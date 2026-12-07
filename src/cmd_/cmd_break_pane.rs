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
use crate::options_::*;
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
    exec: CmdExec::Raw(cmd_break_pane_exec),
};

/// Lift a tiled pane out of the layout and make it floating (break-pane -W). The size and the
/// position are the ones saved in the cell when the pane was floating before, or the defaults,
/// and then the arguments.
unsafe fn cmd_break_pane_float(
    item: *mut cmdq_item,
    args: *mut args,
    w: *mut window,
    wp: *mut window_pane,
) -> cmd_retval {
    unsafe {
        let wid = window_id_of(w);
        let lines = window_get_pane_lines(w);

        if window_pane_is_floating(wp) {
            cmdq_error!(item, "pane is already floating");
            return cmd_retval::CMD_RETURN_ERROR;
        }
        if (*w).flags.intersects(window_flag::ZOOMED) {
            cmdq_error!(item, "can't float a pane while window is zoomed");
            return cmd_retval::CMD_RETURN_ERROR;
        }
        // A pane that is not floating and not hidden by the zoom has a cell.
        let Some((_, lc)) = layout_pane_cell(pane_id_of(wp)) else {
            return cmd_retval::CMD_RETURN_NORMAL;
        };

        // The parse changes the geometry that the cell had as a floating cell, also when it fails.
        let mut fg = layout_cell_floating_geometry(wid, lc).unwrap_or_else(layout_geometry_init);
        let mut cmd_args = CommandArgs::new(item, args);
        let parsed = layout_floating_args_parse(&mut cmd_args, lines, wid, &mut fg);
        layout_set_cell_floating_geometry(wid, lc, fg);
        if let Err(cause) = parsed {
            cmdq_error!(item, "failed to float pane: {}", cause);
            return cmd_retval::CMD_RETURN_ERROR;
        }
        layout_remove_tile(wid, lc);
        layout_set_cell_size(wid, lc, fg.sx, fg.sy, fg.xoff, fg.yoff);

        layout_set_cell_floating(wid, lc, true);
        window_pane_list_insert(w, PaneList::ZIndex, wp, PaneListPos::Head);

        if !args_has(args, 'd') {
            window_set_active_pane(w, wp, 1);
        }
        layout_fix_offsets(window_id_of(w));
        layout_fix_panes(window_id_of(w), None);
        events_fire_window("window-layout-changed", window_id_of(w));
        server_redraw_window(w);

        cmd_retval::CMD_RETURN_NORMAL
    }
}

