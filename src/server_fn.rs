// Copyright (c) 2007 Nicholas Marriott <nicholas.marriott@gmail.com>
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
#![deny(clippy::undocumented_unsafe_blocks)]

use crate::compat::imsg::{IMSG_HEADER_SIZE, MAX_IMSGSIZE};
use crate::libc::{WEXITSTATUS, WIFEXITED, WIFSIGNALED, WTERMSIG, close};
#[cfg(feature = "utempter")]
use crate::utempter::utempter_remove_record;
use crate::*;

/// Fire the event for a pane that has exited or died, with its exit status or the signal that
/// ended it. The signal is a number, as `sig2name` gives it where there is no `sys_signame`.
fn server_fire_pane_exit(name: &str, wp: PaneId) {
    let Some(status) = with_state(|st| st.panes.with_any(wp, |p| p.status)) else {
        return;
    };
    let mut ep = events_pane_payload(wp);
    if WIFEXITED(status) {
        event_payload_set_int(&mut ep, "exit_status", WEXITSTATUS(status));
    } else if WIFSIGNALED(status) {
        event_payload_set_string(
            &mut ep,
            "exit_signal",
            WTERMSIG(status).to_string().as_bytes(),
        );
    }
    event_payload_set_int(&mut ep, "exit_success", (status == 0) as i32);
    events_fire(name, ep);
}

/// A number option of a session, or none if the session or its options are gone.
pub fn session_number_option(s: SessionId, name: &str) -> Option<i64> {
    with_state(|st| {
        st.sessions
            .with_any(s, |s| s.options.as_deref().map(|o| o.number(name)))
    })
    .flatten()
}

/// A string option of a session, or none if the session or its options are gone.
pub fn session_string_option(s: SessionId, name: &str) -> Option<Vec<u8>> {
    with_state(|st| {
        st.sessions
            .with_any(s, |s| s.options.as_deref().map(|o| o.string(name)))
    })
    .flatten()
}

/// Unzoom a window and note that it was zoomed, so that `server_pop_zoom` can zoom it again
/// (adapter for the zoom code of window_.rs, which takes the pointer of a window).
fn server_push_zoom(w: WindowId, flag: bool) {
    let w = window_ptr(w);
    if !w.is_null() {
        // SAFETY: the table gave the pointer of a live window just now, and nothing removes it
        // before this call ends.
        unsafe { window_push_zoom(w, false, flag) };
    }
}

/// Zoom the pane again, if `server_push_zoom` noted a zoom (adapter for the zoom code of
/// window_.rs).
fn server_pop_zoom(w: WindowId) {
    let w = window_ptr(w);
    if !w.is_null() {
        // SAFETY: the table gave the pointer of a live window just now, and nothing removes it
        // before this call ends.
        unsafe { window_pop_zoom(w) };
    }
}

/// Set flags on a client, if it is in the table.
pub fn server_set_client_flags(c: ClientId, flags: client_flag) {
    with_state(|st| st.clients.with_mut_any(c, |c| c.flags |= flags));
}

/// Set flags on each client for which `shows` is true. The walk is a cursor, and `shows` reads
/// the client and the other tables in one scope of the client table, so a client costs one
/// lookup of the client table and no allocation.
fn server_set_flags_where(shows: impl Fn(&ServerState, &client) -> bool, flags: client_flag) {
    for c in all_client_ids() {
        with_state(|st| {
            st.clients.with_mut(c, |c| {
                if shows(st, c) {
                    c.flags |= flags;
                }
            })
        });
    }
}

/// True if the session of a client has this window as its current window.
pub fn client_shows_window(st: &ServerState, c: &client, w: WindowId) -> bool {
    let Some(s) = client_session_id(c) else {
        return false;
    };
    let curw = st.sessions.with_any(s, |s| s.curw_id).flatten();
    let window = curw.and_then(|wl| {
        st.winlinks
            .with(wl, |wl| wl.window_ref.as_ref().map(Held::id))
            .flatten()
    });
    window == Some(w)
}

/// Redraw a client.
pub fn server_redraw_client_id(c: ClientId) {
    server_set_client_flags(c, CLIENT_ALLREDRAWFLAGS);
}

/// Redraw a client (adapter for the old callers that have a pointer).
///
/// # Safety
/// `c` points to a live or closed client.
pub unsafe fn server_redraw_client(c: *mut client) {
    // SAFETY: the caller gives a valid client.
    server_redraw_client_id(unsafe { client_id_of(c) });
}

/// Redraw the status line of a client.
pub fn server_status_client_id(c: ClientId) {
    server_set_client_flags(c, client_flag::REDRAWSTATUS);
}

/// Redraw the status line of a client (adapter for the old callers that have a pointer).
///
/// # Safety
/// `c` points to a live or closed client.
pub unsafe fn server_status_client(c: *mut client) {
    // SAFETY: the caller gives a valid client.
    server_status_client_id(unsafe { client_id_of(c) });
}

/// Redraw the clients of a session.
pub fn server_redraw_session_id(s: SessionId) {
    server_set_flags_where(
        |_, c| client_session_id(c) == Some(s),
        CLIENT_ALLREDRAWFLAGS,
    );
}

