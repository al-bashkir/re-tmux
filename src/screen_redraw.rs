// Copyright (c) 2007 Nicholas Marriott <nicholas.marriott@gmail.com>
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
use crate::*;
use crate::options_::*;

const START_ISOLATE: *const u8 = c"\xe2\x81\xa6".as_ptr().cast();
const END_ISOLATE: *const u8 = c"\xe2\x81\xa9".as_ptr().cast();

// Border in relation to a pane.
#[repr(i32)]
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum screen_redraw_border_type {
    SCREEN_REDRAW_OUTSIDE,
    SCREEN_REDRAW_INSIDE,
    SCREEN_REDRAW_BORDER_LEFT,
    SCREEN_REDRAW_BORDER_RIGHT,
    SCREEN_REDRAW_BORDER_TOP,
    SCREEN_REDRAW_BORDER_BOTTOM,
}
const BORDER_MARKERS: [u8; 6] = [b' ', b' ', b'+', b',', b'.', b'-'];

/// Get cell border character.
pub unsafe fn screen_redraw_border_set(
    w: *mut window,
    wp: *mut window_pane,
    pane_lines: pane_lines,
    cell_type: cell_type,
    gc: *mut grid_cell,
) {
    unsafe {
        let mut idx: u32 = 0;

        if cell_type == cell_type::CELL_OUTSIDE && !(*w).fill_character.is_null() {
            utf8_copy(&mut (*gc).data, (*w).fill_character);
            return;
        }

        match pane_lines {
            pane_lines::PANE_LINES_NUMBER => {
                if cell_type == cell_type::CELL_OUTSIDE {
                    (*gc).attr |= grid_attr::GRID_ATTR_CHARSET;
                    utf8_set(
                        &mut (*gc).data,
                        CELL_BORDERS[cell_type::CELL_OUTSIDE as usize],
                    );
                    return;
                }
                (*gc).attr &= !grid_attr::GRID_ATTR_CHARSET;
                if !wp.is_null() && window_pane_index(wp, &raw mut idx) == 0 {
                    utf8_set(&mut (*gc).data, b'0' + ((idx % 10) as u8));
                } else {
                    utf8_set(&mut (*gc).data, b'*');
                }
            }
            pane_lines::PANE_LINES_DOUBLE => {
                (*gc).attr &= !grid_attr::GRID_ATTR_CHARSET;
                utf8_copy(&mut (*gc).data, tty_acs_double_borders(cell_type));
            }
            pane_lines::PANE_LINES_HEAVY => {
                (*gc).attr &= !grid_attr::GRID_ATTR_CHARSET;
                utf8_copy(&mut (*gc).data, tty_acs_heavy_borders(cell_type));
            }
            pane_lines::PANE_LINES_SIMPLE => {
                (*gc).attr &= !grid_attr::GRID_ATTR_CHARSET;
                utf8_set(&mut (*gc).data, SIMPLE_BORDERS[cell_type as usize]);
            }
            pane_lines::PANE_LINES_NONE | pane_lines::PANE_LINES_SPACES => {
                (*gc).attr &= !grid_attr::GRID_ATTR_CHARSET;
                utf8_set(&mut (*gc).data, b' ');
            }
            _ => {
                (*gc).attr |= grid_attr::GRID_ATTR_CHARSET;
                utf8_set(&mut (*gc).data, CELL_BORDERS[cell_type as usize]);
            }
        }
    }
}

/// Return true if the window has only two tiled panes, and set `type_` to the way they are split.
pub unsafe fn screen_redraw_two_panes(w: *mut window, type_: &mut layout_type) -> bool {
    unsafe {
        let mut count = 0;

        for wp in tailq_foreach::<_, discr_entry>(&raw mut (*w).panes).map(NonNull::as_ptr) {
            if window_pane_is_floating(wp)
                || (*wp).layout_cell.is_null()
            {
                continue;
            }
            count += 1;
            if count > 2 || (*(*wp).layout_cell).parent.is_null() {
                return false;
            }
            *type_ = (*(*(*wp).layout_cell).parent).type_;
        }
        count > 1
    }
}

/// Check if cell is on the border of a pane. The sums are in 64 bits: the offsets of a pane can be
/// anywhere in the 32 bit range (a layout string sets them).
pub unsafe fn screen_redraw_pane_border(
    ctx: *mut screen_redraw_ctx,
    wp: *mut window_pane,
    px: i32,
    py: i32,
) -> screen_redraw_border_type {
    unsafe {
        let oo = (*(*wp).window).options;
        let mut hsplit = false;
        let mut vsplit = false;
        let (xoff, yoff) = ((*wp).xoff as i64, (*wp).yoff as i64);
        let (sx, sy) = ((*wp).sx as i64, (*wp).sy as i64);
        let (px, py) = (px as i64, py as i64);
        let ex = xoff + sx;
        let ey = yoff + sy;
        let pane_status = pane_status::try_from(window_pane_get_pane_status(wp)).unwrap();
        let pane_scrollbars = (*ctx).pane_scrollbars;
        let mut sb_w: i64 = 0;
        let sb_pos = if pane_scrollbars != 0 {
            (*ctx).pane_scrollbars_pos
        } else {
            0
        };

        // Inside pane
        if px >= xoff && px < ex && py >= yoff && py < ey {
            return screen_redraw_border_type::SCREEN_REDRAW_INSIDE;
        }

        // A floating pane with no border has nothing around it.
        if window_pane_is_floating(wp) && window_pane_get_pane_lines(wp) == pane_lines::PANE_LINES_NONE {
            return screen_redraw_border_type::SCREEN_REDRAW_OUTSIDE;
        }

        // Are scrollbars enabled?
        if window_pane_show_scrollbar(wp, pane_scrollbars) {
            sb_w = ((*wp).scrollbar_style.width + (*wp).scrollbar_style.pad) as i64;
        }

        // Floating pane borders.
        if window_pane_is_floating(wp) {
            // The border goes around the scrollbar too.
            let mut left = xoff - 1;
            let mut right = xoff + sx;
            if sb_pos == PANE_SCROLLBARS_LEFT {
                left -= sb_w;
            } else {
                right += sb_w;
            }
            if py >= yoff - 1 && py <= yoff + sy {
                if px == left {
                    return screen_redraw_border_type::SCREEN_REDRAW_BORDER_LEFT;
                }
                if px == right {
                    return screen_redraw_border_type::SCREEN_REDRAW_BORDER_RIGHT;
                }
            }
            if px > left && px <= right {
                if py == yoff - 1 {
                    return screen_redraw_border_type::SCREEN_REDRAW_BORDER_TOP;
                }
                if py == yoff + sy {
                    return screen_redraw_border_type::SCREEN_REDRAW_BORDER_BOTTOM;
                }
            }
            return screen_redraw_border_type::SCREEN_REDRAW_OUTSIDE;
        }

        // Get pane indicator
        match pane_border_indicator::try_from(
            options_get_number_(oo, "pane-border-indicators") as i32
        ) {
            Ok(pane_border_indicator::PANE_BORDER_COLOUR)
            | Ok(pane_border_indicator::PANE_BORDER_BOTH) => {
                let mut split_type = layout_type::LAYOUT_WINDOWPANE;
                if screen_redraw_two_panes((*wp).window, &mut split_type) {
                    hsplit = split_type == layout_type::LAYOUT_LEFTRIGHT;
                    vsplit = split_type == layout_type::LAYOUT_TOPBOTTOM;
                }
            }
            _ => (),
        }

        // Left/right borders. The sy / 2 test is to colour only half the active window's border
        // when there are two panes.
        if (yoff == 0 || py >= yoff - 1) && py <= ey {
            if sb_pos == PANE_SCROLLBARS_LEFT {
                if xoff - sb_w == 0 && px == sx + sb_w && (!hsplit || py <= sy / 2) {
                    return screen_redraw_border_type::SCREEN_REDRAW_BORDER_RIGHT;
                }
                if xoff - sb_w != 0 {
                    if px == xoff - sb_w - 1 && (!hsplit || py > sy / 2) {
                        return screen_redraw_border_type::SCREEN_REDRAW_BORDER_LEFT;
                    }
                    if px == xoff + sx + sb_w - 1 {
                        return screen_redraw_border_type::SCREEN_REDRAW_BORDER_RIGHT;
                    }
                }
            } else {
                // sb_pos == PANE_SCROLLBARS_RIGHT or disabled
                if xoff == 0 && px == sx + sb_w && (!hsplit || py <= sy / 2) {
                    return screen_redraw_border_type::SCREEN_REDRAW_BORDER_RIGHT;
                }
                if xoff != 0 {
                    if px == xoff - 1 && (!hsplit || py > sy / 2) {
                        return screen_redraw_border_type::SCREEN_REDRAW_BORDER_LEFT;
                    }
                    if px == xoff + sx + sb_w {
                        return screen_redraw_border_type::SCREEN_REDRAW_BORDER_RIGHT;
                    }
                }
            }
        }

        // Top/bottom borders
        if vsplit && pane_status == pane_status::PANE_STATUS_OFF {
            if yoff == 0 && py == sy && px <= sx / 2 {
                return screen_redraw_border_type::SCREEN_REDRAW_BORDER_BOTTOM;
            }
            if yoff != 0 && py == yoff - 1 && px > sx / 2 {
                return screen_redraw_border_type::SCREEN_REDRAW_BORDER_TOP;
            }
        } else if sb_pos == PANE_SCROLLBARS_LEFT {
            if (xoff - sb_w == 0 || px >= xoff - sb_w) && (px <= ex || (sb_w != 0 && px < ex + sb_w))
            {
                if pane_status != pane_status::PANE_STATUS_BOTTOM && yoff != 0 && py == yoff - 1 {
                    return screen_redraw_border_type::SCREEN_REDRAW_BORDER_TOP;
                }
                if pane_status != pane_status::PANE_STATUS_TOP && py == ey {
                    return screen_redraw_border_type::SCREEN_REDRAW_BORDER_BOTTOM;
                }
            }
        } else {
            // sb_pos == PANE_SCROLLBARS_RIGHT
            if (xoff == 0 || px >= xoff) && (px <= ex || (sb_w != 0 && px < ex + sb_w)) {
                if pane_status != pane_status::PANE_STATUS_BOTTOM && yoff != 0 && py == yoff - 1 {
                    return screen_redraw_border_type::SCREEN_REDRAW_BORDER_TOP;
                }
                if pane_status != pane_status::PANE_STATUS_TOP && py == ey {
                    return screen_redraw_border_type::SCREEN_REDRAW_BORDER_BOTTOM;
                }
            }
        }

        // Outside pane
        screen_redraw_border_type::SCREEN_REDRAW_OUTSIDE
    }
}

