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

use crate::cmd_resize_pane::{
    cmd_resize_pane_item_mouse, cmd_resize_pane_mouse_position, cmd_resize_pane_set_drag,
};
use crate::options_::*;
use crate::*;

pub static CMD_JOIN_PANE_ENTRY: cmd_entry = cmd_entry {
    name: "join-pane",
    alias: Some("joinp"),

    args: args_parse::new("Abdfhl:p:s:t:vWx:X:y:Y:", 0, 0, None),
    usage: "[-AbdfhvW] [-l size] [-s src-pane] [-t dst-pane] [-x width] [-y height] [-X x-position] [-Y y-position]",

    source: cmd_entry_flag::new(
        b's',
        cmd_find_type::CMD_FIND_PANE,
        cmd_find_flags::CMD_FIND_DEFAULT_MARKED,
    ),
    target: cmd_entry_flag::new(b't', cmd_find_type::CMD_FIND_PANE, cmd_find_flags::empty()),

    flags: cmd_flag::empty(),
    exec: CmdExec::Safe(cmd_join_pane_exec),
};

pub static CMD_MOVE_PANE_ENTRY: cmd_entry = cmd_entry {
    name: "move-pane",
    alias: Some("movep"),

    args: args_parse::new("AbdD::fhl:L::MP:R::s:t:U::vWx:X:y:Y:z:", 0, 0, None),
    usage: "[-AbdfhMvW] [-D lines] [-l size] [-L columns] [-P position] [-R columns] [-s src-pane] [-t dst-pane] [-U lines] [-x width] [-y height] [-X x-position] [-Y y-position] [-z z-index]",

    source: cmd_entry_flag::new(
        b's',
        cmd_find_type::CMD_FIND_PANE,
        cmd_find_flags::CMD_FIND_DEFAULT_MARKED,
    ),
    target: cmd_entry_flag::new(b't', cmd_find_type::CMD_FIND_PANE, cmd_find_flags::empty()),

    flags: cmd_flag::empty(),
    exec: CmdExec::Safe(cmd_join_pane_exec),
};

/// Is the pane floating, also when it is hidden (it has no cell and its floating cell is saved)?
fn cmd_join_pane_is_floating_with_hidden(wp: PaneId) -> bool {
    let flags_of = |(w, lc): (WindowId, LayoutCellId)| layout_cell_flags(w, lc);
    layout_pane_cell(wp)
        .and_then(flags_of)
        .or_else(|| layout_pane_saved_cell(wp).and_then(flags_of))
        .is_some_and(|f| f & LAYOUT_CELL_FLOATING != 0)
}

/// Does the pane have a cell (it is not hidden)?
fn cmd_join_pane_has_cell(wp: PaneId) -> bool {
    with_state(|st| st.panes.with_any(wp, |p| p.layout_cell.is_some())) == Some(true)
}

/// The first pane in the Z order that is not floating (a hidden floating pane is floating).
fn cmd_join_pane_first_tiled(w: WindowId) -> Option<PaneId> {
    window_pane_ids_of(w, PaneList::ZIndex)
        .into_iter()
        .find(|&owp| !cmd_join_pane_is_floating_with_hidden(owp))
}

/// The pane before (`forward` is false) or after `wp` in the Z order that is not hidden (it has a
/// cell).
fn cmd_join_pane_visible(w: WindowId, wp: PaneId, forward: bool) -> Option<PaneId> {
    let mut owp = pane_list_neighbour(w, PaneList::ZIndex, wp, forward).map(|i| i.id);
    while let Some(o) = owp {
        if cmd_join_pane_has_cell(o) {
            break;
        }
        owp = pane_list_neighbour(w, PaneList::ZIndex, o, forward).map(|i| i.id);
    }
    owp
}

/// Put `wp`, which is not in the Z order, before `owp`, or last if there is none.
fn cmd_join_pane_z_before(w: WindowId, wp: PaneId, owp: Option<PaneId>) {
    let pos = owp.map_or(PaneListPos::Tail, PaneListPos::Before);
    pane_list_insert(w, PaneList::ZIndex, pos, wp);
}

