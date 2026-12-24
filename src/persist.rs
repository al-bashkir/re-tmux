#![forbid(unsafe_code)]
//! The server side of the saved state (no C file): while `@persist` is on, the server writes its
//! sessions, windows and panes to `$XDG_STATE_HOME/retmux/KEY/state.json`, and the screen text of
//! the panes to `text/N.txt` beside it, after a change. The state model and the file format are in
//! `persist_state.rs`.
//!
//! One timer ticks while the server runs. `persist_dirty` only records the time of a change; a
//! save is made when the change is `SETTLE_MS` old and no newer change came, so a save never
//! records what a shutdown does to the panes. Screen text never moves that time: it is saved with
//! the next save, at most once for each pane every `TEXT_MS`, and only when the pane has printed
//! since. Changes that have no event (a directory, a program, an option) are found by a check
//! every few seconds that compares a new snapshot with the one that was saved.
//!
//! Only the collection of the state runs in the server thread. A thread writes the files, so the
//! server never waits for the disk.
//!
//! Nothing is saved at a stop: `server_signal` calls `persist_stop` for SIGTERM and SIGINT, and
//! no save is made after it (at a reboot the panes fall back to their shells, and that must not
//! reach the file). The exception is the exit of the server because its last session was closed:
//! then `persist_exit_empty` writes the empty state at once.
//!
//! A save also makes a backup (`snapshots/state-TIME.json`, TIME in milliseconds) when the newest
//! one is old enough: the state without its screen text, because the text files belong to the
//! panes of the state and a backup restored by hand would put the text into the wrong panes. The
//! newest `BACKUPS_KEPT` stay.

use std::{
    cell::{Cell, OnceCell, RefCell},
    collections::BTreeMap,
    ffi::OsStr,
    io::Write,
    os::unix::{
        ffi::OsStrExt,
        fs::{DirBuilderExt, OpenOptionsExt},
    },
    path::{Path, PathBuf},
    sync::{
        OnceLock,
        atomic::{AtomicBool, Ordering},
        mpsc,
    },
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};

use crate::options_::{
    OptionsOwner, options_create_session, options_read, options_remove_or_default_name,
    options_write,
};
use crate::persist_state::{
    NAME_OPTIONS, PersistState, SETTLE_MS, SavedAgent, SavedPane, SavedSession, SavedWindow,
    TEXT_MS, agent_command, decode, encode, program_command, program_listed, replay_filter,
    save_due, state_key, template_command, valid_agent_id,
};
use crate::*;

const DEFAULT_PROGRAMS: &str = "vi vim view nvim emacs man less more tail top htop";
/// Milliseconds between two checks for changes that have no event.
const CHECK_MS: u64 = 5000;
/// Milliseconds between two ticks of the timer.
const TICK_MS: u64 = 1000;
/// Milliseconds between two backups.
const BACKUP_MS: u64 = 3_600_000;
/// The backups that stay.
const BACKUPS_KEPT: usize = 24;
/// Milliseconds that the exit of the server waits for the empty state to be written.
const EXIT_WAIT_MS: u64 = 2000;

/// The times in milliseconds: `RETMUX_TEST_PERSIST_MS` makes the settle time, the text time, the
/// check and the tick that long, and `RETMUX_TEST_PERSIST_BACKUP_MS` sets the time between two
/// backups (a regress script cannot wait for seconds or hours). Read once.
struct Times {
    settle: u64,
    text: u64,
    check: u64,
    tick: u64,
    backup: u64,
}

/// A number of milliseconds (above 0) in the environment variable `name`.
fn env_ms(name: &str) -> Option<u64> {
    std::env::var(name)
        .ok()
        .and_then(|text| text.parse::<u64>().ok())
        .filter(|&ms| ms > 0)
}

fn times() -> &'static Times {
    static TIMES: OnceLock<Times> = OnceLock::new();
    TIMES.get_or_init(|| {
        let backup = env_ms("RETMUX_TEST_PERSIST_BACKUP_MS").unwrap_or(BACKUP_MS);
        match env_ms("RETMUX_TEST_PERSIST_MS") {
            Some(ms) => Times {
                settle: ms,
                text: ms,
                check: ms,
                tick: ms,
                backup,
            },
            None => Times {
                settle: SETTLE_MS,
                text: TEXT_MS,
                check: CHECK_MS,
                tick: TICK_MS,
                backup,
            },
        }
    })
}

/// A program of the list that a pane runs: the value is used only after it has been the same for
/// the settle time, so a shutdown that ends nvim does not turn into "the pane runs a shell".
#[derive(Default)]
struct Program {
    seen: Option<Vec<Vec<u8>>>,
    since: u64,
    stable: Option<Vec<Vec<u8>>>,
}

impl Program {
    fn see(&mut self, now: u64, value: Option<Vec<Vec<u8>>>, settle: u64) {
        if value != self.seen {
            self.seen = value;
            self.since = now;
        }
        if now.saturating_sub(self.since) >= settle {
            self.stable.clone_from(&self.seen);
        }
    }
}

/// What the last save knew about the screen text of a pane.
#[derive(Clone, Copy)]
struct TextTrack {
    /// `output_generation` of the pane when the text was captured.
    generation: u64,
    /// Time of the capture.
    at: u64,
    /// True if the text is in a file.
    file: bool,
}

#[derive(Default)]
struct Saver {
    /// `@persist` was on at the last tick.
    on: bool,
    /// The time of the newest change that the file does not have.
    last_change: Option<u64>,
    last_save: u64,
    last_check: u64,
    /// What the last save wrote (no text, no time). None: nothing, or the save failed.
    saved: Option<PersistState>,
    saved_text: bool,
    agent_generation: u64,
    programs: BTreeMap<PaneId, Program>,
    texts: BTreeMap<PaneId, TextTrack>,
}

thread_local! {
    static SAVER: RefCell<Saver> = RefCell::new(Saver::default());
}

fn now_ms() -> u64 {
    monotonic_ms()
}

/// Mark a structural change: the state is written when this is `SETTLE_MS` old.
pub fn persist_dirty() {
    let now = now_ms();
    SAVER.with_borrow_mut(|saver| saver.last_change = Some(now));
}

/// SIGTERM or SIGINT came: the server stops, and nothing is saved from now on.
static STOPPING: AtomicBool = AtomicBool::new(false);
/// The server has had a session. A server that exits with none, because its start failed, did not
/// close the last session by hand, and must not empty the saved state.
static HAD_SESSION: AtomicBool = AtomicBool::new(false);

/// Record that the server stops by a signal. Called before the server closes its sessions.
pub fn persist_stop() {
    STOPPING.store(true, Ordering::Relaxed);
}

/// Did SIGTERM or SIGINT come?
pub fn persist_stopping() -> bool {
    STOPPING.load(Ordering::Relaxed)
}

/// Mark a change if the event is one that changes what is saved.
pub fn persist_event(name: &[u8]) {
    if name == b"session-created" {
        HAD_SESSION.store(true, Ordering::Relaxed);
    }
    if matches!(
        name,
        b"session-created"
            | b"session-closed"
            | b"session-renamed"
            | b"client-session-changed"
            | b"window-linked"
            | b"window-unlinked"
            | b"window-renamed"
            | b"window-layout-changed"
            | b"window-pane-changed"
            | b"session-window-changed"
            | b"pane-created"
    ) {
        persist_dirty();
    }
}

/// The directory of the state of the server on `socket`: `retmux/KEY` in `$XDG_STATE_HOME` (an
/// absolute path), else in `HOME/.local/state`.
pub(crate) fn state_dir(
    xdg: Option<&OsStr>,
    home: Option<&[u8]>,
    socket: &[u8],
) -> Option<PathBuf> {
    let base = match xdg.map(Path::new).filter(|p| p.is_absolute()) {
        Some(dir) => dir.to_path_buf(),
        None => Path::new(OsStr::from_bytes(home?)).join(".local/state"),
    };
    Some(
        base.join("retmux")
            .join(OsStr::from_bytes(&state_key(socket))),
    )
}

/// The directory of the state of this server, or None when there is no place for it.
pub fn persist_dir() -> Option<PathBuf> {
    let xdg = std::env::var_os("XDG_STATE_HOME");
    let socket = socket_path_bytes()?;
    state_dir(xdg.as_deref(), find_home().map(CStr::to_bytes), &socket)
}

/// The words of a command line (NUL between them) if the program is in `list`.
fn program_of(cmdline: &[u8], list: &[u8]) -> Option<Vec<Vec<u8>>> {
    let argv: Vec<Vec<u8>> = cmdline
        .split(|&b| b == 0)
        .filter(|word| !word.is_empty())
        .map(<[u8]>::to_vec)
        .collect();
    let name = argv.first()?.rsplit(|&b| b == b'/').next()?;
    program_listed(list, name).then_some(argv)
}

/// The screen text as `capture-pane -epJ -S -` gives it, without the empty lines at the end, and
/// one newline at the end of what is left (nothing for no text).
fn trim_text(mut text: Vec<u8>) -> Vec<u8> {
    while text.last() == Some(&b'\n') {
        text.pop();
    }
    if !text.is_empty() {
        text.push(b'\n');
    }
    text
}

