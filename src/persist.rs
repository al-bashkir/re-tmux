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

use crate::options_::options_get_number___;
use crate::persist_state::{
    PersistState, SETTLE_MS, SavedAgent, SavedPane, SavedSession, SavedWindow, TEXT_MS, encode,
    program_listed, save_due, state_key,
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
    // SAFETY: get_timer has no requirements.
    unsafe { get_timer() }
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
pub fn persist_event(name: &str) {
    if name == "session-created" {
        HAD_SESSION.store(true, Ordering::Relaxed);
    }
    if matches!(
        name,
        "session-created"
            | "session-closed"
            | "session-renamed"
            | "client-session-changed"
            | "window-linked"
            | "window-unlinked"
            | "window-renamed"
            | "window-layout-changed"
            | "window-pane-changed"
            | "session-window-changed"
            | "pane-created"
    ) {
        persist_dirty();
    }
}

/// The directory of the state of the server on `socket`: `retmux/KEY` in `$XDG_STATE_HOME` (an
/// absolute path), else in `HOME/.local/state`.
fn state_dir(xdg: Option<&OsStr>, home: Option<&[u8]>, socket: &[u8]) -> Option<PathBuf> {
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
    // SAFETY: SOCKET_PATH is set before the server starts and never changes; find_home gives a
    // string that lives for the whole run.
    let (socket, home) = unsafe { (cstr_bytes(SOCKET_PATH)?, find_home()) };
    state_dir(xdg.as_deref(), home.map(CStr::to_bytes), socket)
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
unsafe fn pane_text(wp: *mut window_pane) -> Vec<u8> {
    // SAFETY: the caller gives a valid pane. The grid and the screen are its own, and every line
    // that grid_string_cells gives is a new C string that is freed here.
    unsafe {
        let s = &raw mut (*wp).base;
        let gd = if (*s).saved_grid.is_null() {
            (*s).grid
        } else {
            (*s).saved_grid
        };
        let sx = screen_size_x(s);
        let mut gc: *mut grid_cell = null_mut();
        let mut text = Vec::new();
        for y in 0..(*gd).hsize + (*gd).sy {
            let line = grid_string_cells(
                gd,
                0,
                y,
                sx,
                &raw mut gc,
                grid_string_flags::GRID_STRING_WITH_SEQUENCES,
                s,
            );
            text.extend_from_slice(cstr_bytes(line).unwrap_or_default());
            free_(line);
            let gl = grid_peek_line(gd, y);
            if gl.is_null() || !(*gl).flags.intersects(grid_line_flag::WRAPPED) {
                text.push(b'\n');
            }
        }
        trim_text(text)
    }
}

/// The live server as a state, and the panes of it in the same order (sessions in creation
/// order, windows by index, panes in the order of the window). Nothing is read from a pane's
/// screen: the panes have no text yet.
fn snapshot_with_ids() -> (PersistState, Vec<PaneId>) {
    let stable: BTreeMap<PaneId, Option<Vec<Vec<u8>>>> = SAVER.with_borrow(|saver| {
        saver
            .programs
            .iter()
            .map(|(id, p)| (*id, p.stable.clone()))
            .collect()
    });
    // SAFETY: the global session options live for the whole run.
    let oo = unsafe { &*GLOBAL_S_OPTIONS };
    let agents_on = flag_option(oo, "@persist-agents", true);
    let mut ids = Vec::new();
    let mut state = PersistState::default();
    let mut last_attached = (0, 0);
    // SAFETY: the sessions, the winlinks, the windows and the panes are valid while they are found
    // in the tables, and nothing here changes them.
    unsafe {
        let mut found: Vec<_> = all_sessions().map(NonNull::as_ptr).collect();
        found.sort_by_key(|&s| (*s).id);
        for s in found {
            let attached = (
                (*s).last_attached_time.tv_sec,
                (*s).last_attached_time.tv_usec,
            );
            if attached.0 != 0 && attached > last_attached {
                last_attached = attached;
                state.last_session = (*s).name.as_bytes().to_vec();
            }
            let last = tailq_first(&raw mut (*s).lastw);
            let mut session = SavedSession {
                name: (*s).name.as_bytes().to_vec(),
                active: if (*s).curw.is_null() {
                    0
                } else {
                    (*(*s).curw).idx as u32
                },
                last: (!last.is_null()).then(|| (*last).idx as u32),
                windows: Vec::new(),
            };
            for wl in rb_foreach(&raw mut (*s).windows).map(NonNull::as_ptr) {
                let w = (*wl).window;
                let lcroot = if (*w).saved_layout_root.is_null() {
                    (*w).layout_root
                } else {
                    (*w).saved_layout_root
                };
                let mut window = SavedWindow {
                    index: (*wl).idx as u32,
                    name: cstr_bytes((*w).name).unwrap_or_default().to_vec(),
                    auto_rename: options_get_number___::<i64>(&*(*w).options, "automatic-rename")
                        != 0,
                    layout: layout_dump(w, lcroot, 0).unwrap_or_default().into_bytes(),
                    zoomed: (*w).flags.intersects(window_flag::ZOOMED),
                    ..SavedWindow::default()
                };
                for (index, wp) in tailq_foreach::<_, discr_entry>(&raw mut (*w).panes)
                    .map(NonNull::as_ptr)
                    .enumerate()
                {
                    let id = PaneId((*wp).id);
                    if wp == (*w).active {
                        window.active_pane = index as u32;
                    }
                    window.panes.push(SavedPane {
                        index: index as u32,
                        cwd: cstr_bytes(osdep_get_cwd((*wp).fd))
                            .filter(|dir| !dir.is_empty())
                            .or_else(|| cstr_bytes((*wp).cwd))
                            .unwrap_or_default()
                            .to_vec(),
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
    }
    (state, ids)
}

/// The live server as a state, without screen text and without a time.
pub(crate) fn snapshot() -> PersistState {
    snapshot_with_ids().0
}

/// Write `data` to `path` so that a reader sees the old file or the new one: a new file of mode
/// 0600 beside it, synced, then renamed.
fn write_atomic(path: &Path, data: &[u8]) -> std::io::Result<()> {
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
fn backup_name(ms: u64) -> Vec<u8> {
    format!("state-{ms}.json").into_bytes()
}

/// The time in a name that `backup_name` makes; None for any other name.
fn backup_time(name: &[u8]) -> Option<u64> {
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
    std::thread::Builder::new()
        .name("persist".to_string())
        .spawn(move || {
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
    let mut ids = ids.into_iter();
    for pane in state
        .sessions
        .iter_mut()
        .flat_map(|s| &mut s.windows)
        .flat_map(|w| &mut w.panes)
    {
        let Some(id) = ids.next() else { break };
        if !text_on {
            continue;
        }
        // SAFETY: find gives a live pane, and nothing here frees it.
        let Some(wp) = with_state(|st| st.panes.find(id)).map(NonNull::as_ptr) else {
            continue;
        };
        // SAFETY: as above.
        let generation = unsafe { (*wp).output_generation };
        // A window linked into two sessions has its panes twice: the first one is the capture.
        let mut track = tracks.get(&id).or_else(|| old.get(&id)).copied();
        if track
            .is_none_or(|t| t.generation != generation && now.saturating_sub(t.at) >= times().text)
        {
            // SAFETY: as above.
            let text = unsafe { pane_text(wp) };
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
    for wp in all_panes().map(NonNull::as_ptr) {
        // SAFETY: the pane is valid while it is in the table, and nothing here changes it.
        let (id, fd) = unsafe { (PaneId((*wp).id), (*wp).fd) };
        seen.insert(
            id,
            foreground_cmdline(fd).and_then(|c| program_of(&c, list)),
        );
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
    all_panes().any(|wp| {
        // SAFETY: the pane is valid while it is in the table.
        let (id, generation) =
            unsafe { (PaneId((*wp.as_ptr()).id), (*wp.as_ptr()).output_generation) };
        old.get(&id).is_none_or(|t| t.generation != generation)
    })
}

fn persist_tick() {
    // A failed write is found here, whether @persist is on or not.
    let failed = drain_done();
    if all_sessions().next().is_some() {
        HAD_SESSION.store(true, Ordering::Relaxed);
    }
    // After SIGTERM or SIGINT the panes fall back to their shells: that is not to be saved.
    if persist_stopping() {
        return;
    }
    let now = now_ms();
    let t = times();
    // SAFETY: the global session options live for the whole run.
    let oo = unsafe { &*GLOBAL_S_OPTIONS };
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
    // SAFETY: the global session options live for the whole run.
    let oo = unsafe { &*GLOBAL_S_OPTIONS };
    if persist_stopping()
        || !HAD_SESSION.load(Ordering::Relaxed)
        || all_sessions().next().is_some()
        || !flag_option(oo, "@persist", false)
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

// libevent needs the event at a fixed address. The timer is global: it needs no object.
static mut PERSIST_TIMER: event = unsafe { zeroed() };

fn persist_arm() {
    let ms = times().tick;
    let tv = timeval {
        tv_sec: (ms / 1000) as _,
        tv_usec: ((ms % 1000) * 1000) as _,
    };
    // SAFETY: the timer was set by persist_init; the server is one thread.
    unsafe { evtimer_add(&raw mut PERSIST_TIMER, &raw const tv) };
}

unsafe extern "C-unwind" fn persist_timer_cb(_fd: i32, _events: i16, _arg: *mut c_void) {
    persist_tick();
    persist_arm();
}

/// Set the timer: once, when the server starts.
pub fn persist_init() {
    // SAFETY: the timer is set once, before the loop runs.
    unsafe { evtimer_set_no_args(&raw mut PERSIST_TIMER, persist_timer_cb) };
    persist_arm();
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
}
