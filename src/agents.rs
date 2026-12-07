// retmux only, tmux 3.8 has nothing like it.
//
// Agent panes: a pane whose foreground process has the name of a known agent (Claude Code,
// Codex and so on) gets a state: working, blocked, done or idle. The state does not come from the
// output of the pane: clocks, countdowns and redraws after a change of focus write output while
// the agent does nothing. It comes from signs that an agent shows on purpose (the title, the
// progress bar and the text at the bottom of the screen), read once a second, and from the bell.
use std::{
    cell::{Cell, RefCell},
    collections::BTreeMap,
};

use crate::options_::options_get_user;
use crate::*;

/// What an agent does.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AgentState {
    /// It shows a sign of work.
    Working,
    /// It needs input: it rang the bell, or it shows a dialog.
    Blocked,
    /// It stopped working and nobody saw the pane.
    Done,
    /// It does nothing, or it stopped working and somebody saw the pane.
    Idle,
}

impl AgentState {
    pub fn as_str(self) -> &'static str {
        match self {
            AgentState::Working => "working",
            AgentState::Blocked => "blocked",
            AgentState::Done => "done",
            AgentState::Idle => "idle",
        }
    }

    /// The state that a program reports with a word: `Ok(None)` for "none", which takes the
    /// state away.
    pub fn parse_report(word: &[u8]) -> Result<Option<AgentState>, ()> {
        match word {
            b"working" => Ok(Some(AgentState::Working)),
            b"blocked" => Ok(Some(AgentState::Blocked)),
            b"done" => Ok(Some(AgentState::Done)),
            b"idle" => Ok(Some(AgentState::Idle)),
            b"none" => Ok(None),
            _ => Err(()),
        }
    }
}

/// What a program says about itself with a Program Status report (OSC 7501).
#[derive(Debug, PartialEq, Eq)]
pub struct ProgramStatus {
    /// The state; `None` is "clear": the program takes its state away.
    pub state: Option<AgentState>,
    /// The name of the program, if it gave a good one.
    pub app: Option<Vec<u8>>,
}

/// The most bytes of a report.
const PROGRAM_STATUS_MAX: usize = 4096;
/// The most bytes of an app name.
const APP_MAX: usize = 32;

/// The report in the payload of an OSC 7501 (after "7501;"): pairs `key=value` split by ":". A
/// report that has no state, an unknown state, an id (a child record: retmux keeps one record for a
/// pane), a pair that is not `key=value` with a key of lower case letters, or more than
/// `PROGRAM_STATUS_MAX` bytes is ignored (`None`). A bad app name only drops the app. Other keys
/// are ignored; of a repeated key the last wins; space around keys and values goes.
pub fn parse_program_status(payload: &[u8]) -> Option<ProgramStatus> {
    if payload.len() > PROGRAM_STATUS_MAX {
        return None;
    }
    let mut state = None;
    let mut app = None;
    for pair in payload.split(|&b| b == b':') {
        let eq = pair.iter().position(|&b| b == b'=')?;
        let key = pair[..eq].trim_ascii();
        let value = pair[eq + 1..].trim_ascii();
        if key.is_empty() || !key.iter().all(u8::is_ascii_lowercase) {
            return None;
        }
        match key {
            b"id" => return None,
            b"state" => state = Some(value),
            b"app" => app = Some(value),
            _ => (),
        }
    }
    let state = match state? {
        b"idle" => Some(AgentState::Idle),
        b"working" => Some(AgentState::Working),
        b"blocked" => Some(AgentState::Blocked),
        b"done" | b"error" => Some(AgentState::Done),
        b"clear" => None,
        _ => return None,
    };
    let app = app
        .filter(|a| {
            (1..=APP_MAX).contains(&a.len())
                && a.iter()
                    .all(|&b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'.' | b'+' | b'-'))
        })
        .map(<[u8]>::to_vec);
    Some(ProgramStatus { state, app })
}

/// What the signs on the screen of a pane say about its agent.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Signal {
    /// No sign.
    Nothing,
    /// A sign of work.
    Working,
    /// A dialog that waits for the user.
    Blocked,
}

/// A thing that can change the state of an agent.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AgentEvent {
    /// The pane rang the bell.
    Bell,
    /// The tick looked at the signs of the pane. `quiet` is true when the agent showed no sign of
    /// work for a while.
    Tick { signal: Signal, quiet: bool },
    /// A client shows the pane.
    Seen,
    /// A program says what the state is.
    Report(AgentState),
}

/// The state after an event. An agent that has a reported state only takes reports. `seen` is
/// true when the window of the pane is the current window of an attached client.
pub fn next_state(state: AgentState, reported: bool, event: AgentEvent, seen: bool) -> AgentState {
    match event {
        AgentEvent::Report(AgentState::Done) if seen => AgentState::Idle,
        AgentEvent::Report(reported_state) => reported_state,
        // Seeing a done agent is not a guess: it is idle for a reported agent too.
        AgentEvent::Seen if state == AgentState::Done => AgentState::Idle,
        _ if reported => state,
        AgentEvent::Bell => AgentState::Blocked,
        AgentEvent::Tick {
            signal: Signal::Blocked,
            ..
        } => AgentState::Blocked,
        AgentEvent::Tick {
            signal: Signal::Working,
            ..
        } => AgentState::Working,
        AgentEvent::Tick {
            signal: Signal::Nothing,
            quiet,
        } => match state {
            AgentState::Working if !quiet => AgentState::Working,
            // Work that stopped, a dialog that went away and a done agent: nobody needs to be told
            // about a pane that somebody sees.
            AgentState::Working | AgentState::Blocked | AgentState::Done if seen => {
                AgentState::Idle
            }
            AgentState::Working => AgentState::Done,
            AgentState::Blocked | AgentState::Done | AgentState::Idle => state,
        },
        AgentEvent::Seen => state,
    }
}

/// What the signs of a pane are read from.
#[derive(Debug, Default)]
pub struct PaneView {
    /// The title of the pane.
    pub title: Vec<u8>,
    /// The progress bar (OSC 9;4) is shown, in the state normal or indeterminate.
    pub progress: bool,
    /// The lines at the bottom of the screen that are not empty, the last line last, as text with
    /// no escape sequences and no trailing spaces.
    pub lines: Vec<Vec<u8>>,
}

/// How many of the bottom lines can show a dialog or a bar.
const DIALOG_LINES: usize = 12;
/// How many of the bottom lines can show text of work.
const WORK_LINES: usize = 8;
/// The first and the last char of the spinners in a title: braille (pi, omp and others) and half
/// circles (Claude Code 2.1.228 and later).
const SPINNERS: [(char, char); 2] = [('\u{2800}', '\u{28ff}'), ('\u{25d0}', '\u{25d3}')];
/// Text of work, compared in lower case: Claude Code ("esc to interrupt", "ctrl+c to interrupt",
/// "esc again to interrupt") and opencode ("esc interrupt").
const WORK_TEXT_CI: [&str; 2] = ["to interrupt", "esc interrupt"];
/// The loader of pi and omp, case as it is.
const LOADER: &str = "Working...";
/// The loader of pi and omp in a border: a braille spinner, then this.
const LOADER_AFTER_SPINNER: &str = " Working";
/// The progress bar of opencode: this many of these chars in a row (its logo uses neither).
const BAR_CHARS: [char; 2] = ['■', '⬝'];
const BAR_LEN: usize = 4;
/// Dialogs, compared in lower case: Claude Code asks "Do you want to ..." and shows "Esc to
/// cancel", and some agents say "Waiting for permission" (the first two need both).
const DIALOG_ASK_CI: &str = "do you want to";
const DIALOG_CANCEL_CI: &str = "esc to cancel";
const DIALOG_WAIT_CI: [&str; 2] = ["waiting for permission", "permission required"];

fn is_spinner(c: char) -> bool {
    SPINNERS
        .iter()
        .any(|&(first, last)| (first..=last).contains(&c))
}

fn is_braille(c: char) -> bool {
    ('\u{2800}'..='\u{28ff}').contains(&c)
}

/// True if `line` has `BAR_LEN` of one bar char in a row.
fn has_bar(line: &str) -> bool {
    BAR_CHARS
        .iter()
        .any(|&bar| line.contains(&bar.to_string().repeat(BAR_LEN)))
}

/// True if `line` has a braille char followed by `LOADER_AFTER_SPINNER`.
fn has_spinner_loader(line: &str) -> bool {
    line.match_indices(LOADER_AFTER_SPINNER)
        .any(|(i, _)| line[..i].chars().next_back().is_some_and(is_braille))
}

/// What the signs of a pane say. The text is only compared here: bytes that are not UTF-8 never
/// match, and nothing is stored.
pub fn signal_of(view: &PaneView) -> Signal {
    let all: Vec<String> = view
        .lines
        .iter()
        .map(|l| String::from_utf8_lossy(l).into_owned())
        .collect();
    let bottom = &all[all.len().saturating_sub(DIALOG_LINES)..];
    let lower: Vec<String> = bottom.iter().map(|l| l.to_ascii_lowercase()).collect();
    let has = |needle: &str| lower.iter().any(|l| l.contains(needle));
    if (has(DIALOG_ASK_CI) && has(DIALOG_CANCEL_CI)) || DIALOG_WAIT_CI.iter().any(|n| has(n)) {
        return Signal::Blocked;
    }

    let title = String::from_utf8_lossy(&view.title);
    let mut title_chars = title.chars();
    let spinner = title_chars.next().is_some_and(is_spinner) && title_chars.next() == Some(' ');
    let work_from = bottom.len().saturating_sub(WORK_LINES);
    let text = bottom[work_from..]
        .iter()
        .zip(&lower[work_from..])
        .any(|(l, ci)| {
            WORK_TEXT_CI.iter().any(|n| ci.contains(n))
                || l.contains(LOADER)
                || has_spinner_loader(l)
        });
    if spinner || view.progress || text || bottom.iter().any(|l| has_bar(l)) {
        Signal::Working
    } else {
        Signal::Nothing
    }
}

/// How long an agent must show no sign of work before it is quiet.
const QUIET_MS: u64 = 3000;
/// How long a name check is good for.
const CHECK_MS: u64 = 1000;

/// The value of the global user option `name`, if it is set.
fn global_user_option(name: &str) -> Option<Vec<u8>> {
    // SAFETY: the global session options are set when the server starts and never freed before it
    // ends.
    let oo = unsafe {
        let global = GLOBAL_S_OPTIONS;
        &*global
    };
    options_get_user(oo, name).map(<[u8]>::to_vec)
}

/// The options of the agent search: @agents-names (the names that the user adds to the known
/// agent names) and @agents-ignore (the runs left out; its default when it is not set).
fn search_options() -> (Vec<u8>, Vec<u8>) {
    (
        global_user_option("@agents-names").unwrap_or_default(),
        global_user_option("@agents-ignore")
            .unwrap_or_else(|| crate::agent_detect::DEFAULT_IGNORE.as_bytes().to_vec()),
    )
}

/// The agent of the foreground job of the pane terminal `fd`, whose shell is `pid`.
fn pane_agent(fd: i32, pid: i32) -> Option<Found> {
    let (names, ignore) = search_options();
    foreground_agent(fd, pid, &names, &ignore)
}

/// Where the state of an agent comes from.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Source {
    /// The signs on the screen and the bell.
    Guessed,
    /// The command set-agent-state.
    Command,
    /// A program report (OSC 7501). `group` is the foreground process group of the pane at the
    /// last report: the record ends when another group is in front.
    Program { group: Option<i32> },
}

impl Source {
    /// A reported state: signs and bells do not change it.
    fn reported(self) -> bool {
        self != Source::Guessed
    }
}

/// One agent pane.
struct Agent {
    name: Vec<u8>,
    state: AgentState,
    source: Source,
    /// Time of the last tick or report that saw a sign of work, in ms of the monotonic clock.
    last_working: u64,
    /// Where the agent works, as the last tick saw it.
    place: Option<Place>,
    /// The session ID that the agent reported, if any.
    session: Option<AgentSession>,
    /// The program gave the name itself (OSC 7501 `app=`): a guess from the process name does
    /// not replace it.
    own_name: bool,
}

