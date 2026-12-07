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
use crate::compat::imsg::{IMSG_HEADER_SIZE, MAX_IMSGSIZE};
use crate::libc::{WEXITSTATUS, WIFEXITED, WIFSIGNALED, WTERMSIG, close, gettimeofday};
use crate::options_::*;
use crate::*;

/// Fire the event for a pane that has exited or died, with its exit status or the signal that
/// ended it. The signal is a number, as `sig2name` gives it where there is no `sys_signame`.
unsafe fn server_fire_pane_exit(name: &str, wp: *mut window_pane) {
    unsafe {
        let status = (*wp).status;
        let mut ep = events_pane_payload(pane_id_of(wp));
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
}

/// Set flags on a client, if it is in the table.
fn server_set_client_flags(c: ClientId, flags: client_flag) {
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
fn client_shows_window(st: &ServerState, c: &client, w: WindowId) -> bool {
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

/// Redraw the clients of a session (adapter for the old callers that have a pointer).
///
/// # Safety
/// `s` points to a live or closed session.
pub unsafe fn server_redraw_session(s: *mut session) {
    // SAFETY: the caller gives a valid session.
    server_redraw_session_id(unsafe { session_id_of(s) });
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

/// Redraw the status line of the clients of a session (adapter for the old callers that have a
/// pointer).
///
/// # Safety
/// `s` points to a live or closed session.
pub unsafe fn server_status_session(s: *mut session) {
    // SAFETY: the caller gives a valid session.
    server_status_session_id(unsafe { session_id_of(s) });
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

/// Redraw the status line of the clients of the group of a session (adapter for the old callers
/// that have a pointer).
///
/// # Safety
/// `s` points to a live or closed session.
pub unsafe fn server_status_session_group(s: *mut session) {
    // SAFETY: the caller gives a valid session.
    server_status_session_group_id(unsafe { session_id_of(s) });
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

/// Lock the clients of a session (adapter for the old callers that have a pointer).
///
/// # Safety
/// `s` points to a live or closed session, and the tty and the peer of each client are valid.
pub unsafe fn server_lock_session(s: *mut session) {
    // SAFETY: the caller gives a valid session and valid clients.
    unsafe { server_lock_session_id(session_id_of(s)) };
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

/// Lock a client (adapter for the old callers that have a pointer).
///
/// # Safety
/// `c` points to a live or closed client, and the tty and the peer of each client are valid.
pub unsafe fn server_lock_client(c: *mut client) {
    // SAFETY: the caller gives a valid client.
    unsafe { server_lock_client_id(client_id_of(c)) };
}

pub unsafe fn server_kill_pane(wp: *mut window_pane) {
    unsafe {
        let w = (*wp).window;

        if window_count_panes(w, true) == 1 {
            server_kill_window(w, 1);
            recalculate_sizes();
        } else {
            window_push_zoom(
                w,
                false,
                (*wp)
                    .flags
                    .intersects(window_pane_flags::PANE_FLOATOVERZOOM),
            );
            server_client_remove_pane(wp);
            layout_close_pane(pane_id_of(wp));
            window_remove_pane(w, wp);
            window_pop_zoom(w);
            server_redraw_window(w);
        }
    }
}

pub unsafe fn server_kill_window(w: *mut window, renumber: i32) {
    unsafe {
        window_add_ref(w, c!("server_kill_window"));
        for s in all_sessions().map(NonNull::as_ptr) {
            if !session_has(s, w) {
                continue;
            }

            server_unzoom_window(w);
            while let Some(wl) = winlink_find_by_window(&raw mut (*s).windows, w) {
                if !session_detach(session_id_of(s), (*wl.as_ptr()).id) {
                    server_destroy_session_group(s);
                    break;
                }
                server_redraw_session_group(s);
            }

            if renumber != 0 {
                server_renumber_session(s);
            }
        }

        recalculate_sizes();
        window_remove_ref(w, c!("server_kill_window"));
    }
}

pub unsafe fn server_renumber_session(s: *mut session) {
    unsafe {
        if options_get_number_((*s).options_ptr(), "renumber-windows") != 0 {
            let sg = session_group_contains(s);
            if !sg.is_null() {
                for s in session_group_sessions(sg) {
                    session_renumber_windows(session_id_of(s.as_ptr()));
                }
            } else {
                session_renumber_windows(session_id_of(s));
            }
        }
    }
}

pub unsafe fn server_renumber_all() {
    unsafe {
        for s in all_sessions() {
            server_renumber_session(s.as_ptr());
        }
    }
}

pub unsafe fn server_link_window(
    src: *mut session,
    srcwl: *mut winlink,
    dst: *mut session,
    mut dstidx: i32,
    killflag: bool,
    mut selectflag: bool,
    cause: *mut *mut u8,
) -> i32 {
    unsafe {
        let mut dstwl = null_mut();

        let srcsg = session_group_contains(src);
        let dstsg = session_group_contains(dst);
        if src != dst && !srcsg.is_null() && !dstsg.is_null() && srcsg == dstsg {
            *cause = format_nul!("sessions are grouped");
            return -1;
        }

        if dstidx != -1 {
            dstwl = winlink_find_by_index(&raw mut (*dst).windows, dstidx);
        }
        if !dstwl.is_null() {
            if (*dstwl).window == (*srcwl).window {
                *cause = format_nul!("same index: {}", dstidx);
                return -1;
            }
            if killflag {
                // Can't use session_detach as it won't detach the only window.
                events_fire_winlink("window-unlinked", dstwl);
                (*dstwl).flags &= !WINLINK_ALERTFLAGS;
                winlink_stack_remove(dst, dstwl);
                winlink_remove(&raw mut (*dst).windows, dstwl);

                // Force select/redraw if current.
                if dstwl == (*dst).curw {
                    selectflag = true;
                    session_set_curw(dst, null_mut());
                }
            }
        }

        if dstidx == -1 {
            dstidx = -1 - options_get_number_((*dst).options_ptr(), "base-index") as i32;
        }
        match session_attach(session_id_of(dst), window_id_of((*srcwl).window), dstidx) {
            Ok(wl) => dstwl = winlink_ptr(wl),
            Err(text) => {
                *cause = xstrdup_bytes(&text).as_ptr();
                return -1;
            }
        }

        if marked_wl() == srcwl {
            set_marked_wl(dstwl);
        }
        if selectflag {
            session_select(dst, (*dstwl).idx);
        }
        server_redraw_session_group(dst);

        0
    }
}

pub unsafe fn server_unlink_window(s: *mut session, wl: *mut winlink) {
    unsafe {
        if !session_detach(session_id_of(s), (*wl).id) {
            server_destroy_session_group(s);
        } else {
            server_redraw_session_group(s);
        }
    }
}

pub unsafe fn server_destroy_pane(wp: *mut window_pane, notify: i32) {
    unsafe {
        let w = (*wp).window;
        let mut ctx: MaybeUninit<screen_write_ctx> = MaybeUninit::<screen_write_ctx>::uninit();
        let ctx = ctx.as_mut_ptr();

        let mut gc: MaybeUninit<grid_cell> = MaybeUninit::<grid_cell>::uninit();
        let gc = gc.as_mut_ptr();

        let sx = screen_size_x(&raw mut (*wp).base);
        let sy = screen_size_y(&raw mut (*wp).base);

        if (*wp).fd != -1 {
            #[cfg(feature = "utempter")]
            {
                utempter_remove_record((*wp).fd);
                libc::kill(libc::getpid(), libc::SIGCHLD);
            }
            bufferevent_free((*wp).event);
            (*wp).event = null_mut();
            close((*wp).fd);
            (*wp).fd = -1;
        }

        if (*wp).pipe_fd != -1 {
            bufferevent_free((*wp).pipe_event);
            (*wp).pipe_event = null_mut();
            close((*wp).pipe_fd);
            (*wp).pipe_fd = -1;
        }

        if !(*wp).flags.intersects(window_pane_flags::PANE_STATUSREADY) {
            return;
        }
        let remain_on_exit = options_get_number_((*wp).options_ptr(), "remain-on-exit");
        'out: {
            match remain_on_exit {
                0 => (),
                1..=4 => {
                    if (remain_on_exit == 2 || remain_on_exit == 4)
                        && WIFEXITED((*wp).status)
                        && WEXITSTATUS((*wp).status) == 0
                    {
                        break 'out;
                    }
                    if (*wp).flags.intersects(window_pane_flags::PANE_STATUSDRAWN) {
                        return;
                    }
                    (*wp).flags |= window_pane_flags::PANE_STATUSDRAWN;

                    gettimeofday(&raw mut (*wp).dead_time, null_mut());
                    if notify != 0 {
                        server_fire_pane_exit("pane-died", wp);
                    }

                    let s = options_get_string_((*wp).options_ptr(), "remain-on-exit-format");
                    if *s != b'\0' {
                        screen_write_start_pane(ctx, wp, &raw mut (*wp).base);
                        screen_write_scrollregion(ctx, 0, sy - 1);
                        screen_write_cursormove(ctx, 0, sy as i32 - 1, 0);
                        screen_write_linefeed(ctx, true, 8);
                        memcpy_(gc, &raw const GRID_DEFAULT_CELL, size_of::<grid_cell>());

                        let expanded = format_single(
                            null_mut(),
                            &cstr_to_str(s),
                            null_mut(),
                            null_mut(),
                            null_mut(),
                            wp,
                        );
                        format_draw(ctx, gc, sx, &cstr_to_str(expanded), null_mut(), 0);
                        free_(expanded);

                        screen_write_stop(ctx);
                    }
                    (*wp).base.mode &= !mode_flag::MODE_CURSOR;

                    (*wp).flags |= window_pane_flags::PANE_REDRAW;
                    return;
                }
                _ => (),
            }
        }

        if notify != 0 {
            server_fire_pane_exit("pane-exited", wp);
        }

        window_push_zoom(
            w,
            false,
            (*wp)
                .flags
                .intersects(window_pane_flags::PANE_FLOATOVERZOOM),
        );
        server_client_remove_pane(wp);
        layout_close_pane(pane_id_of(wp));
        window_remove_pane(w, wp);

        if window_panes_empty(w) {
            server_kill_window(w, 1);
        } else {
            window_pop_zoom(w);
            server_redraw_window(w);
        }
    }
}

pub unsafe fn server_destroy_session_group(sess: *mut session) {
    unsafe {
        let sg = session_group_contains(sess);
        if sg.is_null() {
            server_destroy_session(sess);
            session_destroy(sess, 1, c!("server_destroy_session_group"));
        } else {
            for s in session_group_sessions(sg).map(NonNull::as_ptr) {
                server_destroy_session(s);
                session_destroy(s, 1, c!("server_destroy_session_group"));
            }
        }
    }
}

pub unsafe fn server_find_session(
    s: *mut session,
    f: unsafe fn(*mut session, *mut session) -> i32,
) -> *mut session {
    unsafe {
        let mut s_out: *mut session = null_mut();
        for s_loop in all_sessions().map(NonNull::as_ptr) {
            if s_loop != s && f(s_loop, s_out) != 0 {
                s_out = s_loop;
            }
        }
        s_out
    }
}

pub unsafe fn server_newer_session(s_loop: *mut session, s_out: *mut session) -> i32 {
    unsafe {
        if s_out.is_null() {
            return 1;
        }
        (timer::new(&raw const (*s_loop).activity_time)
            > timer::new(&raw const (*s_out).activity_time)) as i32
    }
}

pub unsafe fn server_newer_detached_session(s_loop: *mut session, s_out: *mut session) -> i32 {
    unsafe {
        if (*s_loop).attached != 0 {
            return 0;
        }
        server_newer_session(s_loop, s_out)
    }
}

pub unsafe fn server_destroy_session(s: *mut session) {
    unsafe {
        let detach_on_destroy = options_get_number_((*s).options_ptr(), "detach-on-destroy");
        let sort_crit = sort_criteria {
            order: SORT_NAME,
            reversed: false,
            order_seq: None,
        };

        let mut s_new: *mut session = if detach_on_destroy == 0 {
            server_find_session(s, server_newer_session)
        } else if detach_on_destroy == 2 {
            server_find_session(s, server_newer_detached_session)
        } else if detach_on_destroy == 3 {
            session_previous_session(s, &sort_crit)
        } else if detach_on_destroy == 4 {
            session_next_session(s, &sort_crit)
        } else {
            null_mut()
        };

        if s_new == s {
            s_new = null_mut();
        }

        // If no suitable new session was found above, then look for any
        // session as an alternative in case a client needs it.
        let mut cs_new: *mut session = null_mut();
        if s_new.is_null() && (detach_on_destroy == 1 || detach_on_destroy == 2) {
            cs_new = server_find_session(s, server_newer_session);
        }

        for c in all_clients().map(NonNull::as_ptr) {
            if (*c).session != s {
                continue;
            }
            let mut use_s = s_new;
            if use_s.is_null() && (*c).flags.intersects(client_flag::NO_DETACH_ON_DESTROY) {
                use_s = cs_new;
            }

            client_store_session(c, null_mut());
            client_clear_last_session(c);
            server_client_set_session(c, use_s);
            if use_s.is_null() {
                (*c).flags |= client_flag::EXIT;
            }
        }
        recalculate_sizes();
    }
}

pub unsafe fn server_check_unattached() {
    unsafe {
        for s in all_sessions().map(NonNull::as_ptr) {
            if (*s).attached != 0 {
                continue;
            }
            match options_get_number_((*s).options_ptr(), "destroy-unattached") {
                0 => continue, // off
                1 => (),       // on
                2 => {
                    // keep-last
                    let sg = session_group_contains(s);
                    if sg.is_null() || session_group_count(sg) <= 1 {
                        continue;
                    }
                }
                3 => {
                    // keep-group
                    let sg = session_group_contains(s);
                    if !sg.is_null() && session_group_count(sg) == 1 {
                        continue;
                    }
                }
                _ => (),
            }
            server_destroy_session(s);
            session_destroy(s, 1, c!("server_check_unattached"));
        }
    }
}

pub unsafe fn server_unzoom_window(w: *mut window) {
    unsafe {
        if window_unzoom(w, 1) == 0 {
            server_redraw_window(w);
        }
    }
}