/// The text of the main screen of a pane with its history and its colours. A pane in the
/// alternate screen has the main screen in `saved_grid` (its visible lines only).
fn pane_text(id: PaneId) -> Vec<u8> {
    with_state(|st| st.panes.with(id, |p| screen_text(&p.base))).unwrap_or_default()
}

/// The text of a screen (see `pane_text`).
fn screen_text(s: &screen) -> Vec<u8> {
    let gd = s.saved_grid.as_deref().unwrap_or_else(|| s.grid());
    let sx = s.grid().sx;
    let mut gc = None;
    let mut text = Vec::new();
    for y in 0..gd.hsize + gd.sy {
        let line = grid_string_cells(
            gd,
            0,
            y,
            sx,
            &mut gc,
            grid_string_flags::GRID_STRING_WITH_SEQUENCES,
            s.hyperlinks,
        );
        // The line is a C string: it ends at its first NUL byte.
        let end = line.iter().position(|&b| b == 0).unwrap_or(line.len());
        text.extend_from_slice(&line[..end]);
        if grid_peek_line(gd, y).is_none_or(|gl| !gl.flags.intersects(grid_line_flag::WRAPPED)) {
            text.push(b'\n');
        }
    }
    trim_text(text)
}

/// The live server as a state, and the panes of it in the same order (sessions in creation
/// order, windows by index, panes in the order of the window). Nothing is read from a pane's
/// screen: the panes have no text and no title yet.
fn snapshot_with_ids() -> (PersistState, Vec<PaneId>) {
    let stable: BTreeMap<PaneId, Option<Vec<Vec<u8>>>> = SAVER.with_borrow(|saver| {
        saver
            .programs
            .iter()
            .map(|(id, p)| (*id, p.stable.clone()))
            .collect()
    });
    let agents_on = flag_option(OptionsOwner::GlobalSession, "@persist-agents", true);
    let mut ids = Vec::new();
    let mut state = PersistState::default();
    let mut last_attached = (0, 0);
    let mut found: Vec<SessionId> = all_session_ids().collect();
    found.sort();
    for s in found {
        let Some((attached, name, last, curw)) = with_state(|st| {
            st.sessions.with_any(s, |s| {
                (
                    (s.last_attached_time.tv_sec, s.last_attached_time.tv_usec),
                    s.name.as_bytes().to_vec(),
                    s.lastw.first().copied(),
                    s.curw_id,
                )
            })
        }) else {
            continue;
        };
        if attached.0 != 0 && attached > last_attached {
            last_attached = attached;
            state.last_session.clone_from(&name);
        }
        let last =
            last.and_then(|wl| with_state(|st| st.winlinks.with_any(wl, |wl| wl.idx as u32)));
        let mut session = SavedSession {
            name,
            active: curw.and_then(winlink_idx).map_or(0, |idx| idx as u32),
            last,
            windows: Vec::new(),
        };
        for wl in session_winlink_ids(s) {
            let Some((index, Some(w))) =
                with_state(|st| st.winlinks.with(wl, |wl| (wl.idx as u32, wl.window_id)))
            else {
                continue;
            };
            let Some((name, zoomed)) = with_state(|st| {
                st.windows.with_any(w, |win| {
                    (
                        win.name.to_bytes().to_vec(),
                        win.flags.intersects(window_flag::ZOOMED),
                    )
                })
            }) else {
                continue;
            };
            let (auto_rename, options) = options_read(&[OptionsOwner::Window(w)], |sets| {
                let own = NAME_OPTIONS.iter().filter_map(|&name| {
                    let value = sets[0].find_only(name)?.to_bytes(None, 0);
                    Some((name.as_bytes().to_vec(), value))
                });
                (sets[0].number("automatic-rename") != 0, own.collect())
            })
            .unwrap_or_default();
            let mut window = SavedWindow {
                index,
                name,
                auto_rename,
                options,
                layout: layout_dump(w, false, 0).unwrap_or_default().into_bytes(),
                zoomed,
                ..SavedWindow::default()
            };
            let active = window_active_id(w);
            for (index, id) in window_pane_ids_of(w, PaneList::Panes)
                .into_iter()
                .enumerate()
            {
                if Some(id) == active {
                    window.active_pane = index as u32;
                }
                // The directory of the process is read of the system while the pane is borrowed:
                // it calls no server code.
                let (running, saved) = with_state(|st| {
                    st.panes.with_any(id, |p| {
                        (
                            p.pty().and_then(process_cwd),
                            p.cwd.as_ref().map(|cwd| cwd.to_bytes().to_vec()),
                        )
                    })
                })
                .unwrap_or((None, None));
                window.panes.push(SavedPane {
                    index: index as u32,
                    title: Vec::new(),
                    cwd: running
                        .filter(|dir| !dir.is_empty())
                        .or(saved)
                        .unwrap_or_default(),
                    program: stable.get(&id).cloned().flatten(),
                    agent: agents_on
                        .then(|| agent_session(id))
                        .flatten()
                        .map(|(name, id)| SavedAgent { name, id }),
                    text: None,
                });
                ids.push(id);
            }
            session.windows.push(window);
        }
        state.sessions.push(session);
    }
    (state, ids)
}

/// The live server as a state, without screen text and without a time.
pub(crate) fn snapshot() -> PersistState {
    snapshot_with_ids().0
}

/// Write `data` to `path` so that a reader sees the old file or the new one: a new file of mode
/// 0600 beside it, synced, then renamed.
pub(crate) fn write_atomic(path: &Path, data: &[u8]) -> std::io::Result<()> {
    let mut tmp = path.as_os_str().to_os_string();
    tmp.push(".tmp");
    let tmp = PathBuf::from(tmp);
    match std::fs::remove_file(&tmp) {
        Err(e) if e.kind() != std::io::ErrorKind::NotFound => return Err(e),
        _ => {}
    }
    let result = (|| {
        let mut file = std::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .mode(0o600)
            .open(&tmp)?;
        file.write_all(data)?;
        file.sync_all()?;
        std::fs::rename(&tmp, path)
    })();
    if result.is_err() {
        // The error of the removal is of no use: the first error is the one to tell.
        let _ = std::fs::remove_file(&tmp);
    }
    result
}

/// Is `name` the name of a text file that a save makes (`N.txt`)?
fn text_file_name(name: &[u8]) -> bool {
    name.strip_suffix(b".txt")
        .is_some_and(|n| !n.is_empty() && n.iter().all(u8::is_ascii_digit))
}

/// Write the text files (name and bytes) and then `state.json` that names them, in `dir`. Text
/// files that the state does not name are removed afterwards: only those that a save makes.
// shortcut: the directory is not synced after a rename, so a power loss right after a save can
// bring back the old file (it is a whole file): upgrade if that matters.
pub(crate) fn write_state(
    dir: &Path,
    state: &PersistState,
    texts: &[(Vec<u8>, Vec<u8>)],
) -> std::io::Result<()> {
    let mut builder = std::fs::DirBuilder::new();
    builder.recursive(true).mode(0o700);
    builder.create(dir)?;
    let text_dir = dir.join("text");
    if !texts.is_empty() {
        builder.create(&text_dir)?;
    }
    for (name, data) in texts {
        write_atomic(&text_dir.join(OsStr::from_bytes(name)), data)?;
    }
    write_atomic(&dir.join("state.json"), &encode(state))?;

    let named: Vec<&[u8]> = state
        .sessions
        .iter()
        .flat_map(|s| &s.windows)
        .flat_map(|w| &w.panes)
        .filter_map(|p| p.text.as_deref())
        .collect();
    if let Ok(entries) = std::fs::read_dir(&text_dir) {
        for entry in entries.flatten() {
            let name = entry.file_name();
            let name = name.as_bytes();
            if text_file_name(name) && !named.contains(&name) {
                // A file that stays is only a file that the next save removes.
                let _ = std::fs::remove_file(entry.path());
            }
        }
    }
    Ok(())
}

/// The name of the backup made at `ms` (milliseconds since the epoch).
pub(crate) fn backup_name(ms: u64) -> Vec<u8> {
    format!("state-{ms}.json").into_bytes()
}

/// The time in a name that `backup_name` makes; None for any other name.
pub(crate) fn backup_time(name: &[u8]) -> Option<u64> {
    let digits = name.strip_prefix(b"state-")?.strip_suffix(b".json")?;
    if digits.is_empty() || !digits.iter().all(u8::is_ascii_digit) {
        return None;
    }
    std::str::from_utf8(digits).ok()?.parse().ok()
}

/// Is a backup due at `now`, when the newest one is from `newest`? (A clock that went back makes
/// none due until it has passed `newest`.)
fn backup_due(newest: Option<u64>, now: u64, interval: u64) -> bool {
    newest.is_none_or(|n| now.checked_sub(n).is_some_and(|age| age >= interval))
}

/// The backups to remove so that the newest `keep` stay: by the number in the name, and only names
/// that `backup_name` makes.
fn backups_to_remove(names: &[Vec<u8>], keep: usize) -> Vec<Vec<u8>> {
    let mut backups: Vec<(u64, &Vec<u8>)> = names
        .iter()
        .filter_map(|n| backup_time(n).map(|t| (t, n)))
        .collect();
    backups.sort();
    let old = backups.len().saturating_sub(keep);
    backups[..old].iter().map(|(_, n)| (*n).clone()).collect()
}

