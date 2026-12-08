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
            .with_any(s, |s| s.options.as_ref().map(|o| o.get().number(name)))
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

/// Redraw the clients of the group of a session (adapter for the old callers that have a
/// pointer).
///
/// # Safety
/// `s` points to a live or closed session.
pub unsafe fn server_redraw_session_group(s: *mut session) {
    // SAFETY: the caller gives a valid session.
    server_redraw_session_group_id(unsafe { session_id_of(s) });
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

/// Redraw the clients that show a window (adapter for the old callers that have a pointer).
///
/// # Safety
/// `w` points to a live or closed window.
pub unsafe fn server_redraw_window(w: *mut window) {
    // SAFETY: the caller gives a valid window.
    server_redraw_window_id(unsafe { window_id_of(w) });
}

/// Redraw the menu of the clients that show a window.
pub fn server_redraw_window_menu_id(w: WindowId) {
    server_set_flags_where(
        |st, c| client_shows_window(st, c, w),
        client_flag::REDRAWMENU,
    );
}

/// Redraw the menu of the clients that show a window (adapter for the old callers that have a
/// pointer).
///
/// # Safety
/// `w` points to a live or closed window.
pub unsafe fn server_redraw_window_menu(w: *mut window) {
    // SAFETY: the caller gives a valid window.
    server_redraw_window_menu_id(unsafe { window_id_of(w) });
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
            st.sessions.with_any(s, |s| {
                s.options
                    .as_ref()
                    .map(|o| o.get().string("lock-command").to_vec())
            })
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
        tty_stop_tty(&raw mut (*c).tty);
        tty_raw(
            &raw mut (*c).tty,
            tty_term_string((*c).tty.term, tty_code_code::TTYC_SMCUP),
        );
        tty_raw(
            &raw mut (*c).tty,
            tty_term_string((*c).tty.term, tty_code_code::TTYC_CLEAR),
        );
        tty_raw(
            &raw mut (*c).tty,
            tty_term_string((*c).tty.term, tty_code_code::TTYC_E3),
        );

        (*c).flags |= client_flag::SUSPENDED;
        proc_send(
            (*c).peer,
            msgtype::MSG_LOCK,
            -1,
            cmd.as_ptr().cast(),
            cmd.len(),
        );
    }
}

/// Remove the pointer of a pane from the clients that use it (adapter for the client code).
pub fn server_client_remove_pane_id(wp: PaneId) {
    let wp = pane_ptr_any(wp);
    if !wp.is_null() {
        // SAFETY: the table gave the pointer of a live or closed pane just now. The function only
        // reads the ID of the pane and changes fields of clients.
        unsafe { server_client_remove_pane(wp) };
    }
}

