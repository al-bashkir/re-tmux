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

pub static CMD_SWAP_PANE_ENTRY: cmd_entry = cmd_entry {
    name: "swap-pane",
    alias: Some("swapp"),

    args: args_parse::new("dDs:t:UZ", 0, 0, None),
    usage: "[-dDUZ] [-s src-pane] [-t dst-pane]",

    source: cmd_entry_flag::new(
        b's',
        cmd_find_type::CMD_FIND_PANE,
        cmd_find_flags::CMD_FIND_DEFAULT_MARKED,
    ),
    target: cmd_entry_flag::new(b't', cmd_find_type::CMD_FIND_PANE, cmd_find_flags::empty()),

    flags: cmd_flag::empty(),
    exec: CmdExec::Safe(cmd_swap_pane_exec),
};

/// The first pane from `wp` on (`forward`) or back, in the list order, with a tiled cell.
fn cmd_swap_pane_tiled_pane(w: WindowId, mut wp: Option<PaneId>, forward: bool) -> Option<PaneId> {
    while let Some(pane) = wp {
        if layout_pane_is_tiled(pane) {
            break;
        }
        wp = pane_list_neighbour(w, PaneList::Panes, pane, forward).map(|i| i.id);
    }
    wp
}

/// Put `src_wp` in the place of `dst_wp` in a list of panes, and `dst_wp` in the place of `src_wp`:
/// `dst_wp` leaves the list of `dst_w`, takes the place of `src_wp` in the list of `src_w`, and
/// `src_wp` goes to the place of `dst_wp`.
fn cmd_swap_pane_lists(
    list: PaneList,
    dst_w: WindowId,
    dst_wp: PaneId,
    src_w: WindowId,
    src_wp: PaneId,
) {
    let mut tmp_wp = pane_list_neighbour(dst_w, list, dst_wp, false).map(|i| i.id);
    pane_list_remove(dst_w, list, dst_wp);
    pane_list_replace(src_w, list, src_wp, dst_wp);
    if tmp_wp == Some(src_wp) {
        tmp_wp = Some(dst_wp);
    }
    match tmp_wp {
        None => pane_list_insert(dst_w, list, PaneListPos::Head, src_wp),
        Some(tmp_wp) => pane_list_insert(dst_w, list, PaneListPos::After(tmp_wp), src_wp),
    }
}

/// The size and the offsets of a pane.
fn cmd_swap_pane_place(wp: PaneId) -> Option<(u32, u32, i32, i32)> {
    with_state(|st| st.panes.with_any(wp, |p| (p.sx, p.sy, p.xoff, p.yoff)))
}

/// Set the offsets of a pane.
fn cmd_swap_pane_set_offsets(wp: PaneId, xoff: i32, yoff: i32) {
    with_state(|st| {
        st.panes.with_mut_any(wp, |p| {
            p.xoff = xoff;
            p.yoff = yoff;
        })
    });
}

