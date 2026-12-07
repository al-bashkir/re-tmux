// Copyright (c) 2015 Nicholas Marriott <nicholas.marriott@gmail.com>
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
use crate::compat::strlcat;
use crate::libc::strcmp;
use crate::*;

static CMD_FIND_SESSION_TABLE: [[&str; 2]; 0] = [];

static CMD_FIND_WINDOW_TABLE: [[&str; 2]; 5] = [
    ["{start}", "^"],
    ["{last}", "!"],
    ["{end}", "$"],
    ["{next}", "+"],
    ["{previous}", "-"],
];

static CMD_FIND_PANE_TABLE: [[&str; 2]; 15] = [
    ["{last}", "!"],
    ["{next}", "+"],
    ["{previous}", "-"],
    ["{top}", "top"],
    ["{bottom}", "bottom"],
    ["{left}", "left"],
    ["{right}", "right"],
    ["{top-left}", "top-left"],
    ["{top-right}", "top-right"],
    ["{bottom-left}", "bottom-left"],
    ["{bottom-right}", "bottom-right"],
    ["{up-of}", "{up-of}"],
    ["{down-of}", "{down-of}"],
    ["{left-of}", "{left-of}"],
    ["{right-of}", "{right-of}"],
];

pub unsafe fn cmd_find_inside_pane(c: *mut client) -> *mut window_pane {
    let __func__ = "cmd_find_inside_pane";
    unsafe {
        if c.is_null() {
            return null_mut();
        }

        let mut wp: *mut window_pane = all_panes()
            .map(NonNull::as_ptr)
            .find(|&wp| (*wp).fd != -1 && strcmp((*wp).tty.as_ptr(), (*c).ttyname) == 0)
            .unwrap_or(null_mut());

        if wp.is_null() {
            let envent = environ_find((*c).environ, c!("TMUX_PANE"));
            if !envent.is_null() {
                wp = window_pane_find_by_id_str(&cstr_to_str((*envent).value_ptr()));
            }
        }
        if !wp.is_null() {
            log_debug!(
                "{}: got pane %{} ({})",
                __func__,
                (*wp).id,
                _s((*wp).tty.as_ptr())
            );
        }
        wp
    }
}

pub unsafe fn cmd_find_client_better(c: *const client, than: *const client) -> i32 {
    if than.is_null() {
        return 1;
    }
    unsafe {
        timer::new(&raw const (*c).activity_time).cmp(&timer::new(&raw const (*than).activity_time))
            as i32
    }
}

pub unsafe fn cmd_find_best_client(mut s: *const session) -> *mut client {
    unsafe {
        if (*s).attached == 0 {
            s = null();
        }

        let mut c = null_mut();
        for c_loop in all_clients().map(NonNull::as_ptr) {
            if (*c_loop).session.is_null() {
                continue;
            }
            if !s.is_null() && !std::ptr::eq((*c_loop).session, s) {
                continue;
            }
            if cmd_find_client_better(c_loop, c) != 0 {
                c = c_loop;
            }
        }

        c
    }
}

pub unsafe fn cmd_find_session_better(
    s: *const session,
    than: *const session,
    flags: cmd_find_flags,
) -> i32 {
    if than.is_null() {
        return 1;
    }

    unsafe {
        if flags.intersects(cmd_find_flags::CMD_FIND_PREFER_UNATTACHED) {
            let attached = (*than).attached != 0;
            if attached && (*s).attached == 0 {
                return 1;
            } else if !attached && (*s).attached != 0 {
                return 0;
            }
        }
        (timer::new(&raw const (*s).activity_time) > timer::new(&raw const (*than).activity_time))
            as i32
    }
}

/// Can this session be usefully targeted?
unsafe fn cmd_find_session_valid(s: *mut session) -> bool {
    unsafe {
        session_alive(s)
            && !(*s).curw.is_null()
            && !(*(*s).curw).window.is_null()
            && !(*(*(*s).curw).window).active.is_null()
    }
}

pub unsafe fn cmd_find_best_session(
    slist: *const *mut session,
    ssize: u32,
    flags: cmd_find_flags,
) -> *mut session {
    unsafe {
        log_debug!("{}: {} sessions to try", "cmd_find_best_session", ssize);

        let mut s = null_mut();
        if !slist.is_null() {
            for i in 0..ssize {
                if !cmd_find_session_valid(*slist.add(i as usize)) {
                    continue;
                }
                if cmd_find_session_better(*slist.add(i as usize), s, flags) != 0 {
                    s = *slist.add(i as usize);
                }
            }
        } else {
            for s_loop in all_sessions().map(std::ptr::NonNull::as_ptr) {
                if !cmd_find_session_valid(s_loop) {
                    continue;
                }
                if cmd_find_session_better(s_loop, s, flags) != 0 {
                    s = s_loop;
                }
            }
        }

        s
    }
}

pub unsafe fn cmd_find_best_session_with_window(fs: *mut cmd_find_state) -> i32 {
    let __func__ = "cmd_find_best_session_with_window";
    unsafe {
        let mut slist: *mut *mut session = null_mut();
        let w = (*fs).w_ptr();
        log_debug!("{}: window is @{}", __func__, (*w).id);

        'fail: {
            let mut ssize: u32 = 0;
            for s in all_sessions().map(NonNull::as_ptr) {
                if !session_has(s, w) {
                    continue;
                }
                slist = xreallocarray_(slist, ssize as usize + 1).as_ptr();
                *slist.add(ssize as usize) = s;
                ssize += 1;
            }
            if ssize == 0 {
                break 'fail;
            }
            let s = cmd_find_best_session(slist, ssize, (*fs).flags);
            (*fs).set_s_ptr(s);
            if s.is_null() {
                break 'fail;
            }
            free_(slist);
            return cmd_find_best_winlink_with_window(fs);
        }

        // fail:
        free_(slist);
        -1
    }
}

