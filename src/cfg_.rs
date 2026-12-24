// Copyright (c) 2008 Nicholas Marriott <nicholas.marriott@gmail.com>
//
// Permission to use, copy, modify, and distribute this software for any
// purpose with or without fee is hereby granted, provided that the above
// copyright notice and this permission notice appear in all copies.
//
// THE SOFTWARE IS PROVIDED "AS IS" AND THE AUTHOR DISCLAIMS ALL WARRANTIES
// WITH REGARD TO THIS SOFTWARE INCLUDING ALL IMPLIED WARRANTIES OF
// MERCHANTABILITY AND FITNESS. IN NO EVENT SHALL THE AUTHOR BE LIABLE FOR
// ANY SPECIAL, DIRECT, INDIRECT, OR CONSEQUENTIAL DAMAGES OR ANY DAMAGES
// WHATSOEVER RESULTING FROM LOSS OF MIND, USE, DATA OR PROFITS, WHETHER
// IN AN ACTION OF CONTRACT, NEGLIGENCE OR OTHER TORTIOUS ACTION, ARISING
// OUT OF OR IN CONNECTION WITH THE USE OR PERFORMANCE OF THIS SOFTWARE.
#![forbid(unsafe_code)]

use std::cell::Cell;
use std::os::unix::ffi::OsStrExt;
use std::rc::Rc;

use crate::server_state::{ClientId, SessionId};
use crate::*;

pub static CFG_FINISHED: AtomicBool = AtomicBool::new(false);

/// The files are being loaded or are loaded.
static CFG_STARTED: AtomicBool = AtomicBool::new(false);

/// The causes of the errors of the configuration (the text for the user), until they are shown.
static CFG_CAUSES: Mutex<Vec<Vec<u8>>> = Mutex::new(Vec::new());

thread_local! {
    /// The item that holds the queue of the first client until the configuration is loaded.
    static CFG_ITEM: Cell<Option<CmdqItemId>> = const { Cell::new(None) };

    /// The client that waits for the configuration files, until it is lost.
    static CFG_CLIENT: Cell<Option<ClientId>> = const { Cell::new(None) };
}

/// The working directory of the client that waits for the configuration files, if there is such a
/// client and it has a directory.
pub fn cfg_client_cwd() -> Option<Vec<u8>> {
    let id = CFG_CLIENT.get()?;
    with_state(|st| {
        st.clients
            .with_any(id, |c| c.cwd.as_ref().map(|cwd| cwd.to_vec()))
    })
    .flatten()
}

/// A client is lost: if it is the client that waits for the configuration, its queue goes on, so
/// that the client is not kept until the files are done.
pub fn cfg_client_lost(id: ClientId) {
    if CFG_CLIENT.get() != Some(id) {
        return;
    }
    CFG_CLIENT.set(None);
    if let Some(item) = CFG_ITEM.take() {
        cmdq_continue_id(item);
    }
}

pub static CFG_QUIET: AtomicBool = AtomicBool::new(true);

pub static CFG_FILES: Mutex<Vec<CString>> = Mutex::new(Vec::new());

/// The retmux-only configuration files, read after `CFG_FILES`. They are not in
/// `#{config_files}`, so that format gives what tmux 3.8 gives.
pub static RETMUX_CFG_FILES: Mutex<Vec<CString>> = Mutex::new(Vec::new());

/// A load that gave an error: its cause is in the list of the causes.
#[derive(Debug)]
pub struct CfgLoadFailed;

fn cfg_done() -> cmd_retval {
    if CFG_FINISHED.load(atomic::Ordering::Acquire) {
        return cmd_retval::CMD_RETURN_NORMAL;
    }
    CFG_FINISHED.store(true, atomic::Ordering::Release);

    cfg_show_causes_id(None, false);

    // Before the command of the first client: it finds the restored sessions.
    persist_restore();

    if let Some(item) = CFG_ITEM.take() {
        cmdq_continue_id(item);
    }

    prompt_load_history();

    cmd_retval::CMD_RETURN_NORMAL
}

