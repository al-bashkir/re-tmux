// Copyright (c) 2011 George Nachman <tmux@georgester.com>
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
use crate::cmd_resize_pane::cmd_resize_pane_mouse_position;
use crate::options_::options_set_parent;
use crate::*;

pub static CMD_JOIN_PANE_ENTRY: cmd_entry = cmd_entry {
    name: "join-pane",
    alias: Some("joinp"),

    args: args_parse::new("bdfhvp:l:s:t:", 0, 0, None),
    usage: "[-bdfhv] [-l size] [-s src-pane] [-t dst-pane]",

    source: cmd_entry_flag::new(
        b's',
        cmd_find_type::CMD_FIND_PANE,
        cmd_find_flags::CMD_FIND_DEFAULT_MARKED,
    ),
    target: cmd_entry_flag::new(b't', cmd_find_type::CMD_FIND_PANE, cmd_find_flags::empty()),

    flags: cmd_flag::empty(),
    exec: CmdExec::Raw(cmd_join_pane_exec),
};

pub static CMD_MOVE_PANE_ENTRY: cmd_entry = cmd_entry {
    name: "move-pane",
    alias: Some("movep"),

    args: args_parse::new("bdD::fhMvl:L::P:R::s:t:U::X:Y:z:", 0, 0, None),
    usage: "[-bdfhMv] [-D lines] [-l size] [-L columns] [-P position] [-R columns] [-s src-pane] [-t dst-pane] [-U lines] [-X x-position] [-Y y-position] [-z z-index]",

    source: cmd_entry_flag::new(
        b's',
        cmd_find_type::CMD_FIND_PANE,
        cmd_find_flags::CMD_FIND_DEFAULT_MARKED,
    ),
    target: cmd_entry_flag::new(b't', cmd_find_type::CMD_FIND_PANE, cmd_find_flags::empty()),

    flags: cmd_flag::empty(),
    exec: CmdExec::Raw(cmd_join_pane_exec),
};

/// The first pane in the Z order that is not floating (a hidden floating pane is floating), or null.
unsafe fn cmd_join_pane_first_tiled(w: *mut window) -> *mut window_pane {
    unsafe {
        window_z_panes(w)
            .map(NonNull::as_ptr)
            .find(|&owp| !window_pane_is_floating_with_hidden(owp))
            .unwrap_or(null_mut())
    }
}

/// The pane before `wp` in the Z order that is not hidden (it has a cell), or null.
unsafe fn cmd_join_pane_prev_visible(w: *mut window, wp: *mut window_pane) -> *mut window_pane {
    unsafe {
        let mut owp = window_pane_z_prev(w, wp);
        while !owp.is_null() && (*owp).layout_cell.is_none() {
            owp = window_pane_z_prev(w, owp);
        }
        owp
    }
}

/// The pane after `wp` in the Z order that is not hidden (it has a cell), or null.
unsafe fn cmd_join_pane_next_visible(w: *mut window, wp: *mut window_pane) -> *mut window_pane {
    unsafe {
        let mut owp = window_pane_z_next(w, wp);
        while !owp.is_null() && (*owp).layout_cell.is_none() {
            owp = window_pane_z_next(w, owp);
        }
        owp
    }
}

/// Put `wp`, which is not in the Z order, before `owp`, or last if `owp` is null.
unsafe fn cmd_join_pane_z_before(w: *mut window, wp: *mut window_pane, owp: *mut window_pane) {
    unsafe {
        if owp.is_null() {
            window_pane_list_insert(w, PaneList::ZIndex, wp, PaneListPos::Tail);
        } else {
            let pos = window_pane_list_before(owp);
            window_pane_list_insert(w, PaneList::ZIndex, wp, pos);
        }
    }
}