pub unsafe fn cmd_find_best_winlink_with_window(fs: *mut cmd_find_state) -> i32 {
    let __func__ = "cmd_find_best_winlink_with_window";
    unsafe {
        let s = (*fs).s_ptr();
        let w = (*fs).w_ptr();
        log_debug!("{}: window is @{}", __func__, (*w).id);

        let mut wl = null_mut();
        if !(*s).curw.is_null() && (*(*s).curw).window == w {
            wl = (*s).curw;
        } else {
            for wl_loop in session_winlinks(s).map(NonNull::as_ptr) {
                if (*wl_loop).window == w {
                    wl = wl_loop;
                    break;
                }
            }
        }
        if wl.is_null() {
            return -1;
        }
        (*fs).set_wl_ptr(wl);
        (*fs).idx = (*wl).idx;
    }
    0
}

pub fn cmd_find_map_table<'a>(table: &[[&'static str; 2]], s: &'a str) -> &'a str {
    for entry in table {
        if s == entry[0] {
            return entry[1];
        }
    }
    s
}

pub unsafe fn cmd_find_get_session(fs: *mut cmd_find_state, session: &str) -> i32 {
    let __func__ = "cmd_find_get_session";
    unsafe {
        log_debug!("{}: {}", __func__, session);

        if session.starts_with('$') {
            let s = session_find_by_id_str(session);
            (*fs).set_s_ptr(s);
            if s.is_null() {
                return -1;
            }
            return 0;
        }

        let s = session_find(session); // TODO this is invalid casting away const
        (*fs).set_s_ptr(s);
        if !s.is_null() {
            return 0;
        }

        let c = cmd_find_client(null_mut(), Some(session), 1);
        if !c.is_null() && !(*c).session.is_null() {
            (*fs).set_s_ptr((*c).session);
            return 0;
        }

        if (*fs)
            .flags
            .intersects(cmd_find_flags::CMD_FIND_EXACT_SESSION)
        {
            return -1;
        }

        let session_c = CString::new(session).unwrap();

        let mut s: *mut session = null_mut();
        for s_loop in all_sessions().map(NonNull::as_ptr) {
            if libc::strncmp(
                session_c.as_ptr().cast(),
                CString::new((*s_loop).name.to_string())
                    .unwrap()
                    .as_ptr()
                    .cast(),
                session.len(),
            ) == 0
            {
                if !s.is_null() {
                    return -1;
                }
                s = s_loop;
            }
        }
        if !s.is_null() {
            (*fs).set_s_ptr(s);
            return 0;
        }

        s = null_mut();
        for s_loop in all_sessions().map(NonNull::as_ptr) {
            if libc::fnmatch(
                session_c.as_ptr().cast(),
                CString::new((*s_loop).name.to_string())
                    .unwrap()
                    .as_ptr()
                    .cast(),
                0,
            ) == 0
            {
                if !s.is_null() {
                    return -1;
                }
                s = s_loop;
            }
        }
        if !s.is_null() {
            (*fs).set_s_ptr(s);
            return 0;
        }
    }
    -1
}

pub unsafe fn cmd_find_get_window(
    fs: *mut cmd_find_state,
    current: &cmd_find_state,
    window: &str,
    only: bool,
) -> i32 {
    let __func__ = "cmd_find_get_window";
    unsafe {
        log_debug!("{}: {}", __func__, window);

        if window.starts_with('@') {
            let w = window_find_by_id_str(window);
            (*fs).set_w_ptr(w);
            if w.is_null() {
                return -1;
            }
            return cmd_find_best_session_with_window(fs);
        }

        (*fs).s = current.s;

        if cmd_find_get_window_with_session(fs, window) == 0 {
            return 0;
        }

        if !only && cmd_find_get_session(fs, window) == 0 {
            let wl = (*(*fs).s_ptr()).curw;
            (*fs).set_wl_ptr(wl);
            (*fs).set_w_ptr((*wl).window);
            if !(*fs)
                .flags
                .intersects(cmd_find_flags::CMD_FIND_WINDOW_INDEX)
            {
                (*fs).idx = (*wl).idx;
            }
            return 0;
        }
    }
    -1
}