fn cmd_swap_pane_exec(self_: &cmd, item: CmdqItemId) -> cmd_retval {
    let args = &self_.args;
    let source = cmdq_get_source_id(item);
    let target = cmdq_get_target_id(item);

    let (Some(dst_wl), Some(dst_wp), Some(src_wl), Some(mut src_wp)) =
        (target.wl, target.wp, source.wl, source.wp)
    else {
        return cmd_retval::CMD_RETURN_NORMAL;
    };
    let (Some(dst_w), Some(mut src_w)) = (winlink_window(dst_wl), winlink_window(src_wl)) else {
        return cmd_retval::CMD_RETURN_NORMAL;
    };
    let (Some(dst_idx), Some(src_idx)) = (winlink_idx(dst_wl), winlink_idx(src_wl)) else {
        return cmd_retval::CMD_RETURN_NORMAL;
    };

    if window_modal_id(src_w) == Some(src_wp) || window_modal_id(dst_w) == Some(dst_wp) {
        cmdq_error_id!(item, "pane is modal");
        return cmd_retval::CMD_RETURN_ERROR;
    }

    if window_push_zoom_id(dst_w, false, args.has(b'Z')) {
        server_redraw_window_id(dst_w);
    }

    let mut retval = cmd_retval::CMD_RETURN_NORMAL;
    'out: {
        if args.has(b'D') {
            if layout_pane_is_floating(dst_wp) {
                cmdq_error_id!(item, "cannot swap down on floating pane");
                retval = cmd_retval::CMD_RETURN_ERROR;
                break 'out;
            }
            src_w = dst_w;
            let next = pane_list_neighbour(dst_w, PaneList::Panes, dst_wp, true).map(|i| i.id);
            let first = pane_list_first(dst_w, PaneList::Panes).map(|i| i.id);
            let Some(found) = cmd_swap_pane_tiled_pane(dst_w, next, true)
                .or_else(|| cmd_swap_pane_tiled_pane(dst_w, first, true))
            else {
                break 'out;
            };
            src_wp = found;
        } else if args.has(b'U') {
            if layout_pane_is_floating(dst_wp) {
                cmdq_error_id!(item, "cannot swap up on floating pane");
                retval = cmd_retval::CMD_RETURN_ERROR;
                break 'out;
            }
            src_w = dst_w;
            let prev = pane_list_neighbour(dst_w, PaneList::Panes, dst_wp, false).map(|i| i.id);
            let last = pane_list_last(dst_w, PaneList::Panes).map(|i| i.id);
            let Some(found) = cmd_swap_pane_tiled_pane(dst_w, prev, false)
                .or_else(|| cmd_swap_pane_tiled_pane(dst_w, last, false))
            else {
                break 'out;
            };
            src_wp = found;
        }

        if src_w != dst_w && window_push_zoom_id(src_w, false, args.has(b'Z')) {
            server_redraw_window_id(src_w);
        }

        if src_wp == dst_wp {
            break 'out;
        }

        server_client_remove_pane_id(src_wp);
        server_client_remove_pane_id(dst_wp);

        cmd_swap_pane_lists(PaneList::Panes, dst_w, dst_wp, src_w, src_wp);
        // From 3b19536df9 (a later commit): swap the panes on the Z index list as well. The
        // redraw code walks that list and stops only at the pane it started from.
        cmd_swap_pane_lists(PaneList::ZIndex, dst_w, dst_wp, src_w, src_wp);

        layout_swap_pane_cells(src_wp, dst_wp);

        let style_flags =
            window_pane_flags::PANE_STYLECHANGED | window_pane_flags::PANE_THEMECHANGED;
        window_pane_link_window_id(src_wp, Some(dst_w));
        window_pane_set_options_parent_id(src_wp, dst_w);
        window_pane_set_flags_id(src_wp, style_flags);
        window_pane_link_window_id(dst_wp, Some(src_w));
        window_pane_set_options_parent_id(dst_wp, src_w);
        window_pane_set_flags_id(dst_wp, style_flags);

        let (Some((sx, sy, xoff, yoff)), Some((dst_sx, dst_sy, dst_xoff, dst_yoff))) =
            (cmd_swap_pane_place(src_wp), cmd_swap_pane_place(dst_wp))
        else {
            break 'out;
        };
        cmd_swap_pane_set_offsets(src_wp, dst_xoff, dst_yoff);
        window_pane_resize_id(src_wp, dst_sx, dst_sy);
        cmd_swap_pane_set_offsets(dst_wp, xoff, yoff);
        window_pane_resize_id(dst_wp, sx, sy);

        // Keep always-on-top panes in front of the other floating panes.
        if window_pane_is_always_on_top_id(src_wp) != window_pane_is_always_on_top_id(dst_wp) {
            window_fix_pane_zindex_id(src_w);
            if src_w != dst_w {
                window_fix_pane_zindex_id(dst_w);
            }
        }

        if !args.has(b'd') {
            if src_w != dst_w {
                window_set_active_pane_id(src_w, dst_wp, true);
                window_set_active_pane_id(dst_w, src_wp, true);
            } else {
                window_set_active_pane_id(src_w, dst_wp, true);
            }
        } else if src_w != dst_w {
            if window_active_id(src_w) == Some(src_wp) {
                window_set_active_pane_id(src_w, dst_wp, true);
            }
            if window_active_id(dst_w) == Some(dst_wp) {
                window_set_active_pane_id(dst_w, src_wp, true);
            }
        }
        if src_w != dst_w {
            window_forget_modal_last_id(src_w, src_wp);
            window_forget_modal_last_id(dst_w, dst_wp);
            window_pane_stack_remove_id(src_w, src_wp);
            window_pane_stack_remove_id(dst_w, dst_wp);
            window_pane_palette_from_options_id(src_wp);
            window_pane_palette_from_options_id(dst_wp);
            layout_fix_panes(src_w, None);
            redraw_invalidate_scene_id(src_w);
            server_redraw_window_id(src_w);
        }
        layout_fix_panes(dst_w, None);
        redraw_invalidate_scene_id(dst_w);
        server_redraw_window_id(dst_w);
        if src_w != dst_w {
            window_fire_pane_moved_id(src_wp, src_w, src_idx, dst_w, dst_idx);
            window_fire_pane_moved_id(dst_wp, dst_w, dst_idx, src_w, src_idx);
        }
        events_fire_window("window-layout-changed", src_w);
        if src_w != dst_w {
            events_fire_window("window-layout-changed", dst_w);
        }
    }

    if window_pop_zoom_id(src_w) {
        server_redraw_window_id(src_w);
    }
    if src_w != dst_w && window_pop_zoom_id(dst_w) {
        server_redraw_window_id(dst_w);
    }

    retval
}