/// Check if a cell is on a border of the pane `wp` or, for a tiled pane, of any tiled pane.
pub unsafe fn screen_redraw_cell_border(
    ctx: *mut screen_redraw_ctx,
    wp: *mut window_pane,
    px: i32,
    py: i32,
) -> i32 {
    unsafe {
        let c = (*ctx).c;
        let w = (*(*(*c).session).curw).window;
        let sx = (*w).sx as i32;
        let mut sy = (*w).sy as i32;
        let sb_pos = if (*ctx).pane_scrollbars != 0 {
            (*ctx).pane_scrollbars_pos
        } else {
            0
        };
        let sb_w = ((*wp).scrollbar_style.width + (*wp).scrollbar_style.pad) as i64;

        if window_pane_get_pane_status(wp) == pane_status::PANE_STATUS_BOTTOM as i32 {
            sy -= 1;
        }

        // For floating panes, only check the pane itself.
        if window_pane_is_floating(wp) {
            return screen_redraw_cell_border1(ctx, sb_pos, sb_w, wp, px, py).max(0);
        }

        // Outside the window or on the window border?
        if px > sx || py > sy {
            return 0;
        }
        if px == sx || py == sy {
            return 1;
        }

        // If checking a cell from a tiled pane, ignore floating panes because two side-by-side or
        // top-bottom panes share a border which is used to do split colouring. Essentially, treat
        // all tiled panes as being in a single z-index.
        for wp2 in tailq_foreach::<_, discr_zentry>(&raw mut (*w).z_index).map(NonNull::as_ptr) {
            if !window_pane_is_visible(wp2) || window_pane_is_floating(wp2) {
                continue;
            }
            let n = screen_redraw_cell_border1(ctx, sb_pos, sb_w, wp2, px, py);
            if n != -1 {
                return n;
            }
        }
        0
    }
}

/// Check a single cell position against the pane `wp`: 0 if it is inside the pane, 1 if it is on
/// the border, -1 if it is not near the pane.
unsafe fn screen_redraw_cell_border1(
    ctx: *mut screen_redraw_ctx,
    sb_pos: i32,
    sb_w: i64,
    wp: *mut window_pane,
    px: i32,
    py: i32,
) -> i32 {
    unsafe {
        let (xoff, yoff) = ((*wp).xoff as i64, (*wp).yoff as i64);
        let (psx, psy) = ((*wp).sx as i64, (*wp).sy as i64);
        let (pxl, pyl) = (px as i64, py as i64);

        if sb_pos == PANE_SCROLLBARS_LEFT {
            if (pxl < xoff - 1 - sb_w || pxl > xoff + psx) && (pyl < yoff - 1 || pyl > yoff + psy) {
                return -1;
            }
        } else if (pxl < xoff - 1 || pxl > xoff + psx + sb_w) && (pyl < yoff - 1 || pyl > yoff + psy) {
            // PANE_SCROLLBARS_RIGHT or off.
            return -1;
        }
        match screen_redraw_pane_border(ctx, wp, px, py) {
            screen_redraw_border_type::SCREEN_REDRAW_INSIDE => 0,
            screen_redraw_border_type::SCREEN_REDRAW_OUTSIDE => -1,
            _ => 1,
        }
    }
}