pub unsafe fn cmd_find_get_window_with_session(fs: *mut cmd_find_state, window: &str) -> i32 {
    let __func__ = "cmd_find_get_window_with_session";
    unsafe {
        log_debug!("{}: {}", __func__, window);

        let exact = (*fs)
            .flags
            .intersects(cmd_find_flags::CMD_FIND_EXACT_WINDOW);

        let s = (*fs).s_ptr();
        (*fs).set_wl_ptr((*s).curw);
        (*fs).set_w_ptr((*(*s).curw).window);

        if window.starts_with('@') {
            let w = window_find_by_id_str(window);
            (*fs).set_w_ptr(w);
            if w.is_null() || !session_has(s, w) {
                return -1;
            }
            return cmd_find_best_winlink_with_window(fs);
        }

        if !exact && (window.starts_with('+') || window.starts_with('-')) {
            let n = if window.len() > 1 {
                let Ok(n) = strtonum_(&window[1..], 1, i32::MAX) else {
                    return -1;
                };
                n
            } else {
                1
            };
            if (*fs)
                .flags
                .intersects(cmd_find_flags::CMD_FIND_WINDOW_INDEX)
            {
                if window.starts_with('+') {
                    if i32::MAX - (*(*s).curw).idx < n {
                        return -1;
                    }
                    (*fs).idx = (*(*s).curw).idx + n;
                } else {
                    if n > (*(*s).curw).idx {
                        return -1;
                    }
                    (*fs).idx = (*(*s).curw).idx - n;
                }
                return 0;
            }
            let wl = if window.starts_with('+') {
                winlink_next_by_number((*s).curw, s, n)
            } else {
                winlink_previous_by_number((*s).curw, s, n)
            };
            (*fs).set_wl_ptr(wl);
            if !wl.is_null() {
                (*fs).idx = (*wl).idx;
                (*fs).set_w_ptr((*wl).window);
                return 0;
            }
        }

        if !exact {
            match window {
                "!" => {
                    let wl = session_lastw_first(s);
                    (*fs).set_wl_ptr(wl);
                    if wl.is_null() {
                        return -1;
                    }
                    (*fs).idx = (*wl).idx;
                    (*fs).set_w_ptr((*wl).window);
                    return 0;
                }
                "^" => {
                    let wl = session_winlink_first(s);
                    (*fs).set_wl_ptr(wl);
                    if wl.is_null() {
                        return -1;
                    }
                    (*fs).idx = (*wl).idx;
                    (*fs).set_w_ptr((*wl).window);
                    return 0;
                }
                "$" => {
                    let wl = session_winlink_last(s);
                    (*fs).set_wl_ptr(wl);
                    if wl.is_null() {
                        return -1;
                    }
                    (*fs).idx = (*wl).idx;
                    (*fs).set_w_ptr((*wl).window);
                    return 0;
                }
                _ => (),
            }
        }

        #[expect(clippy::allow_attributes)]
        #[allow(
            clippy::collapsible_if,
            reason = "collapsing doesn't work with if let; false positive"
        )]
        if !window.starts_with('+') && !window.starts_with('-') {
            if let Ok(idx) = strtonum_(window, 0, i32::MAX) {
                let wl = winlink_find_by_index(&raw mut (*s).windows, idx);
                (*fs).set_wl_ptr(wl);
                if !wl.is_null() {
                    (*fs).idx = (*wl).idx;
                    (*fs).set_w_ptr((*wl).window);
                    return 0;
                }
                if (*fs)
                    .flags
                    .intersects(cmd_find_flags::CMD_FIND_WINDOW_INDEX)
                {
                    (*fs).idx = idx;
                    return 0;
                }
            }
        }

        (*fs).wl = None;
        for wl in session_winlinks(s).map(NonNull::as_ptr) {
            if streq_((*(*wl).window).name_ptr(), window) {
                if (*fs).wl.is_some() {
                    return -1;
                }
                (*fs).set_wl_ptr(wl);
            }
        }

        if (*fs).wl.is_some() {
            let wl = (*fs).wl_ptr();
            (*fs).idx = (*wl).idx;
            (*fs).set_w_ptr((*wl).window);
            return 0;
        }

        if exact {
            return -1;
        }
        let window_c = CString::new(window).unwrap();

        (*fs).wl = None;
        for wl in session_winlinks(s).map(NonNull::as_ptr) {
            #[expect(clippy::disallowed_methods)]
            if libc::strncmp(
                window.as_ptr().cast(),
                (*(*wl).window).name_ptr(),
                window.len(),
            ) == 0
            {
                if (*fs).wl.is_some() {
                    return -1;
                }
                (*fs).set_wl_ptr(wl);
            }
        }

        if (*fs).wl.is_some() {
            let wl = (*fs).wl_ptr();
            (*fs).idx = (*wl).idx;
            (*fs).set_w_ptr((*wl).window);
            return 0;
        }

        (*fs).wl = None;
        for wl in session_winlinks(s).map(NonNull::as_ptr) {
            if libc::fnmatch(window_c.as_ptr().cast(), (*(*wl).window).name_ptr(), 0) == 0 {
                if (*fs).wl.is_some() {
                    return -1;
                }
                (*fs).set_wl_ptr(wl);
            }
        }

        if (*fs).wl.is_some() {
            let wl = (*fs).wl_ptr();
            (*fs).idx = (*wl).idx;
            (*fs).set_w_ptr((*wl).window);
            return 0;
        }
    }
    -1
}

pub unsafe fn cmd_find_get_pane(
    fs: *mut cmd_find_state,
    current: &cmd_find_state,
    pane: &str,
    only: bool,
) -> i32 {
    let __func__ = "cmd_find_get_pane";
    unsafe {
        log_debug!("{}: {}", __func__, pane);

        if pane.starts_with('%') {
            let wp = window_pane_find_by_id_str(pane);
            (*fs).set_wp_ptr(wp);
            if wp.is_null() {
                return -1;
            }
            (*fs).set_w_ptr((*wp).window);
            return cmd_find_best_session_with_window(fs);
        }

        (*fs).s = current.s;
        (*fs).wl = current.wl;
        (*fs).idx = current.idx;
        (*fs).w = current.w;

        if cmd_find_get_pane_with_window(fs, pane) == 0 {
            return 0;
        }

        if !only && cmd_find_get_window(fs, current, pane, false) == 0 {
            (*fs).set_wp_ptr((*(*fs).w_ptr()).active);
            return 0;
        }
    }
    -1
}

pub unsafe fn cmd_find_get_pane_with_session(fs: *mut cmd_find_state, pane: &str) -> i32 {
    let __func__ = "cmd_find_get_pane_with_session";
    unsafe {
        log_debug!("{}: {}", __func__, pane);

        if pane.starts_with('%') {
            let wp = window_pane_find_by_id_str(pane);
            (*fs).set_wp_ptr(wp);
            if wp.is_null() {
                return -1;
            }
            (*fs).set_w_ptr((*wp).window);
            return cmd_find_best_winlink_with_window(fs);
        }

        let wl = (*(*fs).s_ptr()).curw;
        (*fs).set_wl_ptr(wl);
        (*fs).idx = (*wl).idx;
        (*fs).set_w_ptr((*wl).window);

        cmd_find_get_pane_with_window(fs, pane)
    }
}

