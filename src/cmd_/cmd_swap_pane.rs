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
use crate::compat::queue::{
    tailq_first, tailq_insert_after, tailq_insert_head, tailq_last, tailq_next, tailq_prev,
    tailq_remove, tailq_replace,
};
use crate::options_::*;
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
    exec: cmd_swap_pane_exec,
};

/// The first pane from `wp` on, in the list order, with a tiled cell, or null.
unsafe fn cmd_swap_pane_next_tiled_pane(mut wp: *mut window_pane) -> *mut window_pane {
    unsafe {
        while !wp.is_null() && !layout_cell_is_tiled((*wp).layout_cell) {
            wp = tailq_next::<_, _, discr_entry>(wp);
        }
        wp
    }
}

/// The first pane from `wp` back, in the list order, with a tiled cell, or null.
unsafe fn cmd_swap_pane_prev_tiled_pane(mut wp: *mut window_pane) -> *mut window_pane {
    unsafe {
        while !wp.is_null() && !layout_cell_is_tiled((*wp).layout_cell) {
            wp = tailq_prev::<_, _, discr_entry>(wp);
        }
        wp
    }
}

unsafe fn cmd_swap_pane_exec(self_: *mut cmd, item: *mut cmdq_item) -> cmd_retval {
    unsafe {
        let args = cmd_get_args(self_);
        let source = cmdq_get_source(item);
        let target = cmdq_get_target(item);

        let dst_w = (*(*target).wl).window;
        let dst_wp = (*target).wp;
        let mut src_w = (*(*source).wl).window;
        let mut src_wp = (*source).wp;
        let dst_idx = (*(*target).wl).idx;
        let src_idx = (*(*source).wl).idx;

        if src_wp == (*src_w).modal || dst_wp == (*dst_w).modal {
            cmdq_error!(item, "pane is modal");
            return cmd_retval::CMD_RETURN_ERROR;
        }

        if window_push_zoom(dst_w, false, args_has(args, 'Z')) {
            server_redraw_window(dst_w);
        }

        let mut retval = cmd_retval::CMD_RETURN_NORMAL;
        'out: {
            if args_has(args, 'D') {
                if window_pane_is_floating(dst_wp) {
                    cmdq_error!(item, "cannot swap down on floating pane");
                    retval = cmd_retval::CMD_RETURN_ERROR;
                    break 'out;
                }
                src_w = dst_w;
                src_wp = cmd_swap_pane_next_tiled_pane(tailq_next::<_, _, discr_entry>(dst_wp));
                if src_wp.is_null() {
                    src_wp = cmd_swap_pane_next_tiled_pane(tailq_first(&raw mut (*dst_w).panes));
                }
            } else if args_has(args, 'U') {
                if window_pane_is_floating(dst_wp) {
                    cmdq_error!(item, "cannot swap up on floating pane");
                    retval = cmd_retval::CMD_RETURN_ERROR;
                    break 'out;
                }
                src_w = dst_w;
                src_wp = cmd_swap_pane_prev_tiled_pane(tailq_prev::<_, _, discr_entry>(dst_wp));
                if src_wp.is_null() {
                    src_wp = cmd_swap_pane_prev_tiled_pane(tailq_last(&raw mut (*dst_w).panes));
                }
            }

            if src_w != dst_w && window_push_zoom(src_w, false, args_has(args, 'Z')) {
                server_redraw_window(src_w);
            }

            if src_wp == dst_wp {
                break 'out;
            }

            server_client_remove_pane(src_wp);
            server_client_remove_pane(dst_wp);

            let mut tmp_wp = tailq_prev::<_, _, discr_entry>(dst_wp);
            tailq_remove::<_, discr_entry>(&raw mut (*dst_w).panes, dst_wp);
            tailq_replace::<_, discr_entry>(&raw mut (*src_w).panes, src_wp, dst_wp);
            if tmp_wp == src_wp {
                tmp_wp = dst_wp;
            }
            if tmp_wp.is_null() {
                tailq_insert_head::<_, discr_entry>(&raw mut (*dst_w).panes, src_wp);
            } else {
                tailq_insert_after::<_, discr_entry>(&raw mut (*dst_w).panes, tmp_wp, src_wp);
            }

            // From 3b19536df9 (a later commit): swap the panes on the Z index list as well. The
            // redraw code walks that list and stops only at the pane it started from.
            tmp_wp = tailq_prev::<_, _, discr_zentry>(dst_wp);
            tailq_remove::<_, discr_zentry>(&raw mut (*dst_w).z_index, dst_wp);
            tailq_replace::<_, discr_zentry>(&raw mut (*src_w).z_index, src_wp, dst_wp);
            if tmp_wp == src_wp {
                tmp_wp = dst_wp;
            }
            if tmp_wp.is_null() {
                tailq_insert_head::<_, discr_zentry>(&raw mut (*dst_w).z_index, src_wp);
            } else {
                tailq_insert_after::<_, discr_zentry>(&raw mut (*dst_w).z_index, tmp_wp, src_wp);
            }

            let src_lc = (*src_wp).layout_cell;
            let dst_lc = (*dst_wp).layout_cell;
            (*src_lc).wp = dst_wp;
            (*dst_wp).layout_cell = src_lc;
            (*dst_lc).wp = src_wp;
            (*src_wp).layout_cell = dst_lc;

            (*src_wp).window = dst_w;
            options_set_parent(&mut *(*src_wp).options_ptr(), (*dst_w).options_ptr());
            (*src_wp).flags |=
                window_pane_flags::PANE_STYLECHANGED | window_pane_flags::PANE_THEMECHANGED;
            (*dst_wp).window = src_w;
            options_set_parent(&mut *(*dst_wp).options_ptr(), (*src_w).options_ptr());
            (*dst_wp).flags |=
                window_pane_flags::PANE_STYLECHANGED | window_pane_flags::PANE_THEMECHANGED;

            let sx = (*src_wp).sx;
            let sy = (*src_wp).sy;
            let xoff = (*src_wp).xoff;
            let yoff = (*src_wp).yoff;
            (*src_wp).xoff = (*dst_wp).xoff;
            (*src_wp).yoff = (*dst_wp).yoff;
            window_pane_resize(src_wp, (*dst_wp).sx, (*dst_wp).sy);
            (*dst_wp).xoff = xoff;
            (*dst_wp).yoff = yoff;
            window_pane_resize(dst_wp, sx, sy);

            if !args_has(args, 'd') {
                if src_w != dst_w {
                    window_set_active_pane(src_w, dst_wp, 1);
                    window_set_active_pane(dst_w, src_wp, 1);
                } else {
                    tmp_wp = dst_wp;
                    window_set_active_pane(src_w, tmp_wp, 1);
                }
            } else {
                if (*src_w).active == src_wp {
                    window_set_active_pane(src_w, dst_wp, 1);
                }
                if (*dst_w).active == dst_wp {
                    window_set_active_pane(dst_w, src_wp, 1);
                }
            }
            if src_w != dst_w {
                window_pane_stack_remove(&raw mut (*src_w).last_panes, src_wp);
                window_pane_stack_remove(&raw mut (*dst_w).last_panes, dst_wp);
                colour_palette_from_option(Some(&mut (*src_wp).palette), (*src_wp).options_ptr());
                colour_palette_from_option(Some(&mut (*dst_wp).palette), (*dst_wp).options_ptr());
                layout_fix_panes(src_w, null_mut());
                redraw_invalidate_scene(src_w);
                server_redraw_window(src_w);
            }
            layout_fix_panes(dst_w, null_mut());
            redraw_invalidate_scene(dst_w);
            server_redraw_window(dst_w);
            if src_w != dst_w {
                window_fire_pane_moved(src_wp, src_w, src_idx, dst_w, dst_idx);
                window_fire_pane_moved(dst_wp, dst_w, dst_idx, src_w, src_idx);
            }
            events_fire_window("window-layout-changed", window_id_of(src_w));
            if src_w != dst_w {
                events_fire_window("window-layout-changed", window_id_of(dst_w));
            }
        }

        if window_pop_zoom(src_w) {
            server_redraw_window(src_w);
        }
        if src_w != dst_w && window_pop_zoom(dst_w) {
            server_redraw_window(dst_w);
        }

        retval
    }
}