/// Work out type of border cell from surrounding cells.
pub unsafe fn screen_redraw_type_of_cell(
    ctx: *mut screen_redraw_ctx,
    wp: *mut window_pane,
    px: i32,
    py: i32,
) -> cell_type {
    unsafe {
        let c = (*ctx).c;
        let pane_status = pane_status::try_from(window_pane_get_pane_status(wp)).unwrap();
        let w = (*(*(*c).session).curw).window;
        let sx = (*w).sx as i32;
        let mut sy = (*w).sy as i32;
        let mut borders = 0;

        // Is this outside the window?
        if pane_status == pane_status::PANE_STATUS_BOTTOM {
            sy -= 1;
        }
        if px > sx || py > sy {
            return cell_type::CELL_OUTSIDE;
        }

        // Construct a bitmask of whether the cells to the left (bit 4), right,
        // top, and bottom (bit 1) of this cell are borders.
        let border = |x: i32, y: i32| screen_redraw_cell_border(ctx, wp, x, y) != 0;
        if !window_pane_is_floating(wp) {
            if px == 0 || border(px - 1, py) {
                borders |= 8;
            }
            if px <= sx && border(px + 1, py) {
                borders |= 4;
            }
            match pane_status {
                pane_status::PANE_STATUS_TOP => {
                    if py != 0 && border(px, py - 1) {
                        borders |= 2;
                    }
                    if border(px, py + 1) {
                        borders |= 1;
                    }
                }
                pane_status::PANE_STATUS_BOTTOM => {
                    if py == 0 || border(px, py - 1) {
                        borders |= 2;
                    }
                    if py != sy && border(px, py + 1) {
                        borders |= 1;
                    }
                }
                _ => {
                    if py == 0 || border(px, py - 1) {
                        borders |= 2;
                    }
                    if border(px, py + 1) {
                        borders |= 1;
                    }
                }
            }
        } else {
            if border(px - 1, py) {
                borders |= 8;
            }
            if px <= sx && border(px + 1, py) {
                borders |= 4;
            }
            match pane_status {
                pane_status::PANE_STATUS_TOP => {
                    if py != 0 && border(px, py - 1) {
                        borders |= 2;
                    }
                    if border(px, py + 1) {
                        borders |= 1;
                    }
                }
                pane_status::PANE_STATUS_BOTTOM => {
                    if border(px, py - 1) {
                        borders |= 2;
                    }
                    if py != sy && border(px, py + 1) {
                        borders |= 1;
                    }
                }
                _ => {
                    if border(px, py - 1) {
                        borders |= 2;
                    }
                    if border(px, py + 1) {
                        borders |= 1;
                    }
                }
            }
        }

        // Figure out what kind of border this cell is. Only one bit set
        // doesn't make sense (can't have a border cell with no others
        // connected).
        match borders {
            15 => cell_type::CELL_JOIN,        // 1111, left right top bottom
            14 => cell_type::CELL_BOTTOMJOIN,  // 1110, left right top
            13 => cell_type::CELL_TOPJOIN,     // 1101, left right bottom
            12 => cell_type::CELL_LEFTRIGHT,   // 1100, left right
            11 => cell_type::CELL_RIGHTJOIN,   // 1011, left top bottom
            10 => cell_type::CELL_BOTTOMRIGHT, // 1010, left top
            9 => cell_type::CELL_TOPRIGHT,     // 1001, left bottom
            7 => cell_type::CELL_LEFTJOIN,     // 0111, right top bottom
            6 => cell_type::CELL_BOTTOMLEFT,   // 0110, right top
            5 => cell_type::CELL_TOPLEFT,      // 0101, right bottom
            3 => cell_type::CELL_TOPBOTTOM,    // 0011, top bottom
            _ => cell_type::CELL_OUTSIDE,
        }
    }
}

/// Check if cell inside a pane.
pub unsafe fn screen_redraw_check_cell(
    ctx: *mut screen_redraw_ctx,
    px: i32,
    py: i32,
    wpp: *mut *mut window_pane,
) -> cell_type {
    unsafe {
        let c = (*ctx).c;
        let w = (*(*(*c).session).curw).window;
        let mut wp: *mut window_pane = null_mut();
        let pane_scrollbars = (*ctx).pane_scrollbars;
        let sb_pos = (*ctx).pane_scrollbars_pos;
        let sx = (*w).sx as i32;
        let sy = (*w).sy as i32;
        let (pxl, pyl) = (px as i64, py as i64);

        *wpp = null_mut();

        // Outside the window.
        if px > sx || py > sy {
            return cell_type::CELL_OUTSIDE;
        }

        // Find the pane highest in the Z index at this point.
        for cand in tailq_foreach::<_, discr_zentry>(&raw mut (*w).z_index).map(NonNull::as_ptr) {
            if window_pane_is_floating(cand) && (px >= sx || py >= sy)
            {
                // Clip floating panes to the window.
                continue;
            }
            let sb_w = ((*cand).scrollbar_style.width + (*cand).scrollbar_style.pad) as i64;
            let (xoff, yoff) = ((*cand).xoff as i64, (*cand).yoff as i64);
            let (psx, psy) = ((*cand).sx as i64, (*cand).sy as i64);
            let found = if sb_pos == PANE_SCROLLBARS_LEFT {
                pxl >= xoff - 1 - sb_w && pxl <= xoff + psx && pyl >= yoff - 1 && pyl <= yoff + psy
            } else {
                // PANE_SCROLLBARS_RIGHT or none.
                pxl >= xoff - 1 && pxl <= xoff + psx + sb_w && pyl >= yoff - 1 && pyl <= yoff + psy
            };
            if found {
                wp = cand;
                break;
            }
        }
        let start = if !wp.is_null() {
            wp
        } else {
            wp = server_client_get_pane(c);
            wp
        };
        if wp.is_null() {
            return cell_type::CELL_OUTSIDE;
        }

        // On the window border.
        if px == sx || py == sy {
            return screen_redraw_type_of_cell(ctx, wp, px, py);
        }

        // If this is a tiled pane, then only check other tiled panes. This is necessary if there
        // are two side-by-side or top-bottom panes with a shared border and half the shared border
        // is the active border.
        let tiled_only = !window_pane_is_floating(wp);

        // Loop until back to start.
        loop {
            'next: {
                if !window_pane_is_visible(wp)
                    || (tiled_only && window_pane_is_floating(wp))
                {
                    break 'next;
                }
                *wpp = wp;

                let sb_w = ((*wp).scrollbar_style.width + (*wp).scrollbar_style.pad) as i64;
                let (xoff, yoff) = ((*wp).xoff as i64, (*wp).yoff as i64);
                let (psx, psy) = ((*wp).sx as i64, (*wp).sy as i64);
                if sb_pos == PANE_SCROLLBARS_LEFT {
                    if (pxl < xoff - 1 - sb_w || pxl > xoff + psx)
                        && (pyl < yoff - 1 || pyl > yoff + psy)
                    {
                        break 'next;
                    }
                } else if (pxl < xoff - 1 || pxl > xoff + psx + sb_w)
                    && (pyl < yoff - 1 || pyl > yoff + psy)
                {
                    // PANE_SCROLLBARS_RIGHT or none.
                    break 'next;
                }

                // Pane border status inside top/bottom border is CELL_INSIDE so it doesn't get
                // overdrawn by a border line. The position is a window position.
                let pane_status = window_pane_get_pane_status(wp);
                if pane_status != pane_status::PANE_STATUS_OFF as i32 {
                    let line = if pane_status == pane_status::PANE_STATUS_TOP as i32 {
                        yoff - 1
                    } else {
                        yoff + psy
                    };
                    let left = xoff + 2;
                    let right = xoff + 2 + (*wp).status_size as i64 - 1;
                    if pyl == line && pxl >= left && pxl <= right {
                        return cell_type::CELL_INSIDE;
                    }
                }

                // Check if CELL_SCROLLBAR.
                if window_pane_show_scrollbar(wp, pane_scrollbars) {
                    // Check if py could lie within a scrollbar. If the pane is at the top then py
                    // == 0 to sy; if the pane is not at the top, then yoff to yoff + sy.
                    if (yoff == 0 && pyl < psy) || (pyl >= yoff && pyl < yoff + psy) {
                        // Check if px lies within a scrollbar.
                        if (sb_pos == PANE_SCROLLBARS_RIGHT
                            && (pxl >= xoff + psx && pxl < xoff + psx + sb_w))
                            || (sb_pos == PANE_SCROLLBARS_LEFT && (pxl >= xoff - sb_w && pxl < xoff))
                        {
                            return cell_type::CELL_SCROLLBAR;
                        }
                    }
                }

                // If definitely inside, return. If not on border, skip.
                // Otherwise work out the cell.
                match screen_redraw_pane_border(ctx, wp, px, py) {
                    screen_redraw_border_type::SCREEN_REDRAW_INSIDE => {
                        return cell_type::CELL_INSIDE;
                    }
                    screen_redraw_border_type::SCREEN_REDRAW_OUTSIDE => break 'next,
                    _ => return screen_redraw_type_of_cell(ctx, wp, px, py),
                }
            }
            // next
            wp = tailq_next::<_, _, discr_zentry>(wp);
            if wp.is_null() {
                wp = tailq_first(&raw mut (*w).z_index);
            }
            if wp == start {
                break;
            }
        }

        cell_type::CELL_OUTSIDE
    }
}

