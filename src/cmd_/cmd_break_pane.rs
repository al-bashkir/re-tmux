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

pub static CMD_BREAK_PANE_ENTRY: cmd_entry = cmd_entry {
    name: "break-pane",
    alias: Some("breakp"),

    args: args_parse::new("abdPF:n:s:t:Wx:X:y:Y:", 0, 0, None),
    usage: "[-abdPW] [-F format] [-n window-name] [-s src-pane] [-t dst-window] [-x width] [-y height] [-X x-position] [-Y y-position]",

    source: cmd_entry_flag::new(b's', cmd_find_type::CMD_FIND_PANE, cmd_find_flags::empty()),
    target: cmd_entry_flag::new(
        b't',
        cmd_find_type::CMD_FIND_WINDOW,
        cmd_find_flags::CMD_FIND_WINDOW_INDEX,
    ),

    flags: cmd_flag::empty(),
    exec: CmdExec::Safe(cmd_break_pane_exec),
};

/// Lift a tiled pane out of the layout and make it floating (break-pane -W). The size and the
/// position are the ones saved in the cell when the pane was floating before, or the defaults,
/// and then the arguments.
fn cmd_break_pane_float(item: CmdqItemId, args: &args, w: WindowId, wp: PaneId) -> cmd_retval {
    let lines = window_get_pane_lines_id(w);

    if layout_pane_is_floating(wp) {
        cmdq_error_id!(item, "pane is already floating");
        return cmd_retval::CMD_RETURN_ERROR;
    }
    if window_is_zoomed_id(w) {
        cmdq_error_id!(item, "can't float a pane while window is zoomed");
        return cmd_retval::CMD_RETURN_ERROR;
    }
    // A pane that is not floating and not hidden by the zoom has a cell.
    let Some((_, lc)) = layout_pane_cell(wp) else {
        return cmd_retval::CMD_RETURN_NORMAL;
    };

    // The parse changes the geometry that the cell had as a floating cell, also when it fails.
    let mut fg = layout_cell_floating_geometry(w, lc).unwrap_or_else(layout_geometry_init);
    let mut item_args = ItemArgs::new(item, args);
    let parsed = layout_floating_args_parse(&mut item_args, lines, w, &mut fg);
    layout_set_cell_floating_geometry(w, lc, fg);
    if let Err(cause) = parsed {
        cmdq_error_id!(item, "failed to float pane: {}", cause);
        return cmd_retval::CMD_RETURN_ERROR;
    }
    layout_remove_tile(w, lc);
    layout_set_cell_floating(w, lc, true);
    layout_set_cell_size(w, lc, fg.sx, fg.sy, fg.xoff, fg.yoff);

    pane_list_insert(w, PaneList::ZIndex, PaneListPos::Head, wp);
    redraw_invalidate_scene_id(w);

    if !args.has(b'd') {
        window_set_active_pane_id(w, wp, true);
    }
    layout_fix_offsets(w);
    layout_fix_panes(w, None);
    events_fire_window("window-layout-changed", w);
    server_redraw_window_id(w);

    cmd_retval::CMD_RETURN_NORMAL
}

