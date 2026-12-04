// retmux only, tmux 3.8 has nothing like it.
//
// Agent panes: a pane whose foreground process has the name of a known agent (Claude Code,
// Codex and so on) gets a state: working, blocked, done or idle. The state comes from the output
// of the pane, its silence and its bells.
use std::{cell::RefCell, collections::BTreeMap};

use crate::options_::options_get_user;
use crate::*;

/// What an agent does.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AgentState {
    /// It writes output now.
    Working,
    /// It needs input: it rang the bell.
    Blocked,
    /// It stopped writing and nobody saw the pane.
    Done,
    /// It stopped writing and somebody saw the pane.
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

/// A thing that can change the state of an agent.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AgentEvent {
    /// The pane wrote output.
    Output,
    /// The pane rang the bell.
    Bell,
    /// The pane wrote no output for a while.
    Quiet,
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
        _ if reported => state,
        AgentEvent::Output => AgentState::Working,
        AgentEvent::Bell => AgentState::Blocked,
        AgentEvent::Quiet if state == AgentState::Working => {
            if seen {
                AgentState::Idle
            } else {
                AgentState::Done
            }
        }
        AgentEvent::Seen if state == AgentState::Done => AgentState::Idle,
        AgentEvent::Quiet | AgentEvent::Seen => state,
    }
}

/// How long a pane must write nothing before a working agent is quiet.
const QUIET_MS: u64 = 3000;
/// How long a name check is good for.
const CHECK_MS: u64 = 1000;

/// The names that the user adds to the known agent names: the words of the global user option
/// @agents-names, as it is.
fn agents_names() -> Vec<u8> {
    // SAFETY: the global session options are set when the server starts and never freed before it
    // ends.
    let oo = unsafe {
        let global = GLOBAL_S_OPTIONS;
        &*global
    };
    options_get_user(oo, "@agents-names")
        .unwrap_or_default()
        .to_vec()
}

/// One agent pane.
struct Agent {
    name: Vec<u8>,
    state: AgentState,
    /// The state comes from a report: output, silence and bells do not change it.
    reported: bool,
    /// Time of the last output, in ms of the monotonic clock.
    last_output: u64,
}

impl Agent {
    /// Apply an event. True if the state changed.
    fn apply(&mut self, event: AgentEvent, seen: bool) -> bool {
        let state = next_state(self.state, self.reported, event, seen);
        let changed = state != self.state;
        self.state = state;
        changed
    }
}

type AgentMap = BTreeMap<PaneId, Agent>;

thread_local! {
    static AGENTS: RefCell<AgentMap> = const { RefCell::new(BTreeMap::new()) };
}

/// What the tick needs to know about a live pane.
struct PaneInfo {
    /// The agent name now. Only a guessed agent needs it.
    name: Option<Vec<u8>>,
    seen: bool,
}

/// True if the name of a pane last checked at `checked` must be read again for an output. Panes
/// that are not agents are checked too, so a busy pane does not read /proc for each output.
fn name_check_due(checked: u64, now: u64) -> bool {
    checked == 0 || now.saturating_sub(checked) >= CHECK_MS
}

/// Apply an output of pane `id`. `name` is `Some` when the name was read: then `Some(Some(name))`
/// is an agent name and `Some(None)` is no agent name. True if something visible changed.
fn apply_output(
    map: &mut AgentMap,
    id: PaneId,
    name: Option<Option<Vec<u8>>>,
    now: u64,
    seen: bool,
) -> bool {
    let mut changed = false;
    match name {
        Some(Some(name)) => {
            let agent = map.entry(id).or_insert_with(|| {
                changed = true;
                Agent {
                    name: Vec::new(),
                    state: AgentState::Idle,
                    reported: false,
                    last_output: now,
                }
            });
            agent.name = name;
        }
        Some(None) if map.get(&id).is_some_and(|a| !a.reported) => {
            map.remove(&id);
            return true;
        }
        Some(None) | None => (),
    }
    if let Some(agent) = map.get_mut(&id) {
        agent.last_output = now;
        changed |= agent.apply(AgentEvent::Output, seen);
    }
    changed
}

/// Apply a bell of pane `id`. True if the state changed.
fn apply_bell(map: &mut AgentMap, id: PaneId, seen: bool) -> bool {
    map.get_mut(&id)
        .is_some_and(|a| a.apply(AgentEvent::Bell, seen))
}