/// Check if the border of a particular pane.
pub unsafe fn screen_redraw_check_is(
    ctx: *mut screen_redraw_ctx,
    px: i32,
    py: i32,
    wp: *mut window_pane,
) -> bool {
    unsafe {
        if wp.is_null() {
            return false; // No active pane.
        }
        let border = screen_redraw_pane_border(ctx, wp, px, py);
        border != screen_redraw_border_type::SCREEN_REDRAW_INSIDE
            && border != screen_redraw_border_type::SCREEN_REDRAW_OUTSIDE
    }
}

/// Update pane status.
pub unsafe fn screen_redraw_make_pane_status(
    c: *mut client,
    wp: NonNull<window_pane>,
    rctx: *mut screen_redraw_ctx,
    pane_lines: pane_lines,
) -> i32 {
    unsafe {
        let w = (*wp.as_ptr()).window;
        let mut gc: grid_cell = std::mem::zeroed();
        let mut width: u32;
        let mut px: i32;
        let mut py: i32;
        let mut ctx: MaybeUninit<screen_write_ctx> = MaybeUninit::uninit();
        let mut old: screen;
        let pane_status = window_pane_get_pane_status(wp.as_ptr());
        let pane_scrollbars = (*rctx).pane_scrollbars;
        let mut sb_w = 0;

        if pane_status == pane_status::PANE_STATUS_OFF as i32 {
            (*wp.as_ptr()).status_size = 0;
            return 0;
        }

        if window_pane_show_scrollbar(wp.as_ptr(), pane_scrollbars) {
            sb_w = ((*wp.as_ptr()).scrollbar_style.width + (*wp.as_ptr()).scrollbar_style.pad) as u32;
        }

        let ft = format_create(
            c,
            null_mut(),
            (FORMAT_PANE | (*wp.as_ptr()).id) as i32,
            format_flags::FORMAT_STATUS,
        );
        format_defaults(
            ft,
            c,
            NonNull::new((*c).session),
            NonNull::new((*(*c).session).curw),
            Some(wp),
        );

        let wp = wp.as_ptr();
        let border_name = if wp == server_client_get_pane(c) {
            c!("pane-active-border-style")
        } else {
            c!("pane-border-style")
        };
        style_apply(&mut gc, (*wp).options, border_name, ft);
        let fmt = options_get_string_((*wp).options, "pane-border-format");

        let expanded = format_expand_time(ft, fmt);
        if (*wp).sx < 4 {
            width = 0;
        } else {
            width = (*wp).sx + sb_w - 2;
        }
        // Keep the status line inside the window: a pane can reach beyond the right edge. C
        // subtracts the scrollbar width again, which cuts the line of a tiled pane at the right
        // edge (its width includes the scrollbar).
        let max_width = (((*w).sx as i64) - ((*wp).xoff as i64 + 2)).max(0);
        width = width.min(max_width as u32);
        (*wp).status_size = width as usize;

        old = (*wp).status_screen.clone();
        screen_init(&raw mut (*wp).status_screen, width, 1, 0);
        (*wp).status_screen.mode = mode_flag::empty();

        screen_write_start(ctx.as_mut_ptr(), &raw mut (*wp).status_screen);

        for i in 0..width {
            px = (*wp).xoff.wrapping_add(2).wrapping_add(i as i32);
            if pane_status == pane_status::PANE_STATUS_TOP as i32 {
                py = (*wp).yoff.wrapping_sub(1);
            } else {
                py = (*wp).yoff.wrapping_add((*wp).sy as i32);
            }
            let cell_type = screen_redraw_type_of_cell(rctx, wp, px, py);
            screen_redraw_border_set(w, wp, pane_lines, cell_type, &raw mut gc);
            screen_write_cell(ctx.as_mut_ptr(), &raw const gc);
        }
        gc.attr &= !grid_attr::GRID_ATTR_CHARSET;

        screen_write_cursormove(ctx.as_mut_ptr(), 0, 0, 0);
        let sle = &raw mut (*wp).border_status_line;
        style_ranges_free(&raw mut (*sle).ranges);
        format_draw(
            ctx.as_mut_ptr(),
            &raw mut gc,
            width,
            &cstr_to_str(expanded),
            &raw mut (*sle).ranges,
            0,
        );

        screen_write_stop(ctx.as_mut_ptr());
        format_free(ft);

        free_((*sle).expanded);
        (*sle).expanded = expanded;

        if grid_compare((*wp).status_screen.grid, old.grid) == 0 {
            screen_free(&raw mut old);
            return 0;
        }
        screen_free(&raw mut old);
        1
    }
}

/// Draw pane status.
pub unsafe fn screen_redraw_draw_pane_status(ctx: *mut screen_redraw_ctx) {
    unsafe {
        let c = (*ctx).c;
        let w = (*(*(*c).session).curw).window;
        let tty = &raw mut (*c).tty;
        log_debug!(
            "{}: {} @{}",
            "screen_redraw_draw_pane_status",
            _s((*c).name),
            (*w).id,
        );

        for wp in tailq_foreach::<_, discr_entry>(&raw mut (*w).panes).map(NonNull::as_ptr) {
            if !window_pane_is_visible(wp) {
                continue;
            }
            let s = &raw mut (*wp).status_screen;

            let size: u32 = (*wp).status_size as u32;
            let pane_status = window_pane_get_pane_status(wp);
            if pane_status == pane_status::PANE_STATUS_OFF as i32 {
                continue;
            }
            let mut yoff: i32 = if pane_status == pane_status::PANE_STATUS_TOP as i32 {
                (*wp).yoff.wrapping_sub(1)
            } else {
                (*wp).yoff.wrapping_add((*wp).sy as i32)
            };
            let xoff: i32 = (*wp).xoff.wrapping_add(2);
            let (ox, oy) = ((*ctx).ox, (*ctx).oy);

            if yoff < oy || yoff >= oy.wrapping_add((*ctx).sy as i32) {
                continue;
            }
            let Some((x, width)) = screen_redraw_visible_span(xoff, size, ox, (*ctx).sx) else {
                continue;
            };

            // The ranges are in window positions; the status screen starts at xoff.
            let r = screen_redraw_get_visible_ranges(wp, x, yoff as u32, width, None);

            if (*ctx).statustop != 0 {
                yoff += (*ctx).statuslines as i32;
            }
            for ri in &r.ranges {
                if ri.nx == 0 {
                    continue;
                }
                tty_draw_line_visible(
                    tty,
                    s,
                    (ri.px as i64 - xoff as i64) as u32,
                    0,
                    ri.nx,
                    (ri.px as i64 - ox as i64) as u32,
                    (yoff - oy) as u32,
                    null(),
                );
            }
        }
        tty_cursor(tty, 0, 0);
    }
}

/// Update status line and change flags if unchanged.
unsafe fn screen_redraw_update(ctx: *mut screen_redraw_ctx, mut flags: client_flag) -> client_flag {
    unsafe {
        let c = (*ctx).c;
        let w = (*(*(*c).session).curw).window;

        let mut redraw = if !(*c).message_string.is_null() {
            status_message_redraw(c)
        } else if !(*c).prompt_string.is_null() {
            status_prompt_redraw(c)
        } else {
            status_redraw(c)
        };

        if redraw == 0 && !flags.intersects(client_flag::REDRAWSTATUSALWAYS) {
            flags &= !client_flag::REDRAWSTATUS;
        }

        if (*c).overlay_draw.is_some() {
            flags |= client_flag::REDRAWOVERLAY;
        }

        let lines = (*ctx).pane_lines;
        redraw = 0;

        // Safe replacement for TAILQ_FOREACH macro
        let mut wp = (*w).panes.tqh_first;
        while !wp.is_null() {
            if screen_redraw_make_pane_status(c, NonNull::new_unchecked(wp), ctx, lines) != 0 {
                redraw = 1;
            }
            wp = (*wp).entry.tqe_next;
        }

        if redraw != 0 {
            flags |= client_flag::REDRAWBORDERS;
        }

        flags
    }
}

