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
use crate::compat::queue::tailq_empty;
use crate::*;

pub static CMD_RESIZE_PANE_ENTRY: cmd_entry = cmd_entry {
    name: "resize-pane",
    alias: Some("resizep"),

    args: args_parse::new("D::L::MR::Tt:U::x:y:Z", 0, 1, None),
    usage: "[-MTZ] [-D lines] [-L columns] [-R columns] [-U lines] [-x width] [-y height] [-t target-pane]",

    target: cmd_entry_flag::new(b't', cmd_find_type::CMD_FIND_PANE, cmd_find_flags::empty()),

    flags: cmd_flag::CMD_AFTERHOOK,
    exec: cmd_resize_pane_exec,
    source: cmd_entry_flag::zeroed(),
};

unsafe fn cmd_resize_pane_exec(self_: *mut cmd, item: *mut cmdq_item) -> cmd_retval {
    unsafe {
        let args = cmd_get_args(self_);
        let target = cmdq_get_target(item);
        let wp = (*target).wp;
        let wl = (*target).wl;
        let w = (*wl).window;
        let mut cause: *mut u8 = null_mut();
        let x: i32;
        let mut y: i32;
        let gd = (*wp).base.grid;

        if args_has(args, 'T') {
            if !tailq_empty(&raw mut (*wp).modes) {
                return cmd_retval::CMD_RETURN_NORMAL;
            }
            let mut lines = screen_size_y(&raw mut (*wp).base) - 1 - (*wp).base.cy;
            if lines > (*gd).hsize {
                lines = (*gd).hsize;
            }
            grid_remove_history(gd, lines);
            (*wp).base.cy += lines;
            (*wp).flags |= window_pane_flags::PANE_REDRAW;
            return cmd_retval::CMD_RETURN_NORMAL;
        }

        if args_has(args, 'M') {
            return cmd_resize_pane_mouse_update(item);
        }

        if args_has(args, 'Z') {
            if (*w).flags.intersects(window_flag::ZOOMED) {
                window_unzoom(w, 1);
            } else {
                window_zoom(wp);
            }
            server_redraw_window(w);
            return cmd_retval::CMD_RETURN_NORMAL;
        }
        if !window_pane_is_floating(wp) {
            server_unzoom_window(w);
        }
        let lc = (*wp).layout_cell; // may have been replaced by unzoom

        if args_has(args, 'x') {
            x = args_percentage(
                args,
                b'x',
                0,
                PANE_MAXIMUM as i64,
                (*w).sx as i64,
                &raw mut cause,
            ) as i32;
            if !cause.is_null() {
                cmdq_error!(item, "width {}", _s(cause));
                free_(cause);
                return cmd_retval::CMD_RETURN_ERROR;
            }
            if window_pane_is_floating(wp) {
                if layout_resize_floating_pane_to(
                    wp,
                    layout_type::LAYOUT_LEFTRIGHT,
                    x as u32,
                    &raw mut cause,
                ) != 0
                {
                    cmdq_error!(item, "size {}", _s(cause));
                    free_(cause);
                    return cmd_retval::CMD_RETURN_ERROR;
                }
            } else {
                layout_resize_pane_to(wp, layout_type::LAYOUT_LEFTRIGHT, x as u32);
            }
        }
        if args_has(args, 'y') {
            y = args_percentage(
                args,
                b'y',
                0,
                PANE_MAXIMUM as i64,
                (*w).sy as i64,
                &raw mut cause,
            ) as i32;
            if !cause.is_null() {
                cmdq_error!(item, "height {}", _s(cause));
                free_(cause);
                return cmd_retval::CMD_RETURN_ERROR;
            }

            let status = window_get_pane_status(w);
            match pane_status::try_from(status) {
                Ok(pane_status::PANE_STATUS_TOP) => {
                    if y != i32::MAX && (*wp).yoff == 1 {
                        y += 1;
                    }
                }
                Ok(pane_status::PANE_STATUS_BOTTOM) => {
                    if y != i32::MAX && (*wp).yoff as i64 + (*wp).sy as i64 == (*w).sy as i64 - 1 {
                        y += 1;
                    }
                }
                Ok(
                    pane_status::PANE_STATUS_OFF
                    | pane_status::PANE_STATUS_TOP_FLOATING
                    | pane_status::PANE_STATUS_BOTTOM_FLOATING,
                )
                | Err(_) => (),
            }
            if window_pane_is_floating(wp) {
                if layout_resize_floating_pane_to(
                    wp,
                    layout_type::LAYOUT_TOPBOTTOM,
                    y as u32,
                    &raw mut cause,
                ) != 0
                {
                    cmdq_error!(item, "size {}", _s(cause));
                    free_(cause);
                    return cmd_retval::CMD_RETURN_ERROR;
                }
            } else {
                layout_resize_pane_to(wp, layout_type::LAYOUT_TOPBOTTOM, y as u32);
            }
        }

        for &flag in b"UDLR" {
            if !args_has(args, flag as char) {
                continue;
            }

            let mut argval = args_get(args, flag);
            if argval.is_null() {
                argval = if args_count(args) == 0 {
                    c!("1")
                } else {
                    args_string(args, 0)
                };
            }

            let mut adjust = match strtonum(argval, i32::MIN, i32::MAX) {
                Ok(n) => n,
                Err(errstr) => {
                    cmdq_error!(item, "adjustment {}", _s(errstr.as_ptr()));
                    return cmd_retval::CMD_RETURN_ERROR;
                }
            };

            let type_ = if flag == b'L' || flag == b'R' {
                layout_type::LAYOUT_LEFTRIGHT
            } else {
                layout_type::LAYOUT_TOPBOTTOM
            };

            if window_pane_is_floating(wp) {
                let opposite = flag == b'L' || flag == b'U';

                if layout_resize_floating_pane(wp, type_, adjust, opposite, &raw mut cause) != 0 {
                    cmdq_error!(item, "adjustment {}", _s(cause));
                    free_(cause);
                    return cmd_retval::CMD_RETURN_ERROR;
                }
            } else {
                if flag == b'L' || flag == b'U' {
                    // C negates an int that can be INT_MIN.
                    adjust = adjust.wrapping_neg();
                }
                layout_resize_pane(wp, type_, adjust, 1);
            }
        }

        if !(*lc).parent.is_null() {
            layout_fix_offsets(w);
        }
        layout_fix_panes(w, null_mut());
        events_fire_window("window-layout-changed", w);
        server_redraw_window(w);
    }

    cmd_retval::CMD_RETURN_NORMAL
}