pub unsafe fn cmd_find_get_pane_with_window(fs: *mut cmd_find_state, pane: &str) -> i32 {
    let __func__ = "cmd_find_get_pane_with_window";
    unsafe {
        log_debug!("{}: {}", __func__, pane);

        let w = (*fs).w_ptr();

        if pane.starts_with('%') {
            let wp = window_pane_find_by_id_str(pane);
            (*fs).set_wp_ptr(wp);
            if wp.is_null() {
                return -1;
            }
            if (*wp).window != w {
                return -1;
            }
            return 0;
        }

        match pane {
            "!" => {
                let wp = window_last_pane_first(w);
                (*fs).set_wp_ptr(wp);
                if wp.is_null() {
                    return -1;
                }
                return 0;
            }
            "{up-of}" => {
                let wp = window_pane_find_up((*w).active);
                (*fs).set_wp_ptr(wp);
                if wp.is_null() {
                    return -1;
                }
                return 0;
            }
            "{down-of}" => {
                let wp = window_pane_find_down((*w).active);
                (*fs).set_wp_ptr(wp);
                if wp.is_null() {
                    return -1;
                }
                return 0;
            }
            "{left-of}" => {
                let wp = window_pane_find_left((*w).active);
                (*fs).set_wp_ptr(wp);
                if wp.is_null() {
                    return -1;
                }
                return 0;
            }
            "{right-of}" => {
                let wp = window_pane_find_right((*w).active);
                (*fs).set_wp_ptr(wp);
                if wp.is_null() {
                    return -1;
                }
                return 0;
            }
            _ => (),
        }

        if pane.starts_with('+') || pane.starts_with('-') {
            let n = if pane.len() > 1 {
                let Ok(n) = strtonum_(&pane[1..], 1, i32::MAX) else {
                    return -1;
                };
                n as u32
            } else {
                1
            };
            let wp = (*w).active;
            let wp = if pane.starts_with('+') {
                window_pane_next_by_number(w, wp, n)
            } else {
                window_pane_previous_by_number(w, wp, n)
            };
            (*fs).set_wp_ptr(wp);
            if !wp.is_null() {
                return 0;
            }
        }

        if let Ok(idx) = strtonum_(pane, 0, i32::MAX) {
            let wp = window_pane_at_index(w, idx as u32);
            (*fs).set_wp_ptr(wp);
            if !wp.is_null() {
                return 0;
            }
        }

        let wp = window_find_string(w, pane);
        (*fs).set_wp_ptr(wp);
        if !wp.is_null() {
            return 0;
        }
    }
    -1
}

pub unsafe fn cmd_find_clear_state(fs: *mut cmd_find_state, flags: cmd_find_flags) {
    // SAFETY: the caller gives a valid state.
    unsafe {
        *fs = cmd_find_state {
            flags,
            idx: -1,
            ..cmd_find_state::default()
        };
    }
}

pub unsafe fn cmd_find_empty_state(fs: *const cmd_find_state) -> i32 {
    unsafe {
        ((*fs).s.is_none() && (*fs).wl.is_none() && (*fs).w.is_none() && (*fs).wp.is_none()) as i32
    }
}

pub unsafe fn cmd_find_valid_state(fs: *const cmd_find_state) -> bool {
    unsafe {
        if (*fs).s.is_none() || (*fs).wl.is_none() || (*fs).w.is_none() || (*fs).wp.is_none() {
            return false;
        }

        let s = (*fs).s_ptr();
        let wl = (*fs).wl_ptr();
        let w = (*fs).w_ptr();
        if s.is_null() || wl.is_null() || w.is_null() {
            return false;
        }

        if !session_alive(s) {
            return false;
        }

        if !session_winlinks(s)
            .any(|wl_loop| (*wl_loop.as_ptr()).window == w && wl_loop.as_ptr() == wl)
        {
            return false;
        }

        if w != (*wl).window {
            return false;
        }

        window_has_pane(w, (*fs).wp_ptr())
    }
}

pub unsafe fn cmd_find_copy_state(dst: *mut cmd_find_state, src: *const cmd_find_state) {
    unsafe {
        (*dst).s = (*src).s;
        (*dst).wl = (*src).wl;
        (*dst).idx = (*src).idx;
        (*dst).w = (*src).w;
        (*dst).wp = (*src).wp;
    }
}

pub unsafe fn cmd_find_log_state(prefix: *const u8, fs: *const cmd_find_state) {
    unsafe {
        let s = (*fs).s_ptr();
        if !s.is_null() {
            log_debug!("{}: s=${} {}", _s(prefix), (*s).id, (*s).name);
        } else {
            log_debug!("{}: s=none", _s(prefix));
        }
        let wl = (*fs).wl_ptr();
        if !wl.is_null() {
            log_debug!("{}: wl=%u {}", _s(prefix), (*wl).idx);
        } else {
            log_debug!("{}: wl=none", _s(prefix));
        }
        let wp = (*fs).wp_ptr();
        if !wp.is_null() {
            log_debug!("{}: wp=%%{}", _s(prefix), (*wp).id);
        } else {
            log_debug!("{}: wp=none", _s(prefix));
        }
        if (*fs).idx != -1 {
            log_debug!("{}: idx={}", _s(prefix), (*fs).idx);
        } else {
            log_debug!("{}: idx=none", _s(prefix));
        }
    }
}

pub unsafe fn cmd_find_from_session(
    fs: *mut cmd_find_state,
    s: *mut session,
    flags: cmd_find_flags,
) {
    unsafe {
        cmd_find_clear_state(fs, flags);

        (*fs).set_s_ptr(s);
        let wl = (*s).curw;
        (*fs).set_wl_ptr(wl);
        let w = (*wl).window;
        (*fs).set_w_ptr(w);
        (*fs).set_wp_ptr((*w).active);

        cmd_find_log_state(c!("cmd_find_from_session"), fs);
    }
}

pub unsafe fn cmd_find_from_winlink(
    fs: *mut cmd_find_state,
    wl: *mut winlink,
    flags: cmd_find_flags,
) {
    unsafe {
        cmd_find_clear_state(fs, flags);

        (*fs).set_s_ptr((*wl).session);
        (*fs).set_wl_ptr(wl);
        (*fs).set_w_ptr((*wl).window);
        (*fs).set_wp_ptr((*(*wl).window).active);

        cmd_find_log_state(c!("cmd_find_from_winlink"), fs);
    }
}