/// Redraw the clients of the sessions of the group of a session, or of the session if it has no
/// group.
pub fn server_redraw_session_group_id(s: SessionId) {
    match session_group_of(s) {
        None => server_redraw_session_id(s),
        Some(group) => {
            for s in session_group_session_ids(&group) {
                server_redraw_session_id(s);
            }
        }
    }
}

/// Redraw the status line of the clients of a session.
pub fn server_status_session_id(s: SessionId) {
    server_set_flags_where(
        |_, c| client_session_id(c) == Some(s),
        client_flag::REDRAWSTATUS,
    );
}

/// Redraw the status line of the clients of the sessions of the group of a session, or of the
/// session if it has no group.
pub fn server_status_session_group_id(s: SessionId) {
    match session_group_of(s) {
        None => server_status_session_id(s),
        Some(group) => {
            for s in session_group_session_ids(&group) {
                server_status_session_id(s);
            }
        }
    }
}

/// Redraw the clients that show a window as the current window of their session.
pub fn server_redraw_window_id(w: WindowId) {
    server_set_flags_where(|st, c| client_shows_window(st, c, w), CLIENT_ALLREDRAWFLAGS);
}

/// Redraw the menu of the clients that show a window.
pub fn server_redraw_window_menu_id(w: WindowId) {
    server_set_flags_where(
        |st, c| client_shows_window(st, c, w),
        client_flag::REDRAWMENU,
    );
}

/// Redraw the pane borders of the clients that show a window.
pub fn server_redraw_window_borders_id(w: WindowId) {
    server_set_flags_where(
        |st, c| client_shows_window(st, c, w),
        client_flag::REDRAWBORDERS,
    );
}

/// Redraw the pane borders of the clients that show a window (adapter for the old callers that
/// have a pointer).
///
/// # Safety
/// `w` points to a live or closed window.
pub unsafe fn server_redraw_window_borders(w: *mut window) {
    // SAFETY: the caller gives a valid window.
    server_redraw_window_borders_id(unsafe { window_id_of(w) });
}

/// Redraw the status line of the clients that have a window in their session. This is slightly
/// different: any client that has the window, not only where it is the current window.
pub fn server_status_window_id(w: WindowId) {
    for s in all_session_ids() {
        if session_has_window(s, w) {
            server_status_session_id(s);
        }
    }
}

/// Redraw the status line of the clients that have a window (adapter for the old callers that
/// have a pointer).
///
/// # Safety
/// `w` points to a live or closed window.
pub unsafe fn server_status_window(w: *mut window) {
    // SAFETY: the caller gives a valid window.
    server_status_window_id(unsafe { window_id_of(w) });
}

/// Lock all the clients that have a session.
///
/// # Safety
/// The tty and the peer of each client in the table are valid (the client code owns them).
pub unsafe fn server_lock() {
    for c in all_client_ids() {
        if with_state(|st| st.clients.with(c, |c| client_session_id(c).is_some())) == Some(true) {
            // SAFETY: as the caller says.
            unsafe { server_lock_client_id(c) };
        }
    }
}

/// Lock the clients of a session.
///
/// # Safety
/// The tty and the peer of each client in the table are valid (the client code owns them).
pub unsafe fn server_lock_session_id(s: SessionId) {
    for c in all_client_ids() {
        if with_state(|st| st.clients.with(c, |c| client_session_id(c) == Some(s))) == Some(true) {
            // SAFETY: as the caller says.
            unsafe { server_lock_client_id(c) };
        }
    }
}

/// Lock a client: stop its tty, clear the screen and tell the client to run the lock command. A
/// control client, a suspended client, a client with no session and an empty or too long command
/// are not locked.
///
/// # Safety
/// The tty and the peer of each client in the table are valid (the client code owns them).
pub unsafe fn server_lock_client_id(c: ClientId) {
    let Some((flags, s)) = with_state(|st| st.clients.with(c, |c| (c.flags, client_session_id(c))))
    else {
        return;
    };
    if flags.intersects(client_flag::CONTROL) {
        return;
    }

    if flags.intersects(client_flag::SUSPENDED) {
        return;
    }

    // The command is copied out: the tty and proc calls below run outside the table scopes.
    let Some(mut cmd) = s.and_then(|s| {
        with_state(|st| {
            st.sessions
                .with_any(s, |s| s.options.as_ref().map(|o| o.string("lock-command")))
        })
        .flatten()
    }) else {
        return;
    };
    if cmd.is_empty() || cmd.len() + 1 > MAX_IMSGSIZE - IMSG_HEADER_SIZE {
        return;
    }
    cmd.push(b'\0');

    let c = client_ptr_any(c);
    // SAFETY: `c` is the pointer of the entry that the lookup above found, and nothing removes a
    // client in these calls. The tty and the peer are valid as the caller says.
    unsafe {
        tty_stop_tty(&mut (*c).tty);
        if let Some(fd) = client_fd(c) {
            tty_raw(
                fd,
                tty_term_string((*c).tty.term, tty_code_code::TTYC_SMCUP),
            );
            tty_raw(
                fd,
                tty_term_string((*c).tty.term, tty_code_code::TTYC_CLEAR),
            );
            tty_raw(fd, tty_term_string((*c).tty.term, tty_code_code::TTYC_E3));
        }

        (*c).flags |= client_flag::SUSPENDED;
        client_peer_send(&*c, msgtype::MSG_LOCK, &cmd);
    }
}