unsafe fn cmd_resize_pane_mouse_update(item: *mut cmdq_item) -> cmd_retval {
    unsafe {
        let target = cmdq_get_target(item);
        let event = cmdq_get_event(item);
        let w = (*(*target).wl).window;
        let c = cmdq_get_client(item);
        let mut s = (*target).s;

        if !(*event).m.valid {
            return cmd_retval::CMD_RETURN_NORMAL;
        }
        let Some(wp) = cmd_mouse_pane(&raw mut (*event).m, &raw mut s, null_mut()) else {
            return cmd_retval::CMD_RETURN_NORMAL;
        };
        let wp = wp.as_ptr();
        if c.is_null() || (*c).session != s {
            return cmd_retval::CMD_RETURN_NORMAL;
        }

        if !window_pane_is_floating(wp) {
            (*c).tty.mouse_drag_update = Some(cmd_resize_pane_mouse_resize_tiled);
            cmd_resize_pane_mouse_resize_tiled(c, &raw mut (*event).m);
            return cmd_retval::CMD_RETURN_NORMAL;
        }

        window_redraw_active_switch(w, wp);
        window_set_active_pane(w, wp, 1);

        (*c).tty.mouse_drag_update = Some(cmd_resize_pane_mouse_resize_move_floating);
        cmd_resize_pane_mouse_resize_move_floating(c, &raw mut (*event).m);
        cmd_retval::CMD_RETURN_NORMAL
    }
}

/// Move the position of the mouse in the client to a position in the window: `m.x + m.ox` and so
/// on, less the status lines and the sidebar. The sums are made in 64 bits, a client can send any
/// position.
pub fn cmd_resize_pane_mouse_position(m: &mouse_event, x: u32, y: u32) -> (i64, i64) {
    let mut y = y as i64 + m.oy as i64;
    // A drag that goes into the sidebar stays at the left edge of the window.
    let x = (x as i64 - m.sidebar as i64).max(0) + m.ox as i64;
    if m.statusat == 0 && y >= m.statuslines as i64 {
        y -= m.statuslines as i64;
    } else if m.statusat > 0 && y >= m.statusat as i64 {
        y = m.statusat as i64 - 1;
    }
    (x, y)
}