/// Move a floating pane to a place in the window or in the Z order (move-pane -P).
unsafe fn cmd_join_pane_place(
    item: *mut cmdq_item,
    wl: *mut winlink,
    wp: *mut window_pane,
    position: &str,
) -> cmd_retval {
    unsafe {
        let w = (*wl).window;
        // The caller made sure that the pane is floating, so it has a cell.
        let Some(lcg) = layout_pane_geometry(pane_id_of(wp)) else {
            return cmd_retval::CMD_RETURN_NORMAL;
        };
        let (wx, wy) = ((*w).sx as i32, (*w).sy as i32);
        let (px, py) = (lcg.sx as i32, lcg.sy as i32);
        let mut xoff = lcg.xoff;
        let mut yoff = lcg.yoff;
        // The cells of a pane with a border start one cell in.
        let border = i32::from(window_pane_get_pane_lines(wp) != pane_lines::PANE_LINES_NONE);

        match position {
            "top-left" => (xoff, yoff) = (border, border),
            "top-centre" | "top-center" => (xoff, yoff) = ((wx - px) / 2, border),
            "top-right" => (xoff, yoff) = (wx - px - border, border),
            "centre-left" | "center-left" => (xoff, yoff) = (border, (wy - py) / 2),
            "centre" | "center" => (xoff, yoff) = ((wx - px) / 2, (wy - py) / 2),
            "centre-right" | "center-right" => (xoff, yoff) = (wx - px - border, (wy - py) / 2),
            "bottom-left" => (xoff, yoff) = (border, wy - py - border),
            "bottom-centre" | "bottom-center" => (xoff, yoff) = ((wx - px) / 2, wy - py - border),
            "bottom-right" => (xoff, yoff) = (wx - px - border, wy - py - border),
            "top-left-centre" | "top-left-center" => {
                (xoff, yoff) = (wx / 4 - px / 2, wy / 4 - py / 2);
            }
            "top-right-centre" | "top-right-center" => {
                (xoff, yoff) = ((3 * wx) / 4 - px / 2, wy / 4 - py / 2);
            }
            "bottom-left-centre" | "bottom-left-center" => {
                (xoff, yoff) = (wx / 4 - px / 2, (3 * wy) / 4 - py / 2);
            }
            "bottom-right-centre" | "bottom-right-center" => {
                (xoff, yoff) = ((3 * wx) / 4 - px / 2, (3 * wy) / 4 - py / 2);
            }
            "front" => {
                window_pane_list_insert(w, PaneList::ZIndex, wp, PaneListPos::Head);
            }
            "back" => {
                window_pane_list_remove(w, PaneList::ZIndex, wp);
                cmd_join_pane_z_before(w, wp, cmd_join_pane_first_tiled(w));
            }
            "forward" => {
                let owp = cmd_join_pane_prev_visible(w, wp);
                if !owp.is_null() {
                    window_pane_list_remove(w, PaneList::ZIndex, wp);
                    let pos = window_pane_list_before(owp);
                    window_pane_list_insert(w, PaneList::ZIndex, wp, pos);
                }
            }
            "backward" => {
                let owp = cmd_join_pane_next_visible(w, wp);
                if !owp.is_null() && window_pane_is_floating(owp) {
                    window_pane_list_remove(w, PaneList::ZIndex, wp);
                    let pos = window_pane_list_after(owp);
                    window_pane_list_insert(w, PaneList::ZIndex, wp, pos);
                }
            }
            "forward-loop" => {
                let owp = cmd_join_pane_prev_visible(w, wp);
                window_pane_list_remove(w, PaneList::ZIndex, wp);
                if owp.is_null() {
                    cmd_join_pane_z_before(w, wp, cmd_join_pane_first_tiled(w));
                } else {
                    let pos = window_pane_list_before(owp);
                    window_pane_list_insert(w, PaneList::ZIndex, wp, pos);
                }
            }
            "backward-loop" => {
                let owp = cmd_join_pane_next_visible(w, wp);
                window_pane_list_remove(w, PaneList::ZIndex, wp);
                if !owp.is_null() && window_pane_is_floating(owp) {
                    let pos = window_pane_list_after(owp);
                    window_pane_list_insert(w, PaneList::ZIndex, wp, pos);
                } else {
                    window_pane_list_insert(w, PaneList::ZIndex, wp, PaneListPos::Head);
                }
            }
            _ => {
                cmdq_error!(item, "unknown position: {}", position);
                return cmd_retval::CMD_RETURN_ERROR;
            }
        }

        if xoff != lcg.xoff || yoff != lcg.yoff {
            layout_set_pane_offsets(pane_id_of(wp), xoff, yoff);
            layout_fix_panes(window_id_of(w), None);
        }
        redraw_invalidate_scene(w);
        events_fire_window("window-layout-changed", window_id_of(w));
        server_redraw_window(w);

        cmd_retval::CMD_RETURN_NORMAL
    }
}