/// A session ID that an agent reported with `set-agent-state -i`.
#[derive(Clone, Debug, PartialEq, Eq)]
struct AgentSession {
    id: Vec<u8>,
    /// The foreground process group of the pane when the ID came: the ID goes when another group
    /// is in front. `None` when the system did not say; then the ID stays.
    group: Option<i32>,
}

impl Agent {
    /// Take the name that the process name gives (a guess), as its main name. A name that the
    /// program gave itself stays.
    fn guess_name(&mut self, name: &[u8]) {
        if !self.own_name {
            self.name = crate::persist_state::main_agent_name(name).to_vec();
        }
    }

    /// Apply an event. True if the state changed.
    fn apply(&mut self, event: AgentEvent, seen: bool) -> bool {
        let state = next_state(self.state, self.source.reported(), event, seen);
        let changed = state != self.state;
        self.state = state;
        changed
    }
}

type AgentMap = BTreeMap<PaneId, Agent>;

thread_local! {
    static AGENTS: RefCell<AgentMap> = const { RefCell::new(BTreeMap::new()) };
    /// Counts the changes of the session IDs of the agents.
    static SESSION_GENERATION: Cell<u64> = const { Cell::new(0) };
}

/// What the tick needs to know about a live pane.
struct PaneInfo {
    /// What the name check finds now. Only a guessed agent needs it.
    found: Option<Found>,
    seen: bool,
    /// The signs on the screen. Only a guessed agent needs them.
    signal: Signal,
    /// The foreground process group of the pane. Only an agent that a program reported needs it.
    group: Option<i32>,
    /// Where the pane works now.
    place: Option<Place>,
}

/// True if the program that reported in the foreground group `old` has ended: another group is in
/// front now. With no group known at one of the two times nothing says so.
fn group_changed(old: Option<i32>, now: Option<i32>) -> bool {
    matches!((old, now), (Some(old), Some(now)) if old != now)
}

/// True if the record of a program that reported stays after a tick. It stays while the program
/// runs. When the program has ended, only a done state that nobody has seen stays, until a client
/// shows the pane; working, blocked, idle and seen done go.
fn program_stays(state: AgentState, group_changed: bool, seen: bool) -> bool {
    !group_changed || (state == AgentState::Done && !seen)
}

/// True if the name of a pane last checked at `checked` must be read again for an output. Panes
/// that are not agents are checked too, so a busy pane does not read /proc for each output.
fn name_check_due(checked: u64, now: u64) -> bool {
    checked == 0 || now.saturating_sub(checked) >= CHECK_MS
}

/// The `name` of `apply_output` from what a name check found: a check that cannot tell is as no
/// check.
fn checked_name(found: Option<Found>) -> Option<Option<Vec<u8>>> {
    match found {
        Some(Found::Unsure) => None,
        _ => Some(found.and_then(Found::name)),
    }
}

/// Apply an output of pane `id`: it finds a new agent and loses one whose name is gone, and it
/// changes no state. `name` is `Some` when the name was read: then `Some(Some(name))` is an agent
/// name and `Some(None)` is no agent name. True if something visible changed.
fn apply_output(map: &mut AgentMap, id: PaneId, name: Option<Option<Vec<u8>>>, now: u64) -> bool {
    let mut changed = false;
    match name {
        Some(Some(name)) => {
            let agent = map.entry(id).or_insert_with(|| {
                changed = true;
                Agent {
                    name: Vec::new(),
                    state: AgentState::Idle,
                    source: Source::Guessed,
                    last_working: now,
                    place: None,
                    session: None,
                    own_name: false,
                }
            });
            agent.guess_name(&name);
        }
        Some(None) if map.get(&id).is_some_and(|a| !a.source.reported()) => {
            map.remove(&id);
            return true;
        }
        Some(None) | None => (),
    }
    changed
}

/// Apply a bell of pane `id`. True if the state changed.
fn apply_bell(map: &mut AgentMap, id: PaneId, seen: bool) -> bool {
    map.get_mut(&id)
        .is_some_and(|a| a.apply(AgentEvent::Bell, seen))
}

/// A report of a state for a pane.
struct StateReport<'a> {
    /// `None` takes the pane out of the map (guessing starts again at its next output).
    state: Option<AgentState>,
    source: Source,
    /// The name of the agent if the pane is not an agent yet.
    name: &'a [u8],
    /// `name` is also the new name of an agent that is known (a program that names itself).
    rename: bool,
}

/// Apply a report for pane `id`. A pane that is not an agent becomes one. True if something
/// visible changed.
fn apply_report(
    map: &mut AgentMap,
    id: PaneId,
    report: &StateReport,
    now: u64,
    seen: bool,
) -> bool {
    let Some(state) = report.state else {
        return map.remove(&id).is_some();
    };
    let name = crate::persist_state::main_agent_name(report.name);
    let mut changed = false;
    let agent = map.entry(id).or_insert_with(|| {
        changed = true;
        Agent {
            name: name.to_vec(),
            state,
            source: report.source,
            last_working: now,
            place: None,
            session: None,
            own_name: report.rename,
        }
    });
    agent.source = report.source;
    if report.rename {
        agent.own_name = true;
        if agent.name != name {
            agent.name = name.to_vec();
            changed = true;
        }
    }
    if state == AgentState::Working {
        agent.last_working = now;
    }
    changed |= agent.apply(AgentEvent::Report(state), seen);
    changed
}

/// Store the session ID `id` for pane `pane`, from a pane whose foreground group is `group`. The
/// source of a known agent does not change. A pane that is not an agent becomes one, as a detected
/// program does (`name` is its name). True if something visible changed.
fn apply_session(
    map: &mut AgentMap,
    pane: PaneId,
    name: &[u8],
    id: &[u8],
    group: Option<i32>,
) -> bool {
    let mut changed = false;
    let agent = map.entry(pane).or_insert_with(|| {
        changed = true;
        Agent {
            name: crate::persist_state::main_agent_name(name).to_vec(),
            state: AgentState::Idle,
            source: Source::Guessed,
            last_working: 0,
            place: None,
            session: None,
            own_name: false,
        }
    });
    agent.session = Some(AgentSession {
        id: id.to_vec(),
        group,
    });
    changed
}

/// The agent name and the session ID of pane `pane`, if it has both.
fn session_of(map: &AgentMap, pane: PaneId) -> Option<(Vec<u8>, Vec<u8>)> {
    let agent = map.get(&pane)?;
    Some((agent.name.clone(), agent.session.as_ref()?.id.clone()))
}

/// The agent names and session IDs of all panes: two lists are equal if no ID changed.
fn session_ids(map: &AgentMap) -> Vec<(PaneId, Vec<u8>, Vec<u8>)> {
    map.iter()
        .filter_map(|(&pane, a)| Some((pane, a.name.clone(), a.session.as_ref()?.id.clone())))
        .collect()
}

/// The work of one tick. `infos` has the live panes: an agent whose pane is not in it is gone.
/// True if something visible changed. A new place is a change that shows, but it makes no notice:
/// a notice follows from a state.
fn apply_tick(map: &mut AgentMap, now: u64, infos: &BTreeMap<PaneId, PaneInfo>) -> bool {
    let mut changed = false;
    map.retain(|id, agent| {
        let Some(info) = infos.get(id) else {
            changed = true;
            return false;
        };
        // The program that gave the session ID has ended: the ID is old. This shows nowhere, so
        // it is no change here (agents_update sees it in the list of the IDs).
        if agent
            .session
            .as_ref()
            .is_some_and(|s| group_changed(s.group, info.group))
        {
            agent.session = None;
        }
        match agent.source {
            Source::Guessed => {
                // A program that exits can leave the agent quiet: look at the name again.
                match &info.found {
                    Some(Found::Agent(name)) => agent.guess_name(name),
                    Some(Found::Unsure) => (),
                    None | Some(Found::Ignored) => {
                        changed = true;
                        return false;
                    }
                }
                if info.signal == Signal::Working {
                    agent.last_working = now;
                }
                let quiet = now.saturating_sub(agent.last_working) >= QUIET_MS;
                let event = AgentEvent::Tick {
                    signal: info.signal,
                    quiet,
                };
                changed |= agent.apply(event, info.seen);
            }
            Source::Command => (),
            Source::Program { group } => {
                let ended = group_changed(group, info.group);
                if !program_stays(agent.state, ended, info.seen) {
                    changed = true;
                    return false;
                }
            }
        }
        if info.seen {
            changed |= agent.apply(AgentEvent::Seen, info.seen);
        }
        if agent.place != info.place {
            agent.place.clone_from(&info.place);
            changed = true;
        }
        true
    });
    changed
}

/// True if a client that is not a control client shows the window of the pane as its current
/// window.
unsafe fn pane_seen(wp: *mut window_pane) -> bool {
    // SAFETY: the caller gives a valid pane; the session and the winlink of a client are valid
    // while the client is in the table.
    unsafe {
        let w = (*wp).window;
        all_clients().any(|c| {
            let c = c.as_ptr();
            let s = (*c).session;
            !s.is_null()
                && !(*c)
                    .flags
                    .intersects(CLIENT_UNATTACHEDFLAGS | client_flag::CONTROL)
                && !(*s).curw.is_null()
                && std::ptr::eq((*(*s).curw).window, w)
        })
    }
}

/// The state of the agent in pane `id`, if the pane is an agent.
pub fn agent_state(id: PaneId) -> Option<AgentState> {
    AGENTS.with_borrow(|map| map.get(&id).map(|a| a.state))
}

/// The agent name and the session ID of the agent in pane `id`, if it reported an ID.
pub fn agent_session(id: PaneId) -> Option<(Vec<u8>, Vec<u8>)> {
    AGENTS.with_borrow(|map| session_of(map, id))
}

/// A number that grows each time a session ID, or the name of an agent that has one, changes.
pub fn agents_session_generation() -> u64 {
    SESSION_GENERATION.get()
}

/// True if at least one agent exists on the server.
pub fn agents_any() -> bool {
    AGENTS.with_borrow(|map| !map.is_empty())
}

/// The name, the state and the place of the agent in pane `id`, if the pane is an agent.
pub fn agent_get(id: PaneId) -> Option<(Vec<u8>, AgentState, Option<Place>)> {
    AGENTS.with_borrow(|map| {
        map.get(&id)
            .map(|a| (a.name.clone(), a.state, a.place.clone()))
    })
}

impl AgentState {
    /// How much the state needs the user: blocked, done, working, idle.
    fn urgency(self) -> u8 {
        match self {
            AgentState::Blocked => 3,
            AgentState::Done => 2,
            AgentState::Working => 1,
            AgentState::Idle => 0,
        }
    }
}

/// The state that needs the user most, `None` for no state.
fn most_urgent(states: impl IntoIterator<Item = AgentState>) -> Option<AgentState> {
    states.into_iter().max_by_key(|state| state.urgency())
}

/// The most urgent state of the agents in the panes of window `w`, `None` if it has no agent.
pub unsafe fn window_agent_state(w: *mut window) -> Option<AgentState> {
    // SAFETY: the caller gives a valid window; its panes are valid while it is.
    unsafe {
        most_urgent(
            tailq_foreach::<_, discr_entry>(&raw mut (*w).panes)
                .filter_map(|wp| agent_state(PaneId((*wp.as_ptr()).id))),
        )
    }
}

/// True if the pane with this ID is seen. A pane that is gone counts as seen: nobody needs a
/// message about it.
fn pane_id_seen(id: PaneId) -> bool {
    // SAFETY: find gives a live pane.
    unsafe { with_state(|s| s.panes.find(id)).is_none_or(|wp| pane_seen(wp.as_ptr())) }
}

/// The state of each agent.
fn states(map: &AgentMap) -> BTreeMap<PaneId, AgentState> {
    map.iter().map(|(id, a)| (*id, a.state)).collect()
}

/// The panes that get a message after a change, with the state they got: the agents whose state
/// is now done or blocked, and was another one (or none), and that nobody sees.
fn notices(
    before: &BTreeMap<PaneId, AgentState>,
    after: &BTreeMap<PaneId, AgentState>,
    seen: impl Fn(PaneId) -> bool,
) -> Vec<(PaneId, AgentState)> {
    after
        .iter()
        .filter(|&(id, &state)| {
            matches!(state, AgentState::Done | AgentState::Blocked)
                && before.get(id) != Some(&state)
                && !seen(*id)
        })
        .map(|(id, &state)| (*id, state))
        .collect()
}