/// What `write_backup` did.
#[derive(Debug, Default, PartialEq, Eq)]
struct BackupDone {
    made: bool,
    removed: usize,
}

/// Make a backup of `state` in `dir/snapshots` if none is due, remove the oldest ones, and tell
/// what was done. A backup has no screen text: a text file belongs to the pane of the saved
/// state, and a backup that is restored by hand would put the text into other panes. A state with
/// no session is no backup (it would push a state with sessions out).
fn write_backup(
    dir: &Path,
    state: &PersistState,
    now: u64,
    interval: u64,
    keep: usize,
) -> std::io::Result<BackupDone> {
    if state.sessions.is_empty() {
        return Ok(BackupDone::default());
    }
    let snapshots = dir.join("snapshots");
    let mut names: Vec<Vec<u8>> = match std::fs::read_dir(&snapshots) {
        Ok(entries) => entries
            .flatten()
            .map(|e| e.file_name().as_bytes().to_vec())
            .collect(),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Vec::new(),
        Err(e) => return Err(e),
    };
    let newest = names.iter().filter_map(|n| backup_time(n)).max();
    if !backup_due(newest, now, interval) {
        return Ok(BackupDone::default());
    }
    let mut copy = state.clone();
    for pane in copy
        .sessions
        .iter_mut()
        .flat_map(|s| &mut s.windows)
        .flat_map(|w| &mut w.panes)
    {
        pane.text = None;
    }
    std::fs::DirBuilder::new()
        .recursive(true)
        .mode(0o700)
        .create(&snapshots)?;
    // A name that is not used yet, whatever the clock says.
    let name = backup_name(now.max(newest.map_or(0, |n| n + 1)));
    write_atomic(&snapshots.join(OsStr::from_bytes(&name)), &encode(&copy))?;
    names.push(name);
    let mut removed = 0;
    for name in backups_to_remove(&names, keep) {
        // A file that stays is only a file that the next backup removes.
        if std::fs::remove_file(snapshots.join(OsStr::from_bytes(&name))).is_ok() {
            removed += 1;
        }
    }
    Ok(BackupDone {
        made: true,
        removed,
    })
}

/// What the thread that writes does.
struct Job {
    dir: PathBuf,
    state: PersistState,
    texts: Vec<(Vec<u8>, Vec<u8>)>,
    /// Microseconds that the server thread needed to collect the state.
    collected: u128,
    /// Make a backup if the newest is this many milliseconds old (None: no backup).
    backup: Option<u64>,
}

/// What the thread that writes tells the server thread about a job.
enum Done {
    Saved {
        sessions: usize,
        texts: usize,
        collected: u128,
        written: u128,
        /// None: no backup was tried. Err: the error text of a backup that failed.
        backup: Option<Result<BackupDone, String>>,
    },
    Failed {
        dir: PathBuf,
        error: String,
    },
}

/// The log line for the result of a job.
fn done_line(done: &Done) -> String {
    match done {
        Done::Saved {
            sessions,
            texts,
            collected,
            written,
            backup,
        } => {
            let mut line = format!(
                "persist: saved {sessions} sessions, {texts} text files: collected in {collected} us, written in {written} us"
            );
            match backup {
                Some(Ok(BackupDone {
                    made: true,
                    removed,
                })) => {
                    line.push_str(&format!("; backup made, {removed} old removed"));
                }
                Some(Err(error)) => line.push_str(&format!("; backup failed: {error}")),
                _ => {}
            }
            line
        }
        Done::Failed { dir, error } => {
            format!("persist: save failed in {}: {error}", dir.display())
        }
    }
}

fn run_job(job: &Job) -> Done {
    let start = Instant::now();
    match write_state(&job.dir, &job.state, &job.texts) {
        Ok(()) => {
            let written = start.elapsed().as_micros();
            let backup = job.backup.map(|interval| {
                let now = SystemTime::now()
                    .duration_since(UNIX_EPOCH)
                    .map_or(0, |d| d.as_millis() as u64);
                write_backup(&job.dir, &job.state, now, interval, BACKUPS_KEPT)
                    .map_err(|e| e.to_string())
            });
            Done::Saved {
                sessions: job.state.sessions.len(),
                texts: job.texts.len(),
                collected: job.collected,
                written,
                backup,
            }
        }
        Err(e) => Done::Failed {
            dir: job.dir.clone(),
            error: e.to_string(),
        },
    }
}

/// The thread that writes, as the server thread sees it.
struct Worker {
    jobs: mpsc::Sender<Job>,
    done: mpsc::Receiver<Done>,
    /// Jobs that the thread has taken and the server thread has not yet seen a result of.
    pending: Cell<usize>,
}

thread_local! {
    /// None when the thread could not be started.
    static WORKER: OnceCell<Option<Worker>> = const { OnceCell::new() };
}

/// Start the thread that writes: at the first job, because a thread does not survive the fork of
/// the server.
fn start_worker() -> Option<Worker> {
    let (jobs, rx) = mpsc::channel::<Job>();
    let (tx, done) = mpsc::channel::<Done>();
    // This thread never logs and takes no lock that a forked child can take. log_debug locks
    // LOG_FILE; if the server forks a pane while this thread holds it, the child runs log_close,
    // takes the same lock, and no thread of the child can unlock it: the pane never starts. The
    // result goes to the server thread instead (drain_done), which logs it.
    crate::sys::spawn_thread(Some("persist"), move || {
        for job in rx {
            if tx.send(run_job(&job)).is_err() {
                break;
            }
        }
    })
    .map_err(|e| log_debug!("persist: no thread: {e}"))
    .ok()?;
    Some(Worker {
        jobs,
        done,
        pending: Cell::new(0),
    })
}

/// Give a job to the thread that writes. False if it cannot take it.
fn submit(job: Job) -> bool {
    WORKER.with(|w| {
        w.get_or_init(start_worker).as_ref().is_some_and(|worker| {
            let sent = worker.jobs.send(job).is_ok();
            if sent {
                worker.pending.set(worker.pending.get() + 1);
            }
            sent
        })
    })
}

/// Log the results that the thread that writes has sent. True if one of them is a failure.
fn drain_done() -> bool {
    let mut failed = false;
    WORKER.with(|w| {
        let Some(Some(worker)) = w.get() else { return };
        while let Ok(done) = worker.done.try_recv() {
            worker.pending.set(worker.pending.get().saturating_sub(1));
            failed |= matches!(done, Done::Failed { .. });
            log_debug!("{}", done_line(&done));
        }
    });
    failed
}

/// Write `job` after every job that the thread has taken, and wait for the result for at most
/// `limit`: the thread keeps its jobs in order, so an older state cannot replace this one later.
/// A thread that was never started is no thread with an older job: the job is written here. The
/// results are logged here, in the server thread.
fn write_last(job: Job, limit: Duration) {
    let deadline = Instant::now() + limit;
    let mut results = Vec::new();
    let mut waiting = false;
    let direct = WORKER.with(|w| {
        let Some(Some(worker)) = w.get() else {
            return Some(job);
        };
        if let Err(mpsc::SendError(job)) = worker.jobs.send(job) {
            return Some(job);
        }
        worker.pending.set(worker.pending.get() + 1);
        while worker.pending.get() > 0 {
            let left = deadline.saturating_duration_since(Instant::now());
            let Ok(done) = worker.done.recv_timeout(left) else {
                break;
            };
            worker.pending.set(worker.pending.get() - 1);
            results.push(done);
        }
        waiting = worker.pending.get() > 0;
        None
    });
    if let Some(job) = direct {
        results.push(run_job(&job));
    }
    for done in &results {
        log_debug!("{}", done_line(done));
    }
    if waiting {
        log_debug!("persist: the empty state is not written after {limit:?}");
    }
}

/// Collect the state and the screen text that is due, and give them to the thread that writes.
fn save(now: u64, text_on: bool) {
    if persist_stopping() {
        return;
    }
    let start = Instant::now();
    let Some(dir) = persist_dir() else {
        log_debug!("persist: no state directory (no HOME and no XDG_STATE_HOME)");
        SAVER.with_borrow_mut(|saver| saver.last_change = None);
        return;
    };
    let (mut state, ids) = snapshot_with_ids();
    let snapshot = state.clone();
    let old = SAVER.with_borrow(|saver| saver.texts.clone());
    let mut tracks = BTreeMap::new();
    let mut texts = Vec::new();
    let host = host_name();
    let mut ids = ids.into_iter();
    for pane in state
        .sessions
        .iter_mut()
        .flat_map(|s| &mut s.windows)
        .flat_map(|w| &mut w.panes)
    {
        let Some(id) = ids.next() else { break };
        // The pane is live.
        let Some((generation, title)) = with_state(|st| {
            st.panes
                .with(id, |p| (p.output_generation, p.base.title().to_vec()))
        }) else {
            continue;
        };
        // A title goes with the next save, as the text does: a program can set a new one many
        // times in a second.
        if Some(&title) != host.as_ref() {
            pane.title = title;
        }
        if !text_on {
            continue;
        }
        // A window linked into two sessions has its panes twice: the first one is the capture.
        let mut track = tracks.get(&id).or_else(|| old.get(&id)).copied();
        if track
            .is_none_or(|t| t.generation != generation && now.saturating_sub(t.at) >= times().text)
        {
            let text = pane_text(id);
            track = Some(TextTrack {
                generation,
                at: now,
                file: !text.is_empty(),
            });
            if !text.is_empty() {
                texts.push((format!("{}.txt", id.0).into_bytes(), text));
            }
        }
        if let Some(t) = track {
            if t.file {
                pane.text = Some(format!("{}.txt", id.0).into_bytes());
            }
            tracks.insert(id, t);
        }
    }
    state.saved = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_secs() as i64);
    let sent = submit(Job {
        dir,
        state,
        texts,
        collected: start.elapsed().as_micros(),
        backup: Some(times().backup),
    });
    if !sent {
        log_debug!("persist: no thread to write the state");
    }
    SAVER.with_borrow_mut(|saver| {
        // A job that was not taken is a save that failed: the next check writes all of it.
        saver.saved = sent.then_some(snapshot);
        saver.saved_text = text_on;
        saver.last_change = None;
        saver.last_save = now;
        saver.texts = if sent { tracks } else { BTreeMap::new() };
    });
}