pub fn start_cfg() {
    // Configuration files are loaded without a client, so commands are run
    // in the global queue with item->client NULL.
    //
    // However, we must block the initial client (but just the initial
    // client) so that its command runs after the configuration is loaded.
    // Because start_cfg() is called so early, we can be sure the client's
    // command queue is currently empty and our callback will be at the
    // front - we need to get in before MSG_COMMAND.

    //
    // If the initial client is lost before the configuration finishes, the next client to
    // identify is first in the list and ends up here. It is blocked instead, but the files are
    // not loaded again.

    let c = all_client_ids().next();
    CFG_CLIENT.set(c);
    if let Some(c) = c {
        let item = cmdq_new_callback("cfg_client_done", |item| {
            let lost = cmdq_get_client_id(item).is_some_and(|c| {
                with_state(|st| {
                    st.clients
                        .with_any(c, |c| c.flags.intersects(client_flag::DEAD))
                }) != Some(false)
            });
            if !lost && !CFG_FINISHED.load(atomic::Ordering::Acquire) {
                cmd_retval::CMD_RETURN_WAIT
            } else {
                cmd_retval::CMD_RETURN_NORMAL
            }
        });
        CFG_ITEM.set(Some(item));
        cmdq_append_id(Some(c), item);
    }
    if CFG_STARTED.swap(true, atomic::Ordering::AcqRel) {
        return;
    }

    let flags: cmd_parse_input_flags = if CFG_QUIET.load(atomic::Ordering::Relaxed) {
        cmd_parse_input_flags::CMD_PARSE_QUIET
    } else {
        cmd_parse_input_flags::empty()
    };

    let mut files = CFG_FILES.lock().unwrap().clone();
    files.extend(RETMUX_CFG_FILES.lock().unwrap().iter().cloned());
    for file in &files {
        let _ = load_cfg(file.to_bytes(), c, None, None, flags);
    }

    cmdq_append_id(None, cmdq_new_callback("cfg_done", |_| cfg_done()));
}

/// Where the text of a file comes from.
fn cfg_parse_input(
    path: &[u8],
    flags: cmd_parse_input_flags,
    item: Option<CmdqItemId>,
    c: Option<ClientId>,
) -> cmd_parse_input<'_> {
    cmd_parse_input {
        flags: Cell::new(flags),
        file: Some(path),
        line: Cell::new(1),
        item,
        c,
        ..Default::default()
    }
}

/// Queue the commands of a file after `item` (at the end of the global queue if there is none).
/// It gives the last item that it queued. A file that is only parsed queues nothing.
fn cfg_queue(
    cmdlist: &Rc<cmd_list>,
    path: &[u8],
    item: Option<CmdqItemId>,
    current: Option<&cmd_find_state>,
    flags: cmd_parse_input_flags,
) -> Option<CmdqItemId> {
    if flags.intersects(cmd_parse_input_flags::CMD_PARSE_PARSEONLY) {
        return None;
    }

    let mut state = match item.and_then(cmdq_get_state_id) {
        Some(state) => state.copy(current),
        None => cmdq_state::new(None, None, cmdq_state_flags::empty()),
    };
    state.add_format_bytes("current_file", path);
    let state = Rc::new(state);

    let first = cmdq_new_commands(cmdlist, Some(&state));
    match item {
        Some(item) => cmdq_insert_after_id(item, first),
        None => cmdq_append_id(None, first),
    }
}

/// Load a configuration file: parse it and queue its commands after `item`. The result is the last
/// item that it queued. A file that does not exist is not an error with `CMD_PARSE_QUIET`.
pub fn load_cfg(
    path: &[u8],
    c: Option<ClientId>,
    item: Option<CmdqItemId>,
    current: Option<&cmd_find_state>,
    flags: cmd_parse_input_flags,
) -> Result<Option<CmdqItemId>, CfgLoadFailed> {
    log_debug!("loading {}", _b(path));
    let mut f = match std::fs::OpenOptions::new()
        .read(true)
        .open(std::ffi::OsStr::from_bytes(path))
    {
        Ok(f) => std::io::BufReader::new(f),
        Err(err) => {
            if matches!(err.kind(), std::io::ErrorKind::NotFound)
                && flags.intersects(cmd_parse_input_flags::CMD_PARSE_QUIET)
            {
                return Ok(None);
            }
            // The text of strerror, as in C (the text of std adds " (os error N)").
            let why = err
                .raw_os_error()
                .map_or_else(|| err.to_string(), strerror_text);
            cfg_add_cause_bytes(&[path, b": ", why.as_bytes()].concat());
            return Err(CfgLoadFailed);
        }
    };

    let pi = cfg_parse_input(path, flags, item, c);
    let cmdlist = cmd_parse_file(&mut f, Some(&pi)).map_err(|error| {
        cfg_add_cause_bytes(&error);
        CfgLoadFailed
    })?;
    drop(f);

    Ok(cfg_queue(&cmdlist, path, item, current, flags))
}

/// Load the text of a configuration file that the caller has read (the bytes of the file `path`).
/// The result is the last item that it queued.
pub fn load_cfg_from_buffer(
    buf: &[u8],
    path: &[u8],
    c: Option<ClientId>,
    item: Option<CmdqItemId>,
    current: Option<&cmd_find_state>,
    flags: cmd_parse_input_flags,
) -> Result<Option<CmdqItemId>, CfgLoadFailed> {
    log_debug!("loading {}", _b(path));

    let pi = cfg_parse_input(path, flags, item, c);
    let cmdlist = cmd_parse_buffer(buf, Some(&pi)).map_err(|error| {
        cfg_add_cause_bytes(&error);
        CfgLoadFailed
    })?;

    Ok(cfg_queue(&cmdlist, path, item, current, flags))
}