/// The text of a message for an agent in `session:window.pane` that is done or blocked.
fn notice_text(name: &[u8], session: &str, window: i32, pane: u32, state: AgentState) -> Vec<u8> {
    let what = if state == AgentState::Blocked {
        "needs input"
    } else {
        "is done"
    };
    [
        b"agent ",
        name,
        format!(" in {session}:{window}.{pane} {what}").as_bytes(),
    ]
    .concat()
}

/// The user event that a notice for `state` fires.
fn agent_event(state: AgentState) -> &'static str {
    if state == AgentState::Blocked {
        "@agent-blocked"
    } else {
        "@agent-done"
    }
}

/// Fire the user event of a notice, for the agent `name` in pane `wp`, seen as window `wl` of
/// session `s`. The target of the event is the pane; the payload has the session, window, window
/// index, pane, agent name and agent state, so a hook (`set-hook -g @agent-done ...`) has them as
/// the formats `hook_session`, `hook_window`, `hook_window_index`, `hook_pane`, `hook_agent_name`
/// and `hook_agent_state`.
unsafe fn agents_fire_event(
    s: *mut session,
    wl: *mut winlink,
    wp: *mut window_pane,
    name: &[u8],
    state: AgentState,
) {
    // SAFETY: the caller gives a valid session, winlink and pane; the payload takes its own
    // references. The sinks only queue commands, so nothing changes the objects here.
    unsafe {
        let mut ep = event_payload_create();
        let mut fs: cmd_find_state = zeroed();
        cmd_find_from_winlink_pane(&raw mut fs, wl, wp, cmd_find_flags::empty());
        event_payload_set_target(&mut ep, &raw const fs);
        event_payload_set_session(&mut ep, "session", s);
        event_payload_set_window(&mut ep, "window", (*wl).window);
        event_payload_set_int(&mut ep, "window_index", (*wl).idx);
        event_payload_set_pane(&mut ep, "pane", wp);
        event_payload_set_string(&mut ep, "agent_name", name);
        event_payload_set_string(&mut ep, "agent_state", state.as_str().as_bytes());
        events_fire(agent_event(state), ep);
    }
}

/// The escape sequence that shows a desktop notification on a terminal.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum NotifyOsc {
    Osc9,
    Osc99,
    Osc777,
}

/// What the server knows about the terminal of a client.
struct TerminalInfo<'a> {
    /// `TERM_PROGRAM` and `LC_TERMINAL` of the client environment, empty if not set.
    term_program: &'a [u8],
    lc_terminal: &'a [u8],
    /// `KITTY_WINDOW_ID` is set and not empty.
    kitty: bool,
    /// The XTVERSION reply (`client.term_type`), empty if none yet.
    term_type: &'a [u8],
    /// TERM of the client (`client.term_name`).
    term: &'a [u8],
}

/// The sequence that the terminal of a client understands, if one is known. The environment goes
/// first (local and exact), then the XTVERSION reply (it covers ssh, where the environment is not
/// sent), then TERM. A terminal that is tmux gets none: the outer terminal is not known, and
/// passthrough is off by default.
fn terminal_osc(t: &TerminalInfo) -> Option<NotifyOsc> {
    match t.term_program {
        b"tmux" => return None,
        b"ghostty" | b"iTerm.app" | b"WezTerm" => return Some(NotifyOsc::Osc9),
        _ => (),
    }
    if t.lc_terminal == b"iTerm2" {
        return Some(NotifyOsc::Osc9);
    }
    if t.kitty {
        return Some(NotifyOsc::Osc99);
    }
    let ty = t.term_type;
    if ty.starts_with(b"tmux ") {
        return None;
    }
    if ty.starts_with(b"kitty(") {
        return Some(NotifyOsc::Osc99);
    }
    if [&b"ghostty "[..], b"iTerm2 ", b"WezTerm "]
        .iter()
        .any(|p| ty.starts_with(p))
    {
        return Some(NotifyOsc::Osc9);
    }
    if ty.starts_with(b"foot(") {
        return Some(NotifyOsc::Osc777);
    }
    match t.term {
        b"xterm-kitty" => Some(NotifyOsc::Osc99),
        b"xterm-ghostty" => Some(NotifyOsc::Osc9),
        term if term.windows(7).any(|w| w == b"wezterm") => Some(NotifyOsc::Osc9),
        term if term.starts_with(b"foot") => Some(NotifyOsc::Osc777),
        _ => None,
    }
}

/// The text for a notification: the text goes into an escape sequence of the terminal, so only
/// text that ends nothing stays (as `fit` in the sidebar). New line, return and tab become a
/// space; other control characters (C0, DEL, C1, also U+009C) and bytes that are not UTF-8 are
/// dropped. This is the trust boundary, not the storage.
fn osc_text(text: &[u8]) -> Vec<u8> {
    let mut out = String::new();
    for chunk in text.utf8_chunks() {
        out.extend(chunk.valid().chars().filter_map(|ch| {
            if matches!(ch, '\n' | '\r' | '\t') {
                Some(' ')
            } else {
                (!ch.is_control()).then_some(ch)
            }
        }));
    }
    out.into_bytes()
}

/// The sequence that shows `text` as a notification.
fn osc_sequence(osc: NotifyOsc, text: &[u8]) -> Vec<u8> {
    let head: &[u8] = match osc {
        NotifyOsc::Osc9 => b"\x1b]9;",
        NotifyOsc::Osc99 => b"\x1b]99;;",
        NotifyOsc::Osc777 => b"\x1b]777;notify;retmux;",
    };
    [head, &osc_text(text), b"\x1b\\"].concat()
}

/// The ways to tell a client about a notice.
#[derive(Debug, Default, PartialEq, Eq)]
struct NotifyChannels {
    /// A desktop notification through the terminal of the client.
    terminal: bool,
    /// A message in the status line.
    message: bool,
    /// A desktop notification that the server shows (once for a notice, not for each client). Only
    /// the global option can name it.
    system: bool,
}

/// The channels that the value of `@agents-notify` names: words split at spaces, commas and tabs.
/// Not set: the terminal only. A value with no known word: no channel.
fn notify_channels(value: Option<&[u8]>) -> NotifyChannels {
    let Some(value) = value else {
        return NotifyChannels {
            terminal: true,
            ..NotifyChannels::default()
        };
    };
    let mut channels = NotifyChannels::default();
    for word in value.split(|b| matches!(b, b' ' | b',' | b'\t')) {
        match word {
            b"terminal" => channels.terminal = true,
            b"message" => channels.message = true,
            b"system" => channels.system = true,
            _ => (),
        }
    }
    channels
}

/// The command that shows `text` as a desktop notification: osascript on macOS, else
/// notify-send. The text is cleaned (as for the terminal) and it is one argument: no shell.
fn system_notify_argv(macos: bool, text: &[u8]) -> Vec<Vec<u8>> {
    let head: &[&str] = if macos {
        &[
            "osascript",
            "-e",
            "on run argv",
            "-e",
            "display notification (item 2 of argv) with title (item 1 of argv)",
            "-e",
            "end run",
            "retmux",
        ]
    } else {
        &["notify-send", "--app-name=retmux", "retmux"]
    };
    head.iter()
        .map(|w| w.as_bytes().to_vec())
        .chain([osc_text(text)])
        .collect()
}

/// Show `text` as a desktop notification with the notifier of the system. The job does not wait
/// for the notifier and has no output; a notifier that is not there only gets a line in the log.
fn notify_system(text: &[u8]) {
    let argv = system_notify_argv(cfg!(target_os = "macos"), text);
    // osc_text keeps no NUL byte, so this cannot fail.
    let Ok(words) = argv
        .into_iter()
        .map(CString::new)
        .collect::<Result<Vec<_>, _>>()
    else {
        return;
    };
    let mut ptrs: Vec<*mut u8> = words.iter().map(|w| w.as_ptr().cast_mut().cast()).collect();
    // SAFETY: job_run copies the arguments before it returns, and `words` outlives the call. No
    // session, environment or callback is given: the job has the global environment, and the
    // server frees it when the notifier has exited and closed its output.
    let job = unsafe {
        job_run(
            null(),
            ptrs.len() as c_int,
            ptrs.as_mut_ptr(),
            null_mut(),
            null_mut(),
            null(),
            None,
            None,
            None,
            null_mut(),
            job_flag::JOB_NOWAIT,
            -1,
            -1,
        )
    };
    if job.is_null() {
        log_debug!("system notification: the notifier did not start");
    }
}

/// The value of the variable `name` in the environment of a client, empty if it is not set.
unsafe fn client_env<'a>(c: *mut client, name: &CStr) -> &'a [u8] {
    // SAFETY: the client and its environment are valid; an entry and its value stay valid while
    // the client does not change them.
    unsafe {
        let env = (*c).environ;
        if env.is_null() {
            return b"";
        }
        let envent = environ_find(env, name.as_ptr().cast());
        if envent.is_null() {
            return b"";
        }
        cstr_bytes((*envent).value.map_or(null(), |v| v.as_ptr())).unwrap_or_default()
    }
}

/// Show `text` as a desktop notification on the terminal of the client, if the terminal is
/// known.
unsafe fn notify_terminal(c: *mut client, text: &[u8]) {
    // SAFETY: the client is valid; the tty buffers the bytes for the event loop.
    unsafe {
        let info = TerminalInfo {
            term_program: client_env(c, c"TERM_PROGRAM"),
            lc_terminal: client_env(c, c"LC_TERMINAL"),
            kitty: !client_env(c, c"KITTY_WINDOW_ID").is_empty(),
            term_type: cstr_bytes((*c).term_type).unwrap_or_default(),
            term: cstr_bytes((*c).term_name).unwrap_or_default(),
        };
        if let Some(osc) = terminal_osc(&info)
            && (*c).tty.flags.intersects(tty_flags::TTY_STARTED)
        {
            tty_puts_(&raw mut (*c).tty, &osc_sequence(osc, text));
        }
    }
}

/// Tell the attached clients that the agent in pane `id` is done or blocked.
unsafe fn agents_notify(id: PaneId, state: AgentState) {
    // SAFETY: find gives a live pane; the sessions and the winlinks are valid while they are
    // found in the tables.
    unsafe {
        let Some(wp) = with_state(|s| s.panes.find(id)).map(NonNull::as_ptr) else {
            return;
        };
        let Some(name) = AGENTS.with_borrow(|map| map.get(&id).map(|a| a.name.clone())) else {
            return;
        };

        // The first session by name that has the window of the pane.
        let w = (*wp).window;
        let Some((s, wl)) = all_sessions().find_map(|s| {
            winlink_find_by_window(&raw mut (*s.as_ptr()).windows, w).map(|wl| (s.as_ptr(), wl))
        }) else {
            return;
        };
        let mut pane = 0;
        if window_pane_index(wp, &raw mut pane) != 0 {
            return;
        }

        let text = notice_text(&name, &(*s).name, (*wl.as_ptr()).idx, pane, state);
        agents_fire_event(s, wl.as_ptr(), wp, &name, state);
        // The system channel is the server's own: the global option, once, with or without clients.
        if notify_channels(options_get_user(&*GLOBAL_S_OPTIONS, "@agents-notify")).system {
            notify_system(&text);
        }
        // No client shows the window of the pane: the pane is not seen, or no message is made.
        for c in all_clients().map(NonNull::as_ptr) {
            if (*c).session.is_null()
                || (*c)
                    .flags
                    .intersects(CLIENT_UNATTACHEDFLAGS | client_flag::CONTROL)
            {
                continue;
            }
            let channels = notify_channels(options_get_user(client_options(&*c), "@agents-notify"));
            if channels.terminal {
                notify_terminal(c, &text);
            }
            if channels.message {
                status_message_set_bytes(c, -1, 1, false, false, &text);
            }
        }
    }
}

