//! The saved states of a server, from the shell (no C file): `retmux list-saves` shows
//! `state.json`, its backups and `state.json.bad`; `retmux restore-save N` puts backup N back as
//! `state.json`. They run in the client, after the socket path is known, and never start a
//! server.

#![forbid(unsafe_code)]

use std::ffi::{CStr, OsStr};
use std::os::unix::ffi::OsStrExt;
use std::os::unix::fs::DirBuilderExt;
use std::os::unix::net::UnixStream;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use crate::bar_data::local_time_text;
use crate::persist::{backup_name, backup_time, state_dir, write_atomic};
use crate::persist_state::{PersistState, decode, encode};
use crate::{c_eprintln, c_println, find_home};

/// The most bytes of session names in a row of `list-saves`.
const NAMES_MAX: usize = 40;

/// Run `args` (the command and its arguments) here if it is one of the commands of this file;
/// None for any other command, which goes to the server as usual.
pub fn client_command(args: &[Vec<u8>], socket: &[u8]) -> Option<i32> {
    let (name, rest) = args.split_first()?;
    match name.as_slice() {
        b"list-saves" => Some(list_saves(rest, socket)),
        b"restore-save" => Some(restore_save(rest, socket)),
        b"setup-agents" => Some(crate::agent_setup::setup_agents(rest)),
        b"completion" => Some(completion(rest)),
        _ => None,
    }
}

/// `retmux completion bash` and `retmux completion zsh`: print the completion of retmux and tmux
/// for the shell.
fn completion(args: &[Vec<u8>]) -> i32 {
    let script = match args {
        [shell] if shell == b"bash" => include_str!("../contrib/completion/retmux.bash"),
        [shell] if shell == b"zsh" => include_str!("../contrib/completion/retmux.zsh"),
        _ => {
            c_eprintln!("usage: completion bash|zsh");
            return 1;
        }
    };
    c_println!("{}", script.trim_end());
    0
}

/// One saved state: `now` (`state.json`), a backup number (1 is the newest) or `bad`
/// (`state.json.bad`).
pub(crate) struct Save {
    pub label: String,
    pub path: PathBuf,
    /// The time of the save, or the time of the file when it does not decode (Unix seconds).
    pub time: Option<i64>,
    pub state: Result<PersistState, String>,
}

/// The saved states in the state directory `dir`: `now`, the backups newest first, `bad`.
pub(crate) fn saves(dir: &Path) -> Vec<Save> {
    let mut backups: Vec<(u64, PathBuf)> = std::fs::read_dir(dir.join("snapshots"))
        .into_iter()
        .flatten()
        .flatten()
        .filter_map(|entry| Some((backup_time(entry.file_name().as_bytes())?, entry.path())))
        .collect();
    backups.sort_by_key(|b| std::cmp::Reverse(b.0));
    let named = backups
        .into_iter()
        .enumerate()
        .map(|(i, (_, path))| ((i + 1).to_string(), path));
    [("now".to_string(), dir.join("state.json"))]
        .into_iter()
        .chain(named)
        .chain([("bad".to_string(), dir.join("state.json.bad"))])
        .filter_map(|(label, path)| read_save(label, path))
        .collect()
}

/// The save in `path`; None when there is no such file.
fn read_save(label: String, path: PathBuf) -> Option<Save> {
    let meta = std::fs::metadata(&path).ok()?;
    let state = std::fs::read(&path)
        .map_err(|e| e.to_string())
        .and_then(|bytes| decode(&bytes));
    let mtime = meta
        .modified()
        .ok()
        .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
        .and_then(|d| i64::try_from(d.as_secs()).ok());
    let time = state.as_ref().ok().map(|s| s.saved).or(mtime);
    Some(Save {
        label,
        path,
        time,
        state,
    })
}