/// Remove the pointer of a pane from the clients that use it (adapter for the client code).
pub fn server_client_remove_pane_id(wp: PaneId) {
    if with_state(|st| st.panes.with_any(wp, |_| ())).is_none() {
        return;
    }
    for c in all_client_ids() {
        with_state(|st| {
            st.clients.with_mut_any(c, |c| {
                if c.tty.mouse_last_pane == wp.0 as i32 {
                    c.tty.mouse_last_pane = -1;
                    c.tty.mouse_drag_update = MouseDragUpdate::Off;
                    c.tty.mouse_scrolling_flag = 0;
                }
            })
        });
    }
}

/// True if the client is inside this server: the environment has `$TMUX` and a pane has the
/// terminal of the client (adapter for the client code). A client that is gone is not nested.
pub fn server_client_check_nested_id(c: ClientId) -> bool {
    let Some(ttyname) = with_client(c, |c| {
        let tmux = c.environ.as_deref().and_then(|env| env.find(b"TMUX"));
        tmux.is_some_and(|tmux| tmux.value().is_some_and(|value| !value.is_empty()))
            .then(|| c.ttyname.clone().unwrap_or_default())
    })
    .flatten() else {
        return false;
    };
    all_pane_ids().any(|wp| {
        with_state(|st| st.panes.with_any(wp, |p| until_nul(&p.tty) == &*ttyname)) == Some(true)
    })
}

/// Open the terminal of a client if it needs one (adapter for the client code). The error is the
/// text of the cause. A client that is gone opens nothing.
pub fn server_client_open_id(c: ClientId) -> Result<(), Vec<u8>> {
    let c = client_ptr_any(c);
    if c.is_null() {
        return Ok(());
    }
    let mut cause: *mut u8 = null_mut();
    // SAFETY: the table gave the pointer of a client just now, and `cause` is a place for the text.
    let result = unsafe { server_client_open(c, &raw mut cause) };
    if result == 0 {
        return Ok(());
    }
    let text = if cause.is_null() {
        b"(null)".to_vec()
    } else {
        // SAFETY: a cause that is set is a C string that came from `xstrdup` or `format_nul`, and
        // nothing uses it after this block.
        unsafe {
            let text = CStr::from_ptr(cause.cast()).to_bytes().to_vec();
            free_(cause);
            text
        }
    };
    Err(text)
}

/// The flag that a name sets on a control client, and the pause age that goes with it: `pause-after`
/// and `pause-after=N` (N in seconds, kept in milliseconds).
fn server_client_control_flag(next: &[u8]) -> Option<(client_flag, Option<u32>)> {
    if next == b"pause-after" {
        return Some((client_flag::CONTROL_PAUSEAFTER, Some(0)));
    }
    if let Some(age) = CString::new(next)
        .ok()
        .and_then(|next| crate::libc::sscanf_pause_after(&next))
    {
        // The product wraps as an unsigned int does in C.
        return Some((
            client_flag::CONTROL_PAUSEAFTER,
            Some(age.wrapping_mul(1000)),
        ));
    }
    Some(match next {
        b"no-output" => (client_flag::CONTROL_NOOUTPUT, None),
        b"wait-exit" => (client_flag::CONTROL_WAITEXIT, None),
        b"new-layouts" => (client_flag::CONTROL_NEWLAYOUTS, None),
        _ => return None,
    })
}

/// Set the flags of a client from a list in a C string, then tell the client its flags (adapter for
/// the client code). A name can have a `!` before it to clear the flag. A client that is gone
/// changes nothing.
pub fn server_client_set_flags_id(c: ClientId, flags: &CStr) {
    for next in flags.to_bytes().split(|&b| b == b',') {
        let (not, next) = match next.strip_prefix(b"!") {
            Some(next) => (true, next),
            None => (false, next),
        };

        let mut reset = false;
        with_state(|st| {
            st.clients.with_mut_any(c, |c| {
                let control = c
                    .flags
                    .intersects(client_flag::CONTROL)
                    .then(|| server_client_control_flag(next))
                    .flatten();
                if let Some((_, Some(age))) = control {
                    c.pause_age = age;
                }
                let mut flag = control.map_or(client_flag::empty(), |(flag, _)| flag);
                match next {
                    b"read-only" => flag = client_flag::READONLY,
                    b"ignore-size" => flag = client_flag::IGNORESIZE,
                    b"no-detach-on-destroy" => flag = client_flag::NO_DETACH_ON_DESTROY,
                    _ => {}
                }
                if flag.is_empty() {
                    return;
                }

                if not {
                    if c.flags.intersects(client_flag::READONLY) {
                        flag &= !client_flag::READONLY;
                    }
                    c.flags &= !flag;
                } else {
                    c.flags |= flag;
                }
                reset = flag == client_flag::CONTROL_NOOUTPUT;
            })
        });
        if reset {
            control_reset_offsets(c);
        }
    }
    if let Some(bits) = with_client(c, |c| c.flags.bits()) {
        client_send(c, msgtype::MSG_FLAGS, &bits.to_ne_bytes());
    }
}