/// Set up redraw context.
pub unsafe fn screen_redraw_set_context(c: *mut client, ctx: *mut screen_redraw_ctx) {
    unsafe {
        let s = (*c).session;
        let oo = (*s).options;
        let w = (*(*s).curw).window;
        let wo = (*w).options;

        // Zero out context
        memset0(ctx);
        (*ctx).c = c;

        let mut lines = status_line_size(c);
        if !(*c).message_string.is_null() || !(*c).prompt_string.is_null() {
            lines = if lines == 0 { 1 } else { lines };
        }
        if lines != 0 && options_get_number_(oo, "status-position") == 0 {
            (*ctx).statustop = 1;
        }
        (*ctx).statuslines = lines;

        (*ctx).pane_lines = (options_get_number_(wo, "pane-border-lines") as i32)
            .try_into()
            .unwrap();

        (*ctx).pane_scrollbars = options_get_number_(wo, "pane-scrollbars") as i32;
        (*ctx).pane_scrollbars_pos = options_get_number_(wo, "pane-scrollbars-position") as i32;

        let mut ox = 0u32;
        let mut oy = 0u32;
        tty_window_offset(
            &raw mut (*c).tty,
            &raw mut ox,
            &raw mut oy,
            &raw mut (*ctx).sx,
            &raw mut (*ctx).sy,
        );
        (*ctx).ox = ox as i32;
        (*ctx).oy = oy as i32;

        log_debug!(
            "{}: {} @{} ox={} oy={} sx={} sy={} {}/{}",
            "screen_redraw_set_context",
            _s((*c).name),
            (*w).id,
            (*ctx).ox,
            (*ctx).oy,
            (*ctx).sx,
            (*ctx).sy,
            (*ctx).statuslines,
            (*ctx).statustop,
        );
    }
}

/// Redraw entire screen.
pub unsafe fn screen_redraw_screen(c: *mut client) {
    unsafe {
        let mut ctx = MaybeUninit::<screen_redraw_ctx>::uninit();
        let ctx = ctx.as_mut_ptr();

        if (*c).flags.intersects(client_flag::SUSPENDED) {
            return;
        }

        screen_redraw_set_context(c, ctx);

        let flags = screen_redraw_update(ctx, (*c).flags);
        if !flags.intersects(CLIENT_ALLREDRAWFLAGS) {
            return;
        }

        tty_sync_start(&raw mut (*c).tty);
        tty_update_mode(&raw mut (*c).tty, (*c).tty.mode, null_mut());

        if flags.intersects(client_flag::REDRAWWINDOW | client_flag::REDRAWBORDERS) {
            log_debug!("{}: redrawing borders", _s((*c).name));
            screen_redraw_draw_borders(ctx);
            screen_redraw_draw_pane_status(ctx);
            screen_redraw_draw_pane_scrollbars(ctx);
        }
        if flags.intersects(client_flag::REDRAWWINDOW) {
            log_debug!("{}: redrawing panes", _s((*c).name));
            screen_redraw_draw_panes(ctx);
            screen_redraw_draw_pane_scrollbars(ctx);
        }
        if (*ctx).statuslines != 0
            && flags.intersects(client_flag::REDRAWSTATUS | client_flag::REDRAWSTATUSALWAYS)
        {
            log_debug!("{}: redrawing status", _s((*c).name));
            screen_redraw_draw_status(ctx);
        }
        if let Some(overlay_draw) = (*c).overlay_draw
            && flags.intersects(client_flag::REDRAWOVERLAY)
        {
            log_debug!("{}: redrawing overlay", _s((*c).name));
            overlay_draw(c, (*c).overlay_data, ctx);
        }

        tty_reset(&raw mut (*c).tty);
    }
}

/// Redraw a single pane and its scrollbar.
pub unsafe fn screen_redraw_pane(
    c: *mut client,
    wp: *mut window_pane,
    redraw_scrollbar_only: bool,
) {
    unsafe {
        let mut ctx = MaybeUninit::<screen_redraw_ctx>::uninit();

        if !window_pane_is_visible(wp) {
            return;
        }

        screen_redraw_set_context(c, ctx.as_mut_ptr());
        tty_sync_start(&raw mut (*c).tty);
        tty_update_mode(&raw mut (*c).tty, (*c).tty.mode, null_mut());

        if !redraw_scrollbar_only {
            screen_redraw_draw_pane(ctx.as_mut_ptr(), wp);
        }

        if window_pane_show_scrollbar(wp, (*ctx.as_ptr()).pane_scrollbars) {
            screen_redraw_draw_pane_scrollbar(ctx.as_mut_ptr(), wp);
        }

        tty_reset(&raw mut (*c).tty);
    }
}

/// Get border cell style.
pub unsafe fn screen_redraw_draw_borders_style(
    ctx: *mut screen_redraw_ctx,
    x: u32,
    y: u32,
    wp: *mut window_pane,
    ngc: *mut grid_cell,
) {
    unsafe {
        let c = (*ctx).c;
        let s = (*c).session;
        let active = server_client_get_pane(c);

        // The style of the border and of the active border are cached apart: the cells of one
        // pane can be both.
        //
        // A floating pane has the active colour for all its border only if it is active (not at
        // the crossing with the border of a tiled pane).
        let floating = window_pane_is_floating(wp);
        let is_active = if floating {
            wp == active
        } else {
            screen_redraw_check_is(ctx, x as i32, y as i32, active)
        };
        let (flag, gc, border_name) = if is_active {
            (
                &raw mut (*wp).active_border_gc_set,
                &raw mut (*wp).active_border_gc,
                c!("pane-active-border-style"),
            )
        } else {
            (
                &raw mut (*wp).border_gc_set,
                &raw mut (*wp).border_gc,
                c!("pane-border-style"),
            )
        };

        if *flag == 0 {
            let ft = format_create_defaults(null_mut(), c, s, (*s).curw, wp);

            // The pane options inherit the window value.
            style_apply(gc, (*wp).options, border_name, ft);

            format_free(ft);
            *flag = 1;
        }
        memcpy__(ngc, gc);
    }
}

