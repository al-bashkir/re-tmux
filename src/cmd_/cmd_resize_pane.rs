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

pub static CMD_RESIZE_PANE_ENTRY: cmd_entry = cmd_entry {
    name: "resize-pane",
    alias: Some("resizep"),

    args: args_parse::new("D::L::MR::Tt:U::x:y:Z", 0, 1, None),
    usage: "[-MTZ] [-D lines] [-L columns] [-R columns] [-U lines] [-x width] [-y height] [-t target-pane]",

    target: cmd_entry_flag::new(b't', cmd_find_type::CMD_FIND_PANE, cmd_find_flags::empty()),

    flags: cmd_flag::CMD_AFTERHOOK,
    exec: CmdExec::Safe(cmd_resize_pane_exec),
    source: cmd_entry_flag::zeroed(),
};

/// The size of a window (0 by 0 if it is gone).
fn cmd_resize_pane_window_size(w: WindowId) -> (u32, u32) {
    with_state(|st| st.windows.with_any(w, |win| (win.sx, win.sy))).unwrap_or_default()
}

fn cmd_resize_pane_exec(self_: &cmd, item: CmdqItemId) -> cmd_retval {
    let args = &self_.args;
    let target = cmdq_get_target_id(item);
    let (Some(wl), Some(wp)) = (target.wl, target.wp) else {
        return cmd_retval::CMD_RETURN_NORMAL;
    };
    let Some(w) = winlink_window(wl) else {
        return cmd_retval::CMD_RETURN_NORMAL;
    };

    if args.has(b'T') {
        window_pane_trim_history_id(wp);
        return cmd_retval::CMD_RETURN_NORMAL;
    }

    if args.has(b'M') {
        return cmd_resize_pane_mouse_update(item, w);
    }

    if args.has(b'Z') {
        if window_is_zoomed_id(w) {
            window_unzoom_id(w, true);
        } else {
            window_zoom_id(wp);
        }
        server_redraw_window_id(w);
        return cmd_retval::CMD_RETURN_NORMAL;
    }
    if !layout_pane_is_floating(wp) {
        server_unzoom_window_id(w);
    }
    let lc = layout_pane_cell(wp).map(|(_, lc)| lc); // may have been replaced by unzoom

    if args.has(b'x') {
        let (wsx, _) = cmd_resize_pane_window_size(w);
        let x = match args.percentage(b'x', 0, PANE_MAXIMUM as i64, wsx as i64) {
            Ok(x) => x as i32,
            Err(cause) => {
                cmdq_error_id!(item, "width {}", cause.to_string_lossy());
                return cmd_retval::CMD_RETURN_ERROR;
            }
        };
        if layout_pane_is_floating(wp) {
            if let Err(cause) =
                layout_resize_floating_pane_to(wp, layout_type::LAYOUT_LEFTRIGHT, x as u32)
            {
                cmdq_error_id!(item, "size {}", cause);
                return cmd_retval::CMD_RETURN_ERROR;
            }
        } else {
            layout_resize_pane_to(wp, layout_type::LAYOUT_LEFTRIGHT, x as u32);
        }
    }
    if args.has(b'y') {
        let (_, wsy) = cmd_resize_pane_window_size(w);
        let mut y = match args.percentage(b'y', 0, PANE_MAXIMUM as i64, wsy as i64) {
            Ok(y) => y as i32,
            Err(cause) => {
                cmdq_error_id!(item, "height {}", cause.to_string_lossy());
                return cmd_retval::CMD_RETURN_ERROR;
            }
        };

        // The status line of a floating pane, and with separate borders of a tiled pane, is on
        // its border: it takes no row.
        let status = if layout_pane_is_floating(wp) || window_border_type_is_separate_id(w) {
            pane_status::PANE_STATUS_OFF as i32
        } else {
            window_get_pane_status_id(w)
        };
        let (yoff, sy) =
            with_state(|st| st.panes.with_any(wp, |p| (p.yoff, p.sy))).unwrap_or((0, 0));
        match pane_status::try_from(status) {
            Ok(pane_status::PANE_STATUS_TOP) => {
                if y != i32::MAX && yoff == 1 {
                    y += 1;
                }
            }
            Ok(pane_status::PANE_STATUS_BOTTOM) => {
                if y != i32::MAX && yoff as i64 + sy as i64 == wsy as i64 - 1 {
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
        if layout_pane_is_floating(wp) {
            if let Err(cause) =
                layout_resize_floating_pane_to(wp, layout_type::LAYOUT_TOPBOTTOM, y as u32)
            {
                cmdq_error_id!(item, "size {}", cause);
                return cmd_retval::CMD_RETURN_ERROR;
            }
        } else {
            layout_resize_pane_to(wp, layout_type::LAYOUT_TOPBOTTOM, y as u32);
        }
    }

    for &flag in b"UDLR" {
        if !args.has(flag) {
            continue;
        }

        let text = match args.flag_values(flag).last().and_then(args_value::as_bytes) {
            Some(text) => text,
            None if args.count() == 0 => &b"1"[..],
            None => args.string(0).map_or(&b""[..], CStr::to_bytes),
        };

        let mut adjust = match std::str::from_utf8(text)
            .map_err(|_| c"invalid")
            .and_then(|text| strtonum_(text, i32::MIN, i32::MAX))
        {
            Ok(n) => n,
            Err(errstr) => {
                cmdq_error_id!(item, "adjustment {}", errstr.to_string_lossy());
                return cmd_retval::CMD_RETURN_ERROR;
            }
        };

        let type_ = if flag == b'L' || flag == b'R' {
            layout_type::LAYOUT_LEFTRIGHT
        } else {
            layout_type::LAYOUT_TOPBOTTOM
        };

        if layout_pane_is_floating(wp) {
            let opposite = flag == b'L' || flag == b'U';

            if let Err(cause) = layout_resize_floating_pane(wp, type_, adjust, opposite) {
                cmdq_error_id!(item, "adjustment {}", cause);
                return cmd_retval::CMD_RETURN_ERROR;
            }
        } else {
            if flag == b'L' || flag == b'U' {
                // C negates an int that can be INT_MIN.
                adjust = adjust.wrapping_neg();
            }
            layout_resize_pane(wp, type_, adjust, true);
        }
    }

    if lc.is_some_and(|lc| layout_cell_has_parent(w, lc)) {
        layout_fix_offsets(w);
    }
    layout_fix_panes(w, None);
    events_fire_window("window-layout-changed", w);
    server_redraw_window_id(w);

    cmd_retval::CMD_RETURN_NORMAL
}

/// The mouse event of the key event of an item (a copy), or none if the item is gone.
pub fn cmd_resize_pane_item_mouse(item: CmdqItemId) -> Option<mouse_event> {
    cmdq_get_event_id(item).map(|event| event.m)
}

/// Set what a mouse drag of a client does on each move, or clear it (`Off`).
pub fn cmd_resize_pane_set_drag(c: ClientId, update: MouseDragUpdate) {
    with_state(|st| {
        st.clients
            .with_mut_any(c, |c| c.tty.mouse_drag_update = update)
    });
}

/// resize-pane -M: `w` is the window of the target.
fn cmd_resize_pane_mouse_update(item: CmdqItemId, w: WindowId) -> cmd_retval {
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
        cmd_resize_pane_set_drag(c, MouseDragUpdate::ResizeTiled);
        cmd_resize_pane_mouse_tiled(c, &m);
        return cmd_retval::CMD_RETURN_NORMAL;
    }

    window_redraw_active_switch_id(w, wp, true);
    window_set_active_pane_id(w, wp, true);

    cmd_resize_pane_set_drag(c, MouseDragUpdate::ResizeFloating);
    cmd_resize_pane_mouse_move_floating(c, &m);
    cmd_retval::CMD_RETURN_NORMAL
}

/// The column `x` (with the offset of the window already added) less a side status line: after one
/// at the left edge, and before one at the right edge.
fn mouse_past_side(m: &mouse_event, x: i64) -> i64 {
    let (at, width) = (i64::from(m.sideat), i64::from(m.sidewidth));
    match at {
        0 if x >= width => x - width,
        1.. if x >= at => at - 1,
        _ => x,
    }
}

/// Move the position of the mouse in the client to a position in the window: `m.x + m.ox` and so
/// on, less the status lines, the side status line and the sidebar. The sums are made in 64 bits, a client can send any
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
    (mouse_past_side(m, x), y)
}

/// The position of the mouse in the window, kept inside the part of the window that the client
/// shows: `(ox, oy, width, height)`, of a size that is not zero. A client can send any position.
fn mouse_position_in_view(m: &mouse_event, view: (u32, u32, u32, u32)) -> (i64, i64) {
    let (ox, oy, width, height) = view;
    let mut x = i64::from(m.x) - i64::from(m.sidebar);
    let mut y = i64::from(m.y);
    if m.sideat == 0 {
        x -= i64::from(m.sidewidth);
    }
    if m.statusat == 0 {
        y -= i64::from(m.statuslines);
    }
    (
        x.clamp(0, i64::from(width) - 1) + i64::from(ox),
        y.clamp(0, i64::from(height) - 1) + i64::from(oy),
    )
}

/// Drag the top border to move a floating pane (the pane the drag started in) or any other border
/// to resize it. Drag a corner to resize in both directions. On the bottom border, the first two
/// and last two cells act as corners. This is the update of `MouseDragUpdate::ResizeFloating`.
pub fn cmd_resize_pane_mouse_move_floating(c: ClientId, m: &mouse_event) {
    let min = PANE_MINIMUM as i64;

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
    let Some(lcg) = layout_pane_geometry(wp) else {
        return;
    };
    let Some((sx, sy, wxoff, wyoff, wp_sb)) = with_state(|st| {
        st.panes.with_any(wp, |p| {
            (
                p.sx as i64,
                p.sy as i64,
                p.xoff as i64,
                p.yoff as i64,
                (p.scrollbar_style.width + p.scrollbar_style.pad) as i64,
            )
        })
    }) else {
        return;
    };
    let Some(sb_pos) = with_state(|st| st.windows.with_any(w, |win| win.sb_pos)) else {
        return;
    };
    let (lcsx, lcsy) = (lcg.sx as i64, lcg.sy as i64);
    let (lcxoff, lcyoff) = (lcg.xoff as i64, lcg.yoff as i64);

    // The left and right borders are outside the scrollbar.
    let mut left = wxoff - 1;
    let mut right = wxoff + sx;
    let top = wyoff - 1;
    let bottom = wyoff + sy;
    if window_pane_scrollbar_reserve_id(wp) {
        if sb_pos == PANE_SCROLLBARS_LEFT {
            left -= wp_sb;
        } else if sb_pos == PANE_SCROLLBARS_RIGHT {
            right += wp_sb;
        }
    }

    // Keep the drag inside the part of the window that the client can see.
    let Some(((_, ox, oy, width, height), drag_x, drag_y)) = with_state(|st| {
        st.clients.with_any(c, |c| {
            let tty = &c.tty;
            (tty_window_offset(tty), tty.mouse_drag_x, tty.mouse_drag_y)
        })
    }) else {
        return;
    };
    if width == 0 || height == 0 {
        return;
    }
    let (x, y) = mouse_position_in_view(m, (ox, oy, width, height));

    // The grabbed cell stays on its border as the pane changes. (It is an int in C.)
    let (lx, ly) = (i64::from(drag_x as i32), i64::from(drag_y as i32));

    // A grabbed position that a client made up gives no size or offset past the largest window.
    let max = i64::from(WINDOW_MAXIMUM);
    let size = |v: i64| v.clamp(min, max) as u32;
    let off = |v: i64| v.clamp(-max, max) as i32;

    let (mut new_sx, mut new_sy) = (lcsx as u32, lcsy as u32);
    let (mut new_xoff, mut new_yoff) = (lcxoff as i32, lcyoff as i32);
    if lx == left && ly == top {
        // Top left corner.
        new_sx = size(lcsx + (lx - x));
        new_sy = size(lcsy + (ly - y));
        new_xoff = off(lcxoff + (x - lx));
        new_yoff = off(lcyoff + (y - ly));
    } else if lx == right && ly == top {
        // Top right corner.
        new_sx = size(lcsx + (x - lx));
        new_sy = size(lcsy + (ly - y));
        new_yoff = off(lcyoff + (y - ly));
    } else if (lx == left || lx == left + 1) && ly == bottom {
        // Bottom left corner.
        if lcsy + (y - ly) < min {
            return;
        }
        new_sx = size(lcsx + (lx - x));
        new_sy = size(lcsy + (y - ly));
        new_xoff = off(lcxoff + (x - lx));
    } else if (lx == right || lx == right - 1) && ly == bottom {
        // Bottom right corner.
        new_sx = size(lcsx + (x - lx));
        new_sy = size(lcsy + (y - ly));
    } else if lx == right {
        // Right border.
        if lcsx + (x - lx) < min {
            return;
        }
        new_sx = size(lcsx + (x - lx));
    } else if lx == left {
        // Left border.
        if lcsx + (lx - x) < min {
            return;
        }
        new_sx = size(lcsx + (lx - x));
        new_xoff = off(lcxoff + (x - lx));
    } else if ly == bottom {
        // Bottom border.
        if lcsy + (y - ly) < min {
            return;
        }
        new_sy = size(lcsy + (y - ly));
    } else if ly == top {
        // Top border (move instead of resize).
        new_xoff = off(lcxoff + (x - lx));
        new_yoff = off(lcyoff + (y - ly));
    } else {
        return;
    }

    let old = window_pane_place_id(wp);
    layout_set_pane_geometry(
        wp,
        layout_geometry {
            sx: new_sx,
            sy: new_sy,
            xoff: new_xoff,
            yoff: new_yoff,
        },
    );
    layout_fix_panes(w, None);

    // Advance the grab point only along the edges that are resized.
    if let Some((new_wxoff, new_wyoff, new_wsx, new_wsy)) = with_state(|st| {
        st.panes.with_any(wp, |p| {
            (
                i64::from(p.xoff),
                i64::from(p.yoff),
                i64::from(p.sx),
                i64::from(p.sy),
            )
        })
    }) {
        let mut dx = new_wxoff - wxoff;
        let mut dy = new_wyoff - wyoff;
        if lx == right || (ly == bottom && lx == right - 1) {
            dx += new_wsx - sx;
        }
        if ly == bottom {
            dy += new_wsy - sy;
        }
        with_state(|st| {
            st.clients.with_mut_any(c, |c| {
                c.tty.mouse_drag_x = c.tty.mouse_drag_x.wrapping_add(dx as u32);
                c.tty.mouse_drag_y = c.tty.mouse_drag_y.wrapping_add(dy as u32);
            })
        });
    }

    if let Some(old) = old {
        window_redraw_floating_pane(wp, old);
    }
    server_redraw_window_borders_id(w);
}

/// Resize the tiled panes at the border of a mouse drag. This is the update of
/// `MouseDragUpdate::ResizeTiled`.
pub fn cmd_resize_pane_mouse_tiled(c: ClientId, m: &mouse_event) {
    const OFFSETS: [[i32; 2]; 5] = [[0, 0], [0, 1], [1, 0], [0, -1], [-1, 0]];
    let mut ncells: u32 = 0;
    let mut cells = [None; OFFSETS.len()];
    let mut resizes: u32 = 0;

    let Some(w) = mouse_window(m)
        .and_then(|(_, wl)| wl)
        .and_then(winlink_window)
    else {
        cmd_resize_pane_set_drag(c, MouseDragUpdate::Off);
        return;
    };

    let mut y: u32 = m.y.wrapping_add(m.oy);
    let x: u32 = m.x.saturating_sub(m.sidebar).wrapping_add(m.ox);
    let x = mouse_past_side(m, i64::from(x)) as u32;
    if m.statusat == 0 && y >= m.statuslines {
        y = y.wrapping_sub(m.statuslines);
    } else if m.statusat > 0 && y >= m.statusat as u32 {
        y = (m.statusat - 1) as u32;
    }
    let mut ly: u32 = m.ly.wrapping_add(m.oy);
    let lx: u32 = m.lx.saturating_sub(m.sidebar).wrapping_add(m.ox);
    let lx = mouse_past_side(m, i64::from(lx)) as u32;
    if m.statusat == 0 && ly >= m.statuslines {
        ly = ly.wrapping_sub(m.statuslines);
    } else if m.statusat > 0 && ly >= m.statusat as u32 {
        ly = (m.statusat - 1) as u32;
    }

    for offset in OFFSETS {
        let Some(lc) = layout_search_by_border(
            w,
            (lx as i32 + offset[0]).max(0) as u32,
            (ly as i32 + offset[1]).max(0) as u32,
        ) else {
            continue;
        };

        if cells[..ncells as usize].contains(&Some(lc)) {
            continue;
        }

        cells[ncells as usize] = Some(lc);
        ncells += 1;
    }
    if ncells == 0 {
        return;
    }

    for i in 0..ncells {
        let Some(lc) = cells[i as usize] else {
            continue;
        };
        let Some(type_) = layout_parent_type(w, lc) else {
            continue;
        };
        if y != ly && type_ == layout_type::LAYOUT_TOPBOTTOM {
            layout_resize_layout(w, lc, type_, (y as i32).wrapping_sub(ly as i32), false);
            resizes += 1;
        } else if x != lx && type_ == layout_type::LAYOUT_LEFTRIGHT {
            layout_resize_layout(w, lc, type_, (x as i32).wrapping_sub(lx as i32), false);
            resizes += 1;
        }
    }
    if resizes != 0 {
        server_redraw_window_id(w);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_window_position_of_the_mouse_is_after_the_sidebar_and_the_status_line() {
        let mut m = mouse_event::default();
        (m.ox, m.oy, m.statusat, m.statuslines) = (2, 3, 0, 1);
        assert_eq!(cmd_resize_pane_mouse_position(&m, 10, 5), (12, 7));
        m.sidebar = 26;
        assert_eq!(cmd_resize_pane_mouse_position(&m, 36, 5), (12, 7));
        // A drag that goes into the sidebar stays at the left edge of the window.
        assert_eq!(cmd_resize_pane_mouse_position(&m, 3, 5), (2, 7));
    }
}