/// Set the size of the terminal of a client (adapter for the commands that have a client ID).
pub fn tty_set_size_id(c: ClientId, sx: u32, sy: u32, xpixel: u32, ypixel: u32) {
    with_client_tty(c, |tty| tty_set_size(tty, sx, sy, xpixel, ypixel));
}

/// Update the offsets of a client for its window (adapter for the commands that have a client ID).
/// The client has a session with a current window.
pub fn tty_update_client_offset_id(c: ClientId) {
    let c = client_ptr_any(c);
    if !c.is_null() {
        // SAFETY: the table gave the pointer of a client just now.
        unsafe { tty_update_client_offset(c) };
    }
}

/// Run `f` on the terminal of a client. A client that is gone gives none. `f` writes to the terminal
/// only: it frees no client and runs no code that does.
pub fn with_client_tty<R>(c: ClientId, f: impl FnOnce(&mut tty) -> R) -> Option<R> {
    let c = client_ptr_any(c);
    if c.is_null() {
        return None;
    }
    // SAFETY: the table gave the pointer of a client just now, so its terminal is valid. Nothing
    // else holds a reference of the terminal while `f` runs (see above).
    Some(f(unsafe { &mut (*c).tty }))
}

/// Ask the terminal of a client for its clipboard (adapter for the commands that have a client ID).
pub fn tty_clipboard_query_id(c: ClientId) {
    with_client_tty(c, tty_clipboard_query);
}

/// Read a reply with the foreground or background colour of a terminal (adapter for the commands
/// that have a client ID). It gives the result of `tty_keys_colours` (0, -1 or 1), and sets `fg`
/// or `bg` when the colour is valid. A client that is gone gives -1.
pub fn tty_keys_colours_id(c: ClientId, text: &[u8], fg: &mut i32, bg: &mut i32) -> i32 {
    let c = client_ptr_any(c);
    // C reads the first byte of a string that is empty: it is NUL, not an escape. A slice that is
    // empty has no byte to read.
    if c.is_null() || text.is_empty() {
        return -1;
    }
    let mut size = 0usize;
    // SAFETY: the table gave the pointer of a client just now, so its terminal is valid. `text`
    // is valid for reads of its length, and the function reads a byte only after it checked that
    // the length reaches it (the first byte is there, as the text is not empty). `size`, `fg` and
    // `bg` are valid for a write.
    unsafe {
        tty_keys_colours(
            &raw mut (*c).tty,
            text.as_ptr(),
            text.len(),
            &raw mut size,
            fg,
            bg,
        )
    }
}

/// Make a table the key table of a client: the client takes a reference to the new table and gives
/// up the one of the old table.
pub fn server_client_replace_key_table_id(c: ClientId, table: KeyTableId) {
    if with_client(c, |_| ()).is_none() || key_table_name_any(table).is_none() {
        return;
    }
    key_tables_ref(table);
    if let Some(old) = with_client(c, |c| c.keytable).flatten() {
        key_tables_unref(old);
    }
    with_state(|st| st.clients.with_mut_any(c, |c| c.keytable = Some(table)));
}

/// Detach a client: it has a session and is not one that never detaches. The client then exits with
/// the name of its session. A client that is gone does nothing.
pub fn server_client_detach_id(c: ClientId, msgtype: msgtype) {
    let Some((Some(s), flags)) = with_client(c, |c| (c.session, c.flags)) else {
        return;
    };
    if flags.intersects(CLIENT_NODETACHFLAGS) {
        return;
    }
    // The session is read before the scope of the client table starts.
    let Some(name) = with_state(|st| {
        st.sessions
            .with_any(s, |s| Box::<[u8]>::from(until_nul(s.name.as_bytes())))
    }) else {
        return;
    };
    with_state(|st| {
        st.clients.with_mut_any(c, |c| {
            c.flags |= client_flag::EXIT;
            c.exit_type = exit_type::CLIENT_EXIT_DETACH;
            c.exit_msgtype = msgtype;
            c.exit_session = Some(name);
        })
    });
}

/// Suspend a client: it has a session and is not one that is not attached. A client that is gone
/// does nothing.
pub fn server_client_suspend_id(c: ClientId) {
    let Some((Some(_), flags)) = with_client(c, |c| (c.session, c.flags)) else {
        return;
    };
    if flags.intersects(CLIENT_UNATTACHEDFLAGS) {
        return;
    }
    with_client_tty(c, tty_stop_tty);
    with_state(|st| {
        st.clients
            .with_mut_any(c, |c| c.flags |= client_flag::SUSPENDED)
    });
    client_send(c, msgtype::MSG_SUSPEND, &[]);
}

/// Tell a client to run a shell command in its place (adapter for the client code).
pub fn server_client_exec_id(c: ClientId, cmd: &CStr) {
    server_client_exec(c, cmd.to_bytes());
}