/// Draw arrow indicator if enabled.
unsafe fn screen_redraw_draw_border_arrows(
    ctx: *mut screen_redraw_ctx,
    i: i32,
    j: i32,
    cell_type: cell_type,
    wp: *mut window_pane,
    active: *mut window_pane,
    gc: *mut grid_cell,
) {
    unsafe {
        let c = (*ctx).c;
        let s = (*c).session;
        let w = (*(*s).curw).window;
        let oo = (*w).options;
        let x = (*ctx).ox.wrapping_add(i);
        let y = (*ctx).oy.wrapping_add(j);
        let mut arrows = false;
        let mut type_ = layout_type::LAYOUT_WINDOWPANE;

        if wp.is_null() || active.is_null() {
            return;
        }
        if i != (*wp).xoff.wrapping_add(1) && j != (*wp).yoff.wrapping_add(1) {
            return;
        }

        // Only the active floating pane has arrows, and no floating pane has them if a tiled
        // pane is active.
        if wp != active
            && (window_pane_is_floating(active)
                || window_pane_is_floating(wp))
        {
            return;
        }

        if !matches!(
            pane_border_indicator::try_from(options_get_number_(oo, "pane-border-indicators") as i32),
            Ok(pane_border_indicator::PANE_BORDER_ARROWS | pane_border_indicator::PANE_BORDER_BOTH)
        ) {
            return;
        }

        let mut border = screen_redraw_pane_border(ctx, active, x, y);
        if border == screen_redraw_border_type::SCREEN_REDRAW_INSIDE {
            return;
        }

        if i == (*wp).xoff.wrapping_add(1) {
            if border == screen_redraw_border_type::SCREEN_REDRAW_OUTSIDE {
                if screen_redraw_two_panes((*wp).window, &mut type_) {
                    border = if active == tailq_first(&raw mut (*w).panes) {
                        screen_redraw_border_type::SCREEN_REDRAW_BORDER_BOTTOM
                    } else {
                        screen_redraw_border_type::SCREEN_REDRAW_BORDER_TOP
                    };
                    arrows = true;
                }
            } else if cell_type == cell_type::CELL_LEFTRIGHT
                || (cell_type == cell_type::CELL_TOPJOIN
                    && border == screen_redraw_border_type::SCREEN_REDRAW_BORDER_BOTTOM)
                || (cell_type == cell_type::CELL_BOTTOMJOIN
                    && border == screen_redraw_border_type::SCREEN_REDRAW_BORDER_TOP)
            {
                arrows = true;
            }
        }
        if j == (*wp).yoff.wrapping_add(1) {
            if border == screen_redraw_border_type::SCREEN_REDRAW_OUTSIDE {
                if screen_redraw_two_panes((*wp).window, &mut type_) {
                    border = if active == tailq_first(&raw mut (*w).panes) {
                        screen_redraw_border_type::SCREEN_REDRAW_BORDER_RIGHT
                    } else {
                        screen_redraw_border_type::SCREEN_REDRAW_BORDER_LEFT
                    };
                    arrows = true;
                }
            } else if cell_type == cell_type::CELL_TOPBOTTOM
                || (cell_type == cell_type::CELL_LEFTJOIN
                    && border == screen_redraw_border_type::SCREEN_REDRAW_BORDER_RIGHT)
                || (cell_type == cell_type::CELL_RIGHTJOIN
                    && border == screen_redraw_border_type::SCREEN_REDRAW_BORDER_LEFT)
            {
                arrows = true;
            }
        }
        if arrows {
            (*gc).attr |= grid_attr::GRID_ATTR_CHARSET;
            utf8_set(&raw mut (*gc).data, BORDER_MARKERS[border as usize]);
        }
    }
}

/// Draw a border cell.
pub unsafe fn screen_redraw_draw_borders_cell(ctx: *mut screen_redraw_ctx, i: u32, j: u32) {
    unsafe {
        let c = (*ctx).c;
        let s = (*c).session;
        let w = (*(*s).curw).window;
        let oo = (*w).options;
        let tty = &raw mut (*c).tty;
        let active = server_client_get_pane(c);
        let mut gc: grid_cell = zeroed();
        let x = ((*ctx).ox as u32).wrapping_add(i);
        let y = ((*ctx).oy as u32).wrapping_add(j);

        if let Some(overlay_check) = (*c).overlay_check {
            let r = overlay_check(c, (*c).overlay_data, x, y, 1);
            if server_client_ranges_is_empty(&*r) {
                return;
            }
        }

        let mut wp = null_mut();
        let cell_type = screen_redraw_check_cell(ctx, x as i32, y as i32, &raw mut wp);
        if cell_type == cell_type::CELL_INSIDE || cell_type == cell_type::CELL_SCROLLBAR {
            return;
        }

        if wp.is_null() || cell_type == cell_type::CELL_OUTSIDE {
            if (*ctx).no_pane_gc_set == 0 {
                let ft = format_create_defaults(null_mut(), c, s, (*s).curw, null_mut());
                memcpy__(&raw mut (*ctx).no_pane_gc, &raw const GRID_DEFAULT_CELL);
                style_add(&raw mut (*ctx).no_pane_gc, oo, c!("pane-border-style"), ft);
                format_free(ft);
                (*ctx).no_pane_gc_set = 1;
            }
            memcpy__(&raw mut gc, &raw const (*ctx).no_pane_gc);
        } else {
            screen_redraw_draw_borders_style(ctx, x, y, wp, &raw mut gc);

            if server_is_marked(s, (*s).curw, MARKED_PANE.wp)
                && screen_redraw_check_is(ctx, x as i32, y as i32, MARKED_PANE.wp)
            {
                gc.attr ^= grid_attr::GRID_ATTR_REVERSE;
            }
        }
        let pane_lines = if wp.is_null() {
            (*ctx).pane_lines
        } else {
            window_pane_get_pane_lines(wp)
        };
        screen_redraw_border_set(w, wp, pane_lines, cell_type, &raw mut gc);

        let isolates = cell_type == cell_type::CELL_TOPBOTTOM
            && (*c).flags.intersects(client_flag::UTF8)
            && tty_term_has((*tty).term, tty_code_code::TTYC_BIDI);

        if (*ctx).statustop != 0 {
            tty_cursor(tty, i, (*ctx).statuslines + j);
        } else {
            tty_cursor(tty, i, j);
        }
        if isolates {
            tty_puts(tty, END_ISOLATE);
        }

        screen_redraw_draw_border_arrows(ctx, i as i32, j as i32, cell_type, wp, active, &raw mut gc);

        tty_cell(tty, &raw mut gc, null());
        if isolates {
            tty_puts(tty, START_ISOLATE);
        }
    }
}

/// Draw the borders.
pub unsafe fn screen_redraw_draw_borders(ctx: *mut screen_redraw_ctx) {
    unsafe {
        let c = (*ctx).c;
        let s = (*c).session;
        let w = (*(*s).curw).window;

        log_debug!(
            "{}: {} @{}",
            "screen_redraw_draw_borders",
            _s((*c).name),
            (*w).id,
        );

        for wp in tailq_foreach::<_, discr_entry>(&raw mut (*w).panes).map(NonNull::as_ptr) {
            (*wp).border_gc_set = 0;
            (*wp).active_border_gc_set = 0;
        }

        for j in 0..(*c).tty.sy - (*ctx).statuslines {
            for i in 0..(*c).tty.sx {
                screen_redraw_draw_borders_cell(ctx, i, j);
            }
        }
    }
}

/// Draw the panes.
pub unsafe fn screen_redraw_draw_panes(ctx: *mut screen_redraw_ctx) {
    unsafe {
        let c = (*ctx).c;
        let w = (*(*(*c).session).curw).window;

        log_debug!(
            "{}: {} @{}",
            "screen_redraw_draw_panes",
            _s((*c).name),
            (*w).id
        );

        for wp in tailq_foreach::<_, discr_entry>(&raw mut (*w).panes).map(NonNull::as_ptr) {
            if window_pane_is_visible(wp) {
                screen_redraw_draw_pane(ctx, wp);
            }
        }
    }
}

/// Draw the status line.
pub unsafe fn screen_redraw_draw_status(ctx: *mut screen_redraw_ctx) {
    unsafe {
        let c = (*ctx).c;
        let w = (*(*(*c).session).curw).window;
        let tty = &raw mut (*c).tty;
        let s = (*c).status.active;

        log_debug!(
            "{}: {} @{}",
            "screen_redraw_draw_status",
            _s((*c).name),
            (*w).id
        );

        let y = if (*ctx).statustop != 0 {
            0
        } else {
            (*c).tty.sy - (*ctx).statuslines
        };

        for i in 0..(*ctx).statuslines {
            tty_draw_line_visible(
                tty,
                s,
                0,
                i,
                (*tty).sx,
                0,
                y + i,
                null(),
            );
        }
    }
}