/// Resize or move a floating pane (the pane the drag started in) with the mouse. A corner or border
/// of the pane is dragged; the top border moves the pane.
unsafe fn cmd_resize_pane_mouse_resize_move_floating(c: *mut client, m: *mut mouse_event) {
    unsafe {
        let min = PANE_MINIMUM as i64;

        let mut wl: *mut winlink = null_mut();
        let Some(wp) = cmd_mouse_pane(m, null_mut(), &raw mut wl) else {
            (*c).tty.mouse_drag_update = None;
            return;
        };
        let wp = wp.as_ptr();
        let w = (*wl).window;
        let lc = (*wp).layout_cell;
        if lc.is_null() {
            return;
        }
        let (sx, sy) = ((*wp).sx as i64, (*wp).sy as i64);
        let (wxoff, wyoff) = ((*wp).xoff as i64, (*wp).yoff as i64);
        let (lcsx, lcsy) = ((*lc).g.sx as i64, (*lc).g.sy as i64);
        let (lcxoff, lcyoff) = ((*lc).g.xoff as i64, (*lc).g.yoff as i64);

        // The left and right borders are outside the scrollbar.
        let sb_pos = (*w).sb_pos;
        let mut left = wxoff - 1;
        let mut right = wxoff + sx;
        if window_pane_scrollbar_reserve(wp) {
            let sb = ((*wp).scrollbar_style.width + (*wp).scrollbar_style.pad) as i64;
            if sb_pos == PANE_SCROLLBARS_LEFT {
                left -= sb;
            } else if sb_pos == PANE_SCROLLBARS_RIGHT {
                right += sb;
            }
        }

        let (x, y) = cmd_resize_pane_mouse_position(&*m, (*m).x, (*m).y);
        let (lx, ly) = cmd_resize_pane_mouse_position(&*m, (*m).lx, (*m).ly);

        // A client can send any position: keep the sizes and offsets in the window (positions
        // that are not in the window would be a pane of any size).
        let size_x = |v: i64| v.max(min).min(((*w).sx as i64).max(min)) as u32;
        let size_y = |v: i64| v.max(min).min(((*w).sy as i64).max(min)) as u32;
        // The tty code adds the pane offsets as unsigned numbers (a pane has no negative offset
        // yet), so the pane stays at 0 or more.
        let off_x = |v: i64| v.clamp(0, (*w).sx as i64) as i32;
        let off_y = |v: i64| v.clamp(0, (*w).sy as i64) as i32;

        let new_sx;
        let new_sy;
        let new_xoff;
        let new_yoff;
        if (lx == left || lx == left + 1) && ly == wyoff - 1 {
            // Top left corner.
            new_sx = size_x(lcsx + (lx - x));
            new_sy = size_y(lcsy + (ly - y));
            new_xoff = off_x(x + 1); // because mouse is on border at xoff - 1
            new_yoff = off_y(y + 1);
        } else if (lx == right + 1 || lx == right) && ly == wyoff - 1 {
            // Top right corner.
            new_sx = size_x(x - lcxoff);
            new_sy = size_y(lcsy + (ly - y));
            new_xoff = lcxoff as i32;
            new_yoff = off_y(y + 1);
        } else if (lx == left || lx == left + 1) && ly == wyoff + sy {
            // Bottom left corner.
            new_sx = size_x(lcsx + (lx - x));
            if y - lcyoff < min {
                return;
            }
            new_sy = size_y(y - lcyoff);
            new_xoff = off_x(x + 1);
            new_yoff = lcyoff as i32;
        } else if (lx == right + 1 || lx == right) && ly == wyoff + sy {
            // Bottom right corner.
            new_sx = size_x(x - lcxoff);
            new_sy = size_y(y - lcyoff);
            new_xoff = lcxoff as i32;
            new_yoff = lcyoff as i32;
        } else if lx == right {
            // Right border.
            if x - lcxoff < min {
                return;
            }
            new_sx = size_x(x - lcxoff);
            new_sy = lcsy as u32;
            new_xoff = lcxoff as i32;
            new_yoff = lcyoff as i32;
        } else if lx == left {
            // Left border.
            if lcsx + (lx - x) < min {
                return;
            }
            new_sx = size_x(lcsx + (lx - x));
            new_sy = lcsy as u32;
            new_xoff = off_x(x + 1);
            new_yoff = lcyoff as i32;
        } else if ly == wyoff + sy {
            // Bottom border.
            if y - lcyoff < min {
                return;
            }
            new_sx = lcsx as u32;
            new_sy = size_y(y - lcyoff);
            new_xoff = lcxoff as i32;
            new_yoff = lcyoff as i32;
        } else if ly == wyoff - 1 {
            // Top border (move instead of resize).
            new_sx = lcsx as u32;
            new_sy = lcsy as u32;
            new_xoff = off_x(lcxoff + (x - lx));
            new_yoff = off_y(y + 1);
        } else {
            return;
        }

        layout_set_size(lc, new_sx, new_sy, new_xoff, new_yoff);
        layout_fix_panes(w, null_mut());
        server_redraw_window(w);
        server_redraw_window_borders(w);
    }
}