/// A time of a row: `YYYY-MM-DD HH:MM` in the local time zone.
fn save_time(time: Option<i64>) -> String {
    let mut text = time.map_or_else(String::new, |t| {
        String::from_utf8_lossy(&local_time_text(t)).into_owned()
    });
    // local_time_text gives `%F %T`: ASCII, so the cut is at a char boundary.
    text.truncate(16);
    text
}

/// The session names of `state` for a row: control characters as `?` (the file is data, not
/// terminal output), cut at a char boundary at `NAMES_MAX` bytes.
fn names_text(state: &PersistState) -> String {
    let all: String = state
        .sessions
        .iter()
        .map(|s| String::from_utf8_lossy(&s.name).into_owned())
        .collect::<Vec<_>>()
        .join(", ")
        .chars()
        .map(|c| if c.is_control() { '?' } else { c })
        .collect();
    if all.len() <= NAMES_MAX {
        return all;
    }
    let mut end = NAMES_MAX;
    while !all.is_char_boundary(end) {
        end -= 1;
    }
    format!("{}...", &all[..end])
}

/// One line of `list-saves`.
fn row(save: &Save) -> String {
    let time = save_time(save.time);
    let line = match &save.state {
        Ok(state) => {
            let windows = state.sessions.iter().flat_map(|s| &s.windows);
            let panes: Vec<_> = windows.clone().flat_map(|w| &w.panes).collect();
            format!(
                "{:<4} {:<16}  {:<8}  {:<7}  {:<5}  {:<6}  {}",
                save.label,
                time,
                state.sessions.len(),
                windows.count(),
                panes.len(),
                panes.iter().filter(|p| p.agent.is_some()).count(),
                names_text(state)
            )
        }
        Err(e) => format!("{:<4} {:<16}  cannot read: {}", save.label, time, e),
    };
    line.trim_end().to_string()
}

/// Does a server answer on `socket`? A stale socket file (connection refused) is no server.
fn server_running(socket: &[u8]) -> bool {
    UnixStream::connect(Path::new(OsStr::from_bytes(socket))).is_ok()
}

/// The state directory of the server on `socket`, as the server finds it.
fn state_dir_of(socket: &[u8]) -> Option<PathBuf> {
    let xdg = std::env::var_os("XDG_STATE_HOME");
    state_dir(xdg.as_deref(), find_home().map(CStr::to_bytes), socket)
}

/// `path` with the home directory as `~`.
pub(crate) fn tilde(path: &Path) -> String {
    let text = path.to_string_lossy();
    match find_home().map(|h| h.to_string_lossy()) {
        Some(home) if !home.is_empty() && text.starts_with(&*home) => {
            format!("~{}", &text[home.len()..])
        }
        _ => text.into_owned(),
    }
}

fn list_saves(args: &[Vec<u8>], socket: &[u8]) -> i32 {
    if !args.is_empty() {
        c_eprintln!("usage: list-saves");
        return 1;
    }
    let shown = String::from_utf8_lossy(socket);
    let (dir, list) = match state_dir_of(socket) {
        Some(dir) => {
            let list = saves(&dir);
            (dir, list)
        }
        None => (PathBuf::new(), Vec::new()),
    };
    if list.is_empty() {
        c_println!("No saved state for {shown}.");
        return 0;
    }
    let running = if server_running(socket) {
        "running"
    } else {
        "not running"
    };
    c_println!("Server {shown}: {running}");
    c_println!("State: {}", tilde(&dir));
    c_println!(
        "{:<4} {:<16}  {:<8}  {:<7}  {:<5}  {:<6}  {}",
        "#",
        "Saved",
        "Sessions",
        "Windows",
        "Panes",
        "Agents",
        "Names"
    );
    for save in &list {
        c_println!("{}", row(save));
    }
    if list.iter().any(|s| s.label.parse::<usize>().is_ok()) {
        c_println!("Go back to a backup: retmux kill-server, then retmux restore-save N.");
    }
    0
}