/// Apply a report for pane `id`: `None` takes the pane out of the map (guessing starts again at
/// its next output). A pane that is not an agent becomes one with `name`. True if something
/// visible changed.
fn apply_report(
    map: &mut AgentMap,
    id: PaneId,
    state: Option<AgentState>,
    name: &[u8],
    now: u64,
    seen: bool,
) -> bool {
    let Some(state) = state else {
        return map.remove(&id).is_some();
    };
    let mut changed = false;
    let agent = map.entry(id).or_insert_with(|| {
        changed = true;
        Agent {
            name: name.to_vec(),
            state,
            reported: true,
            last_output: now,
        }
    });
    agent.reported = true;
    changed |= agent.apply(AgentEvent::Report(state), seen);
    changed
}

/// The work of one tick. `infos` has the live panes: an agent whose pane is not in it is gone.
/// True if something visible changed.
fn apply_tick(map: &mut AgentMap, now: u64, infos: &BTreeMap<PaneId, PaneInfo>) -> bool {
    let mut changed = false;
    map.retain(|id, agent| {
        let Some(info) = infos.get(id) else {
            changed = true;
            return false;
        };
        if !agent.reported {
            // A program that exits can leave the agent quiet: look at the name again.
            let Some(name) = &info.name else {
                changed = true;
                return false;
            };
            agent.name.clone_from(name);
            if now.saturating_sub(agent.last_output) >= QUIET_MS {
                changed |= agent.apply(AgentEvent::Quiet, info.seen);
            }
        }
        if info.seen {
            changed |= agent.apply(AgentEvent::Seen, info.seen);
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

/// The name and the state of the agent in pane `id`, if the pane is an agent.
pub fn agent_get(id: PaneId) -> Option<(Vec<u8>, AgentState)> {
    AGENTS.with_borrow(|map| map.get(&id).map(|a| (a.name.clone(), a.state)))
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
}

/// The channels that the value of `@agents-notify` names: words split at spaces, commas and tabs.
/// Not set: the terminal only. A value with no known word: no channel.
fn notify_channels(value: Option<&[u8]>) -> NotifyChannels {
    let Some(value) = value else {
        return NotifyChannels {
            terminal: true,
            message: false,
        };
    };
    let mut channels = NotifyChannels::default();
    for word in value.split(|b| matches!(b, b' ' | b',' | b'\t')) {
        match word {
            b"terminal" => channels.terminal = true,
            b"message" => channels.message = true,
            _ => (),
        }
    }
    channels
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
    if AGENTS.with_borrow_mut(change) {
        let after = AGENTS.with_borrow(states);
        agents_changed(&notices(&before, &after, pane_id_seen));
    }
    agents_timer_update();
}

/// A program reports the state of pane `wp`: `None` takes the state away.
pub unsafe fn agents_report(wp: *mut window_pane, state: Option<AgentState>) {
    // SAFETY: the caller gives a valid pane. get_timer has no requirements.
    let (id, fd, pid, now) = unsafe { (PaneId((*wp).id), (*wp).fd, (*wp).pid, get_timer()) };
    let known = AGENTS.with_borrow(|map| map.contains_key(&id));
    let name = if known || state.is_none() {
        Vec::new()
    } else {
        foreground_agent_name(fd, pid, &agents_names())
            .unwrap_or_else(|| command_name(&foreground_cmdline(fd).unwrap_or_default()))
    };
    // SAFETY: the caller gives a valid pane.
    let seen = state.is_some() && unsafe { pane_seen(wp) };
    agents_update(|map| apply_report(map, id, state, &name, now, seen));
}

/// Handle a pane event with the pane of its payload.
unsafe fn agents_pane_event(ep: &event_payload, event: AgentEvent) {
    let Some(wp) = event_payload_get_pane(ep, "pane") else {
        return;
    };
    let wp = wp.as_ptr();
    // SAFETY: the payload keeps a reference to the pane.
    let (id, fd, pid) = unsafe { (PaneId((*wp).id), (*wp).fd, (*wp).pid) };
    // SAFETY: get_timer has no requirements.
    let now = unsafe { get_timer() };

    match event {
        AgentEvent::Output => {
            // SAFETY: the payload keeps a reference to the pane.
            let due = unsafe { name_check_due((*wp).agent_checked, now) };
            if due {
                // SAFETY: the payload keeps a reference to the pane.
                unsafe { (*wp).agent_checked = now };
            }
            let name = due.then(|| foreground_agent_name(fd, pid, &agents_names()));
            // Most panes are not agents: look for the clients only for an agent.
            let agent = matches!(name, Some(Some(_)))
                || (name.is_none() && AGENTS.with_borrow(|map| map.contains_key(&id)));
            // SAFETY: the payload keeps a reference to the pane.
            let seen = agent && unsafe { pane_seen(wp) };
            agents_update(|map| apply_output(map, id, name, now, seen));
        }
        AgentEvent::Bell => {
            let agent = AGENTS.with_borrow(|map| map.contains_key(&id));
            // SAFETY: the payload keeps a reference to the pane.
            let seen = agent && unsafe { pane_seen(wp) };
            agents_update(|map| apply_bell(map, id, seen));
        }
        _ => (),
    }
}

unsafe fn agents_activity_cb(_name: &str, ep: &event_payload, _sink_data: *mut c_void) {
    // SAFETY: the callback gets a valid payload.
    unsafe { agents_pane_event(ep, AgentEvent::Output) };
}

unsafe fn agents_bell_cb(_name: &str, ep: &event_payload, _sink_data: *mut c_void) {
    // SAFETY: the callback gets a valid payload.
    unsafe { agents_pane_event(ep, AgentEvent::Bell) };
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

unsafe extern "C-unwind" fn agents_timer_cb(_fd: i32, _events: i16, _arg: *mut c_void) {
    // The agents and their guessed flags, copied: the lookups below call other code.
    let ids: Vec<(PaneId, bool)> =
        AGENTS.with_borrow(|map| map.iter().map(|(id, a)| (*id, a.reported)).collect());

    let names = agents_names();
    let mut infos = BTreeMap::new();
    for (id, reported) in ids {
        // SAFETY: find gives a live pane, and the pane stays valid in this callback.
        unsafe {
            let Some(wp) = with_state(|s| s.panes.find(id)).map(NonNull::as_ptr) else {
                continue;
            };
            if window_pane_exited(wp) {
                continue;
            }
            let name = if reported {
                None
            } else {
                foreground_agent_name((*wp).fd, (*wp).pid, &names)
            };
            infos.insert(
                id,
                PaneInfo {
                    name,
                    seen: pane_seen(wp),
                },
            );
        }
    }

    // SAFETY: get_timer has no requirements.
    let now = unsafe { get_timer() };
    agents_update(|map| apply_tick(map, now, &infos));
}

/// Set the timer and the event sinks: once, when the server starts.
pub fn agents_init() {
    // SAFETY: the timer is set once, before the loop runs.
    unsafe { evtimer_set_no_args(&raw mut AGENTS_TIMER, agents_timer_cb) };
    events_add_sink("pane-activity", agents_activity_cb, null_mut());
    events_add_sink("pane-bell", agents_bell_cb, null_mut());
}

#[cfg(test)]
mod tests {
    use super::*;
    use AgentEvent::*;
    use AgentState::*;

    const STATES: [AgentState; 4] = [Working, Blocked, Done, Idle];

    #[test]
    fn guessed_output_and_bell() {
        for state in STATES {
            for seen in [false, true] {
                assert_eq!(next_state(state, false, Output, seen), Working);
                assert_eq!(next_state(state, false, Bell, seen), Blocked);
            }
        }
    }

    #[test]
    fn guessed_quiet() {
        assert_eq!(next_state(Working, false, Quiet, false), Done);
        assert_eq!(next_state(Working, false, Quiet, true), Idle);
        for state in [Blocked, Done, Idle] {
            for seen in [false, true] {
                assert_eq!(next_state(state, false, Quiet, seen), state);
            }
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
        for state in STATES {
            for event in [Output, Bell, Quiet, Seen] {
                for seen in [false, true] {
                    assert_eq!(next_state(state, true, event, seen), state);
                }
            }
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

    fn agent(state: AgentState, reported: bool, last_output: u64) -> Agent {
        Agent {
            name: b"claude".to_vec(),
            state,
            reported,
            last_output,
        }
    }

    fn info(name: Option<&[u8]>, seen: bool) -> PaneInfo {
        PaneInfo {
            name: name.map(<[u8]>::to_vec),
            seen,
        }
    }

    #[test]
    fn output_of_a_new_agent() {
        let mut map = AgentMap::new();
        assert!(apply_output(
            &mut map,
            PaneId(1),
            Some(Some(b"codex".to_vec())),
            10,
            false
        ));
        assert_eq!(map[&PaneId(1)].state, Working);
        assert_eq!(map[&PaneId(1)].name, b"codex");
        // The same output again changes nothing.
        assert!(!apply_output(&mut map, PaneId(1), None, 20, false));
    }

    #[test]
    fn output_of_a_pane_that_is_not_an_agent() {
        let mut map = AgentMap::new();
        assert!(!apply_output(&mut map, PaneId(1), Some(None), 10, false));
        assert!(map.is_empty());
    }

    #[test]
    fn output_when_the_name_is_gone() {
        let mut map = AgentMap::new();
        map.insert(PaneId(1), agent(Working, false, 0));
        map.insert(PaneId(2), agent(Idle, true, 0));
        assert!(apply_output(&mut map, PaneId(1), Some(None), 5000, false));
        assert!(!map.contains_key(&PaneId(1)));
        // A reported agent stays, and its state stays.
        assert!(!apply_output(&mut map, PaneId(2), Some(None), 5000, false));
        assert_eq!(map[&PaneId(2)].state, Idle);
        assert_eq!(map[&PaneId(2)].last_output, 5000);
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
    fn tick_quiet_working_agent() {
        let mut map = AgentMap::new();
        map.insert(PaneId(1), agent(Working, false, 1000));
        map.insert(PaneId(2), agent(Working, false, 1000));
        let mut infos = BTreeMap::new();
        infos.insert(PaneId(1), info(Some(b"claude"), false));
        infos.insert(PaneId(2), info(Some(b"claude"), true));

        // 2999 ms of silence: still working.
        assert!(!apply_tick(&mut map, 3999, &infos));
        assert_eq!(map[&PaneId(1)].state, Working);
        // 3000 ms: done when not seen, idle when seen.
        assert!(apply_tick(&mut map, 4000, &infos));
        assert_eq!(map[&PaneId(1)].state, Done);
        assert_eq!(map[&PaneId(2)].state, Idle);
        // Nothing more to do.
        assert!(!apply_tick(&mut map, 5000, &infos));
    }

    #[test]
    fn tick_seen_turns_done_to_idle_and_keeps_blocked() {
        let mut map = AgentMap::new();
        map.insert(PaneId(1), agent(Done, false, 0));
        map.insert(PaneId(2), agent(Blocked, false, 0));
        let mut infos = BTreeMap::new();
        infos.insert(PaneId(1), info(Some(b"claude"), false));
        infos.insert(PaneId(2), info(Some(b"claude"), false));
        assert!(!apply_tick(&mut map, 10_000, &infos));

        infos.insert(PaneId(1), info(Some(b"claude"), true));
        infos.insert(PaneId(2), info(Some(b"claude"), true));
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
        infos.insert(PaneId(2), info(None, false));
        infos.insert(PaneId(3), info(None, false));
        assert!(apply_tick(&mut map, 10_000, &infos));
        assert_eq!(map.keys().copied().collect::<Vec<_>>(), [PaneId(3)]);
    }

    #[test]
    fn tick_keeps_the_state_of_a_reported_agent() {
        let mut map = AgentMap::new();
        map.insert(PaneId(1), agent(Working, true, 0));
        let mut infos = BTreeMap::new();
        infos.insert(PaneId(1), info(None, true));
        assert!(!apply_tick(&mut map, 100_000, &infos));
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
        };
        let terminal = NotifyChannels {
            terminal: true,
            message: false,
        };
        let message = NotifyChannels {
            terminal: false,
            message: true,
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
        assert!(apply_report(
            &mut map,
            PaneId(1),
            Some(Blocked),
            b"vim",
            10,
            false
        ));
        assert_eq!(map[&PaneId(1)].state, Blocked);
        assert_eq!(map[&PaneId(1)].name, b"vim");
        assert!(map[&PaneId(1)].reported);
        // The same report again changes nothing.
        assert!(!apply_report(
            &mut map,
            PaneId(1),
            Some(Blocked),
            b"x",
            20,
            false
        ));
        assert_eq!(map[&PaneId(1)].name, b"vim");
    }

    #[test]
    fn report_done_for_a_seen_pane_is_idle() {
        let mut map = AgentMap::new();
        assert!(apply_report(
            &mut map,
            PaneId(1),
            Some(Done),
            b"x",
            10,
            true
        ));
        assert_eq!(map[&PaneId(1)].state, Idle);
    }

    #[test]
    fn report_takes_over_a_guessed_agent() {
        let mut map = AgentMap::new();
        map.insert(PaneId(1), agent(Working, false, 0));
        assert!(apply_report(
            &mut map,
            PaneId(1),
            Some(Idle),
            b"x",
            10,
            false
        ));
        assert_eq!(map[&PaneId(1)].state, Idle);
        assert!(map[&PaneId(1)].reported);
        assert_eq!(map[&PaneId(1)].name, b"claude");
        // Output does not change it now.
        assert!(!apply_output(&mut map, PaneId(1), None, 20, false));
        assert_eq!(map[&PaneId(1)].state, Idle);
    }

    #[test]
    fn report_none_takes_the_pane_out() {
        let mut map = AgentMap::new();
        map.insert(PaneId(1), agent(Idle, true, 0));
        assert!(apply_report(&mut map, PaneId(1), None, b"", 10, false));
        assert!(map.is_empty());
        assert!(!apply_report(&mut map, PaneId(1), None, b"", 10, false));
        // Guessing starts again with the next output.
        assert!(apply_output(
            &mut map,
            PaneId(1),
            Some(Some(b"claude".to_vec())),
            20,
            false
        ));
        assert_eq!(map[&PaneId(1)].state, Working);
        assert!(!map[&PaneId(1)].reported);
    }
}