/// Move a floating pane by a number of cells or to a position (move-pane -X -Y -U -D -L -R).
unsafe fn cmd_join_pane_move(
    item: *mut cmdq_item,
    args: *mut args,
    wl: *mut winlink,
    wp: *mut window_pane,
) -> cmd_retval {
    unsafe {
        let w = (*wl).window;
        // The caller made sure that the pane is floating, so it has a cell.
        let Some(lcg) = layout_pane_geometry(pane_id_of(wp)) else {
            return cmd_retval::CMD_RETURN_NORMAL;
        };
        let mut xoff = lcg.xoff;
        let mut yoff = lcg.yoff;
        let mut cause: *mut u8 = null_mut();
        let lines = window_pane_get_pane_lines(wp);

        // The position given is the position of the border, the cell is 1 more.
        if args_has(args, 'X') {
            xoff = args_percentage_and_expand(
                args,
                b'X',
                -((*w).sx as i64),
                (*w).sx as i64,
                (*w).sx as i64,
                item,
                &raw mut cause,
            ) as i32;
            if !cause.is_null() {
                cmdq_error!(item, "position {}", _s(cause));
                free_(cause);
                return cmd_retval::CMD_RETURN_ERROR;
            }
            if lines != pane_lines::PANE_LINES_NONE {
                xoff += 1;
            }
        }
        if args_has(args, 'Y') {
            yoff = args_percentage_and_expand(
                args,
                b'Y',
                -((*w).sy as i64),
                (*w).sy as i64,
                (*w).sy as i64,
                item,
                &raw mut cause,
            ) as i32;
            if !cause.is_null() {
                cmdq_error!(item, "position {}", _s(cause));
                free_(cause);
                return cmd_retval::CMD_RETURN_ERROR;
            }
            if lines != pane_lines::PANE_LINES_NONE {
                yoff += 1;
            }
        }

        for &flag in b"UDLR" {
            if !args_has(args, flag as char) {
                continue;
            }

            let mut argval = args_get(args, flag);
            if argval.is_null() {
                argval = c!("1");
            }
            let adjust = match strtonum(argval, i32::MIN, i32::MAX) {
                Ok(n) => n,
                Err(errstr) => {
                    cmdq_error!(item, "offset {}", _s(errstr.as_ptr()));
                    return cmd_retval::CMD_RETURN_ERROR;
                }
            };

            // C adds ints and relies on the wrap.
            match flag {
                b'U' => yoff = yoff.wrapping_sub(adjust),
                b'D' => yoff = yoff.wrapping_add(adjust),
                b'L' => xoff = xoff.wrapping_sub(adjust),
                _ => xoff = xoff.wrapping_add(adjust),
            }
        }

        if xoff != lcg.xoff || yoff != lcg.yoff {
            layout_set_pane_offsets(pane_id_of(wp), xoff, yoff);
            layout_fix_panes(window_id_of(w), None);
            events_fire_window("window-layout-changed", window_id_of(w));
            server_redraw_window(w);
        }

        cmd_retval::CMD_RETURN_NORMAL
    }
}

/// Start moving a floating pane with the mouse (move-pane -M).
unsafe fn cmd_join_pane_mouse_update(item: *mut cmdq_item) -> cmd_retval {
    unsafe {
        let target = cmdq_get_target(item);
        let event = cmdq_get_event(item);
        let c = cmdq_get_client(item);
        let mut s = (*target).s_ptr();
        let mut wl: *mut winlink = null_mut();

        if !(*event).m.valid {
            return cmd_retval::CMD_RETURN_NORMAL;
        }
        let Some(wp) = cmd_mouse_pane(&raw mut (*event).m, &raw mut s, &raw mut wl) else {
            return cmd_retval::CMD_RETURN_NORMAL;
        };
        let wp = wp.as_ptr();
        if c.is_null() || (*c).session != s {
            return cmd_retval::CMD_RETURN_NORMAL;
        }
        if !window_pane_is_floating(wp) {
            return cmd_retval::CMD_RETURN_NORMAL;
        }

        let w = (*wl).window;
        window_redraw_active_switch(w, wp);
        window_set_active_pane(w, wp, 1);

        (*c).tty.mouse_drag_update = Some(cmd_join_pane_mouse_move);
        cmd_join_pane_mouse_move(c, &raw mut (*event).m);
        cmd_retval::CMD_RETURN_NORMAL
    }
}