pub unsafe fn cmd_find_from_session_window(
    fs: *mut cmd_find_state,
    s: *mut session,
    w: *mut window,
    flags: cmd_find_flags,
) -> i32 {
    unsafe {
        cmd_find_clear_state(fs, flags);

        (*fs).set_s_ptr(s);
        (*fs).set_w_ptr(w);
        if cmd_find_best_winlink_with_window(fs) != 0 {
            cmd_find_clear_state(fs, flags);
            return -1;
        }
        (*fs).set_wp_ptr((*w).active);

        cmd_find_log_state(c!("cmd_find_from_session_window"), fs);
    }
    0
}

pub unsafe fn cmd_find_from_window(
    fs: *mut cmd_find_state,
    w: *mut window,
    flags: cmd_find_flags,
) -> i32 {
    unsafe {
        cmd_find_clear_state(fs, flags);

        (*fs).set_w_ptr(w);
        if cmd_find_best_session_with_window(fs) != 0 {
            cmd_find_clear_state(fs, flags);
            return -1;
        }
        if cmd_find_best_winlink_with_window(fs) != 0 {
            cmd_find_clear_state(fs, flags);
            return -1;
        }
        (*fs).set_wp_ptr((*w).active);

        cmd_find_log_state(c!("cmd_find_from_window"), fs);
        0
    }
}

pub unsafe fn cmd_find_from_winlink_pane(
    fs: *mut cmd_find_state,
    wl: *mut winlink,
    wp: *mut window_pane,
    flags: cmd_find_flags,
) {
    unsafe {
        cmd_find_clear_state(fs, flags);

        (*fs).set_s_ptr((*wl).session);
        (*fs).set_wl_ptr(wl);
        (*fs).idx = (*wl).idx;
        (*fs).set_w_ptr((*wl).window);
        (*fs).set_wp_ptr(wp);

        cmd_find_log_state(c!("cmd_find_from_winlink_pane"), fs);
    }
}

pub unsafe fn cmd_find_from_pane(
    fs: *mut cmd_find_state,
    wp: *mut window_pane,
    flags: cmd_find_flags,
) -> i32 {
    unsafe {
        if cmd_find_from_window(fs, (*wp).window, flags) != 0 {
            return -1;
        }
        (*fs).set_wp_ptr(wp);

        cmd_find_log_state(c!("cmd_find_from_pane"), fs);
    }

    0
}

pub unsafe fn cmd_find_from_nothing(fs: *mut cmd_find_state, flags: cmd_find_flags) -> i32 {
    unsafe {
        cmd_find_clear_state(fs, flags);

        let s = cmd_find_best_session(null_mut(), 0, flags);
        (*fs).set_s_ptr(s);
        if s.is_null() {
            cmd_find_clear_state(fs, flags);
            return -1;
        }
        let wl = (*s).curw;
        (*fs).set_wl_ptr(wl);
        (*fs).idx = (*wl).idx;
        let w = (*wl).window;
        (*fs).set_w_ptr(w);
        (*fs).set_wp_ptr((*w).active);

        cmd_find_log_state(c!("cmd_find_from_nothing"), fs);
    }
    0
}

pub unsafe fn cmd_find_from_mouse(
    fs: *mut cmd_find_state,
    m: *mut mouse_event,
    flags: cmd_find_flags,
) -> i32 {
    unsafe {
        cmd_find_clear_state(fs, flags);

        if !(*m).valid {
            return -1;
        }

        let mut s = null_mut();
        let mut wl = null_mut();
        let wp = transmute_ptr(cmd_mouse_pane(m, &raw mut s, &raw mut wl));
        (*fs).set_s_ptr(s);
        (*fs).set_wl_ptr(wl);
        (*fs).set_wp_ptr(wp);
        if wp.is_null() {
            cmd_find_clear_state(fs, flags);
            return -1;
        }
        (*fs).set_w_ptr((*wl).window);

        cmd_find_log_state(c!("cmd_find_from_mouse"), fs);
    }
    0
}

pub unsafe fn cmd_find_from_client(
    fs: *mut cmd_find_state,
    c: *mut client,
    flags: cmd_find_flags,
) -> i32 {
    let __func__ = c!("cmd_find_from_client");
    unsafe {
        'unknown_pane: {
            if c.is_null() {
                return cmd_find_from_nothing(fs, flags);
            }

            if !(*c).session.is_null() {
                cmd_find_clear_state(fs, flags);

                let wp = (*(*(*(*c).session).curw).window).active;
                (*fs).set_wp_ptr(wp);
                if wp.is_null() {
                    cmd_find_from_session(fs, (*c).session, flags);
                    return 0;
                }
                (*fs).set_s_ptr((*c).session);
                let wl = (*(*c).session).curw;
                (*fs).set_wl_ptr(wl);
                (*fs).set_w_ptr((*wl).window);

                cmd_find_log_state(__func__, fs);
                return 0;
            }
            cmd_find_clear_state(fs, flags);

            let wp = cmd_find_inside_pane(c);
            if wp.is_null() {
                break 'unknown_pane;
            }

            (*fs).set_w_ptr((*wp).window);
            if cmd_find_best_session_with_window(fs) != 0 {
                break 'unknown_pane;
            }
            let wl = (*(*fs).s_ptr()).curw;
            (*fs).set_wl_ptr(wl);
            let w = (*wl).window;
            (*fs).set_w_ptr(w);
            (*fs).set_wp_ptr((*w).active);

            cmd_find_log_state(__func__, fs);
            return 0;
        }
        // unknown_pane
        cmd_find_from_nothing(fs, flags)
    }
}

