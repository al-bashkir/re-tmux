// Copyright (c) 2009 Nicholas Marriott <nicholas.marriott@gmail.com>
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
use crate::compat::queue::{tailq_first, tailq_next, tailq_prev};
use crate::options_::*;
use crate::*;

pub static CMD_SELECT_PANE_ENTRY: cmd_entry = cmd_entry {
    name: "select-pane",
    alias: Some("selectp"),

    args: args_parse::new("DdegLlMmP:RT:t:UZ", 0, 0, None), // -P and -g deprecated
    usage: "[-DdeLlMmRUZ] [-T title] [-t target-pane]",

    target: cmd_entry_flag::new(b't', cmd_find_type::CMD_FIND_PANE, cmd_find_flags::empty()),

    flags: cmd_flag::empty(),
    exec: cmd_select_pane_exec,
    source: cmd_entry_flag::zeroed(),
};

pub static CMD_LAST_PANE_ENTRY: cmd_entry = cmd_entry {
    name: "last-pane",
    alias: Some("lastp"),

    args: args_parse::new("det:Z", 0, 0, None),
    usage: "[-deZ] [-t target-window]",

    target: cmd_entry_flag::new(
        b't',
        cmd_find_type::CMD_FIND_WINDOW,
        cmd_find_flags::empty(),
    ),

    flags: cmd_flag::empty(),
    exec: cmd_select_pane_exec,
    source: cmd_entry_flag::zeroed(),
};

pub unsafe fn cmd_select_pane_redraw(w: *mut window) {
    unsafe {
        // Redraw entire window if it is bigger than the client (the
        // offset may change), otherwise just draw borders.

        for c in all_clients().map(NonNull::as_ptr) {
            if (*c).session.is_null() || ((*c).flags.intersects(client_flag::CONTROL)) {
                continue;
            }
            if (*(*(*c).session).curw).window == w && tty_window_bigger(&raw mut (*c).tty) {
                server_redraw_client(c);
            } else {
                if (*(*(*c).session).curw).window == w {
                    (*c).flags |= client_flag::REDRAWBORDERS;
                }
                if session_has((*c).session, w) {
                    (*c).flags |= client_flag::REDRAWSTATUS;
                }
            }
        }
    }
}

/// select-pane -m or -M: change the marked pane and fire the event with the pane that is marked
/// now (if there is one) and the pane that was marked before.
unsafe fn cmd_select_pane_marked_pane(self_: *mut cmd, item: *mut cmdq_item) -> cmd_retval {
    unsafe {
        let args = cmd_get_args(self_);
        let target = cmdq_get_target(item);
        let wl = (*target).wl;
        let wp = (*target).wp;
        let s = (*target).s;
        let mut lwp = null_mut();

        if args_has(args, 'm') && !window_pane_is_visible(wp) {
            return cmd_retval::CMD_RETURN_NORMAL;
        }
        if server_check_marked() {
            lwp = MARKED_PANE.wp;
        }

        if args_has(args, 'M') || server_is_marked(s, wl, wp) {
            server_clear_marked();
        } else {
            server_set_marked(s, wl, wp);
        }
        let mwp = MARKED_PANE.wp;

        let mut ep = event_payload_create();
        let mut fs: cmd_find_state = zeroed();
        if !mwp.is_null() {
            cmd_find_from_pane(&raw mut fs, mwp, cmd_find_flags::empty());
        } else if !lwp.is_null() {
            cmd_find_from_pane(&raw mut fs, lwp, cmd_find_flags::empty());
        } else {
            cmd_find_from_pane(&raw mut fs, wp, cmd_find_flags::empty());
        }
        event_payload_set_target(&mut ep, &raw const fs);
        if !mwp.is_null() {
            event_payload_set_pane(&mut ep, "pane", mwp);
            event_payload_set_pane(&mut ep, "new_pane", mwp);
            event_payload_set_window(&mut ep, "window", (*mwp).window);
        } else if !lwp.is_null() {
            event_payload_set_pane(&mut ep, "pane", lwp);
            event_payload_set_window(&mut ep, "window", (*lwp).window);
        } else {
            event_payload_set_pane(&mut ep, "pane", wp);
            event_payload_set_window(&mut ep, "window", (*wp).window);
        }
        if !lwp.is_null() {
            event_payload_set_pane(&mut ep, "old_pane", lwp);
        }
        event_payload_set_int(&mut ep, "marked", !mwp.is_null() as i32);
        events_fire("marked-pane-changed", ep);

        if !lwp.is_null() {
            (*lwp).flags |= window_pane_flags::PANE_REDRAW
                | window_pane_flags::PANE_STYLECHANGED
                | window_pane_flags::PANE_THEMECHANGED;
            server_redraw_window_borders((*lwp).window);
            server_status_window((*lwp).window);
        }
        if !mwp.is_null() {
            (*mwp).flags |= window_pane_flags::PANE_REDRAW
                | window_pane_flags::PANE_STYLECHANGED
                | window_pane_flags::PANE_THEMECHANGED;
            server_redraw_window_borders((*mwp).window);
            server_status_window((*mwp).window);
        }
        if window_pane_is_floating(wp) {
            window_redraw_active_switch((*wp).window, wp);
            window_set_active_pane((*wp).window, wp, 1);
        }
    }
    cmd_retval::CMD_RETURN_NORMAL
}