/// Move the pane of a mouse drag by the distance the mouse moved. The offsets stay in the window:
/// a client can send any position, and the tty code adds the pane offsets as unsigned numbers.
unsafe fn cmd_join_pane_mouse_move(c: *mut client, m: *mut mouse_event) {
    unsafe {
        let mut wl: *mut winlink = null_mut();
        let Some(wp) = cmd_mouse_pane(m, null_mut(), &raw mut wl) else {
            (*c).tty.mouse_drag_update = None;
            return;
        };
        let w = (*wl).window;
        let Some(lcg) = layout_pane_geometry(pane_id_of(wp.as_ptr())) else {
            return;
        };

        let (x, y) = cmd_resize_pane_mouse_position(&*m, (*m).x, (*m).y);
        let (lx, ly) = cmd_resize_pane_mouse_position(&*m, (*m).lx, (*m).ly);

        if x != lx || y != ly {
            let xoff = (i64::from(lcg.xoff) + (x - lx)).clamp(0, i64::from((*w).sx)) as i32;
            let yoff = (i64::from(lcg.yoff) + (y - ly)).clamp(0, i64::from((*w).sy)) as i32;
            layout_set_pane_offsets(pane_id_of(wp.as_ptr()), xoff, yoff);
            layout_fix_panes(window_id_of(w), None);
            server_redraw_window(w);
            server_redraw_window_borders(w);
        }
    }
}

/// Move a floating pane to a place in the Z order (move-pane -z).
unsafe fn cmd_join_pane_zindex(
    item: *mut cmdq_item,
    wl: *mut winlink,
    wp: *mut window_pane,
    s: *const u8,
) -> cmd_retval {
    unsafe {
        let w = (*wl).window;

        let z = match strtonum(s, 0, u32::MAX) {
            Ok(n) => n,
            Err(errstr) => {
                cmdq_error!(item, "z-index {}", _s(errstr.as_ptr()));
                return cmd_retval::CMD_RETURN_ERROR;
            }
        };
        window_pane_list_remove(w, PaneList::ZIndex, wp);

        // The first pane that is tiled, or the one at the index (the hidden panes are not
        // counted): the pane goes before it.
        let mut n = 0u32;
        let mut owp = window_z_panes(w).next().map_or(null_mut(), NonNull::as_ptr);
        while !owp.is_null() {
            if !window_pane_is_floating_with_hidden(owp) {
                break;
            }
            if (*owp).layout_cell.is_some() {
                if n >= z {
                    break;
                }
                n += 1;
            }
            owp = window_pane_z_next(w, owp);
        }
        cmd_join_pane_z_before(w, wp, owp);

        redraw_invalidate_scene(w);
        events_fire_window("window-layout-changed", window_id_of(w));
        server_redraw_window(w);

        cmd_retval::CMD_RETURN_NORMAL
    }
}

/// Put a floating pane in the tiled layout again (join-pane with the same source and target).
unsafe fn cmd_join_pane_tile(
    item: *mut cmdq_item,
    args: *mut args,
    w: *mut window,
    wp: *mut window_pane,
) -> cmd_retval {
    unsafe {
        let wid = window_id_of(w);

        if !window_pane_is_floating(wp) {
            cmdq_error!(item, "pane is not floating");
            return cmd_retval::CMD_RETURN_ERROR;
        }
        if (*w).flags.intersects(window_flag::ZOOMED) {
            cmdq_error!(item, "can't tile a pane while window is zoomed");
            return cmd_retval::CMD_RETURN_ERROR;
        }
        // A floating pane has a cell.
        let Some((_, lc)) = layout_pane_cell(pane_id_of(wp)) else {
            return cmd_retval::CMD_RETURN_NORMAL;
        };

        if let Some(g) = layout_cell_geometry(wid, lc) {
            layout_set_cell_floating_geometry(wid, lc, g);
        }

        if !layout_insert_tile(wid, Some(lc)) {
            cmdq_error!(item, "no space for a new pane");
            return cmd_retval::CMD_RETURN_ERROR;
        }
        layout_set_cell_floating(wid, lc, false);

        window_pane_list_insert(w, PaneList::ZIndex, wp, PaneListPos::Tail);

        if !args_has(args, 'd') {
            window_set_active_pane(w, wp, 1);
        }
        layout_fix_offsets(window_id_of(w));
        layout_fix_panes(window_id_of(w), None);
        redraw_invalidate_scene(w);
        events_fire_window("window-layout-changed", window_id_of(w));
        server_redraw_window(w);

        cmd_retval::CMD_RETURN_NORMAL
    }
}