/// Tell a client that it is ready, if it is not a control client (adapter for the client code).
pub fn server_client_send_ready_id(c: ClientId) {
    if with_client(c, |c| !c.flags.intersects(client_flag::CONTROL)) == Some(true) {
        client_send(c, msgtype::MSG_READY, &[]);
    }
}

/// True if the process at the other end of a client belongs to another user than the server
/// (adapter for the client code). A client that is gone is not another user.
pub fn server_client_is_other_user_id(c: ClientId) -> bool {
    with_client(c, |c| client_peer_uid_or_unknown(c) != crate::sys::getuid()) == Some(true)
}

/// The working directory for a new session or a new window of a client: the directory of the
/// client, or of its session. The result is a copy. C gives a null pointer when the client that
/// loads the configuration has no working directory (and its callers stop on it): a client that is
/// identified always has one, so here a client with none passes the choice on to the next place.
pub fn server_client_get_cwd_id(c: Option<ClientId>, s: Option<SessionId>) -> CString {
    let session_cwd = |s: SessionId| {
        with_state(|st| {
            st.sessions
                .with_any(s, |s| s.cwd.as_ref().map(|cwd| cwd.to_bytes().to_vec()))
        })
        .flatten()
    };
    let client = c.and_then(|c| with_client(c, |c| (c.session, c.cwd.clone())));
    let cwd: Vec<u8> = if !CFG_FINISHED.load(atomic::Ordering::Acquire)
        && let Some(cwd) = cfg_client_cwd()
    {
        cwd
    } else if let Some((None, Some(cwd))) = &client {
        cwd.to_vec()
    } else if let Some(cwd) = s.and_then(session_cwd) {
        cwd
    } else if let Some(cwd) = client
        .and_then(|(session, _)| session)
        .and_then(session_cwd)
    {
        cwd
    } else if let Some(home) = find_home() {
        home.to_bytes().to_vec()
    } else {
        b"/".to_vec()
    };
    // The bytes come from C strings and have no NUL.
    CString::new(cwd).unwrap_or_default()
}

/// Kill a pane. The last pane of a window kills the window.
pub fn server_kill_pane_id(wp: PaneId) {
    let Some((w, flags)) = with_state(|st| st.panes.with_any(wp, |p| (p.window_id, p.flags)))
    else {
        return;
    };
    let Some(w) = w else {
        return;
    };

    if window_count_panes_id(w, true) == 1 {
        server_kill_window_id(w, true);
        recalculate_sizes();
    } else {
        server_push_zoom(w, flags.intersects(window_pane_flags::PANE_FLOATOVERZOOM));
        server_client_remove_pane_id(wp);
        layout_close_pane(wp);
        window_remove_pane_id(w, wp);
        server_pop_zoom(w);
        server_redraw_window_id(w);
    }
}

/// Kill a pane (adapter for the old callers that have a pointer).
///
/// # Safety
/// `wp` points to a live or closed pane.
pub unsafe fn server_kill_pane(wp: *mut window_pane) {
    // SAFETY: the caller gives a valid pane.
    server_kill_pane_id(unsafe { pane_id_of(wp) });
}

/// Kill a window: take it out of every session. A session that has only this window is
/// destroyed, with its group. The sessions are renumbered if `renumber` is set.
pub fn server_kill_window_id(w: WindowId, renumber: bool) {
    // The reference comes first, so that it goes last, after the sizes are recalculated: the last
    // reference destroys the window.
    let _hold = Held::new(w, "server_kill_window");
    for s in all_session_ids() {
        if !session_has_window(s, w) {
            continue;
        }

        server_unzoom_window_id(w);
        while let Some(wl) = session_winlink_for_window(s, w) {
            if !session_detach(s, wl) {
                server_destroy_session_group_id(s);
                break;
            }
            server_redraw_session_group_id(s);
        }

        if renumber {
            server_renumber_session_id(s);
        }
    }

    recalculate_sizes();
}

/// Renumber the windows of a session, and of its group, if the option `renumber-windows` is set.
pub fn server_renumber_session_id(s: SessionId) {
    if session_number_option(s, "renumber-windows").is_some_and(|n| n != 0) {
        match session_group_of(s) {
            Some(group) => {
                for s in session_group_session_ids(&group) {
                    session_renumber_windows(s);
                }
            }
            None => session_renumber_windows(s),
        }
    }
}

/// Renumber the windows of every session that has the option `renumber-windows` set.
pub fn server_renumber_all() {
    for s in all_session_ids() {
        server_renumber_session_id(s);
    }
}

