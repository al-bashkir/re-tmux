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
#![forbid(unsafe_code)]

use crate::*;

pub static CMD_SELECT_PANE_ENTRY: cmd_entry = cmd_entry {
    name: "select-pane",
    alias: Some("selectp"),

    args: args_parse::new("DdegLlMmnP:RT:t:UZ", 0, 0, None), // -P and -g deprecated
    usage: "[-DdeLlMmnRUZ] [-T title] [-t target-pane]",

    target: cmd_entry_flag::new(b't', cmd_find_type::CMD_FIND_PANE, cmd_find_flags::empty()),

    flags: cmd_flag::empty(),
    exec: CmdExec::Safe(cmd_select_pane_exec),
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
    exec: CmdExec::Safe(cmd_select_pane_exec),
    source: cmd_entry_flag::zeroed(),
};

fn cmd_select_pane_redraw(w: WindowId) {
    // Redraw entire window if it is bigger than the client (the
    // offset may change), otherwise just draw borders.

    for c in all_client_ids() {
        // The client has a session and is not a control client: does it show the window as its
        // current window, and is the window bigger than its terminal?
        let seen = with_state(|st| {
            st.clients
                .with(c, |cl| {
                    let s = client_session_id(cl)?;
                    if cl.flags.intersects(client_flag::CONTROL) {
                        return None;
                    }
                    let shows = client_shows_window(st, cl, w);
                    let bigger = shows
                        && st
                            .windows
                            .with_any(w, |win| {
                                cl.tty.sx.wrapping_sub(status_window_taken(cl)) < win.sx
                                    || cl.tty.sy.wrapping_sub(status_line_size_in(st, cl)) < win.sy
                            })
                            .unwrap_or(false);
                    Some((s, shows, bigger))
                })
                .flatten()
        });
        let Some((s, shows, bigger)) = seen else {
            continue;
        };

        if shows && bigger {
            server_redraw_client_id(c);
        } else {
            if shows {
                with_state(|st| {
                    st.clients
                        .with_mut(c, |c| c.flags |= client_flag::REDRAWBORDERS)
                });
            }
            if session_has_window(s, w) {
                server_status_client_id(c);
            }
        }
    }
}

/// Turn the input of a pane off or on, and redraw its borders and the status.
fn cmd_select_pane_input(wp: PaneId, off: bool) {
    if off {
        window_pane_set_flags_id(wp, window_pane_flags::PANE_INPUTOFF);
    } else {
        window_pane_clear_flags_id(wp, window_pane_flags::PANE_INPUTOFF);
    }
    if let Some(w) = pane_window_id(wp) {
        server_redraw_window_borders_id(w);
        server_status_window_id(w);
    }
}

/// Redraw a pane that is marked or was marked, with its borders and the status.
fn cmd_select_pane_redraw_marked(wp: PaneId) {
    window_pane_set_flags_id(
        wp,
        window_pane_flags::PANE_REDRAW
            | window_pane_flags::PANE_STYLECHANGED
            | window_pane_flags::PANE_THEMECHANGED,
    );
    if let Some(w) = pane_window_id(wp) {
        server_redraw_window_borders_id(w);
        server_status_window_id(w);
    }
}