/// The pane in front of `wp` in the Z order: it changes when `wp` moves.
fn cmd_join_pane_z_previous(w: WindowId, wp: PaneId) -> Option<PaneId> {
    pane_list_neighbour(w, PaneList::ZIndex, wp, false).map(|i| i.id)
}

/// Move a floating pane to a place in the window or in the Z order (move-pane -P).
fn cmd_join_pane_place(item: CmdqItemId, w: WindowId, wp: PaneId, position: &[u8]) -> cmd_retval {
    // The caller made sure that the pane is floating, so it has a cell.
    let Some(lcg) = layout_pane_geometry(wp) else {
        return cmd_retval::CMD_RETURN_NORMAL;
    };
    let Some((wsx, wsy, _, _)) = window_size_id(w) else {
        return cmd_retval::CMD_RETURN_NORMAL;
    };
    let (wx, wy) = (wsx as i32, wsy as i32);
    let (px, py) = (lcg.sx as i32, lcg.sy as i32);
    let mut xoff = lcg.xoff;
    let mut yoff = lcg.yoff;
    // The cells of a pane with a border start one cell in.
    let border = i32::from(window_pane_get_pane_lines_id(wp) != pane_lines::PANE_LINES_NONE);
    let previous = cmd_join_pane_z_previous(w, wp);

    match position {
        b"top-left" => (xoff, yoff) = (border, border),
        b"top-centre" | b"top-center" => (xoff, yoff) = ((wx - px) / 2, border),
        b"top-right" => (xoff, yoff) = (wx - px - border, border),
        b"centre-left" | b"center-left" => (xoff, yoff) = (border, (wy - py) / 2),
        b"centre" | b"center" => (xoff, yoff) = ((wx - px) / 2, (wy - py) / 2),
        b"centre-right" | b"center-right" => (xoff, yoff) = (wx - px - border, (wy - py) / 2),
        b"bottom-left" => (xoff, yoff) = (border, wy - py - border),
        b"bottom-centre" | b"bottom-center" => (xoff, yoff) = ((wx - px) / 2, wy - py - border),
        b"bottom-right" => (xoff, yoff) = (wx - px - border, wy - py - border),
        b"top-left-centre" | b"top-left-center" => {
            (xoff, yoff) = (wx / 4 - px / 2, wy / 4 - py / 2);
        }
        b"top-right-centre" | b"top-right-center" => {
            (xoff, yoff) = ((3 * wx) / 4 - px / 2, wy / 4 - py / 2);
        }
        b"bottom-left-centre" | b"bottom-left-center" => {
            (xoff, yoff) = (wx / 4 - px / 2, (3 * wy) / 4 - py / 2);
        }
        b"bottom-right-centre" | b"bottom-right-center" => {
            (xoff, yoff) = ((3 * wx) / 4 - px / 2, (3 * wy) / 4 - py / 2);
        }
        b"front" => {
            pane_list_insert(w, PaneList::ZIndex, PaneListPos::Head, wp);
        }
        b"back" => {
            pane_list_remove(w, PaneList::ZIndex, wp);
            cmd_join_pane_z_before(w, wp, cmd_join_pane_first_tiled(w));
        }
        b"forward" => {
            if let Some(owp) = cmd_join_pane_visible(w, wp, false) {
                pane_list_remove(w, PaneList::ZIndex, wp);
                pane_list_insert(w, PaneList::ZIndex, PaneListPos::Before(owp), wp);
            }
        }
        b"backward" => {
            if let Some(owp) = cmd_join_pane_visible(w, wp, true)
                && layout_pane_is_floating(owp)
            {
                pane_list_remove(w, PaneList::ZIndex, wp);
                pane_list_insert(w, PaneList::ZIndex, PaneListPos::After(owp), wp);
            }
        }
        b"forward-loop" => {
            let owp = cmd_join_pane_visible(w, wp, false);
            pane_list_remove(w, PaneList::ZIndex, wp);
            match owp {
                None => cmd_join_pane_z_before(w, wp, cmd_join_pane_first_tiled(w)),
                Some(owp) => pane_list_insert(w, PaneList::ZIndex, PaneListPos::Before(owp), wp),
            }
        }
        b"backward-loop" => {
            let owp = cmd_join_pane_visible(w, wp, true);
            pane_list_remove(w, PaneList::ZIndex, wp);
            match owp {
                Some(owp) if layout_pane_is_floating(owp) => {
                    pane_list_insert(w, PaneList::ZIndex, PaneListPos::After(owp), wp);
                }
                _ => pane_list_insert(w, PaneList::ZIndex, PaneListPos::Head, wp),
            }
        }
        _ => {
            cmdq_error_bytes_id(item, &[b"unknown position: ", position].concat());
            return cmd_retval::CMD_RETURN_ERROR;
        }
    }

    if xoff != lcg.xoff || yoff != lcg.yoff {
        layout_set_pane_offsets(wp, xoff, yoff);
        layout_fix_panes(w, None);
    } else if previous == cmd_join_pane_z_previous(w, wp) {
        return cmd_retval::CMD_RETURN_NORMAL;
    }
    redraw_invalidate_scene_id(w);
    events_fire_window("window-layout-changed", w);
    server_redraw_window_id(w);

    cmd_retval::CMD_RETURN_NORMAL
}