pub unsafe fn cmd_break_pane_exec(self_: *mut cmd, item: *mut cmdq_item) -> cmd_retval {
    unsafe {
        let args = cmd_get_args(self_);
        let current = cmdq_get_current(item);
        let target = cmdq_get_target(item);
        let source = cmdq_get_source(item);
        let tc = cmdq_get_target_client(item);
        let mut wl = (*source).wl_ptr();
        let src_s = (*source).s_ptr();
        let dst_s = (*target).s_ptr();
        let wp = (*source).wp_ptr();
        let mut w = (*wl).window;
        let old_w = w;
        let old_idx = (*wl).idx;

        let name = args_get(args, b'n');
        let mut cause: *mut u8 = null_mut();
        let mut idx = (*target).idx;

        if wp == (*w).modal {
            cmdq_error!(item, "pane is modal");
            return cmd_retval::CMD_RETURN_ERROR;
        }

        if args_has(args, 'W') {
            return cmd_break_pane_float(item, args, w, wp);
        }

        if !name.is_null() && !check_name(name) {
            invalid_name_error(item, "window", name);
            return cmd_retval::CMD_RETURN_ERROR;
        }

        let before = args_has(args, 'b');
        if args_has(args, 'a') || before {
            idx = if !(*target).wl_ptr().is_null() {
                winlink_shuffle_up(dst_s, (*target).wl_ptr(), before)
            } else {
                winlink_shuffle_up(dst_s, (*dst_s).curw, before)
            };
            if idx == -1 {
                return cmd_retval::CMD_RETURN_ERROR;
            }
        }
        server_unzoom_window(w);

        if window_count_panes(w, true) == 1 {
            if server_link_window(
                src_s,
                wl,
                dst_s,
                idx,
                false,
                !args_has(args, 'd'),
                &raw mut cause,
            ) != 0
            {
                cmdq_error!(item, "{}", _s(cause));
                free_(cause);
                return cmd_retval::CMD_RETURN_ERROR;
            }
            if !name.is_null() {
                window_set_name(w, name, false);
                options_set_number((*w).options_ptr(), "automatic-rename", 0);
            }
            server_unlink_window(src_s, wl);
            // The window is now linked in the destination session.
            let Some(dst_wl) = winlink_find_by_window(&raw mut (*dst_s).windows, w) else {
                return cmd_retval::CMD_RETURN_ERROR;
            };
            window_fire_pane_moved(wp, old_w, old_idx, w, (*dst_wl.as_ptr()).idx);
            return cmd_break_pane_print(item, args, tc, dst_s, dst_wl.as_ptr(), wp);
        }
        if idx != -1 && !winlink_find_by_index(&raw mut (*dst_s).windows, idx).is_null() {
            cmdq_error!(item, "index in use: {}", idx);
            return cmd_retval::CMD_RETURN_ERROR;
        }

        // C chooses the new active pane of the old window from the links that the removed pane
        // keeps, so read them before the pane leaves the list.
        let stale = pane_neighbours(window_id_of(w), pane_id_of(wp));
        window_pane_list_remove(w, PaneList::Panes, wp);
        window_pane_list_remove(w, PaneList::ZIndex, wp);
        server_client_remove_pane(wp);
        window_lost_pane_after_remove(w, wp, Some(stale));
        layout_close_pane(pane_id_of(wp));

        w = window_create((*w).sx, (*w).sy, (*w).xpixel, (*w).ypixel);
        window_pane_link_window(wp, w);
        window_add_ref(w, c!("cmd_break_pane_exec"));

        options_set_parent(&mut *(*wp).options_ptr(), (*w).options_ptr());
        (*wp).flags |= window_pane_flags::PANE_STYLECHANGED | window_pane_flags::PANE_THEMECHANGED;
        window_pane_list_insert(w, PaneList::Panes, wp, PaneListPos::Head);
        window_pane_list_insert(w, PaneList::ZIndex, wp, PaneListPos::Head);
        window_link_active(w, wp);
        (*w).latest = tc as *mut c_void;

        // (C 3.7 64e83caf04 has the test the wrong way round here, with a NULL forbid.)
        if name.is_null() {
            let name = default_window_name(window_id_of(w));
            (*w).set_name_bytes(name.as_bytes());
        } else {
            // check_name has accepted the name, so clean_name gives one.
            let name = clean_name(name, false).unwrap_or_default();
            (*w).set_name_bytes(name.as_bytes());
            options_set_number((*w).options_ptr(), "automatic-rename", 0);
        }
        window_set_fill_cells(w);

        if idx == -1 {
            idx = -1 - options_get_number___::<i32>(&*(*dst_s).options_ptr(), "base-index");
        }
        // The index is free here, so the attach does not fail.
        wl = session_attach(session_id_of(dst_s), window_id_of(w), idx)
            .map_or(null_mut(), winlink_ptr);

        // After session_attach: layout_init resizes the pane and its mode (customize-mode) needs
        // the window in a session to rebuild.
        layout_init(window_id_of(w), pane_id_of(wp));
        (*wp).flags |= window_pane_flags::PANE_CHANGED;
        colour_palette_from_option(Some(&mut (*wp).palette), (*wp).options_ptr());

        window_remove_ref(w, c!("cmd_break_pane_exec"));
        events_fire_window("window-created", window_id_of(w));
        window_fire_pane_moved(wp, old_w, old_idx, w, (*wl).idx);
        if !args_has(args, 'd') {
            session_select(dst_s, (*wl).idx);
            cmd_find_from_session(current, dst_s, cmd_find_flags::empty());
        }

        server_redraw_session(src_s);
        if src_s != dst_s {
            server_redraw_session(dst_s);
        }
        server_status_session_group(src_s);
        if src_s != dst_s {
            server_status_session_group(dst_s);
        }

        cmd_break_pane_print(item, args, tc, dst_s, wl, wp)
    }
}

/// Print the new pane for -P.
unsafe fn cmd_break_pane_print(
    item: *mut cmdq_item,
    args: *mut args,
    tc: *mut client,
    dst_s: *mut session,
    wl: *mut winlink,
    wp: *mut window_pane,
) -> cmd_retval {
    unsafe {
        if args_has(args, 'P') {
            let mut template = args_get(args, b'F');
            if template.is_null() {
                template = c!("#{session_name}:#{window_index}.#{pane_index}");
            }
            let cp = format_single_cstr(item, template, tc, dst_s, wl, wp);
            cmdq_print_bytes(item, CStr::from_ptr(cp.cast()).to_bytes());
            free_(cp);
        }

        cmd_retval::CMD_RETURN_NORMAL
    }
}