/// select-pane -m or -M: change the marked pane and fire the event with the pane that is marked
/// now (if there is one) and the pane that was marked before.
fn cmd_select_pane_marked_pane(self_: &cmd, s: SessionId, wl: WinlinkId, wp: PaneId) -> cmd_retval {
    let args = &self_.args;

    if args.has(b'm') && !window_pane_is_visible_id(wp) {
        return cmd_retval::CMD_RETURN_NORMAL;
    }
    let marked = marked_state();
    let lwp = marked.is_valid().then_some(marked.wp).flatten();

    let is_marked =
        marked.s == Some(s) && marked.wl == Some(wl) && marked.wp == Some(wp) && marked.is_valid();
    if args.has(b'M') || is_marked {
        set_marked_state(cmd_find_state {
            idx: -1,
            ..cmd_find_state::default()
        });
    } else {
        set_marked_state(cmd_find_state {
            idx: -1,
            s: Some(s),
            wl: Some(wl),
            w: winlink_window(wl),
            wp: Some(wp),
            ..cmd_find_state::default()
        });
    }
    // The pane that is marked now (the state is not checked here, as in C).
    let mwp = marked_state().wp.filter(|&p| pane_exists_any(p));

    let mut ep = event_payload_create();
    let fs_pane = mwp.or(lwp).unwrap_or(wp);
    let fs = cmd_find_state::from_pane(fs_pane, cmd_find_flags::empty())
        .unwrap_or_else(|| cmd_find_state::cleared(cmd_find_flags::empty()));
    event_payload_set_target(&mut ep, &fs);
    if let Some(mwp) = mwp {
        event_payload_set_pane_id(&mut ep, "pane", mwp);
        event_payload_set_pane_id(&mut ep, "new_pane", mwp);
        if let Some(w) = pane_window_id(mwp) {
            event_payload_set_window_id(&mut ep, "window", w);
        }
    } else {
        let pane = lwp.unwrap_or(wp);
        event_payload_set_pane_id(&mut ep, "pane", pane);
        if let Some(w) = pane_window_id(pane) {
            event_payload_set_window_id(&mut ep, "window", w);
        }
    }
    if let Some(lwp) = lwp {
        event_payload_set_pane_id(&mut ep, "old_pane", lwp);
    }
    event_payload_set_int(&mut ep, "marked", i32::from(mwp.is_some()));
    events_fire("marked-pane-changed", ep);

    for pane in [lwp, mwp].into_iter().flatten() {
        cmd_select_pane_redraw_marked(pane);
    }
    if layout_pane_is_floating(wp)
        && let Some(w) = pane_window_id(wp)
    {
        window_redraw_active_switch_id(w, wp);
        window_set_active_pane_id(w, wp, true);
    }
    cmd_retval::CMD_RETURN_NORMAL
}

/// Make the pane the active pane of its window, with the zoom rules of select-pane.
fn cmd_select_pane_activate(item: CmdqItemId, wl: WinlinkId, w: WindowId, wp: PaneId, zflag: bool) {
    let modal = window_modal_id(w);
    let visible = if modal.is_some() && Some(wp) != modal {
        true
    } else {
        window_pane_is_visible_id(wp)
    };
    if !visible && window_push_zoom_id(w, false, zflag) {
        server_redraw_window_id(w);
    }
    window_redraw_active_switch_id(w, wp);
    if window_set_active_pane_id(w, wp, true) {
        cmdq_set_current_id(
            item,
            cmd_find_state::from_winlink_pane(wl, wp, cmd_find_flags::empty()),
        );
    }
    let current = cmdq_get_current_id(item);
    cmdq_insert_hook_id(item, Some(&current), format_args!("after-select-pane"));
    cmd_select_pane_redraw(w);
    if !visible && window_pop_zoom_id(w) {
        server_redraw_window_id(w);
    }
}