/// True if the client is inside this server: the environment has `$TMUX` and a pane has the
/// terminal of the client (adapter for the client code). A client that is gone is not nested.
pub fn server_client_check_nested_id(c: ClientId) -> bool {
    let c = client_ptr_any(c);
    // SAFETY: the table gave the pointer of a client just now. The function only reads the client
    // and the panes.
    !c.is_null() && unsafe { server_client_check_nested(c) }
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

/// Set the flags of a client from a list in a C string (adapter for the client code).
pub fn server_client_set_flags_id(c: ClientId, flags: &CStr) {
    let c = client_ptr_any(c);
    if !c.is_null() {
        // SAFETY: the table gave the pointer of a client just now, and `flags` is a C string.
        unsafe { server_client_set_flags(c, flags.as_ptr().cast()) };
    }
}

/// Set the size of the terminal of a client (adapter for the commands that have a client ID).
pub fn tty_set_size_id(c: ClientId, sx: u32, sy: u32, xpixel: u32, ypixel: u32) {
    let c = client_ptr_any(c);
    if !c.is_null() {
        // SAFETY: the table gave the pointer of a client just now, so its terminal is valid.
        unsafe { tty_set_size(&raw mut (*c).tty, sx, sy, xpixel, ypixel) };
    }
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

/// Ask the terminal of a client for its clipboard (adapter for the commands that have a client ID).
pub fn tty_clipboard_query_id(c: ClientId) {
    let c = client_ptr_any(c);
    if !c.is_null() {
        // SAFETY: the table gave the pointer of a client just now, so its terminal is valid.
        unsafe { tty_clipboard_query(&raw mut (*c).tty) };
    }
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

/// Give a client the key table that its session sets, or the root table (adapter for the client
/// code).
pub fn server_client_reset_key_table_id(c: ClientId) {
    let c = client_ptr_any(c);
    if !c.is_null() {
        // SAFETY: the table gave the pointer of a client just now.
        unsafe { server_client_set_key_table(c, null()) };
    }
}

/// Make a table the key table of a client: the client takes a reference to the new table and gives
/// up the one of the old table (adapter for the client code).
pub fn server_client_replace_key_table_id(c: ClientId, table: KeyTableId) {
    let (c, table) = (client_ptr_any(c), key_table_ptr(table));
    if c.is_null() || table.is_null() {
        return;
    }
    // SAFETY: the pointers are the ones of a client and a table that are in their tables. The
    // client holds a reference of its table, which it gives up after it took the new one.
    unsafe {
        key_bindings_ref_table(table);
        key_bindings_unref_table((*c).keytable);
        (*c).keytable = table;
    }
}

/// Detach a client (adapter for the client code).
pub fn server_client_detach_id(c: ClientId, msgtype: msgtype) {
    let c = client_ptr_any(c);
    if !c.is_null() {
        // SAFETY: the table gave the pointer of a client just now.
        unsafe { server_client_detach(c, msgtype) };
    }
}

/// Suspend a client (adapter for the client code).
pub fn server_client_suspend_id(c: ClientId) {
    let c = client_ptr_any(c);
    if !c.is_null() {
        // SAFETY: the table gave the pointer of a client just now.
        unsafe { server_client_suspend(c) };
    }
}

/// Tell a client to run a shell command in its place (adapter for the client code).
pub fn server_client_exec_id(c: ClientId, cmd: &CStr) {
    let c = client_ptr_any(c);
    if !c.is_null() {
        // SAFETY: the table gave the pointer of a client just now, and `cmd` is a C string.
        unsafe { server_client_exec(c, cmd.as_ptr().cast()) };
    }
}

/// Tell a client that it is ready, if it is not a control client (adapter for the client code).
pub fn server_client_send_ready_id(c: ClientId) {
    let c = client_ptr_any(c);
    if c.is_null() {
        return;
    }
    // SAFETY: the table gave the pointer of a client just now. The peer of a client that is not
    // lost is valid.
    unsafe {
        if !(*c).flags.intersects(client_flag::CONTROL) {
            proc_send((*c).peer, msgtype::MSG_READY, -1, null(), 0);
        }
    }
}

/// True if the process at the other end of a client belongs to another user than the server
/// (adapter for the client code). A client that is gone is not another user.
pub fn server_client_is_other_user_id(c: ClientId) -> bool {
    let c = client_ptr_any(c);
    if c.is_null() {
        return false;
    }
    // SAFETY: the table gave the pointer of a client just now. The peer of a client that is not
    // lost is valid. `getuid` has no precondition.
    unsafe { proc_get_peer_uid((*c).peer) != libc::getuid() }
}

/// The working directory for a new session or a new window of a client: the directory of the
/// client, or of its session (`server_client_get_cwd`, adapter for the client code).
pub fn server_client_get_cwd_id(c: Option<ClientId>, s: Option<SessionId>) -> CString {
    let c = c.map_or(null_mut(), client_ptr_any);
    let s = s.map_or(null_mut(), session_ptr_any);
    // SAFETY: the pointers are null or the ones of a client and a session that are in their
    // tables. The result is a C string, which is copied before other code runs.
    unsafe { CStr::from_ptr(server_client_get_cwd(c, s).cast()) }.to_owned()
}

/// Show the config errors in the first client (adapter for the config code).
pub fn cfg_show_causes_id(s: SessionId) {
    let s = session_ptr(s);
    if !s.is_null() {
        // SAFETY: the table gave the pointer of a live session just now.
        unsafe { cfg_show_causes(s) };
    }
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

/// Kill a window (adapter for the old callers that have a pointer).
///
/// # Safety
/// `w` points to a live or closed window.
pub unsafe fn server_kill_window(w: *mut window, renumber: i32) {
    // SAFETY: the caller gives a valid window.
    server_kill_window_id(unsafe { window_id_of(w) }, renumber != 0);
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
                let taken = (p.fd, p.event);
                p.event = null_mut();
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
        // SAFETY: `event` is the buffer event of the pty of the pane. The pane code made it, and
        // the field is null now, so nothing frees it again.
        unsafe { bufferevent_free(event) };
        // SAFETY: `fd` is the descriptor of the pty of the pane. The field is -1 now, so nothing
        // closes it again.
        unsafe { close(fd) };
    }

    let pipe = with_state(|st| {
        st.panes.with_mut_any(wp, |p| {
            (p.pipe_fd != -1).then(|| {
                let taken = (p.pipe_fd, p.pipe_event);
                p.pipe_event = null_mut();
                p.pipe_fd = -1;
                taken
            })
        })
    })
    .flatten();
    if let Some((fd, event)) = pipe {
        // SAFETY: `event` is the buffer event of the pipe of the pane. The pane code made it, and
        // the field is null now, so nothing frees it again.
        unsafe { bufferevent_free(event) };
        // SAFETY: `fd` is the descriptor of the pipe of the pane. The field is -1 now, so
        // nothing closes it again.
        unsafe { close(fd) };
    }
}

/// Draw the text of the format at the bottom line of the pane, below the output (adapter for the
/// screen write and format code, which take the pointer of the pane).
fn server_draw_exit_format(wp: PaneId, format: &str, sx: u32, sy: u32) {
    let wp = pane_ptr(wp);
    if wp.is_null() {
        return;
    }
    let mut ctx = MaybeUninit::<screen_write_ctx>::uninit();
    let ctx = ctx.as_mut_ptr();
    let gc = GRID_DEFAULT_CELL;

    // SAFETY: the table gave the pointer of a live pane just now. Nothing in this block removes a
    // pane: the screen write code only draws, and the format code reads. `ctx` is made by
    // `screen_write_start_pane`, before any other call uses it. `expanded` is the string that
    // `format_single` allocates, and it is freed once.
    unsafe {
        screen_write_start_pane(ctx, wp, &raw mut (*wp).base);
        screen_write_scrollregion(ctx, 0, sy - 1);
        screen_write_cursormove(ctx, 0, sy as i32 - 1, 0);
        screen_write_linefeed(ctx, true, 8);

        let expanded = format_single(null_mut(), format, null_mut(), null_mut(), null_mut(), wp);
        format_draw(ctx, &gc, sx, &cstr_to_str(expanded), null_mut(), 0);
        free_(expanded);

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
            let remain = p.options.as_ref().map(|o| o.get().number("remain-on-exit"));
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
                        p.options.as_ref().map(|o| {
                            String::from_utf8_lossy(o.get().string("remain-on-exit-format"))
                                .into_owned()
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

/// A pane that has exited or died (adapter for the old callers that have a pointer).
///
/// # Safety
/// `wp` points to a live or closed pane.
pub unsafe fn server_destroy_pane(wp: *mut window_pane, notify: i32) {
    // SAFETY: the caller gives a valid pane.
    server_destroy_pane_id(unsafe { pane_id_of(wp) }, notify != 0);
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

/// Give the clients of a session another session (adapter for the old callers that have a
/// pointer).
///
/// # Safety
/// `s` points to a live session.
pub unsafe fn server_destroy_session(s: *mut session) {
    // SAFETY: the caller gives a valid session.
    server_destroy_session_id(unsafe { session_id_of(s) });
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

/// Unzoom a window and redraw it, if it was zoomed (adapter for the old callers that have a
/// pointer).
///
/// # Safety
/// `w` points to a live or closed window.
pub unsafe fn server_unzoom_window(w: *mut window) {
    // SAFETY: the caller gives a valid window.
    server_unzoom_window_id(unsafe { window_id_of(w) });
}