fn cmd_break_pane_exec(self_: &cmd, item: CmdqItemId) -> cmd_retval {
    let args = &self_.args;
    let target = cmdq_get_target_id(item);
    let source = cmdq_get_source_id(item);
    let tc = cmdq_get_target_client_id(item);
    let (Some(src_s), Some(dst_s), Some(src_wl), Some(wp)) =
        (source.s, target.s, source.wl, source.wp)
    else {
        return cmd_retval::CMD_RETURN_NORMAL;
    };
    let Some(mut w) = winlink_window(src_wl) else {
        return cmd_retval::CMD_RETURN_NORMAL;
    };
    let old_w = w;
    let Some(old_idx) = winlink_idx(src_wl) else {
        return cmd_retval::CMD_RETURN_NORMAL;
    };

    let name = args.flag_values(b'n').last().and_then(args_value::as_bytes);
    let mut idx = target.idx;

    if window_modal_id(w) == Some(wp) {
        cmdq_error_id!(item, "pane is modal");
        return cmd_retval::CMD_RETURN_ERROR;
    }

    if args.has(b'W') {
        return cmd_break_pane_float(item, args, w, wp);
    }

    if let Some(name) = name
        && !check_name_bytes(name)
    {
        invalid_name_error_id(item, "window", name);
        return cmd_retval::CMD_RETURN_ERROR;
    }

    let before = args.has(b'b');
    if args.has(b'a') || before {
        let wl = target.wl.or_else(|| session_curw(dst_s));
        idx = winlink_shuffle_up_id(dst_s, wl, before);
        if idx == -1 {
            return cmd_retval::CMD_RETURN_ERROR;
        }
    }
    server_unzoom_window_id(w);

    if window_count_panes_id(w, true) == 1 {
        if let Err(cause) = server_link_window_id(src_s, src_wl, dst_s, idx, false, !args.has(b'd'))
        {
            cmdq_error_bytes_id(item, &cause);
            return cmd_retval::CMD_RETURN_ERROR;
        }
        if let Some(name) = name {
            window_set_name_id(w, name, false);
            window_set_number_option_id(w, "automatic-rename", 0);
        }
        server_unlink_window_id(src_s, src_wl);
        // The window is now linked in the destination session.
        let Some(dst_wl) = session_winlink_for_window(dst_s, w) else {
            return cmd_retval::CMD_RETURN_ERROR;
        };
        let Some(dst_idx) = winlink_idx(dst_wl) else {
            return cmd_retval::CMD_RETURN_ERROR;
        };
        window_fire_pane_moved_id(wp, old_w, old_idx, w, dst_idx);
        return cmd_break_pane_print(item, args, tc, dst_s, dst_wl, wp);
    }
    if idx != -1 && session_winlink_at(dst_s, idx).is_some() {
        cmdq_error_id!(item, "index in use: {}", idx);
        return cmd_retval::CMD_RETURN_ERROR;
    }

    // A floating pane stays floating in its new window, at the same place.
    let floating = layout_pane_is_floating(wp)
        .then(|| layout_pane_geometry(wp))
        .flatten();

    // C chooses the new active pane of the old window from the links that the removed pane
    // keeps, so read them before the pane leaves the list.
    let stale = pane_neighbours(w, wp);
    pane_list_remove(w, PaneList::Panes, wp);
    pane_list_remove(w, PaneList::ZIndex, wp);
    server_client_remove_pane_id(wp);
    window_lost_pane_after_remove_id(w, wp, Some(stale));
    layout_close_pane(wp);

    let Some((sx, sy, xpixel, ypixel)) = window_size_id(w) else {
        return cmd_retval::CMD_RETURN_NORMAL;
    };
    w = window_create_id(sx, sy, xpixel, ypixel);
    window_pane_link_window_id(wp, Some(w));
    window_add_ref_id(w, "cmd_break_pane_exec");

    window_pane_set_options_parent_id(wp, w);
    window_pane_set_flags_id(
        wp,
        window_pane_flags::PANE_STYLECHANGED | window_pane_flags::PANE_THEMECHANGED,
    );
    pane_list_insert(w, PaneList::Panes, PaneListPos::Head, wp);
    pane_list_insert(w, PaneList::ZIndex, PaneListPos::Head, wp);
    window_link_active_id(w, Some(wp));
    if let Some(tc) = tc {
        window_set_latest_id(w, tc);
    }

    // (C 3.7 64e83caf04 has the test the wrong way round here, with a NULL forbid.)
    match name {
        None => window_store_name_id(w, default_window_name_id(w).as_bytes()),
        Some(name) => {
            // check_name has accepted the name, so clean_name gives one.
            let name = clean_name_bytes(name, false).unwrap_or_default();
            window_store_name_id(w, name.as_bytes());
            window_set_number_option_id(w, "automatic-rename", 0);
        }
    }
    window_set_fill_cells_id(w);

    if idx == -1 {
        idx = -1 - session_number_option(dst_s, "base-index").unwrap_or(0) as i32;
    }
    // The index is free here, so the attach does not fail.
    let wl = match session_attach(dst_s, w, idx) {
        Ok(wl) => wl,
        Err(cause) => {
            cmdq_error_bytes_id(item, &cause);
            return cmd_retval::CMD_RETURN_ERROR;
        }
    };
    let Some(wl_idx) = winlink_idx(wl) else {
        return cmd_retval::CMD_RETURN_ERROR;
    };

    // After session_attach: layout_init resizes the pane and its mode (customize-mode) needs
    // the window in a session to rebuild.
    layout_init(w, wp);
    if let Some(g) = floating
        && let Some((_, lc)) = layout_pane_cell(wp)
    {
        layout_set_cell_floating(w, lc, true);
        layout_set_cell_size(w, lc, g.sx, g.sy, g.xoff, g.yoff);
        layout_fix_panes(w, None);
    }
    window_pane_set_flags_id(wp, window_pane_flags::PANE_CHANGED);
    window_pane_palette_from_options_id(wp);

    window_remove_ref_id(w, "cmd_break_pane_exec");
    events_fire_window("window-created", w);
    window_fire_pane_moved_id(wp, old_w, old_idx, w, wl_idx);
    if !args.has(b'd') {
        session_select_id(dst_s, wl_idx);
        cmdq_set_current_id(
            item,
            cmd_find_state::from_session(dst_s, cmd_find_flags::empty()),
        );
    }

    server_redraw_session_id(src_s);
    if src_s != dst_s {
        server_redraw_session_id(dst_s);
    }
    server_status_session_group_id(src_s);
    if src_s != dst_s {
        server_status_session_group_id(dst_s);
    }

    cmd_break_pane_print(item, args, tc, dst_s, wl, wp)
}

/// Print the new pane for -P.
fn cmd_break_pane_print(
    item: CmdqItemId,
    args: &args,
    tc: Option<ClientId>,
    dst_s: SessionId,
    wl: WinlinkId,
    wp: PaneId,
) -> cmd_retval {
    if args.has(b'P') {
        let template = args
            .flag_values(b'F')
            .last()
            .and_then(args_value::as_bytes)
            .unwrap_or(b"#{session_name}:#{window_index}.#{pane_index}");
        let mut ft = FormatTree::new(
            cmdq_get_client_id(item),
            Some(item),
            FORMAT_NONE,
            format_flags::empty(),
        );
        ft.defaults(tc, Some(dst_s), Some(wl), Some(wp));
        cmdq_print_bytes_id(item, &ft.expand(template));
    }

    cmd_retval::CMD_RETURN_NORMAL
}