/// Look at the program of each pane. The panes that are gone are forgotten.
fn check_programs(now: u64, list: &[u8]) {
    let mut seen = BTreeMap::new();
    for id in all_pane_ids() {
        // The command line is read of the system while the pane is borrowed: it calls no server
        // code.
        let Some(line) = with_state(|st| {
            st.panes
                .with_any(id, |p| p.pty().and_then(foreground_cmdline))
        }) else {
            continue;
        };
        seen.insert(id, line.and_then(|c| program_of(&c, list)));
    }
    SAVER.with_borrow_mut(|saver| {
        saver.programs.retain(|id, _| seen.contains_key(id));
        for (id, program) in seen {
            saver
                .programs
                .entry(id)
                .or_insert_with(|| Program {
                    since: now,
                    ..Program::default()
                })
                .see(now, program, times().settle);
        }
    });
}

/// Does a pane have screen text that is not saved?
fn text_changed() -> bool {
    let old = SAVER.with_borrow(|saver| saver.texts.clone());
    all_pane_ids().any(|id| {
        with_state(|st| st.panes.with_any(id, |p| p.output_generation))
            .is_some_and(|generation| old.get(&id).is_none_or(|t| t.generation != generation))
    })
}

fn persist_tick() {
    // A failed write is found here, whether @persist is on or not.
    let failed = drain_done();
    if all_session_ids().next().is_some() {
        HAD_SESSION.store(true, Ordering::Relaxed);
    }
    // After SIGTERM or SIGINT the panes fall back to their shells: that is not to be saved.
    if persist_stopping() {
        return;
    }
    let now = now_ms();
    let t = times();
    let oo = OptionsOwner::GlobalSession;
    if !flag_option(oo, "@persist", false) {
        SAVER.with_borrow_mut(|saver| {
            saver.on = false;
            saver.last_change = None;
        });
        return;
    }
    let text_on = flag_option(oo, "@persist-text", true);
    let generation = agents_session_generation();
    let check = SAVER.with_borrow_mut(|saver| {
        if !saver.on || failed {
            // Turned on, or the last save failed: write all of it.
            saver.on = true;
            saver.saved = None;
            saver.texts.clear();
            saver.last_change = Some(now);
        }
        if generation != saver.agent_generation {
            saver.agent_generation = generation;
            saver.last_change = Some(now);
        }
        now.saturating_sub(saver.last_check) >= t.check
    });
    if check {
        check_programs(now, &text_option(oo, "@persist-programs", DEFAULT_PROGRAMS));
        let snapshot = snapshot();
        SAVER.with_borrow_mut(|saver| {
            saver.last_check = now;
            if saver.last_change.is_none()
                && (saver.saved.as_ref() != Some(&snapshot) || saver.saved_text != text_on)
            {
                saver.last_change = Some(now);
            }
        });
    }
    let (last_change, last_save) = SAVER.with_borrow(|saver| (saver.last_change, saver.last_save));
    let text_dirty = text_on && text_changed();
    if save_due(now, last_change, last_save, text_dirty, t.settle, t.text) {
        save(now, text_on);
    }
}

/// The server exits because no session is left. If the user closed the last session (no SIGTERM
/// or SIGINT came), write the empty state now, so that the closed sessions do not come back: the
/// normal save would wait for the settle time, and the server is gone by then.
///
/// The thread that writes may still hold an older state, and a late rename of it would undo the
/// empty one. So the empty state goes through the same thread, after the older jobs, and this waits
/// for it (for `EXIT_WAIT_MS` at most, so a disk that hangs cannot stop the exit for ever). The
/// thread never logs: the result is logged here.
pub fn persist_exit_empty() {
    if persist_stopping()
        || !HAD_SESSION.load(Ordering::Relaxed)
        || all_session_ids().next().is_some()
        || !flag_option(OptionsOwner::GlobalSession, "@persist", false)
    {
        return;
    }
    let Some(dir) = persist_dir() else { return };
    let state = PersistState {
        saved: SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_or(0, |d| d.as_secs() as i64),
        ..PersistState::default()
    };
    write_last(
        Job {
            dir,
            state,
            texts: Vec::new(),
            collected: 0,
            backup: None,
        },
        Duration::from_millis(EXIT_WAIT_MS),
    );
}

thread_local! {
    /// The timer of the tick. It is global: it needs no object.
    static PERSIST_TIMER: RefCell<Timer> = const { RefCell::new(Timer::new()) };
}

fn persist_arm() {
    let ms = times().tick;
    let tv = timeval {
        tv_sec: (ms / 1000) as _,
        tv_usec: ((ms % 1000) * 1000) as _,
    };
    PERSIST_TIMER.with_borrow(|timer| timer.add(Some(&tv)));
}

extern "C-unwind" fn persist_timer_cb(_fd: i32, _events: i16, _arg: *mut c_void) {
    persist_tick();
    persist_arm();
}

/// Set the timer: once, when the server starts.
pub fn persist_init() {
    PERSIST_TIMER.with_borrow_mut(|timer| timer.set(persist_timer_cb, null_mut()));
    persist_arm();
}

// The restore at server start.

/// The nearest directory that exists, from `dir` up to `/`. None for a path that is not absolute
/// and when not even `/` is a directory.
fn nearest_dir(dir: &[u8], is_dir: impl Fn(&[u8]) -> bool) -> Option<Vec<u8>> {
    if !dir.starts_with(b"/") {
        return None;
    }
    let mut path = dir;
    loop {
        let end = path.iter().rposition(|&b| b != b'/').map_or(0, |i| i + 1);
        let trimmed = if end == 0 { b"/" } else { &path[..end] };
        if is_dir(trimmed) {
            return Some(trimmed.to_vec());
        }
        if trimmed == b"/" {
            return None;
        }
        path = &trimmed[..trimmed.iter().rposition(|&b| b == b'/')?];
    }
}

/// The line that tells why a pane did not start in its saved directory.
fn gone_note(saved: &[u8], started: &[u8]) -> Vec<u8> {
    [b"retmux: ", saved, b" is gone, started in ", started].concat()
}

/// Where a pane starts: its saved directory, or the nearest parent that exists (`home` if none),
/// and then the line that says so. A pane with no saved directory starts in `home`.
fn start_dir(
    saved: &[u8],
    home: &[u8],
    is_dir: impl Fn(&[u8]) -> bool,
) -> (Vec<u8>, Option<Vec<u8>>) {
    if saved.is_empty() {
        return (home.to_vec(), None);
    }
    // Linux gives "<dir> (deleted)" for a removed cwd (tmux 3.8 shows it too); the directory may
    // have been made again since.
    let saved = match saved.strip_suffix(b" (deleted)") {
        Some(dir) if !is_dir(saved) => dir,
        _ => saved,
    };
    if saved.starts_with(b"/") && is_dir(saved) {
        return (saved.to_vec(), None);
    }
    let dir = nearest_dir(saved, is_dir).unwrap_or_else(|| home.to_vec());
    let note = gone_note(saved, &dir);
    (dir, Some(note))
}

/// The bytes that are fed into a new pane as its output: the line about a directory that is gone,
/// then the saved screen text, each newline as a carriage return and a newline, then a reset of
/// the colours and a new line, so that the prompt of the shell comes under the old text. Only text
/// and colours pass (`replay_filter`). No line and no text give nothing.
fn replay_text(note: Option<&[u8]>, text: &[u8]) -> Vec<u8> {
    let mut out = Vec::new();
    let mut put = |bytes: &[u8]| {
        for &b in &replay_filter(bytes) {
            if b == b'\n' {
                out.push(b'\r');
            }
            out.push(b);
        }
    };
    if let Some(note) = note {
        put(note);
        put(b"\n");
    }
    put(text);
    if !out.is_empty() {
        out.extend_from_slice(b"\x1b[0m\r\n");
    }
    out
}