pub unsafe fn cmd_find_target(
    fs: *mut cmd_find_state,
    item: *mut cmdq_item,
    target: Option<&str>,
    type_: cmd_find_type,
    mut flags: cmd_find_flags,
) -> i32 {
    let __func__ = "cmd_find_target";

    macro_rules! current {
        ($fs:expr, $current:expr, $flags:expr) => {
            cmd_find_copy_state($fs, $current);
            if $flags.intersects(cmd_find_flags::CMD_FIND_WINDOW_INDEX) {
                (*$fs).idx = -1;
            }
            found!($fs)
        };
    }

    unsafe {
        let m: *mut mouse_event;
        let mut current = cmd_find_state::default();

        let sizeof_tmp = 256;
        let mut tmp: [u8; 256] = [0; 256];

        let mut window_only = false;
        let mut pane_only = false;

        if flags.intersects(cmd_find_flags::CMD_FIND_CANFAIL) {
            flags |= cmd_find_flags::CMD_FIND_QUIET;
        }

        let s = match type_ {
            cmd_find_type::CMD_FIND_PANE => "pane",
            cmd_find_type::CMD_FIND_WINDOW => "window",
            cmd_find_type::CMD_FIND_SESSION => "session",
        };

        tmp[0] = b'\0';
        if flags.intersects(cmd_find_flags::CMD_FIND_PREFER_UNATTACHED) {
            strlcat(tmp.as_mut_ptr(), c!("PREFER_UNATTACHED,"), sizeof_tmp);
        }
        if flags.intersects(cmd_find_flags::CMD_FIND_QUIET) {
            strlcat(tmp.as_mut_ptr(), c!("QUIET,"), sizeof_tmp);
        }
        if flags.intersects(cmd_find_flags::CMD_FIND_WINDOW_INDEX) {
            strlcat(tmp.as_mut_ptr(), c!("WINDOW_INDEX,"), sizeof_tmp);
        }
        if flags.intersects(cmd_find_flags::CMD_FIND_DEFAULT_MARKED) {
            strlcat(tmp.as_mut_ptr(), c!("DEFAULT_MARKED,"), sizeof_tmp);
        }
        if flags.intersects(cmd_find_flags::CMD_FIND_EXACT_SESSION) {
            strlcat(tmp.as_mut_ptr(), c!("EXACT_SESSION,"), sizeof_tmp);
        }
        if flags.intersects(cmd_find_flags::CMD_FIND_EXACT_WINDOW) {
            strlcat(tmp.as_mut_ptr(), c!("EXACT_WINDOW,"), sizeof_tmp);
        }
        if flags.intersects(cmd_find_flags::CMD_FIND_CANFAIL) {
            strlcat(tmp.as_mut_ptr(), c!("CANFAIL,"), sizeof_tmp);
        }
        if tmp[0] != b'\0' {
            tmp[strlen(tmp.as_mut_ptr()) - 1] = b'\0';
        } else {
            strlcat(tmp.as_mut_ptr(), c!("NONE"), sizeof_tmp);
        }
        log_debug!(
            "{}: target {}, type {}, item {:p}, flags {}",
            __func__,
            target.unwrap_or("none"),
            s,
            item,
            _s(tmp.as_ptr()),
        );

        cmd_find_clear_state(fs, flags);

        if server_check_marked() && flags.intersects(cmd_find_flags::CMD_FIND_DEFAULT_MARKED) {
            current = marked_state();
            log_debug!("{}: current is marked pane", __func__);
        } else if cmd_find_valid_state(cmdq_get_current(item)) {
            current = *cmdq_get_current(item);
            log_debug!("{}: current is from queue", __func__);
        } else if cmd_find_from_client(&raw mut current, cmdq_get_client(item), flags) == 0 {
            log_debug!("{}: current is from client", __func__);
        } else {
            if !flags.intersects(cmd_find_flags::CMD_FIND_QUIET) {
                cmdq_error!(item, "no current target");
            }
            return_error!(fs, flags);
        }
        if !cmd_find_valid_state(&raw const current) {
            fatalx("invalid current find state");
        }

        // An empty or NULL target is the current.
        let Some(target) = target else {
            current!(fs, &raw const current, flags);
        };
        if target.is_empty() {
            current!(fs, &raw const current, flags);
        }

        // The current window or active pane of the client.
        const CURRENT_TARGETS: [&str; 3] = ["@", "{active}", "{current}"];
        if CURRENT_TARGETS.contains(&target) {
            let c = cmdq_get_client(item);
            if c.is_null() || (*c).session.is_null() {
                cmdq_error!(item, "no current client");
                return_error!(fs, flags);
            }
            (*fs).set_s_ptr((*c).session);
            let wl = (*(*c).session).curw;
            (*fs).set_wl_ptr(wl);
            (*fs).set_wp_ptr((*(*wl).window).active);
            (*fs).set_w_ptr((*wl).window);
            found!(fs);
        }

        // Mouse target is a plain = or {mouse}.
        if target == "=" || target == "{mouse}" {
            m = &raw mut (*cmdq_get_event(item)).m;
            match type_ {
                cmd_find_type::CMD_FIND_PANE => {
                    let mut s = (*fs).s_ptr();
                    let mut wl = (*fs).wl_ptr();
                    let wp = transmute_ptr(cmd_mouse_pane(m, &raw mut s, &raw mut wl));
                    (*fs).set_s_ptr(s);
                    (*fs).set_wl_ptr(wl);
                    (*fs).set_wp_ptr(wp);
                    if !wp.is_null() {
                        (*fs).set_w_ptr((*wl).window);
                    } else {
                        // FALLTHROUGH; copied from below
                        let mut s = (*fs).s_ptr();
                        let mut wl: *mut winlink = transmute_ptr(cmd_mouse_window(m, &raw mut s));
                        (*fs).set_s_ptr(s);
                        if wl.is_null() && !s.is_null() {
                            wl = (*s).curw;
                        }
                        (*fs).set_wl_ptr(wl);
                        if !wl.is_null() {
                            let w = (*wl).window;
                            (*fs).set_w_ptr(w);
                            (*fs).set_wp_ptr((*w).active);
                        }
                    }
                }
                cmd_find_type::CMD_FIND_WINDOW | cmd_find_type::CMD_FIND_SESSION => {
                    let mut s = (*fs).s_ptr();
                    let mut wl: *mut winlink = transmute_ptr(cmd_mouse_window(m, &raw mut s));
                    (*fs).set_s_ptr(s);
                    if wl.is_null() && !s.is_null() {
                        wl = (*s).curw;
                    }
                    (*fs).set_wl_ptr(wl);
                    if !wl.is_null() {
                        let w = (*wl).window;
                        (*fs).set_w_ptr(w);
                        (*fs).set_wp_ptr((*w).active);
                    }
                }
            }
            if (*fs).wp.is_none() {
                if !flags.intersects(cmd_find_flags::CMD_FIND_QUIET) {
                    cmdq_error!(item, "no mouse target");
                }
                return_error!(fs, flags);
            }
            found!(fs);
        }

        #[expect(
            clippy::literal_string_with_formatting_args,
            reason = "{marked} is the name of a target, not a format"
        )]
        if target == "~" || target == "{marked}" {
            if !server_check_marked() {
                if !flags.intersects(cmd_find_flags::CMD_FIND_QUIET) {
                    cmdq_error!(item, "no marked target");
                }
                return_error!(fs, flags);
            }
            let marked = marked_state();
            cmd_find_copy_state(fs, &raw const marked);
            found!(fs);
        }

        let copy = target; // No need to make copy due to rust slice
        let colon = copy.find(':');
        let period = if let Some(colon) = colon {
            copy[colon + 1..].find('.').map(|i| colon + 1 + i)
        } else {
            copy.find('.')
        };

        let mut session: Option<&str> = None;
        let mut window: Option<&str> = None;
        let mut pane: Option<&str> = None;
        match (colon, period) {
            (Some(colon), Some(period)) => {
                session = Some(&copy[..colon]);
                window = Some(&copy[colon + 1..period]);
                window_only = true;
                pane = Some(&copy[period + 1..]);
                pane_only = true;
            }
            (Some(colon), None) => {
                session = Some(&copy[..colon]);
                window = Some(&copy[colon + 1..]);
                window_only = true;
            }
            (None, Some(period)) => {
                window = Some(&copy[..period]);
                pane = Some(&copy[period + 1..]);
                pane_only = true;
            }
            (None, None) => match copy.chars().next() {
                Some('$') => session = Some(copy),
                Some('@') => window = Some(copy),
                Some('%') => pane = Some(copy),
                _ => match type_ {
                    cmd_find_type::CMD_FIND_SESSION => session = Some(copy),
                    cmd_find_type::CMD_FIND_WINDOW => window = Some(copy),
                    cmd_find_type::CMD_FIND_PANE => pane = Some(copy),
                },
            },
        }

        if session.is_some_and(|s| s.starts_with('=')) {
            session = session.map(|s| &s[1..]);
            (*fs).flags |= cmd_find_flags::CMD_FIND_EXACT_SESSION;
        }
        if window.is_some_and(|w| w.starts_with('=')) {
            window = window.map(|w| &w[1..]);
            (*fs).flags |= cmd_find_flags::CMD_FIND_EXACT_WINDOW;
        }

        if session.is_some_and(str::is_empty) {
            session = None;
        }
        if window.is_some_and(str::is_empty) {
            window = None;
        }
        if pane.is_some_and(str::is_empty) {
            pane = None;
        }

        if session.is_some() {
            session = Some(cmd_find_map_table(
                &CMD_FIND_SESSION_TABLE,
                session.unwrap(),
            ));
        }
        if window.is_some() {
            window = Some(cmd_find_map_table(&CMD_FIND_WINDOW_TABLE, window.unwrap()));
        }
        if pane.is_some() {
            pane = Some(cmd_find_map_table(&CMD_FIND_PANE_TABLE, pane.unwrap()));
        }

        if session.is_some() || window.is_some() || pane.is_some() {
            log_debug!(
                "{}: target {} is {}{}{}{}{}{}",
                __func__,
                target,
                if session.is_none() { "" } else { "session " },
                session.unwrap_or_default(),
                if window.is_none() { "" } else { "window " },
                window.unwrap_or_default(),
                if pane.is_none() { "" } else { "pane " },
                pane.unwrap_or_default(),
            );
        }

        if pane.is_some() && flags.intersects(cmd_find_flags::CMD_FIND_WINDOW_INDEX) {
            if !flags.intersects(cmd_find_flags::CMD_FIND_QUIET) {
                cmdq_error!(item, "can't specify pane here");
            }
            return_error!(fs, flags);
        }

        if let Some(session) = session {
            if cmd_find_get_session(fs, session) != 0 {
                no_session!(item, session, fs, flags);
            }

            match (window, pane) {
                (None, None) => {
                    let wl = (*(*fs).s_ptr()).curw;
                    (*fs).set_wl_ptr(wl);
                    (*fs).idx = -1;
                    let w = (*wl).window;
                    (*fs).set_w_ptr(w);
                    (*fs).set_wp_ptr((*w).active);
                    found!(fs);
                }
                (Some(window), None) => {
                    if cmd_find_get_window_with_session(fs, window) != 0 {
                        no_window!(item, window, fs, flags);
                    }
                    if (*fs).wl.is_some() {
                        (*fs).set_wp_ptr((*(*(*fs).wl_ptr()).window).active);
                    }
                    found!(fs);
                }
                (None, Some(pane)) => {
                    if cmd_find_get_pane_with_session(fs, pane) != 0 {
                        no_pane!(item, pane, fs, flags);
                    }
                    found!(fs);
                }
                (Some(window), Some(pane)) => {
                    if cmd_find_get_window_with_session(fs, window) != 0 {
                        no_window!(item, window, fs, flags);
                    }
                    if cmd_find_get_pane_with_window(fs, pane) != 0 {
                        no_pane!(item, pane, fs, flags);
                    }
                    found!(fs);
                }
            }
        }

        match (window, pane) {
            (Some(window), Some(pane)) => {
                if cmd_find_get_window(fs, &current, window, window_only) != 0 {
                    no_window!(item, window, fs, flags);
                }
                if cmd_find_get_pane_with_window(fs, pane) != 0 {
                    no_pane!(item, pane, fs, flags);
                }
                found!(fs);
            }
            (Some(window), None) => {
                if cmd_find_get_window(fs, &current, window, window_only) != 0 {
                    no_window!(item, window, fs, flags);
                }
                if (*fs).wl.is_some() {
                    (*fs).set_wp_ptr((*(*(*fs).wl_ptr()).window).active);
                }
                found!(fs);
            }
            (None, Some(pane)) => {
                if cmd_find_get_pane(fs, &current, pane, pane_only) != 0 {
                    no_pane!(item, pane, fs, flags);
                }
                found!(fs);
            }
            (None, None) => {
                current!(fs, &raw const current, flags);
            }
        }

        macro_rules! found {
            ($fs:expr) => {
                cmd_find_log_state(c!("cmd_find_target"), $fs);
                return 0;
            };
        }
        use found;

        macro_rules! no_pane {
            ($item:expr, $pane:expr, $fs:expr, $flags:expr) => {
                if !$flags.intersects(cmd_find_flags::CMD_FIND_QUIET) {
                    cmdq_error!($item, "can't find pane: {}", $pane);
                }
                return_error!($fs, $flags);
            };
        }
        use no_pane;

        macro_rules! no_session {
            ($item:expr, $session:expr, $fs:expr, $flags:expr) => {
                if !$flags.intersects(cmd_find_flags::CMD_FIND_QUIET) {
                    cmdq_error!($item, "can't find session: {}", $session);
                }
                return_error!($fs, $flags);
            };
        }
        use no_session;

        macro_rules! no_window {
            ($item:expr, $window:expr, $fs:expr, $flags:expr) => {
                if !$flags.intersects(cmd_find_flags::CMD_FIND_QUIET) {
                    cmdq_error!($item, "can't find window: {}", $window);
                }
                return_error!($fs, $flags);
            };
        }
        use no_window;

        macro_rules! return_error {
            ($fs:expr, $flags:expr) => {
                log_debug!("cmd_find_target: error");

                if $flags.intersects(cmd_find_flags::CMD_FIND_CANFAIL) {
                    return 0;
                } else {
                    return -1;
                }
            };
        }
        use return_error;
    }
}
pub unsafe fn cmd_find_current_client(item: *mut cmdq_item, quiet: i32) -> *mut client {
    let __func__ = "cmd_find_current_client";
    unsafe {
        let mut c: *mut client = null_mut();
        let wp;
        let mut fs = cmd_find_state::default();

        if !item.is_null() {
            c = cmdq_get_client(item);
        }
        if !c.is_null() && !(*c).session.is_null() {
            return c;
        }

        let mut found: *mut client = null_mut();
        if !c.is_null()
            && ({
                wp = cmd_find_inside_pane(c);
                !wp.is_null()
            })
        {
            cmd_find_clear_state(&raw mut fs, cmd_find_flags::CMD_FIND_QUIET);
            fs.set_w_ptr((*wp).window);
            if cmd_find_best_session_with_window(&raw mut fs) == 0 {
                found = cmd_find_best_client(fs.s_ptr());
            }
        } else {
            let s = cmd_find_best_session(null_mut(), 0, cmd_find_flags::CMD_FIND_QUIET);
            if !s.is_null() {
                found = cmd_find_best_client(s);
            }
        }
        if found.is_null() && !item.is_null() && quiet == 0 {
            cmdq_error!(item, "no current client");
        }
        log_debug!("{}: no target, return {:p}", __func__, found);
        found
    }
}