fn restore_save(args: &[Vec<u8>], socket: &[u8]) -> i32 {
    match restore(args, socket) {
        Ok(done) => {
            c_println!("{done}");
            0
        }
        Err(e) => {
            c_eprintln!("restore-save: {e}");
            1
        }
    }
}

/// Put backup N of `args` in place of `state.json`, after the old `state.json` is kept as the
/// newest backup. Nothing is written when an error comes back.
fn restore(args: &[Vec<u8>], socket: &[u8]) -> Result<String, String> {
    let [arg] = args else {
        return Err("usage: restore-save N".into());
    };
    let n = std::str::from_utf8(arg)
        .ok()
        .and_then(|n| n.parse::<usize>().ok())
        .filter(|&n| n > 0)
        .ok_or_else(|| format!("{}: not a backup number", String::from_utf8_lossy(arg)))?;
    // A running server would write over the restored state at its next save.
    if server_running(socket) {
        return Err(
            "the server is running: stop it first (retmux kill-server writes nothing)".into(),
        );
    }
    let dir = state_dir_of(socket).ok_or("no state directory (no HOME and no XDG_STATE_HOME)")?;
    let label = n.to_string();
    let list = saves(&dir);
    let backup = list
        .iter()
        .find(|s| s.label == label)
        .ok_or_else(|| format!("no backup {n}: see retmux list-saves"))?;
    let state = backup
        .state
        .as_ref()
        .map_err(|e| format!("backup {n} cannot be read: {e}"))?;
    let bytes = std::fs::read(&backup.path).map_err(|e| format!("backup {n}: {e}"))?;

    let current = dir.join("state.json");
    let kept = match std::fs::read(&current) {
        Ok(old) => {
            keep_as_backup(&dir, old).map_err(|e| format!("keeping state.json: {e}"))?;
            true
        }
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => false,
        Err(e) => return Err(format!("state.json: {e}")),
    };
    write_atomic(&current, &bytes).map_err(|e| format!("state.json: {e}"))?;
    Ok(format!(
        "state.json is now backup {n} from {} ({} sessions).{} Start the server to restore it.",
        save_time(Some(state.saved)),
        state.sessions.len(),
        if kept {
            " The old state.json is backup 1."
        } else {
            ""
        }
    ))
}