/// Link the window of a winlink of one session into another session at an index (`-1`: the first
/// free index from `base-index` on). With `killflag` the window at the index is unlinked first.
/// The new window is selected if `selectflag` is set or if the window that was unlinked was the
/// current one. The error is the text for the user.
pub fn server_link_window_id(
    src: SessionId,
    srcwl: WinlinkId,
    dst: SessionId,
    mut dstidx: i32,
    killflag: bool,
    mut selectflag: bool,
) -> Result<(), Vec<u8>> {
    let srcsg = session_group_of(src);
    let dstsg = session_group_of(dst);
    if src != dst && srcsg.is_some() && srcsg == dstsg {
        return Err(b"sessions are grouped".to_vec());
    }

    let mut dstwl = None;
    if dstidx != -1 {
        dstwl = session_winlink_at(dst, dstidx);
    }
    if let Some(dstwl) = dstwl {
        if winlink_window(dstwl) == winlink_window(srcwl) {
            return Err(format!("same index: {dstidx}").into_bytes());
        }
        if killflag {
            // Can't use session_detach as it won't detach the only window.
            events_fire_winlink_id("window-unlinked", dstwl);
            winlink_update_flags(dstwl, |f| *f &= !WINLINK_ALERTFLAGS);
            winlink_stack_remove_id(dst, dstwl);
            session_winlink_remove(dst, dstwl);

            // Force select/redraw if current. The winlink has left the index, and the session
            // still has it as the current winlink, as in C.
            if session_curw(dst) == Some(dstwl) {
                selectflag = true;
                session_set_curw_id(dst, None);
            }
        }
    }

    if dstidx == -1 {
        dstidx = -1 - session_number_option(dst, "base-index").unwrap_or(0) as i32;
    }
    // The source winlink always has a window, as the source session always has the winlink.
    let Some(w) = winlink_window(srcwl) else {
        return Err(b"no window".to_vec());
    };
    let dstwl = session_attach(dst, w, dstidx)?;

    let marked = marked_wl();
    if !marked.is_null() && marked == winlink_ptr(srcwl) {
        set_marked_wl(winlink_ptr(dstwl));
    }
    if selectflag && let Some(idx) = winlink_idx(dstwl) {
        session_select_id(dst, idx);
    }
    server_redraw_session_group_id(dst);

    Ok(())
}

/// Take a winlink out of a session. A session that has only this window is destroyed, with its
/// group.
pub fn server_unlink_window_id(s: SessionId, wl: WinlinkId) {
    if !session_detach(s, wl) {
        server_destroy_session_group_id(s);
    } else {
        server_redraw_session_group_id(s);
    }
}

/// Close the pty and the pipe of a pane, if it has them: the output of the pane ends here.
fn server_close_pane_files(wp: PaneId) {
    // The handles are taken out of the pane in one scope; the calls that close them run after it.
    let fd = with_state(|st| {
        st.panes.with_mut_any(wp, |p| {
            (p.fd != -1).then(|| {
                let taken = (p.fd, p.event.take());
                p.fd = -1;
                taken
            })
        })
    })
    .flatten();
    if let Some((fd, event)) = fd {
        #[cfg(feature = "utempter")]
        {
            // SAFETY: `fd` is the descriptor of the pty of the pane, which stays open until the
            // close below.
            unsafe { utempter_remove_record(fd) };
            // SAFETY: the signal goes to this process, as the C code does, to tell the signal
            // handler that a child has gone.
            unsafe { libc::kill(libc::getpid(), libc::SIGCHLD) };
        }
        // The event is freed first.
        drop(event);
        // SAFETY: `fd` is the descriptor of the pty of the pane. The field is -1 now, so nothing
        // closes it again.
        unsafe { close(fd) };
    }

    // The event goes first, then the descriptor (the order of the C code).
    let pipe = with_state(|st| {
        st.panes
            .with_mut_any(wp, |p| (p.pipe_event.take(), p.pipe_fd.take()))
    });
    drop(pipe);
}

/// Draw the text of the format at the bottom line of the pane, below the output (adapter for the
/// screen write and format code, which take the pointer of the pane).
fn server_draw_exit_format(id: PaneId, format: &str, sx: u32, sy: u32) {
    let wp = pane_ptr(id);
    if wp.is_null() {
        return;
    }
    let gc = GRID_DEFAULT_CELL;

    // SAFETY: the table gave the pointer of a live pane just now. Nothing in this block removes a
    // pane: the screen write code only draws, and the format code reads.
    unsafe {
        let mut started = screen_write_start_pane(wp, &raw mut (*wp).base);
        let ctx = &raw mut started;
        (*ctx).scrollregion(0, sy - 1);
        (*ctx).cursormove(0, sy as i32 - 1, 0);
        (*ctx).linefeed(true, 8);

        // The text ends at its first NUL byte, and a byte that is not UTF-8 is drawn as U+FFFD.
        let expanded = FormatTree::single(None, format.as_bytes(), None, None, None, Some(id));
        let expanded = String::from_utf8_lossy(until_nul(&expanded));
        format_draw(&mut *ctx, &gc, sx, expanded.as_bytes(), None, false);

        screen_write_stop(ctx);
    }
}