/// The line that starts again what a pane ran, or None for a shell. An agent (with
/// `@persist-agents` on) comes first: `@persist-NAME-command` with its `{id}`, else the command of
/// the table. Then a program that `programs` lists: `@persist-NAME-command`, else its saved
/// argv. `command_option` gives the value of `@persist-NAME-command`.
fn restore_line(
    pane: &SavedPane,
    has_session_vim: bool,
    programs: &[u8],
    agents_on: bool,
    command_option: impl Fn(&[u8]) -> Option<Vec<u8>>,
) -> Option<Vec<u8>> {
    if let Some(agent) = pane.agent.as_ref().filter(|_| agents_on) {
        return match command_option(&agent.name) {
            Some(template) => {
                valid_agent_id(&agent.id).then(|| template_command(&template, Some(&agent.id)))
            }
            None => agent_command(&agent.name, &agent.id),
        };
    }
    let argv = pane.program.as_ref()?;
    let name = argv.first()?.rsplit(|&b| b == b'/').next()?;
    if !program_listed(programs, name) {
        return None;
    }
    Some(match command_option(name) {
        Some(template) => template_command(&template, None),
        None => program_command(argv, has_session_vim),
    })
}

/// What the restore reads once, before it makes a pane.
struct Restore {
    oo: OptionsOwner,
    programs: Vec<u8>,
    agents_on: bool,
    /// The text files that the state names (the new panes get the IDs that later saves write
    /// `N.txt` for, so every file is read before the first pane is made). Empty with
    /// `@persist-text` off.
    texts: BTreeMap<Vec<u8>, Vec<u8>>,
    home: Vec<u8>,
}

/// A pane that the restore made, and what goes into it.
struct Made<'a> {
    wp: PaneId,
    saved: &'a SavedPane,
    cwd: Vec<u8>,
    note: Option<Vec<u8>>,
}

impl Restore {
    fn start_dir(&self, saved: &[u8]) -> (Vec<u8>, Option<Vec<u8>>) {
        start_dir(saved, &self.home, |dir| {
            Path::new(OsStr::from_bytes(dir)).is_dir()
        })
    }

    /// The value of `@persist-NAME-command` (None if it is not set or empty).
    fn command_option(&self, name: &[u8]) -> Option<Vec<u8>> {
        let name = std::str::from_utf8(name).ok()?;
        self.oo
            .user_value(&format!("@persist-{name}-command"))
            .filter(|v| !v.is_empty())
    }

    /// The line that starts the program or the agent of a pane again.
    fn line(&self, pane: &SavedPane, cwd: &[u8]) -> Option<Vec<u8>> {
        let vim = Path::new(OsStr::from_bytes(cwd)).join("Session.vim");
        restore_line(pane, vim.exists(), &self.programs, self.agents_on, |name| {
            self.command_option(name)
        })
    }
}

/// The text file names that the state names.
fn text_names(state: &PersistState) -> impl Iterator<Item = &Vec<u8>> {
    state
        .sessions
        .iter()
        .flat_map(|s| &s.windows)
        .flat_map(|w| &w.panes)
        .filter_map(|p| p.text.as_ref())
}

/// A C string from bytes; a name with a NUL byte (only a file that was edited by hand has one)
/// is `fallback`.
fn c_string(bytes: &[u8], fallback: &'static CStr) -> CString {
    CString::new(bytes).unwrap_or_else(|_| fallback.to_owned())
}

/// Type `line` and Enter into a pane, as `send-keys -l` and `send-keys Enter` do.
fn type_line(id: PaneId, line: &[u8]) {
    let open = with_state(|st| {
        st.panes.with_any(id, |p| {
            p.has_pty() && !p.flags.intersects(window_pane_flags::PANE_INPUTOFF)
        })
    });
    if open == Some(true) {
        let mut bytes = line.to_vec();
        bytes.push(b'\r');
        window_pane_write_id(id, &bytes);
    }
}

/// Put the saved text into the new panes as their output, set the window as it was saved, and
/// start the programs again. The server runs this in one callback: no output of a pane is read
/// before it returns.
fn restore_panes(r: &Restore, w: WindowId, sw: &SavedWindow, made: &[Made]) {
    // The layout is a C string: a name with a NUL byte is empty.
    let layout: &[u8] = if sw.layout.contains(&0) {
        b""
    } else {
        &sw.layout
    };
    let mut cause = None;
    let applied = made.len() == sw.panes.len() && !sw.layout.is_empty() && {
        cause = layout_parse(w, layout)
            .map(|pctx| layout_apply(w, pctx))
            .err();
        cause.is_none()
    };
    if !applied {
        let why = if made.len() != sw.panes.len() {
            "not every pane was made".to_string()
        } else {
            cause.unwrap_or_else(|| "no layout".to_string())
        };
        let name = with_state(|st| {
            st.windows
                .with_any(w, |win| win.name.to_string_lossy().into_owned())
        });
        log_debug!(
            "persist: window {} layout not applied ({why}), tiled",
            name.unwrap_or_default()
        );
        let tiled = layout_set_lookup(b"tiled");
        layout_set_select(w, tiled.max(0) as u32);
    }

    if let Some(m) = made.get(sw.active_pane as usize) {
        window_set_active_pane_id(w, m.wp, false);
    }
    for m in made {
        let text = m
            .saved
            .text
            .as_ref()
            .and_then(|name| r.texts.get(name))
            .map_or(&[][..], Vec::as_slice);
        let bytes = replay_text(m.note.as_deref(), text);
        input_parse_buffer(m.wp, &bytes);
        if !m.saved.title.is_empty() {
            window_pane_set_title_id(m.wp, &m.saved.title);
        }
        if let Some(line) = r.line(m.saved, &m.cwd) {
            type_line(m.wp, &line);
        }
    }
    if sw.zoomed
        && let Some(active) = window_active_id(w)
    {
        window_zoom_id(active);
    }
}

/// The name of a session, for the log.
fn session_name(s: SessionId) -> String {
    with_state(|st| st.sessions.with_any(s, |s| s.name.to_string())).unwrap_or_default()
}

/// Split a pane in two across its longer side. None if it has no space for two.
fn split_longer_way(wp: PaneId, flags: spawn_flags) -> Option<LayoutCellId> {
    let (sx, sy) = with_state(|st| st.panes.with_any(wp, |p| (p.sx, p.sy)))?;
    let type_ = if sx > 2 * sy {
        layout_type::LAYOUT_LEFTRIGHT
    } else {
        layout_type::LAYOUT_TOPBOTTOM
    };
    layout_split_pane(wp, type_, -1, flags)
}

/// Make the window and the panes of `sw` in session `s`. False if the window was not made.
fn restore_window(r: &Restore, s: SessionId, sw: &SavedWindow) -> bool {
    let Some(first) = sw.panes.first() else {
        return false;
    };
    let Ok(idx) = i32::try_from(sw.index) else {
        return false;
    };
    let (cwd, note) = r.start_dir(&first.cwd);
    let cwd_c = c_string(&cwd, c"/");
    let name = CString::new(sw.name.as_slice())
        .ok()
        .filter(|n| !n.is_empty());

    let spec = WindowSpec {
        item: None,
        s,
        wl: None,
        tc: None,
        name: name.as_deref().map(CStr::to_bytes),
        argv: Vec::new(),
        environ: Environ::new(),
        idx,
        cwd: Some(cwd_c.as_c_str()),
        flags: spawn_flags::SPAWN_DETACHED,
    };
    let wl = match spawn_window_spec(&spec) {
        Ok(wl) => wl,
        Err(cause) => {
            log_debug!(
                "persist: window {} of {} not made: {}",
                sw.index,
                session_name(s),
                cause
            );
            return false;
        }
    };
    let Some(w) = winlink_window(wl) else {
        return false;
    };
    options_write(OptionsOwner::Window(w), |oo| {
        // A name given to the window turned automatic-rename off for it: only a window that the
        // user named stays so.
        if name.is_some() && sw.auto_rename {
            let _ = options_remove_or_default_name(oo, "automatic-rename", None);
        }
        for name in NAME_OPTIONS {
            if let Some((_, value)) = sw.options.iter().find(|(n, _)| n == name.as_bytes()) {
                oo.set_string(name, false, value);
            }
        }
    });
    if let Ok(root) = layout_json_parse(&sw.layout) {
        resize_window(w, root.sx, root.sy, -1, -1);
    }

    let Some(first_pane) = window_pane_ids_of(w, PaneList::Panes).first().copied() else {
        return false;
    };
    let mut made = vec![Made {
        wp: first_pane,
        saved: first,
        cwd,
        note,
    }];
    for saved in sw.panes.iter().skip(1) {
        // Split the last pane: the saved layout is set on the panes later.
        let Some(last) = window_pane_ids_of(w, PaneList::Panes).last().copied() else {
            break;
        };
        let flags = spawn_flags::SPAWN_DETACHED | spawn_flags::SPAWN_NONOTIFY;
        let split = split_longer_way(last, flags).or_else(|| {
            // Each split halves the last pane: give all panes the same space and try again.
            layout_set_select(w, layout_set_lookup(b"tiled").max(0) as u32);
            split_longer_way(last, flags)
        });
        let Some(lc) = split else {
            log_debug!(
                "persist: no space for pane {} of window {}",
                saved.index,
                sw.index
            );
            break;
        };
        let (cwd, note) = r.start_dir(&saved.cwd);
        let cwd_c = c_string(&cwd, c"/");
        let spec = PaneSpec {
            item: None,
            s,
            wl,
            tc: None,
            wp0: Some(last),
            cell: Some(lc),
            argv: Vec::new(),
            environ: Environ::new(),
            cwd: Some(cwd_c.as_c_str()),
            flags,
        };
        match spawn_pane_spec(&spec) {
            Ok(wp) => made.push(Made {
                wp,
                saved,
                cwd,
                note,
            }),
            Err(cause) => {
                // spawn_pane_spec has torn the half-made pane down.
                log_debug!(
                    "persist: pane {} of window {} not made: {}",
                    saved.index,
                    sw.index,
                    cause
                );
                break;
            }
        }
    }
    restore_panes(r, w, sw, &made);
    true
}