/// Write `old` (the bytes of `state.json`) as the newest backup in the form of the server's
/// backups: without screen text (a text file can be gone, or be in another pane, by the time the
/// backup is used). A file that does not decode is kept as it is.
fn keep_as_backup(dir: &Path, old: Vec<u8>) -> std::io::Result<()> {
    let copy = match decode(&old) {
        Ok(mut state) => {
            for pane in state
                .sessions
                .iter_mut()
                .flat_map(|s| &mut s.windows)
                .flat_map(|w| &mut w.panes)
            {
                pane.text = None;
            }
            encode(&state)
        }
        Err(_) => old,
    };
    let snapshots = dir.join("snapshots");
    std::fs::DirBuilder::new()
        .recursive(true)
        .mode(0o700)
        .create(&snapshots)?;
    let ms = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| u64::try_from(d.as_millis()).unwrap_or(u64::MAX));
    write_atomic(&snapshots.join(OsStr::from_bytes(&backup_name(ms))), &copy)
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use super::*;
    use crate::persist_state::{SavedAgent, SavedPane, SavedSession, SavedWindow, encode};

    fn window(panes: usize, agents: usize) -> SavedWindow {
        SavedWindow {
            panes: (0..panes)
                .map(|i| SavedPane {
                    agent: (i < agents).then(SavedAgent::default),
                    ..SavedPane::default()
                })
                .collect(),
            ..SavedWindow::default()
        }
    }

    fn session(name: &[u8], windows: Vec<SavedWindow>) -> SavedSession {
        SavedSession {
            name: name.to_vec(),
            windows,
            ..SavedSession::default()
        }
    }

    fn save(label: &str, state: Result<PersistState, String>) -> Save {
        Save {
            label: label.into(),
            path: PathBuf::new(),
            time: Some(1_796_619_841),
            state,
        }
    }

    fn time() -> String {
        save_time(Some(1_796_619_841))
    }

    #[test]
    fn row_counts() {
        let state = PersistState {
            saved: 1_796_619_841,
            sessions: vec![
                session(b"a", vec![window(2, 1), window(1, 0)]),
                session(b"b", vec![window(1, 0)]),
            ],
            ..PersistState::default()
        };
        assert_eq!(
            row(&save("now", Ok(state))),
            format!(
                "{:<4} {:<16}  {:<8}  {:<7}  {:<5}  {:<6}  {}",
                "now",
                time(),
                2,
                3,
                4,
                1,
                "a, b"
            )
        );
        assert_eq!(time().len(), 16);
    }

    #[test]
    fn row_cuts_names_at_char_boundary() {
        let state = PersistState {
            sessions: vec![session("ж".repeat(30).as_bytes(), vec![window(1, 0)])],
            ..PersistState::default()
        };
        let line = row(&save("1", Ok(state)));
        let names = line.rsplit("  ").next().unwrap();
        assert!(names.ends_with("..."), "{names}");
        let cut = names.strip_suffix("...").unwrap();
        assert!(cut.len() <= 40 && cut.len() >= 38, "{}", cut.len());
        assert!(cut.chars().all(|c| c == 'ж'), "{cut}");
    }

    #[test]
    fn row_shows_control_characters_as_question_marks() {
        let state = PersistState {
            sessions: vec![session(b"a\x1b[2Jb", vec![window(1, 0)])],
            ..PersistState::default()
        };
        assert!(row(&save("1", Ok(state))).ends_with("  a?[2Jb"));
    }

    #[test]
    fn row_unreadable() {
        assert_eq!(
            row(&save("bad", Err("bad json".into()))),
            format!("{:<4} {:<16}  cannot read: {}", "bad", time(), "bad json")
        );
    }

    /// A directory of this test in the temp directory.
    struct Scratch(PathBuf);

    impl Scratch {
        fn new(name: &str) -> Self {
            let dir =
                std::env::temp_dir().join(format!("retmux-saves-{name}-{}", std::process::id()));
            // A directory that an earlier run left.
            let _ = std::fs::remove_dir_all(&dir);
            std::fs::create_dir_all(dir.join("snapshots")).unwrap();
            Self(dir)
        }
    }

    impl Drop for Scratch {
        fn drop(&mut self) {
            // The directory is made by the test.
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn saves_order_and_filter() {
        let dir = Scratch::new("order");
        // The time in a file name is milliseconds; `saved` in the file is seconds.
        for (name, saved) in [
            ("state.json", 300),
            ("snapshots/state-100000.json", 100),
            ("snapshots/state-200000.json", 200),
            ("snapshots/state-1.json.tmp", 1),
            ("snapshots/notes.txt", 2),
        ] {
            let state = PersistState {
                saved,
                ..PersistState::default()
            };
            std::fs::write(dir.0.join(name), encode(&state)).unwrap();
        }
        std::fs::write(dir.0.join("state.json.bad"), b"{").unwrap();
        let list = saves(&dir.0);
        let labels: Vec<&str> = list.iter().map(|s| s.label.as_str()).collect();
        assert_eq!(labels, ["now", "1", "2", "bad"]);
        let times: Vec<Option<i64>> = list[..3].iter().map(|s| s.time).collect();
        assert_eq!(times, [Some(300), Some(200), Some(100)]);
        assert!(list[3].state.is_err());
        assert!(
            list[3].time.is_some(),
            "the file time of a file that does not decode"
        );
    }

    #[test]
    fn saves_of_no_dir() {
        assert!(saves(&std::env::temp_dir().join("retmux-saves-none-at-all")).is_empty());
    }
}