/// Move a floating pane by a number of cells or to a position (move-pane -X -Y -U -D -L -R).
fn cmd_join_pane_move(item: CmdqItemId, args: &args, w: WindowId, wp: PaneId) -> cmd_retval {
    // The caller made sure that the pane is floating, so it has a cell.
    let Some(lcg) = layout_pane_geometry(wp) else {
        return cmd_retval::CMD_RETURN_NORMAL;
    };
    let Some((wsx, wsy, _, _)) = window_size_id(w) else {
        return cmd_retval::CMD_RETURN_NORMAL;
    };
    let mut xoff = lcg.xoff;
    let mut yoff = lcg.yoff;
    let lines = window_pane_get_pane_lines_id(wp);

    // The position given is the position of the border, the cell is 1 more.
    if args.has(b'X') {
        xoff = match args.percentage_expand(item, b'X', -(wsx as i64), wsx as i64, wsx as i64) {
            Ok(x) => x as i32,
            Err(cause) => {
                cmdq_error_id!(item, "position {}", cause.to_string_lossy());
                return cmd_retval::CMD_RETURN_ERROR;
            }
        };
        if lines != pane_lines::PANE_LINES_NONE {
            xoff += 1;
        }
    }
    if args.has(b'Y') {
        yoff = match args.percentage_expand(item, b'Y', -(wsy as i64), wsy as i64, wsy as i64) {
            Ok(y) => y as i32,
            Err(cause) => {
                cmdq_error_id!(item, "position {}", cause.to_string_lossy());
                return cmd_retval::CMD_RETURN_ERROR;
            }
        };
        if lines != pane_lines::PANE_LINES_NONE {
            yoff += 1;
        }
    }

    for &flag in b"UDLR" {
        if !args.has(flag) {
            continue;
        }

        let text = args
            .flag_values(flag)
            .last()
            .and_then(args_value::as_bytes)
            .unwrap_or(b"1");
        let adjust = match std::str::from_utf8(text)
            .map_err(|_| c"invalid")
            .and_then(|text| strtonum_(text, i32::MIN, i32::MAX))
        {
            Ok(n) => n,
            Err(errstr) => {
                cmdq_error_id!(item, "offset {}", errstr.to_string_lossy());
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
        layout_set_pane_offsets(wp, xoff, yoff);
        layout_fix_panes(w, None);
        events_fire_window("window-layout-changed", w);
        server_redraw_window_id(w);
    }

    cmd_retval::CMD_RETURN_NORMAL
}

/// Start moving a floating pane with the mouse (move-pane -M).
fn cmd_join_pane_mouse_update(item: CmdqItemId) -> cmd_retval {
    let Some(m) = cmd_resize_pane_item_mouse(item) else {
        return cmd_retval::CMD_RETURN_NORMAL;
    };
    let c = cmdq_get_client_id(item);

    if !m.valid {
        return cmd_retval::CMD_RETURN_NORMAL;
    }
    let Some((s, Some(wl))) = mouse_window(&m) else {
        return cmd_retval::CMD_RETURN_NORMAL;
    };
    let Some(Some(wp)) = mouse_pane_in(wl, &m) else {
        return cmd_retval::CMD_RETURN_NORMAL;
    };
    let Some(c) = c else {
        return cmd_retval::CMD_RETURN_NORMAL;
    };
    let c_session = with_state(|st| st.clients.with_any(c, client_session_id)).flatten();
    if c_session != Some(s) {
        return cmd_retval::CMD_RETURN_NORMAL;
    }
    if !layout_pane_is_floating(wp) {
        return cmd_retval::CMD_RETURN_NORMAL;
    }

    let Some(w) = winlink_window(wl) else {
        return cmd_retval::CMD_RETURN_NORMAL;
    };
    window_redraw_active_switch_id(w, wp, true);
    window_set_active_pane_id(w, wp, true);

    cmd_resize_pane_set_drag(c, MouseDragUpdate::MovePane);
    cmd_join_pane_mouse_move(c, &m);
    cmd_retval::CMD_RETURN_NORMAL
}

/// Move the pane of a mouse drag by the distance the mouse moved. The offsets stay in the window:
/// a client can send any position, and the tty code adds the pane offsets as unsigned numbers.
/// This is the update of `MouseDragUpdate::MovePane`.
pub fn cmd_join_pane_mouse_move(c: ClientId, m: &mouse_event) {
    let Some((wl, wp)) = mouse_window(m)
        .and_then(|(_, wl)| wl)
        .and_then(|wl| mouse_pane_in(wl, m).flatten().map(|wp| (wl, wp)))
    else {
        cmd_resize_pane_set_drag(c, MouseDragUpdate::Off);
        return;
    };
    let Some(w) = winlink_window(wl) else {
        return;
    };
    let Some((wsx, wsy, _, _)) = window_size_id(w) else {
        return;
    };
    let Some(lcg) = layout_pane_geometry(wp) else {
        return;
    };

    let (x, y) = cmd_resize_pane_mouse_position(m, m.x, m.y);
    let (lx, ly) = cmd_resize_pane_mouse_position(m, m.lx, m.ly);

    if x != lx || y != ly {
        let xoff = (i64::from(lcg.xoff) + (x - lx)).clamp(0, i64::from(wsx)) as i32;
        let yoff = (i64::from(lcg.yoff) + (y - ly)).clamp(0, i64::from(wsy)) as i32;
        let old = window_pane_place_id(wp);
        layout_set_pane_offsets(wp, xoff, yoff);
        layout_fix_panes(w, None);
        if let Some(old) = old {
            window_redraw_floating_pane(wp, old);
        }
        server_redraw_window_borders_id(w);
    }
}

/// Move a floating pane to a place in the Z order (move-pane -z).
fn cmd_join_pane_zindex(item: CmdqItemId, args: &args, w: WindowId, wp: PaneId) -> cmd_retval {
    let z = match args.strtonum(b'z', 0, i64::from(u32::MAX)) {
        Ok(n) => n as u32,
        Err(errstr) => {
            cmdq_error_id!(item, "z-index {}", errstr.to_string_lossy());
            return cmd_retval::CMD_RETURN_ERROR;
        }
    };
    let previous = cmd_join_pane_z_previous(w, wp);
    pane_list_remove(w, PaneList::ZIndex, wp);

    // The first pane that is tiled, or the one at the index (the hidden panes are not counted):
    // the pane goes before it.
    let mut n = 0u32;
    let mut before = None;
    for owp in window_pane_ids_of(w, PaneList::ZIndex) {
        if !cmd_join_pane_is_floating_with_hidden(owp) {
            before = Some(owp);
            break;
        }
        if cmd_join_pane_has_cell(owp) {
            if n >= z {
                before = Some(owp);
                break;
            }
            n += 1;
        }
    }
    cmd_join_pane_z_before(w, wp, before);
    if previous == cmd_join_pane_z_previous(w, wp) {
        return cmd_retval::CMD_RETURN_NORMAL;
    }

    redraw_invalidate_scene_id(w);
    events_fire_window("window-layout-changed", w);
    server_redraw_window_id(w);

    cmd_retval::CMD_RETURN_NORMAL
}

/// Put a floating pane in the tiled layout again (join-pane with the same source and target).
fn cmd_join_pane_tile(item: CmdqItemId, args: &args, w: WindowId, wp: PaneId) -> cmd_retval {
    if !layout_pane_is_floating(wp) {
        cmdq_error_id!(item, "pane is not floating");
        return cmd_retval::CMD_RETURN_ERROR;
    }
    if window_is_zoomed_id(w) {
        cmdq_error_id!(item, "can't tile a pane while window is zoomed");
        return cmd_retval::CMD_RETURN_ERROR;
    }
    // A floating pane has a cell.
    let Some((_, lc)) = layout_pane_cell(wp) else {
        return cmd_retval::CMD_RETURN_NORMAL;
    };

    if let Some(g) = layout_cell_geometry(w, lc) {
        layout_set_cell_floating_geometry(w, lc, g);
    }

    if !layout_insert_tile(w, Some(lc)) {
        cmdq_error_id!(item, "no space for a new pane");
        return cmd_retval::CMD_RETURN_ERROR;
    }
    layout_set_cell_floating(w, lc, false);

    pane_list_insert(w, PaneList::ZIndex, PaneListPos::Tail, wp);

    if !args.has(b'd') {
        window_set_active_pane_id(w, wp, true);
    }
    layout_fix_offsets(w);
    layout_fix_panes(w, None);
    redraw_invalidate_scene_id(w);
    events_fire_window("window-layout-changed", w);
    server_redraw_window_id(w);

    cmd_retval::CMD_RETURN_NORMAL
}

/// Take a pane out of its window and give it to `dst_w`: its layout cell, its place in the lists,
/// its options parent and what depends on them. The caller puts it in the lists of `dst_w`.
fn cmd_join_pane_move_to_window(wp: PaneId, src_w: WindowId, dst_w: WindowId) {
    layout_close_pane(wp);
    server_client_remove_pane_id(wp);
    if src_w != dst_w {
        window_lost_pane_id(src_w, wp);
    }
    pane_list_remove(src_w, PaneList::Panes, wp);
    pane_list_remove(src_w, PaneList::ZIndex, wp);

    window_pane_link_window_id(wp, Some(dst_w));
    window_pane_set_options_parent_id(wp, dst_w);
    // The text is expanded outside the read of the options.
    if let Some(text) = options_read(&[OptionsOwner::Pane(wp)], |sets| {
        sets[0].string("pane-scrollbars-style").to_vec()
    }) {
        let mut style = STYLE_DEFAULT;
        style_set_scrollbar_style_from_text(&mut style, &text);
        with_state(|st| st.panes.with_mut_any(wp, |p| p.scrollbar_style = style));
    }
    window_pane_set_flags_id(
        wp,
        window_pane_flags::PANE_STYLECHANGED | window_pane_flags::PANE_THEMECHANGED,
    );
}

/// Move a pane into the window of the target as a floating pane (join-pane and move-pane -W).
/// The floating cell goes next to the cell of the target pane.
fn cmd_join_pane_float(
    item: CmdqItemId,
    args: &args,
    source: &cmd_find_state,
    target: &cmd_find_state,
) -> cmd_retval {
    let (Some(dst_s), Some(dst_wl), Some(dst_wp), Some(src_wl), Some(src_wp)) =
        (target.s, target.wl, target.wp, source.wl, source.wp)
    else {
        return cmd_retval::CMD_RETURN_NORMAL;
    };
    let (Some(src_w), Some(dst_w)) = (winlink_window(src_wl), winlink_window(dst_wl)) else {
        return cmd_retval::CMD_RETURN_NORMAL;
    };
    let (src_idx, dst_idx) = (
        winlink_idx(src_wl).unwrap_or(-1),
        winlink_idx(dst_wl).unwrap_or(-1),
    );

    if src_wp == dst_wp {
        if cmd_join_pane_is_floating_with_hidden(src_wp) {
            cmdq_error_id!(item, "pane is already floating");
        } else {
            cmdq_error_id!(item, "same source and target pane");
        }
        return cmd_retval::CMD_RETURN_ERROR;
    }

    // The border lines of the pane itself, else those of the new window.
    let own_lines = options_read(&[OptionsOwner::Pane(src_wp)], |sets| {
        sets[0]
            .find_only("pane-border-lines")
            .map(|_| sets[0].number("pane-border-lines"))
    })
    .flatten();
    let lines = own_lines.map_or_else(
        || window_get_pane_lines_id(dst_w),
        |n| pane_lines::try_from(n as i32).unwrap_or_default(),
    );

    let mut lg = layout_geometry_init();
    let mut item_args = ItemArgs::new(item, args);
    if let Err(cause) = layout_floating_args_parse(&mut item_args, lines, dst_w, &mut lg) {
        cmdq_error_id!(item, "failed to float pane: {}", cause);
        return cmd_retval::CMD_RETURN_ERROR;
    }

    let keep_zoom = (args.has(b'A') || window_modal_id(dst_w).is_some())
        && window_zoomed_pane_id(dst_w) != Some(src_wp);
    if keep_zoom {
        window_push_zoom_id(dst_w, false, true);
    } else {
        server_unzoom_window_id(dst_w);
    }
    if src_w != dst_w {
        server_unzoom_window_id(src_w);
    }

    cmd_join_pane_move_to_window(src_wp, src_w, dst_w);
    with_state(|st| {
        st.panes.with_mut_any(src_wp, |p| {
            p.flags
                .set(window_pane_flags::PANE_FLOATOVERZOOM, args.has(b'A'));
        })
    });

    pane_list_insert(dst_w, PaneList::Panes, PaneListPos::Tail, src_wp);
    let zpos = window_modal_id(dst_w).map_or(PaneListPos::Head, PaneListPos::After);
    pane_list_insert(dst_w, PaneList::ZIndex, zpos, src_wp);

    let Some(lc) = layout_floating_pane(dst_w, Some(dst_wp), lg) else {
        return cmd_retval::CMD_RETURN_ERROR;
    };
    layout_assign_pane(lc, src_wp, false);
    window_pane_palette_from_options_id(src_wp);
    redraw_invalidate_scene_id(dst_w);

    if !args.has(b'd') {
        window_set_active_pane_id(dst_w, src_wp, true);
        session_select_id(dst_s, dst_idx);
        cmdq_set_current_id(
            item,
            cmd_find_state::from_session(dst_s, cmd_find_flags::empty()),
        );
    }
    if keep_zoom {
        window_pop_zoom_id(dst_w);
    }

    recalculate_sizes();

    if !args.has(b'd') {
        server_redraw_session_id(dst_s);
    } else {
        server_status_session_id(dst_s);
    }

    window_fire_pane_moved_id(src_wp, src_w, src_idx, dst_w, dst_idx);
    if window_count_panes_id(src_w, true) == 0 {
        server_kill_window_id(src_w, true);
    } else if src_w != dst_w {
        server_redraw_window_id(src_w);
        events_fire_window("window-layout-changed", src_w);
    }
    server_redraw_window_id(dst_w);
    events_fire_window("window-layout-changed", dst_w);

    cmd_retval::CMD_RETURN_NORMAL
}

fn cmd_join_pane_exec(self_: &cmd, item: CmdqItemId) -> cmd_retval {
    let args = &self_.args;
    let target = cmdq_get_target_id(item);
    let source = cmdq_get_source_id(item);

    let (Some(dst_s), Some(dst_wl), Some(dst_wp)) = (target.s, target.wl, target.wp) else {
        return cmd_retval::CMD_RETURN_NORMAL;
    };
    let (Some(dst_w), Some(dst_idx)) = (winlink_window(dst_wl), winlink_idx(dst_wl)) else {
        return cmd_retval::CMD_RETURN_NORMAL;
    };

    let is_move = std::ptr::eq(self_.entry, &raw const CMD_MOVE_PANE_ENTRY) && !args.has(b'W');
    if is_move && args.has(b'M') {
        return cmd_join_pane_mouse_update(item);
    }
    if is_move && b"PzXYUDLR".iter().any(|&flag| args.has(flag)) {
        if !layout_pane_is_floating(dst_wp) {
            cmdq_error_id!(item, "pane is not floating");
            return cmd_retval::CMD_RETURN_ERROR;
        }
        if let Some(position) = args.flag_values(b'P').last().and_then(args_value::as_bytes) {
            return cmd_join_pane_place(item, dst_w, dst_wp, position);
        }
        if args
            .flag_values(b'z')
            .last()
            .and_then(args_value::as_bytes)
            .is_some()
        {
            return cmd_join_pane_zindex(item, args, dst_w, dst_wp);
        }
        return cmd_join_pane_move(item, args, dst_w, dst_wp);
    }

    let (Some(src_wl), Some(src_wp)) = (source.wl, source.wp) else {
        return cmd_retval::CMD_RETURN_NORMAL;
    };
    let Some(src_w) = winlink_window(src_wl) else {
        return cmd_retval::CMD_RETURN_NORMAL;
    };

    if window_modal_id(src_w) == Some(src_wp) || window_modal_id(dst_w) == Some(dst_wp) {
        cmdq_error_id!(item, "pane is modal");
        return cmd_retval::CMD_RETURN_ERROR;
    }

    if args.has(b'W') {
        return cmd_join_pane_float(item, args, &source, &target);
    }

    server_unzoom_window_id(dst_w);
    server_unzoom_window_id(src_w);

    if src_wp == dst_wp {
        if layout_pane_is_floating(src_wp) {
            return cmd_join_pane_tile(item, args, src_w, src_wp);
        }
        cmdq_error_id!(item, "source and target panes must be different");
        return cmd_retval::CMD_RETURN_ERROR;
    }

    let mut flags: spawn_flags = spawn_flags::empty();
    if args.has(b'h') {
        flags |= spawn_flags::SPAWN_HORIZONTAL;
    }
    if args.has(b'b') {
        flags |= SPAWN_BEFORE;
    }
    if args.has(b'f') {
        flags |= SPAWN_FULLSIZE;
    }

    let mut item_args = ItemArgs::new(item, args);
    let lc = match layout_get_tiled_cell_args(&mut item_args, dst_w, dst_wp, flags) {
        Ok(lc) => lc,
        Err(cause) => {
            cmdq_error_id!(item, "size or position {}", cause);
            return cmd_retval::CMD_RETURN_ERROR;
        }
    };

    cmd_join_pane_move_to_window(src_wp, src_w, dst_w);
    let (pos, end) = if flags.intersects(SPAWN_BEFORE) {
        (PaneListPos::Before(dst_wp), PaneListPos::Head)
    } else {
        (PaneListPos::After(dst_wp), PaneListPos::Tail)
    };
    // A full size pane is at an edge of the window: the index order follows.
    let index_pos = if flags.intersects(SPAWN_FULLSIZE) {
        end
    } else {
        pos
    };
    pane_list_insert(dst_w, PaneList::Panes, index_pos, src_wp);
    pane_list_insert(dst_w, PaneList::ZIndex, pos, src_wp);
    layout_assign_pane(lc, src_wp, false);
    redraw_invalidate_scene_id(dst_w);
    window_pane_palette_from_options_id(src_wp);

    recalculate_sizes();

    server_redraw_window_id(src_w);
    server_redraw_window_id(dst_w);

    if !args.has(b'd') {
        window_set_active_pane_id(dst_w, src_wp, true);
        session_select_id(dst_s, dst_idx);
        cmdq_set_current_id(
            item,
            cmd_find_state::from_session(dst_s, cmd_find_flags::empty()),
        );
        server_redraw_session_id(dst_s);
    } else {
        server_status_session_id(dst_s);
    }

    window_fire_pane_moved_id(
        src_wp,
        src_w,
        winlink_idx(src_wl).unwrap_or(-1),
        dst_w,
        dst_idx,
    );
    if window_count_panes_id(src_w, true) == 0 {
        server_kill_window_id(src_w, true);
    } else {
        events_fire_window("window-layout-changed", src_w);
    }
    events_fire_window("window-layout-changed", dst_w);

    cmd_retval::CMD_RETURN_NORMAL
}