/// Make session `ss`. None if its name is not usable, it exists already or no window was made.
fn restore_session(r: &Restore, ss: &SavedSession) -> Option<SessionId> {
    let name = std::str::from_utf8(&ss.name).ok().filter(|n| !n.is_empty());
    let Some(name) = name else {
        log_debug!("persist: a session has no usable name, not restored");
        return None;
    };
    if find_session_id_by_name(name).is_some() {
        log_debug!("persist: session {name} exists already, not restored");
        return None;
    }
    let first_dir = ss
        .windows
        .first()
        .and_then(|w| w.panes.first())
        .map_or_else(|| r.home.clone(), |p| r.start_dir(&p.cwd).0);
    let cwd = c_string(&first_dir, c"/");
    let sid = session_create_id(
        None,
        Some(name),
        &cwd,
        Environ::new(),
        Some(options_create_session()),
        None,
    );

    let made = ss
        .windows
        .iter()
        .filter(|sw| restore_window(r, sid, sw))
        .count();
    if made == 0 {
        log_debug!("persist: session {name} has no window that can be made, not restored");
        // session_destroy does nothing for a session that has no current window, and the
        // session would stay in the table: remove it here.
        close_session(sid, name);
        drop(with_state(|st| {
            st.sessions.with_mut_any(sid, |s| s.cwd.take())
        }));
        session_remove_ref_id(sid, "persist_restore");
        return None;
    }

    if let Ok(active) = i32::try_from(ss.active) {
        session_select_id(sid, active);
    }
    // The stack of last windows has the saved last window and nothing else (the selects
    // above have put the windows that were current while the session was made on it).
    while let Some(wl) =
        with_state(|st| st.sessions.with_any(sid, |s| s.lastw.first().copied())).flatten()
    {
        winlink_stack_remove_id(sid, wl);
    }
    if let Some(last) = ss.last.and_then(|l| i32::try_from(l).ok()) {
        let wl = session_winlink_at(sid, last);
        if let Some(wl) = wl
            && Some(wl) != session_curw(sid)
        {
            winlink_stack_push_id(sid, wl);
        }
    }
    events_fire_session("session-created", sid);
    HAD_SESSION.store(true, Ordering::Relaxed);
    Some(sid)
}

/// The sessions that the restore made, in saved order, and the name of the saved last one.
#[derive(Default)]
struct Restored {
    last_name: Vec<u8>,
    sessions: Vec<(Vec<u8>, SessionId)>,
    /// A bare `new-session` has attached to the restored session (it does so once per server).
    attached: bool,
}

thread_local! {
    static RESTORED: RefCell<Restored> = RefCell::new(Restored::default());
}

/// Build the saved sessions again. Called once, when the configuration is read and before the
/// command of the first client runs. Only with `@persist` on and a `state.json` that decodes: a
/// file that does not decode is moved to `state.json.bad` and nothing is restored.
pub fn persist_restore() {
    static DONE: AtomicBool = AtomicBool::new(false);
    if DONE.swap(true, Ordering::Relaxed) {
        return;
    }
    let oo = OptionsOwner::GlobalSession;
    if !flag_option(oo, "@persist", false) {
        return;
    }
    let Some(dir) = persist_dir() else { return };
    let file = dir.join("state.json");
    let bytes = match std::fs::read(&file) {
        Ok(bytes) => bytes,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return,
        Err(e) => {
            log_debug!("persist: cannot read {}: {e}", file.display());
            return;
        }
    };
    let state = match decode(&bytes) {
        Ok(state) => state,
        Err(e) => {
            let bad = dir.join("state.json.bad");
            match std::fs::rename(&file, &bad) {
                Ok(()) => {
                    log_debug!(
                        "persist: state.json does not decode ({e}), moved to state.json.bad"
                    );
                }
                Err(moved) => log_debug!(
                    "persist: state.json does not decode ({e}), and not moved to state.json.bad: {moved}"
                ),
            }
            return;
        }
    };

    let text_dir = dir.join("text");
    let texts = if flag_option(oo, "@persist-text", true) {
        text_names(&state)
            .filter(|name| text_file_name(name))
            .filter_map(|name| {
                let text = std::fs::read(text_dir.join(OsStr::from_bytes(name))).ok()?;
                Some((name.clone(), text))
            })
            .collect()
    } else {
        BTreeMap::new()
    };
    let r = Restore {
        oo,
        programs: text_option(oo, "@persist-programs", DEFAULT_PROGRAMS),
        agents_on: flag_option(oo, "@persist-agents", true),
        texts,
        home: find_home().map_or_else(|| b"/".to_vec(), |h| h.to_bytes().to_vec()),
    };
    let sessions: Vec<_> = state
        .sessions
        .iter()
        .filter_map(|ss| Some((ss.name.clone(), restore_session(&r, ss)?)))
        .collect();
    log_debug!(
        "persist: restored {} of {} sessions",
        sessions.len(),
        state.sessions.len()
    );
    RESTORED.with_borrow_mut(|restored| {
        restored.last_name = state.last_session;
        restored.sessions = sessions;
    });
}

/// The restored session that a bare `retmux` attaches to: the saved last session, else the one
/// that was used most recently (the first of them when none was used). None if the restore made
/// no session that still exists.
fn persist_restored_last() -> Option<SessionId> {
    let alive = |id: &SessionId| session_exists_any(*id);
    RESTORED.with_borrow(|restored| {
        let live: Vec<_> = restored
            .sessions
            .iter()
            .filter(|(_, id)| alive(id))
            .collect();
        live.iter()
            .find(|(name, _)| *name == restored.last_name)
            .or_else(|| {
                live.iter().min_by_key(|(_, id)| {
                    let used = with_state(|st| {
                        st.sessions.with_any(*id, |s| {
                            (s.last_attached_time.tv_sec, s.last_attached_time.tv_usec)
                        })
                    });
                    std::cmp::Reverse(used.unwrap_or((0, 0)))
                })
            })
            .map(|(_, id)| *id)
    })
}