/// A pane that has exited or died: close its files, then keep it with the text of
/// `remain-on-exit-format` or remove it. A window with no pane is killed. `notify` is set to fire
/// the events "pane-died" and "pane-exited".
pub fn server_destroy_pane_id(wp: PaneId, notify: bool) {
    let Some(w) = with_state(|st| st.panes.with_any(wp, |p| p.window_id)) else {
        return;
    };
    let (sx, sy) = with_state(|st| {
        st.panes.with_any(wp, |p| {
            let grid = p.base.grid();
            (grid.sx, grid.sy)
        })
    })
    .unwrap_or_default();

    server_close_pane_files(wp);

    let Some((flags, status, remain_on_exit)) = with_state(|st| {
        st.panes.with_any(wp, |p| {
            let remain = p.options.as_deref().map(|o| o.number("remain-on-exit"));
            (p.flags, p.status, remain.unwrap_or(0))
        })
    }) else {
        return;
    };
    if !flags.intersects(window_pane_flags::PANE_STATUSREADY) {
        return;
    }
    'out: {
        match remain_on_exit {
            0 => (),
            1..=4 => {
                if (remain_on_exit == 2 || remain_on_exit == 4)
                    && WIFEXITED(status)
                    && WEXITSTATUS(status) == 0
                {
                    break 'out;
                }
                if flags.intersects(window_pane_flags::PANE_STATUSDRAWN) {
                    return;
                }
                with_state(|st| {
                    st.panes.with_mut_any(wp, |p| {
                        p.flags |= window_pane_flags::PANE_STATUSDRAWN;
                        if let Some(now) = now() {
                            p.dead_time = now;
                        }
                    })
                });
                if notify {
                    server_fire_pane_exit("pane-died", wp);
                }

                let format = with_state(|st| {
                    st.panes.with_any(wp, |p| {
                        p.options.as_deref().map(|o| {
                            String::from_utf8_lossy(&o.string("remain-on-exit-format")).into_owned()
                        })
                    })
                })
                .flatten()
                .unwrap_or_default();
                if !format.is_empty() {
                    server_draw_exit_format(wp, &format, sx, sy);
                }
                with_state(|st| {
                    st.panes.with_mut_any(wp, |p| {
                        p.base.mode &= !mode_flag::MODE_CURSOR;
                        p.flags |= window_pane_flags::PANE_REDRAW;
                    })
                });
                return;
            }
            _ => (),
        }
    }

    if notify {
        server_fire_pane_exit("pane-exited", wp);
    }

    // A pane with no window cannot be removed from one (C reads a null pointer here).
    let Some(w) = w else {
        return;
    };
    let flags = with_state(|st| st.panes.with_any(wp, |p| p.flags)).unwrap_or(flags);
    server_push_zoom(w, flags.intersects(window_pane_flags::PANE_FLOATOVERZOOM));
    server_client_remove_pane_id(wp);
    layout_close_pane(wp);
    window_remove_pane_id(w, wp);

    if pane_list_is_empty(w, PaneList::Panes) {
        server_kill_window_id(w, true);
    } else {
        server_pop_zoom(w);
        server_redraw_window_id(w);
    }
}

/// Destroy a session and the sessions of its group.
pub fn server_destroy_session_group_id(sess: SessionId) {
    match session_group_of(sess) {
        None => {
            server_destroy_session_id(sess);
            session_destroy_id(sess, true, "server_destroy_session_group");
        }
        Some(group) => {
            for s in session_group_session_ids(&group) {
                server_destroy_session_id(s);
                session_destroy_id(s, true, "server_destroy_session_group");
            }
        }
    }
}

/// The session (not `s`) that `f` likes best: `f` is true for a session that is better than the
/// best one so far.
fn server_find_session(
    s: SessionId,
    f: fn(SessionId, Option<SessionId>) -> bool,
) -> Option<SessionId> {
    let mut s_out = None;
    for s_loop in all_session_ids() {
        if s_loop != s && f(s_loop, s_out) {
            s_out = Some(s_loop);
        }
    }
    s_out
}

/// True if a session has a later activity time than the best one so far, or if there is none.
fn server_newer_session(s_loop: SessionId, s_out: Option<SessionId>) -> bool {
    let Some(s_out) = s_out else {
        return true;
    };
    let activity = |s| {
        with_state(|st| {
            st.sessions
                .with_any(s, |s| (s.activity_time.tv_sec, s.activity_time.tv_usec))
        })
    };
    activity(s_loop) > activity(s_out)
}

/// The same as `server_newer_session`, for a session that is not attached.
fn server_newer_detached_session(s_loop: SessionId, s_out: Option<SessionId>) -> bool {
    if with_state(|st| st.sessions.with_any(s_loop, |s| s.attached)) != Some(0) {
        return false;
    }
    server_newer_session(s_loop, s_out)
}

/// Give the clients of a session another session to use, or tell them to exit, before the session
/// is destroyed. The option `detach-on-destroy` says which session.
pub fn server_destroy_session_id(s: SessionId) {
    let detach_on_destroy = session_number_option(s, "detach-on-destroy").unwrap_or(1);
    let sort_crit = sort_criteria {
        order: SORT_NAME,
        reversed: false,
        order_seq: None,
    };

    let mut s_new = if detach_on_destroy == 0 {
        server_find_session(s, server_newer_session)
    } else if detach_on_destroy == 2 {
        server_find_session(s, server_newer_detached_session)
    } else if detach_on_destroy == 3 {
        session_previous_session_id(s, &sort_crit)
    } else if detach_on_destroy == 4 {
        session_next_session_id(s, &sort_crit)
    } else {
        None
    };

    if s_new == Some(s) {
        s_new = None;
    }

    // If no suitable new session was found above, then look for any
    // session as an alternative in case a client needs it.
    let mut cs_new = None;
    if s_new.is_none() && (detach_on_destroy == 1 || detach_on_destroy == 2) {
        cs_new = server_find_session(s, server_newer_session);
    }

    for c in all_client_ids() {
        let Some((session, flags)) =
            with_state(|st| st.clients.with(c, |c| (client_session_id(c), c.flags)))
        else {
            continue;
        };
        if session != Some(s) {
            continue;
        }
        let mut use_s = s_new;
        if use_s.is_none() && flags.intersects(client_flag::NO_DETACH_ON_DESTROY) {
            use_s = cs_new;
        }

        client_clear_session_id(c);
        server_client_set_session_id(c, use_s);
        if use_s.is_none() {
            server_set_client_flags(c, client_flag::EXIT);
        }
    }
    recalculate_sizes();
}