unsafe fn cmd_join_pane_exec(self_: *mut cmd, item: *mut cmdq_item) -> cmd_retval {
    unsafe {
        let args = cmd_get_args(self_);
        let current = cmdq_get_current(item);
        let target = cmdq_get_target(item);
        let source = cmdq_get_source(item);

        let dst_s = (*target).s_ptr();
        let dst_wl = (*target).wl_ptr();
        let dst_wp = (*target).wp_ptr();
        let dst_w = (*dst_wl).window;
        let dst_idx = (*dst_wl).idx;

        if std::ptr::eq(cmd_get_entry(self_), &CMD_MOVE_PANE_ENTRY) && args_has(args, 'M') {
            return cmd_join_pane_mouse_update(item);
        }
        if std::ptr::eq(cmd_get_entry(self_), &CMD_MOVE_PANE_ENTRY)
            && ['P', 'z', 'X', 'Y', 'U', 'D', 'L', 'R']
                .into_iter()
                .any(|flag| args_has(args, flag))
        {
            if !window_pane_is_floating(dst_wp) {
                cmdq_error!(item, "pane is not floating");
                return cmd_retval::CMD_RETURN_ERROR;
            }
            let s = args_get(args, b'P');
            if !s.is_null() {
                return cmd_join_pane_place(item, dst_wl, dst_wp, &cstr_to_str(s));
            }
            let s = args_get(args, b'z');
            if !s.is_null() {
                return cmd_join_pane_zindex(item, dst_wl, dst_wp, s);
            }
            return cmd_join_pane_move(item, args, dst_wl, dst_wp);
        }

        let src_wl = (*source).wl_ptr();
        let src_wp = (*source).wp_ptr();
        let src_w = (*src_wl).window;

        if src_wp == (*src_w).modal || dst_wp == (*dst_w).modal {
            cmdq_error!(item, "pane is modal");
            return cmd_retval::CMD_RETURN_ERROR;
        }

        server_unzoom_window(dst_w);
        server_unzoom_window(src_w);

        if src_wp == dst_wp {
            if window_pane_is_floating(src_wp) {
                return cmd_join_pane_tile(item, args, src_w, src_wp);
            }
            cmdq_error!(item, "source and target panes must be different");
            return cmd_retval::CMD_RETURN_ERROR;
        }

        let mut flags: spawn_flags = spawn_flags::empty();
        if args_has(args, 'h') {
            flags |= spawn_flags::SPAWN_HORIZONTAL;
        }
        if args_has(args, 'b') {
            flags |= SPAWN_BEFORE;
        }
        if args_has(args, 'f') {
            flags |= SPAWN_FULLSIZE;
        }

        let lc =
            match layout_get_tiled_cell(item, args, window_id_of(dst_w), pane_id_of(dst_wp), flags)
            {
                Ok(lc) => lc,
                Err(cause) => {
                    cmdq_error!(item, "size or position {}", cause);
                    return cmd_retval::CMD_RETURN_ERROR;
                }
            };

        layout_close_pane(pane_id_of(src_wp));

        server_client_remove_pane(src_wp);
        if src_w != dst_w {
            window_lost_pane(src_w, src_wp);
        }
        window_pane_list_remove(src_w, PaneList::Panes, src_wp);
        window_pane_list_remove(src_w, PaneList::ZIndex, src_wp);

        window_pane_link_window(src_wp, dst_w);
        options_set_parent(&mut *(*src_wp).options_ptr(), (*dst_w).options_ptr());
        (*src_wp).flags |=
            window_pane_flags::PANE_STYLECHANGED | window_pane_flags::PANE_THEMECHANGED;
        if flags.intersects(SPAWN_BEFORE) {
            let pos = window_pane_list_before(dst_wp);
            window_pane_list_insert(dst_w, PaneList::Panes, src_wp, pos);
            window_pane_list_insert(dst_w, PaneList::ZIndex, src_wp, pos);
        } else {
            let pos = window_pane_list_after(dst_wp);
            window_pane_list_insert(dst_w, PaneList::Panes, src_wp, pos);
            window_pane_list_insert(dst_w, PaneList::ZIndex, src_wp, pos);
        }
        layout_assign_pane(lc, pane_id_of(src_wp), false);
        redraw_invalidate_scene(dst_w);
        colour_palette_from_option(Some(&mut (*src_wp).palette), (*src_wp).options_ptr());

        recalculate_sizes();

        server_redraw_window(src_w);
        server_redraw_window(dst_w);

        if !args_has(args, 'd') {
            window_set_active_pane(dst_w, src_wp, 1);
            session_select(dst_s, dst_idx);
            cmd_find_from_session(current, dst_s, cmd_find_flags::empty());
            server_redraw_session(dst_s);
        } else {
            server_status_session(dst_s);
        }

        window_fire_pane_moved(src_wp, src_w, (*src_wl).idx, dst_w, dst_idx);
        if window_count_panes(src_w, true) == 0 {
            server_kill_window(src_w, 1);
        } else {
            events_fire_window("window-layout-changed", window_id_of(src_w));
        }
        events_fire_window("window-layout-changed", window_id_of(dst_w));

        cmd_retval::CMD_RETURN_NORMAL
    }
}