/// The target (`$<id>`: an ID, never read as a name or an index) of the session that a bare
/// `retmux` attaches to, the first time it is asked after a restore: the restored last session, if
/// it still exists. Later calls give None, so the next bare `new-session` makes a new session as
/// tmux does.
pub fn persist_take_restored_target() -> Option<String> {
    if RESTORED.with_borrow(|restored| restored.attached) {
        return None;
    }
    let id = persist_restored_last()?;
    RESTORED.with_borrow_mut(|restored| restored.attached = true);
    Some(format!("${}", id.0))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn program_of_a_command_line() {
        let list = b"vi vim nvim";
        assert_eq!(
            program_of(b"nvim\0a b.txt\0", list),
            Some(vec![b"nvim".to_vec(), b"a b.txt".to_vec()])
        );
        // The program is found by the base name of the first word.
        assert_eq!(
            program_of(b"/usr/bin/vim\0", list),
            Some(vec![b"/usr/bin/vim".to_vec()])
        );
        assert_eq!(program_of(b"zsh\0", list), None);
        assert_eq!(program_of(b"-zsh\0", list), None);
        assert_eq!(program_of(b"", list), None);
        assert_eq!(program_of(b"nvim\0", b""), None);
    }

    #[test]
    fn a_program_counts_after_the_settle_time() {
        let nvim = Some(vec![b"nvim".to_vec()]);
        let mut p = Program::default();
        p.see(0, nvim.clone(), 5000);
        assert_eq!(p.stable, None);
        p.see(4999, nvim.clone(), 5000);
        assert_eq!(p.stable, None);
        p.see(5000, nvim.clone(), 5000);
        assert_eq!(p.stable, nvim);
        // The shell after nvim ended: nvim stays until the shell has been there for the settle time.
        p.see(6000, None, 5000);
        p.see(10999, None, 5000);
        assert_eq!(p.stable, nvim);
        p.see(11000, None, 5000);
        assert_eq!(p.stable, None);
        // A value that comes back resets the time.
        p.see(12000, nvim.clone(), 5000);
        p.see(14000, None, 5000);
        p.see(18999, nvim.clone(), 5000);
        assert_eq!(p.stable, None);
    }

    #[test]
    fn text_is_trimmed() {
        assert_eq!(trim_text(b"a\nb\n\n\n".to_vec()), b"a\nb\n");
        assert_eq!(trim_text(b"\n\n".to_vec()), b"");
        assert_eq!(trim_text(b"a\n\nb".to_vec()), b"a\n\nb\n");
        assert_eq!(trim_text(Vec::new()), b"");
    }

    #[test]
    fn log_lines_of_results() {
        let saved = Done::Saved {
            sessions: 3,
            texts: 8,
            collected: 61,
            written: 304,
            backup: None,
        };
        assert_eq!(
            done_line(&saved),
            "persist: saved 3 sessions, 8 text files: collected in 61 us, written in 304 us"
        );
        let failed = Done::Failed {
            dir: PathBuf::from("/x/key"),
            error: "Permission denied (os error 13)".to_string(),
        };
        assert_eq!(
            done_line(&failed),
            "persist: save failed in /x/key: Permission denied (os error 13)"
        );
    }

    #[test]
    fn log_lines_of_backups() {
        let line = |backup| {
            done_line(&Done::Saved {
                sessions: 1,
                texts: 0,
                collected: 1,
                written: 2,
                backup,
            })
        };
        let base = "persist: saved 1 sessions, 0 text files: collected in 1 us, written in 2 us";
        assert_eq!(line(Some(Ok(BackupDone::default()))), base);
        assert_eq!(
            line(Some(Ok(BackupDone {
                made: true,
                removed: 2
            }))),
            format!("{base}; backup made, 2 old removed")
        );
        assert_eq!(
            line(Some(Err("Permission denied".to_string()))),
            format!("{base}; backup failed: Permission denied")
        );
    }

    #[test]
    fn the_last_job_is_written_after_the_older_ones() {
        let scratch = Scratch::new("last");
        let dir = scratch.0.join("retmux/key");
        let job = |state| Job {
            dir: dir.clone(),
            state,
            texts: Vec::new(),
            collected: 0,
            backup: None,
        };
        let sessions = || (0..20).map(|_| state_with_text("1.txt"));
        // Older states are in the thread when the empty one comes: it is the file at the end.
        for state in sessions() {
            assert!(submit(job(state)));
        }
        write_last(job(PersistState::default()), Duration::from_secs(10));
        let saved = std::fs::read(dir.join("state.json")).unwrap();
        assert_eq!(
            crate::persist_state::decode(&saved),
            Ok(PersistState::default())
        );
        // And the result of every job was seen: none is pending any more.
        assert!(!drain_done());
        WORKER.with(|w| assert_eq!(w.get().unwrap().as_ref().unwrap().pending.get(), 0));
    }

    #[test]
    fn a_job_that_fails_gives_the_error_to_the_caller() {
        let job = Job {
            dir: PathBuf::from("/proc/retmux-no-such-dir/key"),
            state: PersistState::default(),
            texts: Vec::new(),
            collected: 0,
            backup: None,
        };
        assert!(matches!(run_job(&job), Done::Failed { .. }));
    }

    #[test]
    fn text_file_names() {
        assert!(text_file_name(b"12.txt"));
        assert!(!text_file_name(b".txt"));
        assert!(!text_file_name(b"a.txt"));
        assert!(!text_file_name(b"12.txt.tmp"));
        assert!(!text_file_name(b"state.json"));
    }

    #[test]
    fn directory_of_the_state() {
        let home = Some(b"/home/u".as_slice());
        let socket = b"/tmp/retmux-1000/default";
        assert_eq!(
            state_dir(None, home, socket),
            Some(PathBuf::from(
                "/home/u/.local/state/retmux/tmp_retmux-1000_default"
            ))
        );
        assert_eq!(
            state_dir(Some(OsStr::new("/x/state")), home, socket),
            Some(PathBuf::from("/x/state/retmux/tmp_retmux-1000_default"))
        );
        // A relative XDG_STATE_HOME is not used (as the XDG rule says).
        assert_eq!(
            state_dir(Some(OsStr::new("rel")), home, socket),
            state_dir(None, home, socket)
        );
        assert_eq!(state_dir(None, None, socket), None);
    }

    /// A directory of this test in the temp directory.
    struct Scratch(PathBuf);

    impl Scratch {
        fn new(name: &str) -> Self {
            let dir =
                std::env::temp_dir().join(format!("retmux-persist-{name}-{}", std::process::id()));
            // A directory that an earlier run left.
            let _ = std::fs::remove_dir_all(&dir);
            Self(dir)
        }
    }

    impl Drop for Scratch {
        fn drop(&mut self) {
            // The directory is made by the test.
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    fn mode(path: &Path) -> u32 {
        use std::os::unix::fs::PermissionsExt;
        std::fs::metadata(path).unwrap().permissions().mode() & 0o777
    }

    fn state_with_text(name: &str) -> PersistState {
        PersistState {
            sessions: vec![SavedSession {
                name: b"s".to_vec(),
                windows: vec![SavedWindow {
                    panes: vec![SavedPane {
                        text: Some(name.as_bytes().to_vec()),
                        ..SavedPane::default()
                    }],
                    ..SavedWindow::default()
                }],
                ..SavedSession::default()
            }],
            ..PersistState::default()
        }
    }

    #[test]
    fn write_state_modes_text_before_state_and_stale_files() {
        let scratch = Scratch::new("write");
        let dir = scratch.0.join("retmux/key");
        write_state(
            &dir,
            &state_with_text("3.txt"),
            &[(b"3.txt".to_vec(), b"hello\n".to_vec())],
        )
        .unwrap();
        assert_eq!(mode(&dir), 0o700);
        assert_eq!(mode(&dir.join("text")), 0o700);
        assert_eq!(mode(&dir.join("state.json")), 0o600);
        assert_eq!(mode(&dir.join("text/3.txt")), 0o600);
        assert_eq!(std::fs::read(dir.join("text/3.txt")).unwrap(), b"hello\n");
        let saved = crate::persist_state::decode(&std::fs::read(dir.join("state.json")).unwrap());
        assert_eq!(saved, Ok(state_with_text("3.txt")));
        assert!(!dir.join("state.json.tmp").exists());

        // A file of a pane that is gone is removed; a file that is not a text file stays.
        std::fs::write(dir.join("text/9.txt"), b"old").unwrap();
        std::fs::write(dir.join("text/notes"), b"mine").unwrap();
        write_state(&dir, &state_with_text("3.txt"), &[]).unwrap();
        assert!(dir.join("text/3.txt").exists());
        assert!(!dir.join("text/9.txt").exists());
        assert!(dir.join("text/notes").exists());
        // No text at all: every text file of a save goes.
        write_state(&dir, &PersistState::default(), &[]).unwrap();
        assert!(!dir.join("text/3.txt").exists());
        assert!(dir.join("text/notes").exists());
    }

    #[test]
    fn write_state_in_a_directory_that_cannot_be_made_keeps_the_error() {
        let scratch = Scratch::new("fail");
        std::fs::create_dir_all(&scratch.0).unwrap();
        // A file where the directory should be.
        std::fs::write(scratch.0.join("retmux"), b"").unwrap();
        let dir = scratch.0.join("retmux/key");
        assert!(write_state(&dir, &PersistState::default(), &[]).is_err());
    }

    fn names(list: &[&str]) -> Vec<Vec<u8>> {
        list.iter().map(|n| n.as_bytes().to_vec()).collect()
    }

    #[test]
    fn backup_names() {
        assert_eq!(backup_name(1_700_000_000_123), b"state-1700000000123.json");
        assert_eq!(
            backup_time(b"state-1700000000123.json"),
            Some(1_700_000_000_123)
        );
        assert_eq!(backup_time(b"state-0.json"), Some(0));
        for bad in [
            &b"state-.json"[..],
            b"state-a.json",
            b"state-12.json.tmp",
            b"state-12.jsonx",
            b"xstate-12.json",
            b"state-1 2.json",
            b"state--1.json",
            b"state-99999999999999999999999.json",
            b"state.json",
            b"",
        ] {
            assert_eq!(backup_time(bad), None, "{}", String::from_utf8_lossy(bad));
        }
    }

    #[test]
    fn a_backup_is_due_after_the_interval() {
        assert!(backup_due(None, 5, 3_600_000));
        assert!(!backup_due(Some(1000), 1000 + 3_599_999, 3_600_000));
        assert!(backup_due(Some(1000), 1000 + 3_600_000, 3_600_000));
        // A clock that went back: the newest backup is in the future, so none is due.
        assert!(!backup_due(Some(5000), 1000, 3_600_000));
    }

    #[test]
    fn the_newest_backups_stay() {
        // Sorted by the number, not by the text: 9 is older than 10.
        let list = names(&[
            "state-10.json",
            "state-9.json",
            "state-100.json",
            "state-2.json",
            "notes",
            "state-x.json",
            "state-7.json.tmp",
            "state-3.json",
        ]);
        assert_eq!(
            backups_to_remove(&list, 3),
            names(&["state-2.json", "state-3.json"])
        );
        assert_eq!(backups_to_remove(&list, 4), names(&["state-2.json"]));
        assert!(backups_to_remove(&list, 5).is_empty());
        assert!(backups_to_remove(&list, 24).is_empty());
        assert_eq!(backups_to_remove(&list, 0).len(), 5);
        assert!(backups_to_remove(&[], 3).is_empty());
    }

    #[test]
    fn a_backup_has_no_screen_text_and_the_old_ones_go() {
        let scratch = Scratch::new("backup");
        let dir = scratch.0.join("retmux/key");
        let state = state_with_text("3.txt");
        // Files that retmux did not make are in the directory before the first backup.
        std::fs::DirBuilder::new()
            .recursive(true)
            .mode(0o700)
            .create(dir.join("snapshots"))
            .unwrap();
        std::fs::write(dir.join("snapshots/notes"), b"mine").unwrap();
        std::fs::write(dir.join("snapshots/state-x.json"), b"mine").unwrap();
        for i in 0..30u64 {
            // The interval is 10: a call 5 after a backup makes nothing.
            let now = 1000 + i * 10;
            let done = write_backup(&dir, &state, now, 10, 24).unwrap();
            assert_eq!(
                (done.made, done.removed),
                (true, usize::from(i >= 24)),
                "call {i}"
            );
            let done = write_backup(&dir, &state, now + 5, 10, 24).unwrap();
            assert_eq!((done.made, done.removed), (false, 0), "call {i}");
        }
        let mut found: Vec<_> = std::fs::read_dir(dir.join("snapshots"))
            .unwrap()
            .map(|e| e.unwrap().file_name().into_string().unwrap())
            .collect();
        found.sort();
        assert_eq!(found.len(), 24 + 2);
        assert!(found.contains(&"notes".to_string()));
        assert!(found.contains(&"state-x.json".to_string()));
        assert!(found.contains(&"state-1290.json".to_string()));
        assert!(!found.contains(&"state-1050.json".to_string()));
        assert_eq!(mode(&dir.join("snapshots")), 0o700);
        let file = dir.join("snapshots/state-1290.json");
        assert_eq!(mode(&file), 0o600);
        let saved = crate::persist_state::decode(&std::fs::read(&file).unwrap()).unwrap();
        let mut expected = state_with_text("3.txt");
        expected.sessions[0].windows[0].panes[0].text = None;
        assert_eq!(saved, expected);
        // No copy of the text file, and no backup of a state with no session.
        assert!(!dir.join("snapshots/text").exists());
        let done = write_backup(&dir, &PersistState::default(), 99_999, 10, 24).unwrap();
        assert!(!done.made);
    }

    #[test]
    fn the_nearest_directory_that_exists() {
        let is_dir = |d: &[u8]| matches!(d, b"/" | b"/a" | b"/a/b");
        assert_eq!(nearest_dir(b"/a/b", is_dir), Some(b"/a/b".to_vec()));
        assert_eq!(nearest_dir(b"/a/b/c/d", is_dir), Some(b"/a/b".to_vec()));
        assert_eq!(nearest_dir(b"/a/b/", is_dir), Some(b"/a/b".to_vec()));
        assert_eq!(nearest_dir(b"/a//x", is_dir), Some(b"/a".to_vec()));
        assert_eq!(nearest_dir(b"/x/y", is_dir), Some(b"/".to_vec()));
        assert_eq!(nearest_dir(b"/", is_dir), Some(b"/".to_vec()));
        // No directory (not even /), a relative path and no path: the caller takes HOME.
        assert_eq!(nearest_dir(b"/a", |_| false), None);
        assert_eq!(nearest_dir(b"a/b", is_dir), None);
        assert_eq!(nearest_dir(b"", is_dir), None);
        // Bytes that are not UTF-8 are a name like another.
        let odd = |d: &[u8]| matches!(d, b"/" | b"/\xff");
        assert_eq!(nearest_dir(b"/\xff/\xfe", odd), Some(b"/\xff".to_vec()));
    }

    #[test]
    fn a_directory_that_linux_marks_deleted() {
        // Linux names the cwd of a shell whose directory was removed "<dir> (deleted)".
        let is_dir = |d: &[u8]| matches!(d, b"/" | b"/a" | b"/a/build" | b"/a/x (deleted)");
        // Removed and made again (rm -rf build; mkdir build): the new one, no note.
        assert_eq!(
            start_dir(b"/a/build (deleted)", b"/h", is_dir),
            (b"/a/build".to_vec(), None)
        );
        // Removed for good: the parent, and the note names the directory without the mark.
        assert_eq!(
            start_dir(b"/a/gone (deleted)", b"/h", is_dir),
            (b"/a".to_vec(), Some(gone_note(b"/a/gone", b"/a")))
        );
        // A directory whose real name ends so is kept.
        assert_eq!(
            start_dir(b"/a/x (deleted)", b"/h", is_dir),
            (b"/a/x (deleted)".to_vec(), None)
        );
    }

    #[test]
    fn the_line_for_a_directory_that_is_gone() {
        assert_eq!(
            gone_note(b"/home/u/work", b"/home/u"),
            b"retmux: /home/u/work is gone, started in /home/u".to_vec()
        );
    }

    #[test]
    fn the_text_that_is_replayed_into_a_pane() {
        // Each newline is a carriage return and a newline, then colours are reset and a line is
        // started.
        assert_eq!(
            replay_text(None, b"a\nb\n"),
            b"a\r\nb\r\n\x1b[0m\r\n".to_vec()
        );
        // Colours stay, any other escape sequence goes.
        assert_eq!(
            replay_text(None, b"x\x1b[2Jy\x1b[31mred\x1b[0m\n\x1b]0;title\x07"),
            b"xy\x1b[31mred\x1b[0m\r\n\x1b[0m\r\n".to_vec()
        );
        // The line about a directory comes first, and it is filtered too.
        assert_eq!(
            replay_text(Some(b"retmux: /a is gone, started in /"), b"t\n"),
            b"retmux: /a is gone, started in /\r\nt\r\n\x1b[0m\r\n".to_vec()
        );
        assert_eq!(
            replay_text(Some(b"retmux: /a\x1b[2J\x1b[H is gone"), b""),
            b"retmux: /a is gone\r\n\x1b[0m\r\n".to_vec()
        );
        // No text and no line: nothing to replay.
        assert_eq!(replay_text(None, b""), Vec::<u8>::new());
        assert_eq!(replay_text(None, b"\x1b[2J"), Vec::<u8>::new());
    }

    #[test]
    fn where_a_pane_starts() {
        let is_dir = |d: &[u8]| matches!(d, b"/" | b"/home/u" | b"/home/u/work");
        let home = b"/home/u";
        assert_eq!(
            start_dir(b"/home/u/work", home, is_dir),
            (b"/home/u/work".to_vec(), None)
        );
        assert_eq!(
            start_dir(b"/home/u/work/x/y", home, is_dir),
            (
                b"/home/u/work".to_vec(),
                Some(b"retmux: /home/u/work/x/y is gone, started in /home/u/work".to_vec())
            )
        );
        // No saved directory: home, and nothing to tell. A relative path is gone: home.
        assert_eq!(start_dir(b"", home, is_dir), (home.to_vec(), None));
        assert_eq!(
            start_dir(b"rel", home, is_dir),
            (
                home.to_vec(),
                Some(b"retmux: rel is gone, started in /home/u".to_vec())
            )
        );
        assert_eq!(
            start_dir(b"/x", home, |_| false),
            (
                home.to_vec(),
                Some(b"retmux: /x is gone, started in /home/u".to_vec())
            )
        );
    }

    fn pane(program: Option<&[&[u8]]>, agent: Option<(&[u8], &[u8])>) -> SavedPane {
        SavedPane {
            program: program.map(|argv| argv.iter().map(|w| w.to_vec()).collect()),
            agent: agent.map(|(name, id)| SavedAgent {
                name: name.to_vec(),
                id: id.to_vec(),
            }),
            ..SavedPane::default()
        }
    }

    #[test]
    fn the_line_that_starts_a_pane_again() {
        let list = b"vim nvim less";
        let none = |_: &[u8]| None;
        let set = |name: &[u8]| match name {
            b"claude" => Some(b"/x/claude --resume {id}".to_vec()),
            b"less" => Some(b"/x/less -R".to_vec()),
            _ => None,
        };
        // A program of the list: its argv, quoted; nvim with Session.vim.
        let vim = pane(Some(&[b"vim", b"a b"]), None);
        assert_eq!(
            restore_line(&vim, false, list, true, none),
            Some(b"'vim' 'a b'".to_vec())
        );
        let nvim = pane(Some(&[b"/usr/bin/nvim", b"x"]), None);
        assert_eq!(
            restore_line(&nvim, true, list, true, none),
            Some(b"'/usr/bin/nvim' -S Session.vim".to_vec())
        );
        // A program that is not listed, and a shell.
        let top = pane(Some(&[b"top"]), None);
        assert_eq!(restore_line(&top, false, list, true, none), None);
        assert_eq!(
            restore_line(&pane(None, None), false, list, true, none),
            None
        );
        // @persist-NAME-command replaces the rule of a program, by the base name.
        let less = pane(Some(&[b"/usr/bin/less", b"f"]), None);
        assert_eq!(
            restore_line(&less, false, list, true, set),
            Some(b"/x/less -R".to_vec())
        );
        // An agent: the table, or @persist-NAME-command with the quoted ID.
        let pi = pane(None, Some((b"pi", b"abc")));
        assert_eq!(
            restore_line(&pi, false, list, true, none),
            Some(b"pi --session 'abc'".to_vec())
        );
        let claude = pane(None, Some((b"claude", b"a1-b")));
        assert_eq!(
            restore_line(&claude, false, list, true, set),
            Some(b"/x/claude --resume 'a1-b'".to_vec())
        );
        // An ID that is not valid (the file was edited), an agent that is not in the table, and
        // @persist-agents off: no agent line.
        let bad = pane(None, Some((b"claude", b"a;b")));
        assert_eq!(restore_line(&bad, false, list, true, set), None);
        assert_eq!(restore_line(&bad, false, list, true, none), None);
        let odd = pane(None, Some((b"nobody", b"abc")));
        assert_eq!(restore_line(&odd, false, list, true, none), None);
        assert_eq!(restore_line(&claude, false, list, false, set), None);
    }
}