/// Set the session of a client (adapter for the client code).
pub fn server_client_set_session_id(c: ClientId, s: Option<SessionId>) {
    let c = client_ptr_any(c);
    let s = s.map_or(null_mut(), session_ptr);
    if !c.is_null() {
        // SAFETY: the table gave the pointer of the client just now, and `s` is the pointer of a
        // live session or null. The client code owns the rest of the client.
        unsafe { server_client_set_session(c, s) };
    }
}

/// Destroy the sessions that are not attached and have `destroy-unattached` set (`keep-last`
/// keeps the last session of a group, and a session with no group; `keep-group` keeps the last
/// session of a group).
pub fn server_check_unattached() {
    for s in all_session_ids() {
        if with_state(|st| st.sessions.with(s, |s| s.attached)) != Some(0) {
            continue;
        }
        let group_count =
            || session_group_of(s).and_then(|g| with_session_group(&g, session_group::count));
        match session_number_option(s, "destroy-unattached").unwrap_or(0) {
            0 => continue, // off
            1 => (),       // on
            2 => {
                // keep-last
                if group_count().is_none_or(|n| n <= 1) {
                    continue;
                }
            }
            3 => {
                // keep-group
                if group_count() == Some(1) {
                    continue;
                }
            }
            _ => (),
        }
        server_destroy_session_id(s);
        session_destroy_id(s, true, "server_check_unattached");
    }
}

/// The default colour of a pane, from `pick` (the foreground or the background of its default
/// cell). It gives none if the pane is not in the table (adapter for the formats: the tty code
/// takes a pane pointer).
pub fn pane_default_colour(wp: PaneId, pick: fn(&grid_cell) -> i32) -> Option<i32> {
    let wp = pane_ptr_any(wp);
    if wp.is_null() {
        return None;
    }
    let mut gc = MaybeUninit::<grid_cell>::uninit();
    // SAFETY: the pane is in the table, and the call writes the whole cell. It runs outside any
    // scope of the table, as it can change the pane (a style that has changed).
    Some(unsafe {
        tty_default_colours(gc.as_mut_ptr(), wp, null_mut());
        pick(gc.assume_init_ref())
    })
}

/// The flags of a winlink as text (`window_printable_flags`), or none if the winlink is not in
/// the table (adapter for the formats: the window code takes a winlink pointer).
pub fn winlink_printable_flags(wl: WinlinkId, escape: i32) -> Option<String> {
    let wl = winlink_ptr(wl);
    // SAFETY: the pointer is the one of a winlink in the table, and nothing here frees an object.
    (!wl.is_null()).then(|| unsafe { window_printable_flags(wl, escape) })
}

/// Unzoom a window and redraw it, if it was zoomed.
pub fn server_unzoom_window_id(w: WindowId) {
    let wp = window_ptr(w);
    if wp.is_null() {
        return;
    }
    // SAFETY: the table gave the pointer of a live window just now, and nothing removes it before
    // this call ends.
    if unsafe { window_unzoom(wp, 1) } == 0 {
        server_redraw_window_id(w);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_control_flag_is_a_name_or_pause_after_with_seconds() {
        use client_flag as f;
        let flag =
            |next: &[u8]| server_client_control_flag(next).map(|(flag, age)| (flag.bits(), age));
        assert_eq!(
            flag(b"pause-after"),
            Some((f::CONTROL_PAUSEAFTER.bits(), Some(0)))
        );
        assert_eq!(
            flag(b"pause-after=20"),
            Some((f::CONTROL_PAUSEAFTER.bits(), Some(20_000)))
        );
        // The product wraps as an unsigned int does in C.
        assert_eq!(
            flag(b"pause-after=4294967"),
            Some((
                f::CONTROL_PAUSEAFTER.bits(),
                Some(4_294_967u32.wrapping_mul(1000))
            ))
        );
        assert_eq!(flag(b"no-output"), Some((f::CONTROL_NOOUTPUT.bits(), None)));
        assert_eq!(flag(b"wait-exit"), Some((f::CONTROL_WAITEXIT.bits(), None)));
        assert_eq!(
            flag(b"new-layouts"),
            Some((f::CONTROL_NEWLAYOUTS.bits(), None))
        );
        assert_eq!(flag(b"pause-after="), None);
        assert_eq!(flag(b"read-only"), None);
        assert_eq!(flag(b""), None);
    }
}