pub unsafe fn cmd_select_pane_exec(self_: *mut cmd, item: *mut cmdq_item) -> cmd_retval {
    unsafe {
        let args = cmd_get_args(self_);
        let entry = cmd_get_entry(self_);
        let current = cmdq_get_current(item);
        let target = cmdq_get_target(item);
        let wl = (*target).wl;
        let w = (*wl).window;
        let s = (*target).s;
        let mut wp = (*target).wp;
        let oo = (*wp).options_ptr();
        let zflag = args_has(args, 'Z');

        let mut lastwp: *mut window_pane;

        if std::ptr::eq(entry, &CMD_LAST_PANE_ENTRY) || args_has(args, 'l') {
            // Check for no last pane found in case the other pane was
            // spawned without being visited (for example split-window -d).
            lastwp = tailq_first(&raw mut (*w).last_panes);
            if lastwp.is_null() && window_count_panes(w, true) == 2 {
                lastwp = tailq_prev::<_, _, discr_entry>((*w).active);
                if lastwp.is_null() {
                    lastwp = tailq_next::<_, _, discr_entry>((*w).active);
                }
            }
            if lastwp.is_null() {
                cmdq_error!(item, "no last pane");
                return cmd_retval::CMD_RETURN_ERROR;
            }
            if args_has(args, 'e') {
                (*lastwp).flags &= !window_pane_flags::PANE_INPUTOFF;
                server_redraw_window_borders((*lastwp).window);
                server_status_window((*lastwp).window);
            } else if args_has(args, 'd') {
                (*lastwp).flags |= window_pane_flags::PANE_INPUTOFF;
                server_redraw_window_borders((*lastwp).window);
                server_status_window((*lastwp).window);
            } else {
                let visible = if !(*w).modal.is_null() && lastwp != (*w).modal {
                    true
                } else {
                    window_pane_is_visible(lastwp)
                };
                if !visible && window_push_zoom(w, false, zflag) {
                    server_redraw_window(w);
                }
                window_redraw_active_switch(w, lastwp);
                if window_set_active_pane(w, lastwp, 1) != 0 {
                    cmd_find_from_winlink(current, wl, cmd_find_flags::empty());
                    cmd_select_pane_redraw(w);
                }
                if !visible && window_pop_zoom(w) {
                    server_redraw_window(w);
                }
            }
            return cmd_retval::CMD_RETURN_NORMAL;
        }

        if args_has(args, 'm') || args_has(args, 'M') {
            return cmd_select_pane_marked_pane(self_, item);
        }

        let style = args_get(args, b'P');
        if !style.is_null() {
            let o = options_set_string!(oo, "window-style", false, "{}", _s(style));
            if o.is_null() {
                cmdq_error!(item, "bad style: {}", _s(style));
                return cmd_retval::CMD_RETURN_ERROR;
            }
            options_set_string!(oo, "window-active-style", false, "{}", _s(style),);
            (*wp).flags |= window_pane_flags::PANE_REDRAW
                | window_pane_flags::PANE_STYLECHANGED
                | window_pane_flags::PANE_THEMECHANGED;
        }
        if args_has(args, 'g') {
            cmdq_print!(item, "{}", _s(options_get_string_(oo, "window-style")),);
            return cmd_retval::CMD_RETURN_NORMAL;
        }

        if args_has(args, 'L') {
            window_push_zoom(w, false, true);
            wp = window_pane_find_left(wp);
            window_pop_zoom(w);
        } else if args_has(args, 'R') {
            window_push_zoom(w, false, true);
            wp = window_pane_find_right(wp);
            window_pop_zoom(w);
        } else if args_has(args, 'U') {
            window_push_zoom(w, false, true);
            wp = window_pane_find_up(wp);
            window_pop_zoom(w);
        } else if args_has(args, 'D') {
            window_push_zoom(w, false, true);
            wp = window_pane_find_down(wp);
            window_pop_zoom(w);
        }
        if wp.is_null() {
            return cmd_retval::CMD_RETURN_NORMAL;
        }

        if args_has(args, 'e') {
            (*wp).flags &= !window_pane_flags::PANE_INPUTOFF;
            server_redraw_window_borders((*wp).window);
            server_status_window((*wp).window);
            return cmd_retval::CMD_RETURN_NORMAL;
        }
        if args_has(args, 'd') {
            (*wp).flags |= window_pane_flags::PANE_INPUTOFF;
            server_redraw_window_borders((*wp).window);
            server_status_window((*wp).window);
            return cmd_retval::CMD_RETURN_NORMAL;
        }

        if args_has(args, 'T') {
            let title = format_single_from_target(item, args_get_(args, 'T'));
            if screen_set_title(
                &mut (*wp).base,
                CStr::from_ptr(title.cast()).to_bytes(),
                false,
            ) {
                input_fire_pane_title_changed(wp, title);
                server_redraw_window_borders((*wp).window);
                server_status_window((*wp).window);
            }
            free_(title);
            return cmd_retval::CMD_RETURN_NORMAL;
        }

        if wp == (*w).active {
            return cmd_retval::CMD_RETURN_NORMAL;
        }
        let visible = if !(*w).modal.is_null() && wp != (*w).modal {
            true
        } else {
            window_pane_is_visible(wp)
        };
        if !visible && window_push_zoom(w, false, zflag) {
            server_redraw_window(w);
        }
        window_redraw_active_switch(w, wp);
        if window_set_active_pane(w, wp, 1) != 0 {
            cmd_find_from_winlink_pane(current, wl, wp, cmd_find_flags::empty());
        }
        cmdq_insert_hook!(s, item, current, "after-select-pane");
        cmd_select_pane_redraw(w);
        if !visible && window_pop_zoom(w) {
            server_redraw_window(w);
        }

        cmd_retval::CMD_RETURN_NORMAL
    }
}
