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
#![deny(clippy::undocumented_unsafe_blocks)]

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

        let status = window_get_pane_status_id(w);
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
    let item = cmdq_item_ptr(item);
    if item.is_null() {
        return None;
    }
    // SAFETY: the table gave the pointer of an item just now. The key event is a field of its
    // state, and the mouse event is a plain value that is copied out.
    Some(unsafe { (*cmdq_get_event(item)).m })
}

/// Set the function that a mouse drag of a client calls, or clear it.
pub fn cmd_resize_pane_set_drag(
    c: ClientId,
    update: Option<unsafe fn(*mut client, *mut mouse_event)>,
) {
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
        cmd_resize_pane_set_drag(c, Some(cmd_resize_pane_mouse_resize_tiled));
        cmd_resize_pane_mouse_tiled(c, &m);
        return cmd_retval::CMD_RETURN_NORMAL;
    }

    window_redraw_active_switch_id(w, wp);
    window_set_active_pane_id(w, wp, true);

    cmd_resize_pane_set_drag(c, Some(cmd_resize_pane_mouse_resize_move_floating));
    cmd_resize_pane_mouse_move_floating(c, &m);
    cmd_retval::CMD_RETURN_NORMAL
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

/// The callback of the mouse drag of a client that resizes or moves a floating pane (adapter for
/// the mouse code of the client, which calls it with pointers).
///
/// # Safety
/// `c` points to a live client and `m` to a valid mouse event.
unsafe fn cmd_resize_pane_mouse_resize_move_floating(c: *mut client, m: *mut mouse_event) {
    // SAFETY: as the caller says.
    let (c, m) = unsafe { (client_id_of(c), *m) };
    cmd_resize_pane_mouse_move_floating(c, &m);
}

/// Resize or move a floating pane (the pane the drag started in) with the mouse. A corner or border
/// of the pane is dragged; the top border moves the pane.
fn cmd_resize_pane_mouse_move_floating(c: ClientId, m: &mouse_event) {
    let min = PANE_MINIMUM as i64;

    let Some((wl, wp)) = mouse_window(m)
        .and_then(|(_, wl)| wl)
        .and_then(|wl| mouse_pane_in(wl, m).flatten().map(|wp| (wl, wp)))
    else {
        cmd_resize_pane_set_drag(c, None);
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
    let Some((wsx, wsy, sb_pos)) =
        with_state(|st| st.windows.with_any(w, |win| (win.sx, win.sy, win.sb_pos)))
    else {
        return;
    };
    let (lcsx, lcsy) = (lcg.sx as i64, lcg.sy as i64);
    let (lcxoff, lcyoff) = (lcg.xoff as i64, lcg.yoff as i64);

    // The left and right borders are outside the scrollbar.
    let mut left = wxoff - 1;
    let mut right = wxoff + sx;
    if window_pane_scrollbar_reserve_id(wp) {
        if sb_pos == PANE_SCROLLBARS_LEFT {
            left -= wp_sb;
        } else if sb_pos == PANE_SCROLLBARS_RIGHT {
            right += wp_sb;
        }
    }

    let (x, y) = cmd_resize_pane_mouse_position(m, m.x, m.y);
    let (lx, ly) = cmd_resize_pane_mouse_position(m, m.lx, m.ly);

    // A client can send any position: keep the sizes and offsets in the window (positions
    // that are not in the window would be a pane of any size).
    let size_x = |v: i64| v.max(min).min((wsx as i64).max(min)) as u32;
    let size_y = |v: i64| v.max(min).min((wsy as i64).max(min)) as u32;
    // The tty code adds the pane offsets as unsigned numbers (a pane has no negative offset
    // yet), so the pane stays at 0 or more.
    let off_x = |v: i64| v.clamp(0, wsx as i64) as i32;
    let off_y = |v: i64| v.clamp(0, wsy as i64) as i32;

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
    server_redraw_window_id(w);
    server_redraw_window_borders_id(w);
}

/// The callback of the mouse drag of a client that resizes the tiled panes (adapter for the mouse
/// code of the client, which calls it with pointers).
///
/// # Safety
/// `c` points to a live client and `m` to a valid mouse event.
unsafe fn cmd_resize_pane_mouse_resize_tiled(c: *mut client, m: *mut mouse_event) {
    // SAFETY: as the caller says.
    let (c, m) = unsafe { (client_id_of(c), *m) };
    cmd_resize_pane_mouse_tiled(c, &m);
}

fn cmd_resize_pane_mouse_tiled(c: ClientId, m: &mouse_event) {
    const OFFSETS: [[i32; 2]; 5] = [[0, 0], [0, 1], [1, 0], [0, -1], [-1, 0]];
    let mut ncells: u32 = 0;
    let mut cells = [None; OFFSETS.len()];
    let mut resizes: u32 = 0;

    let Some(w) = mouse_window(m)
        .and_then(|(_, wl)| wl)
        .and_then(winlink_window)
    else {
        cmd_resize_pane_set_drag(c, None);
        return;
    };

    let mut y: u32 = m.y.wrapping_add(m.oy);
    let x: u32 = m.x.saturating_sub(m.sidebar).wrapping_add(m.ox);
    if m.statusat == 0 && y >= m.statuslines {
        y = y.wrapping_sub(m.statuslines);
    } else if m.statusat > 0 && y >= m.statusat as u32 {
        y = (m.statusat - 1) as u32;
    }
    let mut ly: u32 = m.ly.wrapping_add(m.oy);
    let lx: u32 = m.lx.saturating_sub(m.sidebar).wrapping_add(m.ox);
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