pub unsafe fn cmd_find_client(
    item: *mut cmdq_item,
    target: Option<&str>,
    quiet: i32,
) -> *mut client {
    let __func__ = "cmd_find_client";
    unsafe {
        // struct client *c;
        // char *copy;
        // size_t size;

        // A NULL argument means the current client.
        let Some(target) = target else {
            return cmd_find_current_client(item, quiet);
        };

        // Trim a single trailing colon if any.
        let copy = target.strip_suffix(':').unwrap_or(target);

        // Check name and path of each client.
        let c: *mut client = all_clients()
            .map(NonNull::as_ptr)
            .find(|&c| {
                if (*c).session.is_null() {
                    return false;
                }
                if streq_((*c).name, copy) {
                    return true;
                }

                if *(*c).ttyname == b'\0' {
                    return false;
                }
                if streq_((*c).ttyname, copy) {
                    return true;
                }
                if libc::strncmp((*c).ttyname, _PATH_DEV, SIZEOF_PATH_DEV - 1) != 0 {
                    return false;
                }
                streq_((*c).ttyname.add(SIZEOF_PATH_DEV - 1), copy)
            })
            .unwrap_or(null_mut());

        if c.is_null() && quiet == 0 {
            cmdq_error!(item, "can't find client: {}", copy);
        }

        log_debug!("{}: target {}, return {:p}", __func__, target, c);
        c
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Some structs that hold a state are made from zero bytes (`xcalloc`): such a state has to
    /// be the empty state.
    #[test]
    fn zeroed_state_is_empty() {
        // SAFETY: the fields are integers and `Option` of integer IDs. The test checks that the
        // zero bytes are a valid value.
        let fs: cmd_find_state = unsafe { zeroed() };
        // SAFETY: `fs` is a valid state.
        assert_eq!(unsafe { cmd_find_empty_state(&raw const fs) }, 1);
        assert_eq!(fs.idx, 0);
        assert!(fs.flags.is_empty());
    }

    /// A state with no object is not valid, and clearing keeps the flags and sets no index.
    #[test]
    fn cleared_state() {
        let mut fs = cmd_find_state::default();
        // SAFETY: `fs` is a valid state.
        unsafe { cmd_find_clear_state(&raw mut fs, cmd_find_flags::CMD_FIND_QUIET) };
        assert!(fs.flags == cmd_find_flags::CMD_FIND_QUIET);
        assert_eq!(fs.idx, -1);
        // SAFETY: `fs` is a valid state.
        assert!(!unsafe { cmd_find_valid_state(&raw const fs) });
    }
}