/// Called when the state of any agent changed (also when an agent appeared or went away), with
/// the panes that get a message.
fn agents_changed(notices: &[(PaneId, AgentState)]) {
    log_debug!("agents changed");
    agent_sidebar_changed();
    for &(id, state) in notices {
        // SAFETY: no object pointer is kept; the function looks the pane up.
        unsafe { agents_notify(id, state) };
    }
}

/// Run `change` on the map: it says if something visible changed. Then tell what changed, and
/// run the timer if there are agents.
fn agents_update(change: impl FnOnce(&mut AgentMap) -> bool) {
    let before = AGENTS.with_borrow(states);
    let ids = AGENTS.with_borrow(session_ids);
    let changed = AGENTS.with_borrow_mut(change);
    if AGENTS.with_borrow(session_ids) != ids {
        SESSION_GENERATION.set(SESSION_GENERATION.get() + 1);
    }
    if changed {
        let after = AGENTS.with_borrow(states);
        agents_changed(&notices(&before, &after, pane_id_seen));
    }
    agents_timer_update();
}

/// A command reports the state of pane `wp`: `None` takes the state away.
pub unsafe fn agents_report(wp: *mut window_pane, state: Option<AgentState>) {
    // SAFETY: the caller gives a valid pane.
    unsafe { agents_apply_report(wp, state, Source::Command, None) };
}

/// A command reports the session ID `id` (valid) of the agent in pane `wp`. The state and the source
/// of the agent do not change. A pane that is not an agent becomes one, if the foreground program
/// of the pane is a known agent. False if it is not: nothing changed.
pub unsafe fn agents_report_session(wp: *mut window_pane, id: &[u8]) -> bool {
    // SAFETY: the caller gives a valid pane.
    let (pane, fd, pid) = unsafe { (PaneId((*wp).id), (*wp).fd, (*wp).pid) };
    let known = AGENTS.with_borrow(|map| map.contains_key(&pane));
    let name = if known {
        Vec::new()
    } else if let Some(name) = pane_agent(fd, pid).and_then(Found::name) {
        name
    } else {
        return false;
    };
    let group = foreground_pgrp(fd);
    agents_update(|map| apply_session(map, pane, &name, id, group));
    true
}

/// A program in pane `wp` sent a report (OSC 7501): `payload` is what follows "7501;". A report
/// that is not valid is ignored.
pub unsafe fn agents_program_status(wp: *mut window_pane, payload: &[u8]) {
    let Some(status) = parse_program_status(payload) else {
        return;
    };
    // SAFETY: the caller gives a valid pane.
    let group = foreground_pgrp(unsafe { (*wp).fd });
    // SAFETY: the caller gives a valid pane.
    unsafe {
        agents_apply_report(
            wp,
            status.state,
            Source::Program { group },
            status.app.as_deref(),
        );
    }
}

/// Report the state of pane `wp` from `source`. `app` is the name that the program gave itself. A
/// pane that is not an agent yet gets `app`, or else the name of its foreground program.
unsafe fn agents_apply_report(
    wp: *mut window_pane,
    state: Option<AgentState>,
    source: Source,
    app: Option<&[u8]>,
) {
    // SAFETY: the caller gives a valid pane. get_timer has no requirements.
    let (id, fd, pid, now) = unsafe { (PaneId((*wp).id), (*wp).fd, (*wp).pid, get_timer()) };
    let known = AGENTS.with_borrow(|map| map.contains_key(&id));
    let found = if known || state.is_none() {
        None
    } else {
        pane_agent(fd, pid)
    };
    // A run that @agents-ignore leaves out does not make an agent pane, also from its hooks. When
    // the check cannot tell, the report is lost: the next report or output makes the agent.
    if matches!(found, Some(Found::Ignored | Found::Unsure)) {
        return;
    }
    let name = match (app, found) {
        (Some(app), _) => app.to_vec(),
        (None, Some(Found::Agent(name))) => name,
        (None, _) if known || state.is_none() => Vec::new(),
        (None, _) => command_name(&foreground_cmdline(fd).unwrap_or_default()),
    };
    // SAFETY: the caller gives a valid pane.
    let seen = state.is_some() && unsafe { pane_seen(wp) };
    let report = StateReport {
        state,
        source,
        name: &name,
        rename: app.is_some(),
    };
    agents_update(|map| apply_report(map, id, &report, now, seen));
}

/// A pane event that agents care about.
#[derive(Clone, Copy)]
enum PaneEvent {
    /// The pane wrote output.
    Output,
    /// The pane rang the bell.
    Bell,
}

/// Handle a pane event with the pane of its payload.
unsafe fn agents_pane_event(ep: &event_payload, event: PaneEvent) {
    let Some(wp) = event_payload_get_pane(ep, "pane") else {
        return;
    };
    let wp = wp.as_ptr();
    // SAFETY: the payload keeps a reference to the pane.
    let (id, fd, pid) = unsafe { (PaneId((*wp).id), (*wp).fd, (*wp).pid) };
    // SAFETY: get_timer has no requirements.
    let now = unsafe { get_timer() };

    match event {
        PaneEvent::Output => {
            // SAFETY: the payload keeps a reference to the pane.
            let due = unsafe { name_check_due((*wp).agent_checked, now) };
            if due {
                // SAFETY: the payload keeps a reference to the pane.
                unsafe { (*wp).agent_checked = now };
            }
            let name = due.then(|| checked_name(pane_agent(fd, pid))).flatten();
            agents_update(|map| apply_output(map, id, name, now));
        }
        PaneEvent::Bell => {
            let agent = AGENTS.with_borrow(|map| map.contains_key(&id));
            // SAFETY: the payload keeps a reference to the pane.
            let seen = agent && unsafe { pane_seen(wp) };
            agents_update(|map| apply_bell(map, id, seen));
        }
    }
}

unsafe fn agents_activity_cb(_name: &str, ep: &event_payload, _sink_data: *mut c_void) {
    // SAFETY: the callback gets a valid payload.
    unsafe { agents_pane_event(ep, PaneEvent::Output) };
}

unsafe fn agents_bell_cb(_name: &str, ep: &event_payload, _sink_data: *mut c_void) {
    // SAFETY: the callback gets a valid payload.
    unsafe { agents_pane_event(ep, PaneEvent::Bell) };
}

// libevent needs the event at a fixed address. The timer is global: it needs no object.
static mut AGENTS_TIMER: event = unsafe { zeroed() };

/// Run the timer while there are agents, and only then.
fn agents_timer_update() {
    let empty = AGENTS.with_borrow(BTreeMap::is_empty);
    let tv = timeval {
        tv_sec: 1,
        tv_usec: 0,
    };
    // SAFETY: the timer was set by agents_init; the server is one thread.
    unsafe {
        let pending = evtimer_pending(&raw const AGENTS_TIMER, null_mut()) != 0;
        if empty && pending {
            event_del(&raw mut AGENTS_TIMER);
        } else if !empty && !pending {
            evtimer_add(&raw mut AGENTS_TIMER, &raw const tv);
        }
    }
}

/// What the signs of pane `wp` are read from: the title, the progress bar and the bottom lines of
/// the screen that the pane writes to (`base`, not the screen of a mode).
unsafe fn pane_view(wp: *mut window_pane) -> PaneView {
    // SAFETY: the caller gives a valid pane; its base screen and the grid of it are valid. The
    // title is a C string or null. grid_view_string_cells gives a new string that is freed here.
    unsafe {
        let s = &raw mut (*wp).base;
        let progress = matches!(
            (*s).progress_bar.state,
            progress_bar_state::PROGRESS_BAR_NORMAL
                | progress_bar_state::PROGRESS_BAR_INDETERMINATE
        );
        let title = cstr_bytes((*s).title).unwrap_or_default().to_vec();
        let gd = (*s).grid;
        let mut lines = Vec::new();
        for y in (0..(*gd).sy).rev() {
            let line = grid_view_string_cells(gd, 0, y, (*gd).sx);
            let text = cstr_bytes(line).unwrap_or_default().trim_ascii_end();
            if !text.is_empty() {
                lines.push(text.to_vec());
            }
            free_(line);
            if lines.len() == DIALOG_LINES {
                break;
            }
        }
        lines.reverse();
        PaneView {
            title,
            progress,
            lines,
        }
    }
}

/// Where pane `wp` works: its foreground process has the directory. None if the system does not
/// say.
unsafe fn pane_place(wp: *mut window_pane) -> Option<Place> {
    // SAFETY: the caller gives a valid pane. osdep_get_cwd gives null or a C string in a static
    // buffer: it is copied before the next call.
    let dir = unsafe { cstr_bytes(osdep_get_cwd((*wp).fd)) }?;
    (!dir.is_empty()).then(|| place_of(dir, find_home().map(CStr::to_bytes)))
}

unsafe extern "C-unwind" fn agents_timer_cb(_fd: i32, _events: i16, _arg: *mut c_void) {
    // The agents and their sources, copied: the lookups below call other code.
    let ids: Vec<(PaneId, Source, bool)> = AGENTS.with_borrow(|map| {
        map.iter()
            .map(|(id, a)| (*id, a.source, a.session.is_some()))
            .collect()
    });

    let (names, ignore) = search_options();
    let mut infos = BTreeMap::new();
    for (id, source, has_session) in ids {
        // SAFETY: find gives a live pane, and the pane stays valid in this callback.
        unsafe {
            let Some(wp) = with_state(|s| s.panes.find(id)).map(NonNull::as_ptr) else {
                continue;
            };
            if window_pane_exited(wp) {
                continue;
            }
            let guessed = source == Source::Guessed;
            let found = if guessed {
                foreground_agent((*wp).fd, (*wp).pid, &names, &ignore)
            } else {
                None
            };
            let signal = if guessed {
                signal_of(&pane_view(wp))
            } else {
                Signal::Nothing
            };
            let group = if has_session || matches!(source, Source::Program { .. }) {
                foreground_pgrp((*wp).fd)
            } else {
                None
            };
            infos.insert(
                id,
                PaneInfo {
                    found,
                    seen: pane_seen(wp),
                    signal,
                    group,
                    place: pane_place(wp),
                },
            );
        }
    }

    // SAFETY: get_timer has no requirements.
    let now = unsafe { get_timer() };
    agents_update(|map| apply_tick(map, now, &infos));
    // shortcut: a change of @agents-sidebar while no agent exists applies at the next client start,
    // session change, toggle or agent. options_push_changes would apply it at once, but it is
    // C-shaped code and AGENTS.md rule 4 asks for its rewrite first.
    agent_sidebar_schedule();
}

/// Set the timer and the event sinks: once, when the server starts.
pub fn agents_init() {
    // SAFETY: the timer is set once, before the loop runs.
    unsafe { evtimer_set_no_args(&raw mut AGENTS_TIMER, agents_timer_cb) };
    events_add_sink("pane-activity", agents_activity_cb, null_mut());
    events_add_sink("pane-bell", agents_bell_cb, null_mut());
    agent_sidebar_init();
}

#[cfg(test)]
mod tests {
    use super::*;
    use AgentEvent::*;
    use AgentState::*;

    const STATES: [AgentState; 4] = [Working, Blocked, Done, Idle];

    /// The events of a tick for each signal, quiet or not.
    fn ticks(signal: Signal) -> [AgentEvent; 2] {
        [true, false].map(|quiet| Tick { signal, quiet })
    }

    #[test]
    fn guessed_bell() {
        for state in STATES {
            for seen in [false, true] {
                assert_eq!(next_state(state, false, Bell, seen), Blocked);
            }
        }
    }

    #[test]
    fn guessed_tick_with_a_dialog_blocks() {
        for state in STATES {
            for event in ticks(Signal::Blocked) {
                for seen in [false, true] {
                    assert_eq!(next_state(state, false, event, seen), Blocked);
                }
            }
        }
    }

    #[test]
    fn guessed_tick_with_a_sign_of_work_works() {
        for state in STATES {
            for event in ticks(Signal::Working) {
                for seen in [false, true] {
                    assert_eq!(next_state(state, false, event, seen), Working);
                }
            }
        }
    }