/// The part of a span of a window line, from `xoff` and `size` wide, that is on the client (from
/// `ox` and `sx` wide): the window position of its first cell and its width. None if no cell of
/// the span is on the client.
fn screen_redraw_visible_span(xoff: i32, size: u32, ox: i32, sx: u32) -> Option<(u32, u32)> {
    let start = i64::from(xoff.max(ox));
    let end = (i64::from(xoff) + i64::from(size)).min(i64::from(ox) + i64::from(sx));
    if end <= start {
        return None;
    }
    Some((start as u32, (end - start) as u32))
}

/// Check if a single character is within a visible range (not obscured by a floating pane). No
/// ranges means everything is visible.
pub fn screen_redraw_is_visible(r: Option<&visible_ranges>, px: u32) -> bool {
    let Some(r) = r else {
        return true;
    };
    // The end of a range is not part of it.
    r.ranges
        .iter()
        .any(|ri| ri.nx != 0 && px >= ri.px && px < ri.px.saturating_add(ri.nx))
}

/// Construct the ranges array for the line at starting at px,py of width cells of `base_wp` that
/// are unobstructed by the panes in front of it, with all positions in the window. If `r` is given,
/// it is the ranges to start from instead of the whole width.
pub unsafe fn screen_redraw_get_visible_ranges(
    base_wp: *mut window_pane,
    px: u32,
    py: u32,
    width: u32,
    r: Option<&visible_ranges>,
) -> visible_ranges {
    unsafe {
        // Cut the width to the window (C wraps when px is beyond it).
        // A line below the window has no visible cells.
        if !base_wp.is_null() && py >= (*(*base_wp).window).sy {
            return visible_ranges { ranges: Vec::new() };
        }
        let width = match (base_wp.is_null(), r) {
            (false, None) => width.min((*(*base_wp).window).sx.saturating_sub(px)),
            _ => width,
        };
        let mut r = match r {
            Some(r) => r.clone(),
            None => visible_ranges {
                ranges: vec![visible_range { px, nx: width }],
            },
        };
        if base_wp.is_null() {
            return r;
        }

        let w = (*base_wp).window;
        let sb: i32 = options_get_number___(&*(*w).options, "pane-scrollbars");
        let sb_pos: i32 = options_get_number___(&*(*w).options, "pane-scrollbars-position");

        let mut found_self = false;
        for wp in tailq_foreach_reverse::<_, discr_zentry>(&raw mut (*w).z_index)
            .map(NonNull::as_ptr)
        {
            if wp == base_wp {
                found_self = true;
                continue;
            }

            // A floating pane with no border covers only its own cells.
            let no_border = window_pane_is_floating(wp)
                && window_pane_get_pane_lines(wp) == pane_lines::PANE_LINES_NONE;
            // Signed, as the ints of C after bae5c14941: the top border of a pane at row 0 is -1.
            let (tb, bb) = if no_border {
                (
                    i64::from((*wp).yoff),
                    i64::from((*wp).yoff) + i64::from((*wp).sy) - 1,
                )
            } else {
                (
                    i64::from((*wp).yoff) - 1,
                    i64::from((*wp).yoff) + i64::from((*wp).sy),
                )
            };
            let pyl = i64::from(py);
            if !found_self || !window_pane_is_visible(wp) || pyl < tb || pyl > bb {
                continue;
            }
            // The borders of a tiled pane are shared with the panes next to it.
            let floating = window_pane_is_floating(wp);
            if !floating && (pyl == tb || pyl == bb) {
                continue;
            }

            let (sb_w, sb_pos) = if window_pane_show_scrollbar(wp, sb) {
                (
                    (*wp).scrollbar_style.width + (*wp).scrollbar_style.pad,
                    sb_pos,
                )
            } else {
                (0, 0)
            };
            // Signed, as the ints of C: a pane left of the window has a negative right edge.
            let lb: i64 = if no_border {
                i64::from((*wp).xoff).max(0)
            } else if sb_pos == PANE_SCROLLBARS_LEFT {
                if (*wp).xoff > sb_w {
                    i64::from((*wp).xoff) - 1 - i64::from(sb_w)
                } else {
                    0
                }
            } else if (*wp).xoff > 0 {
                // PANE_SCROLLBARS_RIGHT or none.
                i64::from((*wp).xoff) - 1
            } else {
                0
            };
            let mut rb: i64 = if no_border {
                i64::from((*wp).xoff) + i64::from((*wp).sx) - 1
            } else {
                i64::from((*wp).xoff) + i64::from((*wp).sx)
            };
            if !no_border && sb_pos != PANE_SCROLLBARS_LEFT {
                // PANE_SCROLLBARS_RIGHT or none.
                rb += i64::from(sb_w);
            }
            // The last cell of a pane with no border is inside the window, the border cell of
            // another pane may be the one at the window width.
            if (no_border && rb >= i64::from((*w).sx)) || (!no_border && rb > i64::from((*w).sx)) {
                rb = i64::from((*w).sx) - 1;
            }
            // A pane completely outside the window (its left edge is beyond the right edge of
            // the window, or its right edge is left of it) covers nothing; without this the
            // split below would not end.
            if lb > rb {
                continue;
            }

            let mut i = 0;
            while i < r.ranges.len() {
                let ri = r.ranges[i];
                let (rpx, end) = (i64::from(ri.px), i64::from(ri.px) + i64::from(ri.nx));
                if lb > rpx && lb < end && rb >= end {
                    // If the left edge of the pane falls inside this range and the right edge
                    // covers up to the right of the range, then shrink the right edge of the
                    // range.
                    r.ranges[i].nx = (lb - rpx) as u32;
                } else if rb >= rpx && rb < end && lb <= rpx {
                    // Else if the right edge of the pane falls inside this range and the left edge
                    // covers the left of the range, then move px forward to the right edge of the
                    // pane.
                    let cut = (rb + 1) - rpx;
                    r.ranges[i].nx = (i64::from(ri.nx) - cut) as u32;
                    r.ranges[i].px = (rpx + cut) as u32;
                } else if lb > rpx && rb < end {
                    // Else if the pane is fully inside the range then split it into two ranges.
                    r.ranges[i].nx = (lb - rpx) as u32;
                    r.ranges.insert(
                        i + 1,
                        visible_range {
                            px: (rb + 1) as u32,
                            nx: (end - (rb + 1)) as u32,
                        },
                    );
                } else if lb <= rpx && rb >= end {
                    // If the pane completely covers this range then delete it (make it 0 length).
                    r.ranges[i].nx = 0;
                }
                // Otherwise the range is already obscured, do nothing.
                i += 1;
            }
        }
        r
    }
}

/// Draw one pane.
pub unsafe fn screen_redraw_draw_pane(ctx: *mut screen_redraw_ctx, wp: *mut window_pane) {
    unsafe {
        let c = (*ctx).c;
        let w = (*(*(*c).session).curw).window;
        let tty = &raw mut (*c).tty;
        let s = (*wp).screen;
        let palette = &raw mut (*wp).palette;
        let mut defaults: grid_cell = zeroed();

        if (*wp).base.mode.intersects(mode_flag::MODE_SYNC) {
            screen_write_stop_sync(wp);
        }

        log_debug!(
            "{}: {} @{} %%{}",
            "screen_redraw_draw_pane",
            _s((*c).name),
            (*w).id,
            (*wp).id,
        );

        // The offsets are signed, so work in i32 (the sizes are small).
        let (pxoff, pyoff) = ((*wp).xoff, (*wp).yoff);
        let (ox, oy) = ((*ctx).ox, (*ctx).oy);
        let csy = (*ctx).sy as i32;
        let Some((wx, width)) = screen_redraw_visible_span(pxoff, (*wp).sx, ox, (*ctx).sx) else {
            return;
        };

        // woy is the window y offset in the tty.
        let woy = if (*ctx).statustop != 0 {
            (*ctx).statuslines as i32
        } else {
            0
        };

        for j in 0..(*wp).sy {
            // wy is the line in the window.
            let wy = pyoff.wrapping_add(j as i32);
            if wy < oy || wy >= oy.wrapping_add(csy) {
                continue;
            }
            let y = (woy + wy - oy) as u32;

            log_debug!(
                "{}: {} %%{} line {},{} at {},{}, width {}",
                "screen_redraw_draw_pane",
                _s((*c).name),
                (*wp).id,
                wx as i64 - pxoff as i64,
                j,
                wx as i64 - ox as i64,
                y,
                width,
            );

            // Get the visible ranges of the line (not covered by another pane) before drawing it.
            let r = screen_redraw_get_visible_ranges(wp, wx, wy as u32, width, None);

            tty_default_colours(&raw mut defaults, wp);
            let style_ctx = tty_style_ctx {
                defaults: &raw const defaults,
                palette,
                hyperlinks: (*s).hyperlinks,
            };
            for ri in &r.ranges {
                if ri.nx == 0 {
                    continue;
                }
                tty_draw_line_visible(
                    tty,
                    s,
                    (ri.px as i64 - pxoff as i64) as u32,
                    j,
                    ri.nx,
                    (ri.px as i64 - ox as i64) as u32,
                    y,
                    &raw const style_ctx,
                );
            }
        }

        #[cfg(feature = "sixel")]
        crate::tty_::tty_draw_images(c, wp, s);
    }
}