fn cmd_select_pane_exec(self_: &cmd, item: CmdqItemId) -> cmd_retval {
    let args = &self_.args;
    let target = cmdq_get_target_id(item);
    let (Some(s), Some(wl), Some(target_wp)) = (target.s, target.wl, target.wp) else {
        return cmd_retval::CMD_RETURN_NORMAL;
    };
    let Some(w) = winlink_window(wl) else {
        return cmd_retval::CMD_RETURN_NORMAL;
    };
    let zflag = args.has(b'Z');

    if std::ptr::eq(self_.entry, &raw const CMD_LAST_PANE_ENTRY) || args.has(b'l') {
        // Check for no last pane found in case the other pane was
        // spawned without being visited (for example split-window -d).
        let mut lastwp = pane_list_first(w, PaneList::LastPanes).map(|i| i.id);
        if lastwp.is_none() && window_count_panes_id(w, true) == 2 {
            let active = window_active_id(w);
            lastwp = active
                .and_then(|a| pane_list_neighbour(w, PaneList::Panes, a, false))
                .or_else(|| active.and_then(|a| pane_list_neighbour(w, PaneList::Panes, a, true)))
                .map(|i| i.id);
        }
        let Some(lastwp) = lastwp else {
            cmdq_error_id!(item, "no last pane");
            return cmd_retval::CMD_RETURN_ERROR;
        };
        if args.has(b'e') {
            cmd_select_pane_input(lastwp, false);
        } else if args.has(b'd') {
            cmd_select_pane_input(lastwp, true);
        } else {
            let modal = window_modal_id(w);
            let visible = if modal.is_some() && Some(lastwp) != modal {
                true
            } else {
                window_pane_is_visible_id(lastwp)
            };
            if !visible && window_push_zoom_id(w, false, zflag) {
                server_redraw_window_id(w);
            }
            window_redraw_active_switch_id(w, lastwp);
            if window_set_active_pane_id(w, lastwp, true) {
                cmdq_set_current_id(
                    item,
                    cmd_find_state::from_winlink(wl, cmd_find_flags::empty()),
                );
                cmd_select_pane_redraw(w);
            }
            if !visible && window_pop_zoom_id(w) {
                server_redraw_window_id(w);
            }
        }
        return cmd_retval::CMD_RETURN_NORMAL;
    }

    if args.has(b'm') || args.has(b'M') {
        return cmd_select_pane_marked_pane(self_, s, wl, target_wp);
    }

    if let Some(style) = args.flag_values(b'P').last().and_then(args_value::as_bytes) {
        if !window_pane_set_string_option_id(target_wp, "window-style", style) {
            cmdq_error_bytes_id(item, &[b"bad style: ", style].concat());
            return cmd_retval::CMD_RETURN_ERROR;
        }
        window_pane_set_string_option_id(target_wp, "window-active-style", style);
        window_pane_set_flags_id(
            target_wp,
            window_pane_flags::PANE_REDRAW
                | window_pane_flags::PANE_STYLECHANGED
                | window_pane_flags::PANE_THEMECHANGED,
        );
    }
    if args.has(b'g') {
        let style = window_pane_string_option_id(target_wp, "window-style").unwrap_or_default();
        cmdq_print_bytes_id(item, &style);
        return cmd_retval::CMD_RETURN_NORMAL;
    }

    let mut wp = Some(target_wp);
    if args.has(b'L') {
        window_push_zoom_id(w, false, true);
        wp = wp.and_then(window_pane_find_left_id);
        window_pop_zoom_id(w);
    } else if args.has(b'R') {
        window_push_zoom_id(w, false, true);
        wp = wp.and_then(window_pane_find_right_id);
        window_pop_zoom_id(w);
    } else if args.has(b'U') {
        window_push_zoom_id(w, false, true);
        wp = wp.and_then(window_pane_find_up_id);
        window_pop_zoom_id(w);
    } else if args.has(b'D') {
        window_push_zoom_id(w, false, true);
        wp = wp.and_then(window_pane_find_down_id);
        window_pop_zoom_id(w);
    }
    let Some(wp) = wp else {
        return cmd_retval::CMD_RETURN_NORMAL;
    };

    if args.has(b'e') {
        cmd_select_pane_input(wp, false);
        return cmd_retval::CMD_RETURN_NORMAL;
    }
    if args.has(b'd') {
        cmd_select_pane_input(wp, true);
        return cmd_retval::CMD_RETURN_NORMAL;
    }

    if let Some(template) = args.flag_values(b'T').last().and_then(args_value::as_bytes) {
        let title = if args.has(b'n') {
            template.to_vec()
        } else {
            format_single_from_target_bytes(item, template)
        };
        if window_pane_set_title_id(wp, &title) {
            window_pane_fire_title_changed_id(wp, &title);
            // Not for each pane-title-changed event: a program can set many titles in a second.
            persist_dirty();
            if let Some(w) = pane_window_id(wp) {
                server_redraw_window_borders_id(w);
                server_status_window_id(w);
            }
        }
        return cmd_retval::CMD_RETURN_NORMAL;
    }

    if window_active_id(w) == Some(wp) {
        return cmd_retval::CMD_RETURN_NORMAL;
    }
    cmd_select_pane_activate(item, wl, w, wp, zflag);

    cmd_retval::CMD_RETURN_NORMAL
}