    #[test]
    fn guessed_tick_with_no_sign() {
        let tick = |state, quiet, seen| {
            let event = Tick {
                signal: Signal::Nothing,
                quiet,
            };
            next_state(state, false, event, seen)
        };
        // Working: it stays working until it is quiet, then done (idle when seen).
        assert_eq!(tick(Working, false, false), Working);
        assert_eq!(tick(Working, false, true), Working);
        assert_eq!(tick(Working, true, false), Done);
        assert_eq!(tick(Working, true, true), Idle);
        // Blocked and done: they stay until somebody sees the pane.
        for quiet in [false, true] {
            assert_eq!(tick(Blocked, quiet, false), Blocked);
            assert_eq!(tick(Blocked, quiet, true), Idle);
            assert_eq!(tick(Done, quiet, false), Done);
            assert_eq!(tick(Done, quiet, true), Idle);
            // Idle stays idle.
            assert_eq!(tick(Idle, quiet, false), Idle);
            assert_eq!(tick(Idle, quiet, true), Idle);
        }
    }

    #[test]
    fn seen_turns_done_to_idle_only() {
        assert_eq!(next_state(Done, false, Seen, true), Idle);
        for state in [Working, Blocked, Idle] {
            assert_eq!(next_state(state, false, Seen, true), state);
        }
    }

    #[test]
    fn reported_ignores_what_it_guesses_from() {
        let signals = [Signal::Nothing, Signal::Working, Signal::Blocked];
        for state in STATES {
            let ticks = signals.into_iter().flat_map(ticks);
            for event in ticks.chain([Bell]) {
                for seen in [false, true] {
                    assert_eq!(next_state(state, true, event, seen), state);
                }
            }
        }
    }

    #[test]
    fn seen_turns_a_reported_done_to_idle_only() {
        for state in STATES {
            let want = if state == Done { Idle } else { state };
            assert_eq!(next_state(state, true, Seen, true), want);
        }
    }

    #[test]
    fn report_sets_the_state() {
        for state in STATES {
            for reported in [false, true] {
                assert_eq!(next_state(state, reported, Report(Working), false), Working);
                assert_eq!(next_state(state, reported, Report(Blocked), true), Blocked);
                assert_eq!(next_state(state, reported, Report(Done), false), Done);
                assert_eq!(next_state(state, reported, Report(Done), true), Idle);
                assert_eq!(next_state(state, reported, Report(Idle), false), Idle);
            }
        }
    }

    #[test]
    fn state_names() {
        let names: Vec<_> = STATES.iter().map(|s| s.as_str()).collect();
        assert_eq!(names, ["working", "blocked", "done", "idle"]);
    }

    /// What a pane shows: the title, no progress bar, and the lines of `text`.
    fn view(title: &str, text: &str) -> PaneView {
        PaneView {
            title: title.as_bytes().to_vec(),
            progress: false,
            lines: text
                .lines()
                .map(|l| l.trim_end().as_bytes().to_vec())
                .filter(|l| !l.is_empty())
                .collect(),
        }
    }

    // Captures of agents that do nothing, 160 columns wide (the lines are the bottom of the screen).
    const CLAUDE_IDLE: &str = "
 ▐▛███▛█   Claude Code v2.1.337
▝▜██████▀  Opus 5.5 with xhigh effort · Claude Max
 ▝▝   ▝▝   ~/Projects/GITHUB/al-bashkir/tmux-rs
──────────────────────────────────────────────
  Try the new fullscreen renderer?
  · Flicker-free output: no more flashing during long responses
  · Mouse support: click to move your cursor or expand results
  · Selected text auto-copies to your clipboard
  ❯ 1. Yes, try it
    2. Not now
  Enter to confirm · n to cancel
";
    const OMP_IDLE: &str = "
                                            Tip: Lint/type errors piling up? `omp cleanse` (or /cleanse right here)
                                              hunts project diagnostics and fixes them with parallel subagents — 󱊷
                                                                            cancels
──────────────────────────────────────────────
 Update Available
 New version 19.4.4 is available. Run: omp update
──────────────────────────────────────────────
──────────  OpenCode Go · 5h 0% (4h 55m) · 7d 8% (1d 20h) · mo 15% (22d 11h) ·  1.4%/1M 󰁨 ·  1M ·
❯
──────────────────────────────────────────────
 󰵗 ·  kzn ·  DeepSeek V4.1 Flash 1017 ·  GITHUB/al-bashkir/tmux-rs ·  feat/agents-sidebar ?1 · 󰁑 01a2446f-149d
";
    const OPENCODE_IDLE: &str = "
                                                             █▀▀█ █▀▀█ █▀▀█ █▀▀▄ █▀▀▀ █▀▀█ █▀▀█ █▀▀█
                                                             ▀▀▀▀ █▀▀▀ ▀▀▀▀ ▀▀▀▀ ▀▀▀▀ ▀▀▀▀ ▀▀▀▀ ▀▀▀▀
                                           ┃  Ask anything… \"Fix broken tests\"
                                           ┃  Build · DeepSeek V4.1 Flash 1017 OpenCode Go · max
                                           ╹▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀
                                           …/al-bashkir/tmux-rs:feat/agents-sidebar  shift+tab agents  ctrl+p commands
  ⊙ 0 MCP /mcps
";

    #[test]
    fn captures_of_idle_agents_show_nothing() {
        for (title, text) in [
            ("✳ Claude Code", CLAUDE_IDLE),
            ("π > tmux-rs", OMP_IDLE),
            ("OpenCode", OPENCODE_IDLE),
            ("", ""),
        ] {
            assert_eq!(signal_of(&view(title, text)), Signal::Nothing, "{title}");
        }
    }

    #[test]
    fn the_title_shows_work_with_a_spinner() {
        for title in [
            "⠂ Fix the build",
            "⠿ x",
            "\u{2800} x",
            "◐ Fix the build",
            "◓ x",
        ] {
            assert_eq!(signal_of(&view(title, "")), Signal::Working, "{title}");
        }
        // Not a spinner: another char, no space after it, or no title.
        for title in [
            "✳ Claude Code",
            "⠂Fix",
            "◔ x",
            "◒",
            "x ⠂ y",
            " ⠂ x",
            "Fix ◐",
            "",
        ] {
            assert_eq!(signal_of(&view(title, "")), Signal::Nothing, "{title}");
        }
    }

    #[test]
    fn the_progress_bar_shows_work() {
        let mut v = view("x", CLAUDE_IDLE);
        v.progress = true;
        assert_eq!(signal_of(&v), Signal::Working);
    }

    #[test]
    fn text_at_the_bottom_shows_work() {
        for text in [
            "✻ Thinking… (5s · ↑ 1.2k tokens · esc to interrupt)",
            "⏵⏵ auto mode on · esc to interrupt",
            "  Ctrl+C to interrupt",
            "esc again to INTERRUPT",
            "■■■■⬝⬝⬝⬝  esc interrupt",
            "⠋ Working...",
            "   ⠋ Working...",
            "text Working... more",
            "── ⠙ Working ──────",
            "⠙ Working",
            "■■■■",
            "x ■■■■■■ y",
            "⬝⬝⬝⬝⬝⬝⬝⬝",
            "■■■⬝⬝⬝⬝",
        ] {
            let screen = format!("{CLAUDE_IDLE}{text}\n   \n");
            assert_eq!(signal_of(&view("", &screen)), Signal::Working, "{text}");
        }
        // Not signs: "Working" in prose, other case of "Working...", a short bar, a spinner
        // that is not braille, "interrupt" with no "to".
        for text in [
            "Working on it",
            "working...",
            "WORKING...",
            "Working ⠙",
            "◐ Working",
            "⠙Working",
            "■■■ ⬝⬝⬝ ■■■",
            "interrupt",
            "esc to cancel",
        ] {
            let screen = format!("{CLAUDE_IDLE}{text}\n");
            assert_eq!(signal_of(&view("", &screen)), Signal::Nothing, "{text}");
        }
    }

    #[test]
    fn only_the_bottom_lines_count() {
        let blank = "\n".repeat(30);
        let filler = |n: usize| "idle line\n".repeat(n);
        // A sign that is covered by 8 lines or more of text does not count, a blank line does not
        // count as a line.
        let screen = |sign: &str, below: usize| format!("{sign}\n{blank}{}{blank}", filler(below));
        assert_eq!(
            signal_of(&view("", &screen("esc to interrupt", 7))),
            Signal::Working
        );
        assert_eq!(
            signal_of(&view("", &screen("esc to interrupt", 8))),
            Signal::Nothing
        );
        assert_eq!(
            signal_of(&view("", &screen("⠋ Working...", 7))),
            Signal::Working
        );
        assert_eq!(
            signal_of(&view("", &screen("⠋ Working...", 8))),
            Signal::Nothing
        );
        // A bar of 12 lines is seen and one of 13 is not.
        assert_eq!(signal_of(&view("", &screen("■■■■", 11))), Signal::Working);
        assert_eq!(signal_of(&view("", &screen("■■■■", 12))), Signal::Nothing);
    }

    #[test]
    fn a_dialog_blocks() {
        let claude = "Do you want to proceed?\n❯ 1. Yes\n  2. No\nEsc to cancel · Tab to amend\n";
        assert_eq!(signal_of(&view("", claude)), Signal::Blocked);
        for text in [
            "△ Permission required",
            "permission required",
            "Waiting for permission",
            "WAITING FOR PERMISSION...",
        ] {
            assert_eq!(signal_of(&view("", text)), Signal::Blocked, "{text}");
        }
        // A dialog wins over a sign of work, in the title, the bar and the text.
        let mut v = view("⠂ Fix", &format!("esc to interrupt\n{claude}"));
        v.progress = true;
        assert_eq!(signal_of(&v), Signal::Blocked);
        // A dialog needs both of its lines.
        assert_eq!(
            signal_of(&view("", "Do you want to proceed?\n")),
            Signal::Nothing
        );
        assert_eq!(signal_of(&view("", "Esc to cancel\n")), Signal::Nothing);
        // Only the bottom 12 lines count: 13 lines below hide the dialog.
        let screen = format!("{claude}{}", "idle line\n".repeat(12));
        assert_eq!(signal_of(&view("", &screen)), Signal::Nothing);
    }

    #[test]
    fn text_that_is_not_utf8_is_data() {
        let v = PaneView {
            title: b"\xff\xfe".to_vec(),
            progress: false,
            lines: vec![b"\xff esc to interrupt \xc3".to_vec()],
        };
        assert_eq!(signal_of(&v), Signal::Working);
    }

    /// An agent: `reported` makes the source a command.
    fn agent(state: AgentState, reported: bool, last_working: u64) -> Agent {
        let source = if reported {
            Source::Command
        } else {
            Source::Guessed
        };
        source_agent(state, source, last_working)
    }

    fn source_agent(state: AgentState, source: Source, last_working: u64) -> Agent {
        Agent {
            name: b"claude".to_vec(),
            state,
            source,
            last_working,
            place: None,
            session: None,
            own_name: false,
        }
    }

    /// An agent that a program reported, in the foreground group `group`.
    fn program_agent(state: AgentState, group: i32) -> Agent {
        let source = Source::Program { group: Some(group) };
        source_agent(state, source, 0)
    }

    fn info(name: Option<&[u8]>, seen: bool, signal: Signal) -> PaneInfo {
        PaneInfo {
            found: name.map(|name| Found::Agent(name.to_vec())),
            seen,
            signal,
            group: None,
            place: None,
        }
    }