unsafe fn cmd_resize_pane_mouse_resize_tiled(c: *mut client, m: *mut mouse_event) {
    unsafe {
        let mut y: u32;
        let mut ly: u32;

        const OFFSETS: [[c_int; 2]; 5] = [[0, 0], [0, 1], [1, 0], [0, -1], [-1, 0]];
        let mut ncells: u32 = 0;
        let mut cells: [*mut layout_cell; OFFSETS.len()] = zeroed();
        let mut resizes: u32 = 0;

        let wl: *mut winlink = transmute_ptr(cmd_mouse_window(m, null_mut()));
        if wl.is_null() {
            (*c).tty.mouse_drag_update = None;
            return;
        }
        let w: *mut window = (*wl).window;

        y = (*m).y + (*m).oy;
        let x: u32 = (*m).x.saturating_sub((*m).sidebar) + (*m).ox;
        if (*m).statusat == 0 && y >= (*m).statuslines {
            y -= (*m).statuslines;
        } else if (*m).statusat > 0 && y >= (*m).statusat as u32 {
            y = ((*m).statusat - 1) as u32;
        }
        ly = (*m).ly + (*m).oy;
        let lx: u32 = (*m).lx.saturating_sub((*m).sidebar) + (*m).ox;
        if (*m).statusat == 0 && ly >= (*m).statuslines {
            ly -= (*m).statuslines;
        } else if (*m).statusat > 0 && ly >= (*m).statusat as u32 {
            ly = ((*m).statusat - 1) as u32;
        }

        for offset in OFFSETS {
            let mut lc = layout_search_by_border(
                (*w).layout_root,
                (lx as i32 + offset[0]).max(0) as u32,
                (ly as i32 + offset[1]).max(0) as u32,
            );
            if lc.is_null() {
                continue;
            }

            for j in 0..ncells {
                if cells[j as usize] == lc {
                    lc = null_mut();
                    break;
                }
            }
            if lc.is_null() {
                continue;
            }

            cells[ncells as usize] = lc;
            ncells += 1;
        }
        if ncells == 0 {
            return;
        }

        for i in 0..ncells {
            let type_ = (*(*cells[i as usize]).parent).type_;
            if y != ly && type_ == layout_type::LAYOUT_TOPBOTTOM {
                layout_resize_layout(w, cells[i as usize], type_, y as i32 - ly as i32, 0);
                resizes += 1;
            } else if x != lx && type_ == layout_type::LAYOUT_LEFTRIGHT {
                layout_resize_layout(w, cells[i as usize], type_, x as i32 - lx as i32, 0);
                resizes += 1;
            }
        }
        if resizes != 0 {
            server_redraw_window(w);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_window_position_of_the_mouse_is_after_the_sidebar_and_the_status_line() {
        // SAFETY: an all-zero mouse event is valid.
        let mut m: mouse_event = unsafe { zeroed() };
        (m.ox, m.oy, m.statusat, m.statuslines) = (2, 3, 0, 1);
        assert_eq!(cmd_resize_pane_mouse_position(&m, 10, 5), (12, 7));
        m.sidebar = 26;
        assert_eq!(cmd_resize_pane_mouse_position(&m, 36, 5), (12, 7));
        // A drag that goes into the sidebar stays at the left edge of the window.
        assert_eq!(cmd_resize_pane_mouse_position(&m, 3, 5), (2, 7));
    }
}