/// Add the cause of a config error. The bytes that are not valid UTF-8 stay as they are.
pub fn cfg_add_cause_bytes(cause: &[u8]) {
    CFG_CAUSES.lock().unwrap().push(cause.to_vec());
}

/// Take the causes that are waiting.
fn cfg_take_causes() -> Vec<Vec<u8>> {
    std::mem::take(&mut *CFG_CAUSES.lock().unwrap())
}

/// Write a cause to a control client, as a notification.
fn cfg_notify_control(c: ClientId, cause: &[u8]) {
    control_notify_write_bytes(c, &[b"%config-error ", cause].concat());
}

/// Is this a control client?
fn cfg_is_control(c: ClientId) -> bool {
    with_state(|st| {
        st.clients
            .with_any(c, |c| c.flags.intersects(client_flag::CONTROL))
    }) == Some(true)
}

/// Print the causes that are waiting to the client of an item (a control client gets
/// notifications).
pub fn cfg_print_causes(item: CmdqItemId) {
    let c = cmdq_get_client_id(item);

    for cause in cfg_take_causes() {
        match c {
            Some(c) if cfg_is_control(c) => cfg_notify_control(c, &cause),
            _ => cmdq_print_bytes_id(item, &cause),
        }
    }
}

/// Show the causes that are waiting: to the first client if it is a control client, else in the
/// view mode of the active pane of the session `s` (or of the session of the first client, or of
/// the first session). Nothing is shown, and the causes stay, if there is no session that a client
/// has attached.
pub fn cfg_show_causes_id(s: Option<SessionId>, read_only: bool) {
    let c = all_client_ids().next();

    if CFG_CAUSES.lock().unwrap().is_empty() {
        return;
    }

    let c_session = match c.and_then(client_flags_and_session) {
        Some((flags, _)) if flags.intersects(client_flag::CONTROL) => {
            for cause in cfg_take_causes() {
                if let Some(c) = c {
                    cfg_notify_control(c, &cause);
                }
            }
            return;
        }
        Some((_, session)) => session,
        None => None,
    };

    let Some(s) = s.or(c_session).or_else(|| all_session_ids().next()) else {
        return;
    };
    if with_state(|st| st.sessions.with_any(s, |s| s.attached)).unwrap_or(0) == 0 {
        return;
    }
    let Some(wp) = session_curw(s)
        .and_then(winlink_window)
        .and_then(window_active_id)
    else {
        return;
    };

    if !pane_exists_any(wp) {
        return;
    }
    if window_pane_mode_id(wp) != WINDOW_PANE_VIEW_MODE
        && window_pane_keep_through(wp, read_only, || {
            window_pane_set_mode_id(wp, None, &WINDOW_VIEW_MODE, None, None, None)
        }) == -1
    {
        return;
    }
    for cause in cfg_take_causes() {
        window_copy_add_args(wp, false, format_args!("{}", cfg_drawn_text(&cause)));
    }
}

/// The text of the bytes of `cause` that a write to a screen draws, as tmux 3.8 reads it: a byte
/// that is not valid UTF-8 is not changed to U+FFFD. A byte above 0x7f that cannot start a
/// character goes. A byte that starts a character takes the bytes of the character with it, and
/// goes with them if they are not valid. The text ends at the first NUL, and inside a character
/// that the text cuts. The other bytes stay for the writer of the screen.
fn cfg_drawn_text(cause: &[u8]) -> String {
    let cause = cause.split(|&b| b == 0).next().unwrap_or_default();
    let mut text = String::with_capacity(cause.len());
    let mut i = 0;
    while let Some(&ch) = cause.get(i) {
        i += 1;
        if ch <= 0x7f {
            text.push(char::from(ch));
            continue;
        }
        let mut ud = utf8_data::default();
        if utf8_open(&mut ud, ch) != utf8_state::UTF8_MORE {
            continue;
        }
        if cause.len() - i < usize::from(ud.size) - 1 {
            break;
        }
        let mut state;
        while {
            state = utf8_append(&mut ud, cause.get(i).copied().unwrap_or(0));
            state == utf8_state::UTF8_MORE
        } {
            i += 1;
        }
        i += 1;
        if state == utf8_state::UTF8_DONE
            && let Ok(drawn) = std::str::from_utf8(ud.initialized_slice())
        {
            text.push_str(drawn);
        }
    }
    text
}

#[cfg(test)]
mod tests {
    use super::cfg_drawn_text;

    #[test]
    fn drawn_text_drops_the_bytes_that_are_not_characters() {
        assert_eq!(cfg_drawn_text(b"a\x80b"), "ab");
        assert_eq!(cfg_drawn_text(b"e\xe9fgh"), "eh");
        assert_eq!(cfg_drawn_text(b"a\tb\n"), "a\tb\n");
        assert_eq!(cfg_drawn_text(b"ab\xe9f"), "ab");
        assert_eq!(cfg_drawn_text(b"ab\0cd"), "ab");
        assert_eq!(cfg_drawn_text(b"\xc3("), "");
    }
}