    /// The report of a command (set-agent-state) that names the agent `name` if it is new.
    fn command_report(state: Option<AgentState>, name: &[u8]) -> StateReport<'_> {
        StateReport {
            state,
            source: Source::Command,
            name,
            rename: false,
        }
    }

    #[test]
    fn output_of_a_new_agent_starts_idle() {
        let mut map = AgentMap::new();
        assert!(apply_output(
            &mut map,
            PaneId(1),
            Some(Some(b"codex".to_vec())),
            10,
        ));
        assert_eq!(map[&PaneId(1)].state, Idle);
        assert_eq!(map[&PaneId(1)].name, b"codex");
        assert_eq!(map[&PaneId(1)].source, Source::Guessed);
        // The same output again changes nothing.
        assert!(!apply_output(&mut map, PaneId(1), None, 20));
        assert!(!apply_output(
            &mut map,
            PaneId(1),
            Some(Some(b"codex".to_vec())),
            30,
        ));
    }

    #[test]
    fn output_does_not_change_a_state() {
        let mut map = AgentMap::new();
        for (id, state) in [(1, Working), (2, Blocked), (3, Done), (4, Idle)] {
            map.insert(PaneId(id), agent(state, false, 7));
            assert!(!apply_output(&mut map, PaneId(id), None, 5000));
            assert!(!apply_output(
                &mut map,
                PaneId(id),
                Some(Some(b"claude".to_vec())),
                5000,
            ));
            assert_eq!(map[&PaneId(id)].state, state);
            assert_eq!(map[&PaneId(id)].last_working, 7);
        }
    }

    #[test]
    fn output_of_a_pane_that_is_not_an_agent() {
        let mut map = AgentMap::new();
        assert!(!apply_output(&mut map, PaneId(1), Some(None), 10));
        assert!(map.is_empty());
    }

    #[test]
    fn a_check_that_cannot_tell_changes_nothing() {
        // An agent that an @agents-ignore entry names, in disk wait: no new agent, and the agent
        // of a pane stays, on output and on the timer.
        let mut map = AgentMap::new();
        assert!(!apply_output(
            &mut map,
            PaneId(1),
            checked_name(Some(Found::Unsure)),
            10
        ));
        assert!(map.is_empty());
        map.insert(PaneId(2), agent(Working, false, 0));
        assert!(!apply_output(
            &mut map,
            PaneId(2),
            checked_name(Some(Found::Unsure)),
            5000
        ));
        let mut infos = BTreeMap::new();
        infos.insert(
            PaneId(2),
            PaneInfo {
                found: Some(Found::Unsure),
                ..info(None, false, Signal::Working)
            },
        );
        apply_tick(&mut map, 6000, &infos);
        assert_eq!(map[&PaneId(2)].state, Working);
        // A check that finds no agent still drops it.
        assert!(apply_output(&mut map, PaneId(2), checked_name(None), 7000));
        assert!(map.is_empty());
    }

    #[test]
    fn output_when_the_name_is_gone() {
        let mut map = AgentMap::new();
        map.insert(PaneId(1), agent(Working, false, 0));
        map.insert(PaneId(2), agent(Idle, true, 0));
        assert!(apply_output(&mut map, PaneId(1), Some(None), 5000));
        assert!(!map.contains_key(&PaneId(1)));
        // A reported agent stays, and its state stays.
        assert!(!apply_output(&mut map, PaneId(2), Some(None), 5000));
        assert_eq!(map[&PaneId(2)].state, Idle);
    }

    #[test]
    fn name_checks_are_one_a_second() {
        assert!(name_check_due(0, 100));
        assert!(!name_check_due(100, 1099));
        assert!(name_check_due(100, 1100));
    }

    #[test]
    fn bell_blocks_a_guessed_agent_only() {
        let mut map = AgentMap::new();
        map.insert(PaneId(1), agent(Working, false, 0));
        map.insert(PaneId(2), agent(Working, true, 0));
        assert!(apply_bell(&mut map, PaneId(1), false));
        assert!(!apply_bell(&mut map, PaneId(2), false));
        assert!(!apply_bell(&mut map, PaneId(3), false));
        assert_eq!(map[&PaneId(1)].state, Blocked);
        assert_eq!(map[&PaneId(2)].state, Working);
    }

    #[test]
    fn tick_with_a_sign_of_work_then_none() {
        let mut map = AgentMap::new();
        map.insert(PaneId(1), agent(Idle, false, 0));
        map.insert(PaneId(2), agent(Idle, false, 0));
        let mut infos = BTreeMap::new();
        infos.insert(PaneId(1), info(Some(b"claude"), false, Signal::Working));
        infos.insert(PaneId(2), info(Some(b"claude"), true, Signal::Working));
        assert!(apply_tick(&mut map, 1000, &infos));
        assert_eq!(map[&PaneId(1)].state, Working);
        assert_eq!(map[&PaneId(2)].state, Working);
        assert_eq!(map[&PaneId(1)].last_working, 1000);
        // The sign is still there: nothing changes.
        assert!(!apply_tick(&mut map, 2000, &infos));
        assert_eq!(map[&PaneId(1)].last_working, 2000);

        // The sign is gone. 2999 ms later it is still working.
        infos.insert(PaneId(1), info(Some(b"claude"), false, Signal::Nothing));
        infos.insert(PaneId(2), info(Some(b"claude"), true, Signal::Nothing));
        assert!(!apply_tick(&mut map, 4999, &infos));
        assert_eq!(map[&PaneId(1)].state, Working);
        // 3000 ms: done when not seen, idle when seen.
        assert!(apply_tick(&mut map, 5000, &infos));
        assert_eq!(map[&PaneId(1)].state, Done);
        assert_eq!(map[&PaneId(2)].state, Idle);
        // Nothing more to do.
        assert!(!apply_tick(&mut map, 6000, &infos));
    }

    #[test]
    fn tick_with_a_dialog_then_none() {
        let mut map = AgentMap::new();
        map.insert(PaneId(1), agent(Working, false, 0));
        let mut infos = BTreeMap::new();
        infos.insert(PaneId(1), info(Some(b"claude"), false, Signal::Blocked));
        assert!(apply_tick(&mut map, 1000, &infos));
        assert_eq!(map[&PaneId(1)].state, Blocked);
        // A dialog is not work: it does not move the time of the last work.
        assert_eq!(map[&PaneId(1)].last_working, 0);
        // The dialog goes away while nobody looks: it stays blocked. Somebody looks: idle.
        infos.insert(PaneId(1), info(Some(b"claude"), false, Signal::Nothing));
        assert!(!apply_tick(&mut map, 9000, &infos));
        assert_eq!(map[&PaneId(1)].state, Blocked);
        infos.insert(PaneId(1), info(Some(b"claude"), true, Signal::Nothing));
        assert!(apply_tick(&mut map, 10_000, &infos));
        assert_eq!(map[&PaneId(1)].state, Idle);
    }

    #[test]
    fn tick_seen_turns_done_to_idle_and_keeps_a_dialog() {
        let mut map = AgentMap::new();
        map.insert(PaneId(1), agent(Done, false, 0));
        map.insert(PaneId(2), agent(Blocked, false, 0));
        let mut infos = BTreeMap::new();
        infos.insert(PaneId(1), info(Some(b"claude"), false, Signal::Nothing));
        infos.insert(PaneId(2), info(Some(b"claude"), false, Signal::Blocked));
        assert!(!apply_tick(&mut map, 10_000, &infos));

        infos.insert(PaneId(1), info(Some(b"claude"), true, Signal::Nothing));
        infos.insert(PaneId(2), info(Some(b"claude"), true, Signal::Blocked));
        assert!(apply_tick(&mut map, 11_000, &infos));
        assert_eq!(map[&PaneId(1)].state, Idle);
        assert_eq!(map[&PaneId(2)].state, Blocked);
    }

    #[test]
    fn tick_drops_dead_panes_and_lost_names() {
        let mut map = AgentMap::new();
        map.insert(PaneId(1), agent(Idle, false, 0));
        map.insert(PaneId(2), agent(Idle, false, 0));
        map.insert(PaneId(3), agent(Idle, true, 0));
        let mut infos = BTreeMap::new();
        // Pane 1 is gone. Pane 2 runs a shell now. Pane 3 has a reported state: its name is
        // not read.
        infos.insert(PaneId(2), info(None, false, Signal::Nothing));
        infos.insert(PaneId(3), info(None, false, Signal::Nothing));
        assert!(apply_tick(&mut map, 10_000, &infos));
        assert_eq!(map.keys().copied().collect::<Vec<_>>(), [PaneId(3)]);
    }

    #[test]
    fn tick_keeps_the_state_of_a_reported_agent() {
        let mut map = AgentMap::new();
        map.insert(PaneId(1), agent(Working, true, 0));
        let mut infos = BTreeMap::new();
        infos.insert(PaneId(1), info(None, true, Signal::Nothing));
        assert!(!apply_tick(&mut map, 100_000, &infos));
        assert_eq!(map[&PaneId(1)].state, Working);
        // Not even a dialog changes it.
        infos.insert(PaneId(1), info(None, true, Signal::Blocked));
        assert!(!apply_tick(&mut map, 101_000, &infos));
        assert_eq!(map[&PaneId(1)].state, Working);
    }

    fn snapshot(states: &[(u32, AgentState)]) -> BTreeMap<PaneId, AgentState> {
        states.iter().map(|&(id, s)| (PaneId(id), s)).collect()
    }

    #[test]
    fn notices_are_for_new_done_and_blocked_states_of_unseen_panes() {
        let before = snapshot(&[
            (1, Working),
            (2, Working),
            (3, Done),
            (4, Working),
            (5, Idle),
        ]);
        let after = snapshot(&[
            (1, Done),
            (2, Blocked),
            (3, Done),
            (4, Idle),
            (5, Working),
            (6, Blocked),
            (7, Working),
        ]);
        let got = notices(&before, &after, |_| false);
        // 3 did not change, 4 and 5 and 7 are not done or blocked, 6 is new.
        assert_eq!(
            got,
            [
                (PaneId(1), Done),
                (PaneId(2), Blocked),
                (PaneId(6), Blocked)
            ]
        );
        // The panes that are seen get no message.
        let got = notices(&before, &after, |id| id == PaneId(2));
        assert_eq!(got, [(PaneId(1), Done), (PaneId(6), Blocked)]);
        // A pane that went away gets none.
        assert!(notices(&after, &before, |_| false).is_empty());
    }

    #[test]
    fn events_of_states() {
        assert_eq!(agent_event(Blocked), "@agent-blocked");
        assert_eq!(agent_event(Done), "@agent-done");
    }

    #[test]
    fn notice_texts() {
        assert_eq!(
            notice_text(b"claude", "main", 1, 0, Done),
            b"agent claude in main:1.0 is done"
        );
        assert_eq!(
            notice_text(b"c\xffx", "a b", 12, 3, Blocked),
            b"agent c\xffx in a b:12.3 needs input"
        );
    }

    #[test]
    fn most_urgent_state() {
        assert_eq!(most_urgent([]), None);
        assert_eq!(most_urgent([Idle, Working]), Some(Working));
        assert_eq!(most_urgent([Done, Working]), Some(Done));
        assert_eq!(most_urgent([Working, Blocked, Done]), Some(Blocked));
        assert_eq!(most_urgent([Idle]), Some(Idle));
    }

    #[test]
    fn channels_of_the_option() {
        let both = NotifyChannels {
            terminal: true,
            message: true,
            system: false,
        };
        let terminal = NotifyChannels {
            terminal: true,
            message: false,
            system: false,
        };
        let message = NotifyChannels {
            terminal: false,
            message: true,
            system: false,
        };
        assert_eq!(notify_channels(None), terminal);
        assert_eq!(notify_channels(Some(b"message")), message);
        assert_eq!(notify_channels(Some(b"terminal,message")), both);
        assert_eq!(notify_channels(Some(b"terminal message")), both);
        assert_eq!(notify_channels(Some(b"none")), NotifyChannels::default());
        assert_eq!(notify_channels(Some(b"")), NotifyChannels::default());
        assert_eq!(notify_channels(Some(b"bogus terminal")), terminal);
    }

    /// The terminal of a client from the environment words (program, `LC_TERMINAL`), the kitty
    /// variable, the XTVERSION reply and TERM.
    fn osc_of(program: &str, lc: &str, kitty: bool, ty: &str, term: &str) -> Option<NotifyOsc> {
        terminal_osc(&TerminalInfo {
            term_program: program.as_bytes(),
            lc_terminal: lc.as_bytes(),
            kitty,
            term_type: ty.as_bytes(),
            term: term.as_bytes(),
        })
    }

    #[test]
    fn terminals_and_their_sequences() {
        use NotifyOsc::*;
        // The environment.
        assert_eq!(osc_of("ghostty", "", false, "", ""), Some(Osc9));
        assert_eq!(osc_of("iTerm.app", "", false, "", ""), Some(Osc9));
        assert_eq!(osc_of("WezTerm", "", false, "", ""), Some(Osc9));
        assert_eq!(osc_of("tmux", "", false, "", ""), None);
        assert_eq!(osc_of("", "iTerm2", false, "", ""), Some(Osc9));
        assert_eq!(osc_of("", "", true, "", ""), Some(Osc99));
        assert_eq!(osc_of("tmux", "", true, "", ""), None);
        // The XTVERSION reply.
        assert_eq!(osc_of("", "", false, "tmux 3.8", ""), None);
        assert_eq!(osc_of("", "", false, "kitty(0.35.2)", ""), Some(Osc99));
        assert_eq!(osc_of("", "", false, "ghostty 1.0.0", ""), Some(Osc9));
        assert_eq!(osc_of("", "", false, "iTerm2 3.5.0", ""), Some(Osc9));
        assert_eq!(osc_of("", "", false, "WezTerm 2024", ""), Some(Osc9));
        assert_eq!(osc_of("", "", false, "foot(1.18.0)", ""), Some(Osc777));
        assert_eq!(osc_of("", "", false, "tmux 3.8", "xterm-kitty"), None);
        // TERM.
        assert_eq!(osc_of("", "", false, "", "xterm-kitty"), Some(Osc99));
        assert_eq!(osc_of("", "", false, "", "xterm-ghostty"), Some(Osc9));
        assert_eq!(osc_of("", "", false, "", "wezterm"), Some(Osc9));
        assert_eq!(osc_of("", "", false, "", "foot-direct"), Some(Osc777));
        assert_eq!(osc_of("", "", false, "", "xterm-256color"), None);
        assert_eq!(
            osc_of("vscode", "", false, "xterm.js(5.0)", "xterm-256color"),
            None
        );
        // The environment wins over the reply.
        assert_eq!(osc_of("ghostty", "", false, "tmux 3.8", ""), Some(Osc9));

        let text = b"agent claude in main:1.0 is done";
        assert_eq!(
            osc_sequence(Osc9, text),
            b"\x1b]9;agent claude in main:1.0 is done\x1b\\"
        );
        assert_eq!(
            osc_sequence(Osc99, text),
            b"\x1b]99;;agent claude in main:1.0 is done\x1b\\"
        );
        assert_eq!(
            osc_sequence(Osc777, text),
            b"\x1b]777;notify;retmux;agent claude in main:1.0 is done\x1b\\"
        );
    }

    #[test]
    fn text_of_a_notification() {
        assert_eq!(osc_text(b"a\x1bb\x07c"), b"abc");
        assert_eq!(osc_text(b"a\nb\tc"), b"a b c");
        assert_eq!(osc_text("\u{9c}x".as_bytes()), b"x");
        assert_eq!(osc_text(b"\xffok"), b"ok");
        assert_eq!(osc_text(b"\xd1\x9c"), b"\xd1\x9c");
        assert_eq!(osc_text(b"a\x7fb"), b"ab");
    }

    #[test]
    fn report_words() {
        assert_eq!(AgentState::parse_report(b"working"), Ok(Some(Working)));
        assert_eq!(AgentState::parse_report(b"blocked"), Ok(Some(Blocked)));
        assert_eq!(AgentState::parse_report(b"done"), Ok(Some(Done)));
        assert_eq!(AgentState::parse_report(b"idle"), Ok(Some(Idle)));
        assert_eq!(AgentState::parse_report(b"none"), Ok(None));
        assert_eq!(AgentState::parse_report(b"Working"), Err(()));
        assert_eq!(AgentState::parse_report(b""), Err(()));
        assert_eq!(AgentState::parse_report(b"\xff"), Err(()));
    }

    #[test]
    fn report_makes_an_agent_of_any_pane() {
        let mut map = AgentMap::new();
        let report = command_report(Some(Blocked), b"vim");
        assert!(apply_report(&mut map, PaneId(1), &report, 10, false));
        assert_eq!(map[&PaneId(1)].state, Blocked);
        assert_eq!(map[&PaneId(1)].name, b"vim");
        assert_eq!(map[&PaneId(1)].source, Source::Command);
        // The same report again changes nothing.
        let report = command_report(Some(Blocked), b"x");
        assert!(!apply_report(&mut map, PaneId(1), &report, 20, false));
        assert_eq!(map[&PaneId(1)].name, b"vim");
    }

    #[test]
    fn report_done_for_a_seen_pane_is_idle() {
        let mut map = AgentMap::new();
        let report = command_report(Some(Done), b"x");
        assert!(apply_report(&mut map, PaneId(1), &report, 10, true));
        assert_eq!(map[&PaneId(1)].state, Idle);
    }

    #[test]
    fn report_takes_over_a_guessed_agent() {
        let mut map = AgentMap::new();
        map.insert(PaneId(1), agent(Working, false, 0));
        let report = command_report(Some(Idle), b"x");
        assert!(apply_report(&mut map, PaneId(1), &report, 10, false));
        assert_eq!(map[&PaneId(1)].state, Idle);
        assert_eq!(map[&PaneId(1)].source, Source::Command);
        assert_eq!(map[&PaneId(1)].name, b"claude");
        // Output does not change it now.
        assert!(!apply_output(&mut map, PaneId(1), None, 20));
        assert_eq!(map[&PaneId(1)].state, Idle);
    }

    #[test]
    fn report_none_takes_the_pane_out() {
        let mut map = AgentMap::new();
        map.insert(PaneId(1), agent(Idle, true, 0));
        let report = command_report(None, b"");
        assert!(apply_report(&mut map, PaneId(1), &report, 10, false));
        assert!(map.is_empty());
        assert!(!apply_report(&mut map, PaneId(1), &report, 10, false));
        // Guessing starts again with the next output.
        assert!(apply_output(
            &mut map,
            PaneId(1),
            Some(Some(b"claude".to_vec())),
            20,
        ));
        assert_eq!(map[&PaneId(1)].state, Idle);
        assert_eq!(map[&PaneId(1)].source, Source::Guessed);
    }

    /// The report of a program in the foreground group `group`.
    fn program_report<'a>(
        state: Option<AgentState>,
        app: Option<&'a [u8]>,
        name: &'a [u8],
    ) -> StateReport<'a> {
        StateReport {
            state,
            source: Source::Program { group: Some(5) },
            name: app.unwrap_or(name),
            rename: app.is_some(),
        }
    }

    #[test]
    fn program_report_makes_an_agent_with_the_app_as_name() {
        let mut map = AgentMap::new();
        let report = program_report(Some(Working), Some(b"omp"), b"zsh");
        assert!(apply_report(&mut map, PaneId(1), &report, 10, false));
        assert_eq!(map[&PaneId(1)].state, Working);
        assert_eq!(map[&PaneId(1)].name, b"omp");
        assert_eq!(map[&PaneId(1)].source, Source::Program { group: Some(5) });
        // No app: a new agent has the name of the process, a known one keeps its name.
        let report = program_report(Some(Idle), None, b"zsh");
        assert!(apply_report(&mut map, PaneId(1), &report, 20, false));
        assert_eq!(map[&PaneId(1)].name, b"omp");
        let report = program_report(Some(Idle), None, b"zsh");
        assert!(apply_report(&mut map, PaneId(2), &report, 20, false));
        assert_eq!(map[&PaneId(2)].name, b"zsh");
        // An app names a known agent again.
        let report = program_report(Some(Idle), Some(b"agy"), b"zsh");
        assert!(apply_report(&mut map, PaneId(1), &report, 30, false));
        assert_eq!(map[&PaneId(1)].name, b"agy");
        assert!(!apply_report(&mut map, PaneId(1), &report, 40, false));
    }

    #[test]
    fn a_name_that_the_program_gives_wins_over_the_guess() {
        let mut map = AgentMap::new();
        assert!(apply_output(
            &mut map,
            PaneId(1),
            Some(Some(b"claude".to_vec())),
            10
        ));
        let report = program_report(Some(Working), Some(b"myagent"), b"claude");
        assert!(apply_report(&mut map, PaneId(1), &report, 20, false));
        assert_eq!(map[&PaneId(1)].name, b"myagent");
        // The next name check sees the process again: the name stays.
        apply_output(&mut map, PaneId(1), Some(Some(b"claude".to_vec())), 2000);
        assert_eq!(map[&PaneId(1)].name, b"myagent");
    }

    #[test]
    fn an_alias_is_shown_as_its_main_name() {
        let mut map = AgentMap::new();
        apply_output(&mut map, PaneId(1), Some(Some(b"claude-code".to_vec())), 10);
        assert_eq!(map[&PaneId(1)].name, b"claude");
        let report = program_report(Some(Working), Some(b"claude-code"), b"claude");
        apply_report(&mut map, PaneId(2), &report, 10, false);
        assert_eq!(map[&PaneId(2)].name, b"claude");
        // A report of the alias does not change the guessed main name.
        assert!(!apply_report(&mut map, PaneId(2), &report, 20, false));
        let report = program_report(Some(Idle), Some(b"antigravity"), b"agy");
        apply_report(&mut map, PaneId(3), &report, 10, false);
        assert_eq!(map[&PaneId(3)].name, b"agy");
    }

    #[test]
    fn program_report_done_for_a_seen_pane_is_idle() {
        let mut map = AgentMap::new();
        let report = program_report(Some(Done), Some(b"omp"), b"");
        assert!(apply_report(&mut map, PaneId(1), &report, 10, true));
        assert_eq!(map[&PaneId(1)].state, Idle);
    }

    #[test]
    fn program_report_takes_over_and_clear_gives_back() {
        let mut map = AgentMap::new();
        map.insert(PaneId(1), agent(Working, false, 0));
        let report = program_report(Some(Idle), None, b"x");
        assert!(apply_report(&mut map, PaneId(1), &report, 10, false));
        assert_eq!(map[&PaneId(1)].source, Source::Program { group: Some(5) });
        // Signs and bells do not change it, and output does not take it out.
        assert!(!apply_bell(&mut map, PaneId(1), false));
        assert!(!apply_output(&mut map, PaneId(1), Some(None), 20));
        assert_eq!(map[&PaneId(1)].state, Idle);
        let report = program_report(None, None, b"");
        assert!(apply_report(&mut map, PaneId(1), &report, 30, false));
        assert!(map.is_empty());
    }

    fn status(payload: &str) -> Option<ProgramStatus> {
        parse_program_status(payload.as_bytes())
    }

    /// The report with this state and app.
    fn expect(state: Option<AgentState>, app: Option<&str>) -> Option<ProgramStatus> {
        Some(ProgramStatus {
            state,
            app: app.map(|a| a.as_bytes().to_vec()),
        })
    }

    #[test]
    fn program_status_of_the_spec_examples() {
        assert_eq!(
            status(
                "state=blocked:kind=permission:app=terraform:\
                 msg=QXBwbHkgMyB0byBhZGQsIDEgdG8gY2hhbmdlLCAwIHRvIGRlc3Ryb3k/"
            ),
            expect(Some(Blocked), Some("terraform"))
        );
        assert_eq!(
            status("state=idle:app=omp"),
            expect(Some(Idle), Some("omp"))
        );
        assert_eq!(status("state=working"), expect(Some(Working), None));
        assert_eq!(status("state=done"), expect(Some(Done), None));
        // An error is a done state.
        assert_eq!(status("state=error:app=x"), expect(Some(Done), Some("x")));
    }

    #[test]
    fn program_status_clear_is_no_state() {
        assert_eq!(status("state=clear"), expect(None, None));
        assert_eq!(status("state=clear:app=omp"), expect(None, Some("omp")));
    }

    #[test]
    fn program_status_ignores_space_and_unknown_keys() {
        assert_eq!(
            status(" state = working : app = omp "),
            expect(Some(Working), Some("omp"))
        );
        assert_eq!(
            status("title=hello:state=idle:progress=50"),
            expect(Some(Idle), None)
        );
        // The last of a repeated key wins.
        assert_eq!(
            status("state=idle:state=working:app=a:app=b"),
            expect(Some(Working), Some("b"))
        );
    }

    #[test]
    fn program_status_that_is_ignored() {
        for payload in [
            "",
            "app=omp",
            "state=sleeping",
            "state=Idle",
            "state=",
            // A child record: retmux keeps the root only.
            "state=idle:id=1",
            "id=1:state=idle",
            // A key that is not lower case letters, a pair with no key or no "=".
            "State=idle",
            "st1=x:state=idle",
            "=x:state=idle",
            "state",
            "state=idle:",
            "state=idle::app=a",
        ] {
            assert_eq!(status(payload), None, "{payload:?}");
        }
        assert_eq!(parse_program_status(b"state=\xff"), None);
    }

    #[test]
    fn program_status_with_a_bad_app_has_no_app() {
        for app in ["", "a b", "a/b", "a\u{e9}", &"x".repeat(33)] {
            let got = status(&format!("state=idle:app={app}"));
            assert_eq!(got, expect(Some(Idle), None), "{app:?}");
        }
        assert_eq!(
            parse_program_status(b"state=idle:app=a\xffb"),
            expect(Some(Idle), None)
        );
        let long = "x".repeat(32);
        assert_eq!(
            status(&format!("state=idle:app={long}")),
            expect(Some(Idle), Some(&long))
        );
        assert_eq!(
            status("state=idle:app=A_b.c+d-e"),
            expect(Some(Idle), Some("A_b.c+d-e"))
        );
        // A bad app that is followed by a good one: the last wins.
        assert_eq!(
            status("state=idle:app=a b:app=ok"),
            expect(Some(Idle), Some("ok"))
        );
    }

    #[test]
    fn program_status_that_is_too_long() {
        let rest = "state=idle:title=";
        let fill = |len: usize| format!("{rest}{}", "a".repeat(len - rest.len()));
        assert_eq!(status(&fill(4096)), expect(Some(Idle), None));
        assert_eq!(status(&fill(4097)), None);
    }

    #[test]
    fn group_changes() {
        assert!(!group_changed(Some(5), Some(5)));
        assert!(group_changed(Some(5), Some(6)));
        // No group is known at one of the two times: nothing says that the program ended.
        assert!(!group_changed(None, Some(6)));
        assert!(!group_changed(Some(5), None));
        assert!(!group_changed(None, None));
    }

    #[test]
    fn a_program_record_stays_until_its_group_goes() {
        for state in STATES {
            for seen in [false, true] {
                assert!(program_stays(state, false, seen));
            }
        }
        // The program ended: only a done state that nobody saw stays.
        for seen in [false, true] {
            assert!(!program_stays(Working, true, seen));
            assert!(!program_stays(Blocked, true, seen));
            assert!(!program_stays(Idle, true, seen));
        }
        assert!(program_stays(Done, true, false));
        assert!(!program_stays(Done, true, true));
    }

    fn group_info(group: i32, seen: bool) -> BTreeMap<PaneId, PaneInfo> {
        let mut infos = BTreeMap::new();
        infos.insert(
            PaneId(1),
            PaneInfo {
                group: Some(group),
                ..info(None, seen, Signal::Working)
            },
        );
        infos
    }

    /// The infos of a tick for pane 1 with the place `place`; the pane shows no sign.
    fn place_info(place: Option<Place>) -> BTreeMap<PaneId, PaneInfo> {
        let mut infos = BTreeMap::new();
        infos.insert(
            PaneId(1),
            PaneInfo {
                place,
                ..info(Some(b"claude"), false, Signal::Nothing)
            },
        );
        infos
    }

    #[test]
    fn a_tick_stores_the_place_of_every_kind_of_agent_and_a_new_place_is_a_change() {
        let dir = Place::Dir(b"~/P/x".to_vec());
        let branch = Place::Branch(b"main".to_vec());
        for source in [
            Source::Guessed,
            Source::Command,
            Source::Program { group: None },
        ] {
            let mut map = AgentMap::new();
            map.insert(PaneId(1), source_agent(Idle, source, 0));
            let before = states(&map);
            assert!(apply_tick(&mut map, 0, &place_info(Some(dir.clone()))));
            assert_eq!(map[&PaneId(1)].place, Some(dir.clone()));
            // The same place again: nothing changes.
            assert!(!apply_tick(&mut map, 0, &place_info(Some(dir.clone()))));
            assert!(apply_tick(&mut map, 0, &place_info(Some(branch.clone()))));
            assert_eq!(map[&PaneId(1)].place, Some(branch.clone()));
            assert!(apply_tick(&mut map, 0, &place_info(None)));
            assert_eq!(map[&PaneId(1)].place, None);
            // No state changed, so there is no notice.
            assert!(notices(&before, &states(&map), |_| false).is_empty());
        }
    }

    #[test]
    fn tick_keeps_a_program_record_while_its_group_is_in_front() {
        let mut map = AgentMap::new();
        map.insert(PaneId(1), program_agent(Working, 5));
        // Signs, a long quiet time and the same group: nothing changes.
        assert!(!apply_tick(&mut map, 100_000, &group_info(5, true)));
        assert_eq!(map[&PaneId(1)].state, Working);
        let mut infos = group_info(5, false);
        infos.get_mut(&PaneId(1)).unwrap().signal = Signal::Nothing;
        assert!(!apply_tick(&mut map, 200_000, &infos));
        assert_eq!(map[&PaneId(1)].state, Working);
    }

    #[test]
    fn tick_drops_a_program_record_when_its_group_goes() {
        for state in [Working, Blocked, Idle] {
            let mut map = AgentMap::new();
            map.insert(PaneId(1), program_agent(state, 5));
            assert!(apply_tick(&mut map, 10_000, &group_info(6, false)));
            assert!(map.is_empty(), "{state:?}");
        }
        // A record of a command does not look at the group.
        let mut map = AgentMap::new();
        map.insert(PaneId(1), agent(Idle, true, 0));
        assert!(!apply_tick(&mut map, 10_000, &group_info(6, false)));
        assert_eq!(map.len(), 1);
    }

    #[test]
    fn tick_keeps_a_done_program_record_until_seen() {
        let mut map = AgentMap::new();
        map.insert(PaneId(1), program_agent(Done, 5));
        // Not seen: it stays done, tick after tick.
        assert!(!apply_tick(&mut map, 10_000, &group_info(6, false)));
        assert!(!apply_tick(&mut map, 11_000, &group_info(6, false)));
        assert_eq!(map[&PaneId(1)].state, Done);
        // Seen: it goes.
        assert!(apply_tick(&mut map, 12_000, &group_info(6, true)));
        assert!(map.is_empty());
        // The program still runs: the record stays, and a seen done becomes idle.
        map.insert(PaneId(1), program_agent(Done, 5));
        assert!(!apply_tick(&mut map, 13_000, &group_info(5, false)));
        assert_eq!(map[&PaneId(1)].state, Done);
        assert!(apply_tick(&mut map, 14_000, &group_info(5, true)));
        assert_eq!(map[&PaneId(1)].state, Idle);
    }

    /// The map of pane 1 with an agent of `source`.
    fn map_with(source: Source) -> AgentMap {
        let mut map = AgentMap::new();
        map.insert(PaneId(1), source_agent(Idle, source, 0));
        map
    }

    #[test]
    fn a_session_id_keeps_the_source_of_the_agent() {
        for source in [
            Source::Guessed,
            Source::Command,
            Source::Program { group: Some(9) },
        ] {
            let mut map = map_with(source);
            // The agent is known: nothing shows, the name stays.
            assert!(!apply_session(
                &mut map,
                PaneId(1),
                b"other",
                b"abc",
                Some(5)
            ));
            assert_eq!(map[&PaneId(1)].source, source);
            assert_eq!(map[&PaneId(1)].name, b"claude");
            assert_eq!(
                session_of(&map, PaneId(1)),
                Some((b"claude".to_vec(), b"abc".to_vec()))
            );
        }
    }

    #[test]
    fn a_session_id_makes_an_agent_as_a_detected_program_is() {
        let mut map = AgentMap::new();
        assert!(apply_session(
            &mut map,
            PaneId(1),
            b"codex",
            b"abc",
            Some(5)
        ));
        let agent = &map[&PaneId(1)];
        assert_eq!((agent.name.as_slice(), agent.state), (&b"codex"[..], Idle));
        assert_eq!(agent.source, Source::Guessed);
        assert_eq!(
            session_of(&map, PaneId(1)),
            Some((b"codex".to_vec(), b"abc".to_vec()))
        );
        assert_eq!(session_of(&map, PaneId(2)), None);
    }

    #[test]
    fn a_new_session_id_replaces_the_old_one() {
        let mut map = map_with(Source::Command);
        apply_session(&mut map, PaneId(1), b"", b"abc", Some(5));
        apply_session(&mut map, PaneId(1), b"", b"def", Some(7));
        assert_eq!(
            session_of(&map, PaneId(1)),
            Some((b"claude".to_vec(), b"def".to_vec()))
        );
        // The group is the one of the last call: group 7 is in front, so the ID stays.
        apply_tick(&mut map, 0, &group_info(7, false));
        assert_eq!(
            session_of(&map, PaneId(1)),
            Some((b"claude".to_vec(), b"def".to_vec()))
        );
    }

    #[test]
    fn a_tick_drops_the_session_id_when_another_group_is_in_front() {
        for source in [Source::Command, Source::Program { group: None }] {
            let mut map = map_with(source);
            apply_session(&mut map, PaneId(1), b"", b"abc", Some(5));
            // The same group: it stays.
            apply_tick(&mut map, 0, &group_info(5, false));
            assert!(session_of(&map, PaneId(1)).is_some());
            // No group known now: nothing says that the program ended.
            apply_tick(&mut map, 0, &place_info(None));
            assert!(session_of(&map, PaneId(1)).is_some());
            // Another group: the ID goes, the agent stays.
            apply_tick(&mut map, 0, &group_info(6, false));
            assert_eq!(session_of(&map, PaneId(1)), None);
            assert!(map.contains_key(&PaneId(1)));
        }
    }

    #[test]
    fn a_session_id_of_no_known_group_stays() {
        let mut map = map_with(Source::Command);
        apply_session(&mut map, PaneId(1), b"", b"abc", None);
        apply_tick(&mut map, 0, &group_info(6, false));
        assert!(session_of(&map, PaneId(1)).is_some());
    }

    #[test]
    fn the_session_ids_list_shows_every_change() {
        let mut map = map_with(Source::Command);
        let none = session_ids(&map);
        assert!(none.is_empty());
        apply_session(&mut map, PaneId(1), b"", b"abc", Some(5));
        let one = session_ids(&map);
        assert_ne!(one, none);
        // The same ID again is no change.
        apply_session(&mut map, PaneId(1), b"", b"abc", Some(5));
        assert_eq!(session_ids(&map), one);
        apply_session(&mut map, PaneId(1), b"", b"def", Some(5));
        assert_ne!(session_ids(&map), one);
        // An agent that goes takes its ID with it.
        apply_tick(&mut map, 0, &BTreeMap::new());
        assert_eq!(session_ids(&map), none);
    }

    #[test]
    fn channels_with_system() {
        let system = NotifyChannels {
            terminal: false,
            message: false,
            system: true,
        };
        assert_eq!(notify_channels(Some(b"system")), system);
        assert_eq!(
            notify_channels(Some(b"terminal, system,message")),
            NotifyChannels {
                terminal: true,
                message: true,
                system: true,
            }
        );
        // The default has no system notification.
        assert!(!notify_channels(None).system);
        assert!(!notify_channels(Some(b"terminal,message")).system);
        assert!(!notify_channels(Some(b"systems")).system);
    }

    fn args(words: &[&str]) -> Vec<Vec<u8>> {
        words.iter().map(|w| w.as_bytes().to_vec()).collect()
    }

    #[test]
    fn the_command_of_a_system_notification() {
        let text = b"agent claude in main:1.0 is done";
        assert_eq!(
            system_notify_argv(false, text),
            args(&[
                "notify-send",
                "--app-name=retmux",
                "retmux",
                "agent claude in main:1.0 is done"
            ])
        );
        assert_eq!(
            system_notify_argv(true, text),
            args(&[
                "osascript",
                "-e",
                "on run argv",
                "-e",
                "display notification (item 2 of argv) with title (item 1 of argv)",
                "-e",
                "end run",
                "retmux",
                "agent claude in main:1.0 is done"
            ])
        );
        // Control characters go from the text, as for the terminal.
        assert_eq!(
            system_notify_argv(false, b"a\x1b]0;x\x07\nb")[3],
            b"a]0;x b"
        );
    }
}