/// Draw the panes scrollbars.
unsafe fn screen_redraw_draw_pane_scrollbars(ctx: *mut screen_redraw_ctx) {
    unsafe {
        let c = (*ctx).c;
        let w = (*(*(*c).session).curw).window;

        log_debug!(
            "{}: {} @{}",
            "screen_redraw_draw_pane_scrollbars",
            _s((*c).name),
            (*w).id
        );

        for wp in tailq_foreach::<_, discr_entry>(&raw mut (*w).panes).map(NonNull::as_ptr) {
            if window_pane_show_scrollbar(wp, (*ctx).pane_scrollbars) && window_pane_is_visible(wp) {
                screen_redraw_draw_pane_scrollbar(ctx, wp);
            }
        }
    }
}

/// Draw pane scrollbar.
unsafe fn screen_redraw_draw_pane_scrollbar(ctx: *mut screen_redraw_ctx, wp: *mut window_pane) {
    unsafe {
        let s = (*wp).screen;
        let sb = (*ctx).pane_scrollbars;
        let sb_h = (*wp).sy;
        let sb_pos = (*ctx).pane_scrollbars_pos;
        let sb_w = (*wp).scrollbar_style.width;
        let sb_pad = (*wp).scrollbar_style.pad;
        let sb_y = (*wp).yoff.wrapping_sub((*ctx).oy); // sb top
        let mut slider_h: u32;
        let mut slider_y: u32;

        if window_pane_mode(wp) == WINDOW_PANE_NO_MODE {
            if sb == PANE_SCROLLBARS_MODAL {
                return;
            }
            // Show slider at the bottom of the scrollbar.
            let total_height = screen_size_y(s) + screen_hsize(s);
            let percent_view = sb_h as f64 / total_height as f64;
            slider_h = (sb_h as f64 * percent_view) as u32;
            slider_y = sb_h.wrapping_sub(slider_h);
        } else {
            if tailq_first(&raw mut (*wp).modes).is_null() {
                return;
            }
            let Some((cm_y, cm_size)) = window_copy_get_current_offset(wp) else {
                return;
            };
            let total_height = cm_size + sb_h;
            let percent_view = sb_h as f64 / (cm_size + sb_h) as f64;
            slider_h = (sb_h as f64 * percent_view) as u32;
            slider_y = ((sb_h + 1) as f64 * (cm_y as f64 / total_height as f64)) as u32;
        }

        let sb_x: i32 = if sb_pos == PANE_SCROLLBARS_LEFT {
            (*wp)
                .xoff
                .wrapping_sub(sb_w)
                .wrapping_sub(sb_pad)
                .wrapping_sub((*ctx).ox)
        } else {
            (*wp)
                .xoff
                .wrapping_add((*wp).sx as i32)
                .wrapping_sub((*ctx).ox)
        };

        if slider_h < 1 {
            slider_h = 1;
        }
        if slider_y >= sb_h {
            slider_y = sb_h.wrapping_sub(1);
        }

        screen_redraw_draw_scrollbar(ctx, wp, sb_pos, sb_x, sb_y, sb_h, slider_h, slider_y);

        // Store current position and height of the slider.
        (*wp).sb_slider_y = slider_y; // top of slider y pos in scrollbar
        (*wp).sb_slider_h = slider_h; // height of slider
    }
}

#[expect(clippy::too_many_arguments)]
unsafe fn screen_redraw_draw_scrollbar(
    ctx: *mut screen_redraw_ctx,
    wp: *mut window_pane,
    sb_pos: i32,
    sb_x: i32,
    mut sb_y: i32,
    sb_h: u32,
    slider_h: u32,
    slider_y: u32,
) {
    unsafe {
        let c = (*ctx).c;
        let tty = &raw mut (*c).tty;
        let sb_style = &raw mut (*wp).scrollbar_style;
        let sb_w = (*sb_style).width as u32;
        let sb_pad = (*sb_style).pad as u32;
        let ox = (*ctx).ox;
        let oy = (*ctx).oy;
        let sx = (*ctx).sx as i32;
        let mut sy = (*ctx).sy as i32;
        let xoff = (*wp).xoff;
        let yoff = (*wp).yoff;

        if (*ctx).statustop != 0 {
            sb_y += (*ctx).statuslines as i32;
            sy += (*ctx).statuslines as i32;
        }

        // Set up style for slider.
        let gc = (*sb_style).gc;
        let mut slgc = gc;
        slgc.fg = gc.bg;
        slgc.bg = gc.fg;

        let mut imax = sb_w + sb_pad;
        // Clamp at 0: C lets a scrollbar right of the visible area wrap to a huge count.
        if (imax as i32).wrapping_add(sb_x) > sx {
            imax = sx.wrapping_sub(sb_x).max(0) as u32;
        }
        let mut jmax = sb_h;
        if (jmax as i32).wrapping_add(sb_y) > sy {
            jmax = sy.wrapping_sub(sb_y).max(0) as u32;
        }

        // The status line at the top moves the window down in the tty.
        let top = if (*ctx).statustop != 0 {
            (*ctx).statuslines as i32
        } else {
            0
        };

        for j in 0..jmax {
            let py = sb_y.wrapping_add(j as i32);

            // Window cells of this row that are not covered by another pane; the position of a
            // window cell is the position in the tty plus the offset of the window.
            let wy = (py - top + oy).max(0) as u32;
            let r = screen_redraw_get_visible_ranges(wp, (sb_x + ox).max(0) as u32, wy, imax, None);

            for i in 0..imax {
                let px = sb_x.wrapping_add(i as i32);
                if px < xoff - ox - sb_w as i32 - sb_pad as i32
                    || px >= sx
                    || px < 0
                    || py < yoff - oy - 1
                    || py >= sy
                    || py < 0
                    || !screen_redraw_is_visible(Some(&r), (px + ox) as u32)
                    || !tty_check_overlay(tty, px as u32, py as u32)
                {
                    continue;
                }
                tty_cursor(tty, px as u32, py as u32);
                if (sb_pos == PANE_SCROLLBARS_LEFT && i >= sb_w && i < sb_w + sb_pad)
                    || (sb_pos == PANE_SCROLLBARS_RIGHT && i < sb_pad)
                {
                    tty_cell(tty, &raw const GRID_DEFAULT_CELL, null());
                } else {
                    let gcp = if j >= slider_y && j < slider_y + slider_h {
                        &raw const slgc
                    } else {
                        &raw const gc
                    };
                    tty_cell(tty, gcp, null());
                }
            }
        }
    }
}
