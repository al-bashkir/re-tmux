// Copyright (c) 2026 Nicholas Marriott <nicholas.marriott@gmail.com>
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

#[derive(Copy, Clone, Eq, PartialEq)]
enum tty_draw_line_state {
    First,
    Flush,
    New1,
    New2,
    Empty,
    Same,
    Done,
}

/// Clear part of the line.
unsafe fn tty_draw_line_clear(
    tty: *mut tty,
    px: u32,
    py: u32,
    nx: u32,
    defaults: *const grid_cell,
    bg: u32,
    wrapped: bool,
) {
    unsafe {
        // Nothing to clear.
        if nx == 0 {
            return;
        }

        // If genuine BCE is available, can try escape sequences.
        if !(*(*tty).client).overlay_clip
            && !wrapped
            && nx >= 10
            && !tty_fake_bce(&*tty, &*defaults, bg)
        {
            // Off the end of the line, use EL if available.
            if px.saturating_add(nx) >= (*tty).sx
                && tty_term_has((*tty).term, tty_code_code::TTYC_EL)
            {
                tty_cursor(tty, px, py);
                tty_putcode(&mut *tty, tty_code_code::TTYC_EL);
                return;
            }

            // At the start of the line. Use EL1.
            if px == 0 && tty_term_has((*tty).term, tty_code_code::TTYC_EL1) {
                tty_cursor(tty, px + nx - 1, py);
                tty_putcode(&mut *tty, tty_code_code::TTYC_EL1);
                return;
            }

            // Section of line. Use ECH if possible.
            if tty_term_has((*tty).term, tty_code_code::TTYC_ECH) {
                tty_cursor(tty, px, py);
                tty_putcode_i(&mut *tty, tty_code_code::TTYC_ECH, nx as i32);
                return;
            }
        }

        // Couldn't use an escape sequence, use spaces. C clips the clear to the visible ranges
        // here; the Rust callers pass a visible range already (tty_draw_line_visible), and
        // clipping twice moves the edge of a cut wide character.
        if px != 0 || !wrapped {
            tty_cursor(tty, px, py);
        }
        match nx {
            1 => tty_putc(&mut *tty, b' '),
            2 => tty_putn(&mut *tty, b"  ", 2),
            _ => tty_repeat_space(&mut *tty, nx),
        }
    }
}

/// Is this cell empty? Return the number of cells of the line it covers: 0 if the cell is not
/// empty. A cell is not empty unless the background colour stays the same as that of the cell
/// before it (`last_bg`); a selected cell is never empty.
unsafe fn tty_draw_line_get_empty(gc: *const grid_cell, last_bg: i32, nx: u32) -> u32 {
    unsafe {
        let width = (*gc).data.width as u32;

        if width != 1 && width > nx {
            nx
        } else if (*gc).flags.intersects(grid_flag::PADDING) || width == 0 {
            // Padding or a cell with no width cannot be drawn so it must not stop the line from
            // advancing.
            1
        } else if (*gc).flags.intersects(grid_flag::SELECTED) {
            0
        } else if (*gc).bg == last_bg && (*gc).attr.is_empty() && (*gc).link == 0 {
            if (*gc).flags.intersects(grid_flag::CLEARED) {
                1
            } else if (*gc).flags.intersects(grid_flag::TAB) {
                width
            } else {
                u32::from((*gc).data.size == 1 && (*gc).data.data[0] == b' ')
            }
        } else {
            0
        }
    }
}

/// Draw a line from screen to tty, but only the parts of it that are not covered by the overlay
/// of the client. The arguments are the same as for `tty_draw_line`.
pub unsafe fn tty_draw_line_visible(
    tty: *mut tty,
    s: *mut screen,
    px: u32,
    py: u32,
    nx: u32,
    atx: u32,
    aty: u32,
    style_ctx: *const tty_style_ctx,
) {
    unsafe {
        // Copy the ranges: drawing a line can ask the overlay again, which changes them.
        let n = tty_check_overlay_range(&mut *tty, atx, aty, nx);
        let ranges = (&*tty).ranges()[..n].to_vec();
        for rr in ranges {
            if rr.nx != 0 {
                tty_draw_line(tty, s, px + (rr.px - atx), py, rr.nx, rr.px, aty, style_ctx);
            }
        }
    }
}

/// Draw a line from screen to tty. A null `style_ctx` means the default cell, no palette and the
/// hyperlinks of the screen.
pub unsafe fn tty_draw_line(
    tty: *mut tty,
    s: *mut screen,
    mut px: u32,
    py: u32,
    mut nx: u32,
    mut atx: u32,
    aty: u32,
    style_ctx: *const tty_style_ctx,
) {
    unsafe {
        let default_style_ctx = tty_style_ctx {
            defaults: &raw const GRID_DEFAULT_CELL,
            palette: null(),
            dim: 0,
            hyperlinks: (*s).hyperlinks,
        };
        let style_ctx = if style_ctx.is_null() {
            &raw const default_style_ctx
        } else {
            style_ctx
        };
        let defaults = (*style_ctx).defaults;

        let gd = screen_grid(s);
        let mut gc: grid_cell = zeroed();
        let mut ngc: grid_cell = zeroed();
        // The cell that `tty_check_codeset` makes when the terminal cannot show a cell.
        let mut codeset: grid_cell = zeroed();
        let mut last: grid_cell = zeroed();
        let mut wrapped = false;
        let mut buf = [0u8; 1000];

        // py is the line in the screen to draw. px is the start x and nx is the width to draw.
        // atx,aty is the line on the terminal to draw it.
        log_debug!(
            "tty_draw_line: px={} py={} nx={} atx={} aty={}",
            px,
            py,
            nx,
            atx,
            aty
        );

        // There is no point in drawing more than the end of the terminal.
        if atx >= (*tty).sx {
            return;
        }
        if atx.saturating_add(nx) >= (*tty).sx {
            nx = (*tty).sx - atx;
        }
        if nx == 0 {
            return;
        }

        // Clamp the width to cellsize - note this is not cellused, because there may be empty
        // background cells after it (from BCE).
        let y = (*gd).hsize + py;
        let cellsize = grid_get_line(&mut *gd, y).cellsize as u32;
        let ex = if screen_size_x(s) > cellsize {
            cellsize
        } else {
            screen_size_x(s)
        };

        // Turn off cursor while redrawing and reset region and margins.
        let flags = (*tty).flags & tty_flags::TTY_NOCURSOR;
        (*tty).flags |= tty_flags::TTY_NOCURSOR;
        tty_update_mode(tty, (*tty).mode, s);
        tty_region_off(tty);
        tty_margin_off(tty);

        // Start with the default cell as the last cell.
        memcpy__(&raw mut last, &raw const GRID_DEFAULT_CELL);
        last.bg = (*defaults).bg;
        tty_default_attributes(&mut *tty, 8, Some(&*style_ctx));

        'out: {
            // If there is padding at the start, we must have truncated a wide character. Clear
            // it.
            let mut cx = 0;
            for i in px..px + nx {
                gc = grid_view_get_cell(&*gd, i, py);
                if !gc.flags.intersects(grid_flag::PADDING) {
                    break;
                }
                cx += 1;
            }
            if cx != 0 {
                // Find the previous cell for the background colour.
                let mut i = px + 1;
                while i > 0 {
                    gc = grid_view_get_cell(&*gd, i - 1, py);
                    if !gc.flags.intersects(grid_flag::PADDING) {
                        break;
                    }
                    i -= 1;
                }
                let bg = if i == 0 {
                    (*defaults).bg
                } else {
                    let mut bg = gc.bg;
                    if gc.flags.intersects(grid_flag::SELECTED) {
                        memcpy__(&raw mut ngc, &raw const gc);
                        if screen_select_cell(&*s, &mut ngc, &gc) {
                            bg = ngc.bg;
                        }
                    }
                    bg
                };
                tty_attributes(&mut *tty, &last, Some(&*style_ctx));
                log_debug!("tty_draw_line: clearing {} padding cells", cx);
                tty_draw_line_clear(tty, atx, aty, cx, defaults, bg as u32, false);
                if cx == ex {
                    break 'out;
                }
                atx += cx;
                px += cx;
                nx -= cx;
            }

            // Did the previous line wrap on to this one?
            // C ad785736e9 (taken early: redrawing single lines after a sync made it visible).
            if py != 0
                && atx == 0
                && (*tty).cx >= (*tty).sx
                && (*tty).cy != u32::MAX
                && (*tty).cy.wrapping_add(1) == aty
                && nx == (*tty).sx
            {
                let y = (*gd).hsize + py - 1;
                if grid_get_line(&mut *gd, y)
                    .flags
                    .intersects(grid_line_flag::WRAPPED)
                {
                    wrapped = true;
                }
            }

            // Loop over each character in the range.
            let mut last_i = 0u32;
            let mut i = 0u32;
            let mut len = 0usize;
            let mut width = 0u32;
            let mut current_state = tty_draw_line_state::First;
            let mut gcp: *const grid_cell = &raw const GRID_DEFAULT_CELL;
            loop {
                // Work out the next state.
                let empty;
                let next_state;
                if i == nx {
                    // If this is the last cell, we are done. But we need to go through the loop
                    // again to flush anything in the buffer.
                    empty = 0;
                    next_state = tty_draw_line_state::Done;
                } else {
                    if i > nx {
                        fatalx_!("position {} > width {}", i, nx);
                    }

                    if px >= ex || i >= ex - px {
                        // Outside the area being drawn.
                        empty = nx - i;
                        gcp = &raw const GRID_DEFAULT_CELL;
                    } else {
                        // Get the current cell.
                        gc = grid_view_get_cell(&*gd, px + i, py);

                        // Work out empty cells.
                        empty = tty_draw_line_get_empty(&raw const gc, last.bg, nx - i);
                        if empty != 0 {
                            gcp = &raw const gc;
                        } else {
                            // Update for codeset if needed.
                            gcp = tty_check_codeset(&*tty, &gc, &mut codeset);

                            // And for selection.
                            if (*gcp).flags.intersects(grid_flag::SELECTED) {
                                memcpy__(&raw mut ngc, gcp);
                                if screen_select_cell(&*s, &mut ngc, &*gcp) {
                                    gcp = &raw const ngc;
                                }
                            }
                        }
                    }

                    // Work out the next state.
                    next_state = if empty != 0 {
                        tty_draw_line_state::Empty
                    } else if current_state == tty_draw_line_state::First {
                        tty_draw_line_state::Same
                    } else if grid_cells_look_equal(&*gcp, &last) {
                        if (*gcp).data.size as usize > buf.len() - len {
                            tty_draw_line_state::Flush
                        } else {
                            tty_draw_line_state::Same
                        }
                    } else if current_state == tty_draw_line_state::New1 {
                        tty_draw_line_state::New2
                    } else {
                        tty_draw_line_state::New1
                    };
                }

                // If the state has changed, flush any collected data.
                if next_state != current_state {
                    if current_state == tty_draw_line_state::Empty {
                        tty_attributes(&mut *tty, &last, Some(&*style_ctx));
                        tty_draw_line_clear(
                            tty,
                            atx + last_i,
                            aty,
                            i - last_i,
                            defaults,
                            last.bg as u32,
                            wrapped,
                        );
                        wrapped = false;
                    } else if next_state != tty_draw_line_state::Same && len != 0 {
                        tty_attributes(&mut *tty, &last, Some(&*style_ctx));
                        if atx + i - width != 0 || !wrapped {
                            tty_cursor(tty, atx + i - width, aty);
                        }
                        if !last.attr.intersects(grid_attr::GRID_ATTR_CHARSET) {
                            tty_putn(&mut *tty, &buf[..len], width);
                        } else {
                            for &b in &buf[..len] {
                                tty_putc(&mut *tty, b);
                            }
                        }
                        len = 0;
                        width = 0;
                        wrapped = false;
                    }
                    last_i = i;
                }

                // Append the cell if it is not empty.
                if next_state != tty_draw_line_state::Empty
                    && next_state != tty_draw_line_state::Done
                {
                    let size = (*gcp).data.size as usize;
                    buf[len..len + size].copy_from_slice(&(&(*gcp).data.data)[..size]);
                    len += size;
                    width += (*gcp).data.width as u32;
                }

                // If this is the last cell, we are done.
                if next_state == tty_draw_line_state::Done {
                    break;
                }

                // Otherwise move to the next.
                current_state = next_state;
                memcpy__(&raw mut last, gcp);
                if empty != 0 {
                    i += empty;
                } else {
                    i += (*gcp).data.width as u32;
                }
            }
        }

        (*tty).flags = ((*tty).flags & !tty_flags::TTY_NOCURSOR) | flags;
        tty_update_mode(tty, (*tty).mode, s);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cell(data: &[u8], width: u8) -> grid_cell {
        // SAFETY: the default cell is a valid cell and the data fits in it.
        unsafe {
            let mut gc: grid_cell = zeroed();
            memcpy__(&raw mut gc, &raw const GRID_DEFAULT_CELL);
            gc.data.data[..data.len()].copy_from_slice(data);
            gc.data.size = data.len() as u8;
            gc.data.width = width;
            gc
        }
    }

    /// The empty width of `gc` after a cell with the same background.
    fn empty(gc: &grid_cell, nx: u32) -> u32 {
        // SAFETY: gc is a valid cell.
        unsafe { tty_draw_line_get_empty(gc, gc.bg, nx) }
    }

    #[test]
    fn space_is_not_empty_when_the_background_changes() {
        let gc = cell(b" ", 1);
        // SAFETY: gc is a valid cell.
        unsafe {
            assert_eq!(tty_draw_line_get_empty(&gc, gc.bg, 10), 1);
            assert_eq!(tty_draw_line_get_empty(&gc, gc.bg + 1, 10), 0);
            // Cleared cells and tabs are the same.
            let mut gc = cell(b"", 1);
            gc.flags = grid_flag::CLEARED;
            assert_eq!(tty_draw_line_get_empty(&gc, gc.bg + 1, 10), 0);
            // Padding is skipped whatever its background.
            gc.flags = grid_flag::PADDING;
            assert_eq!(tty_draw_line_get_empty(&gc, gc.bg + 1, 10), 1);
        }
    }

    #[test]
    fn space_is_empty_unless_it_has_an_attribute_or_link() {
        let mut gc = cell(b" ", 1);
        assert_eq!(empty(&gc, 10), 1);
        gc.attr = grid_attr::GRID_ATTR_BRIGHT;
        assert_eq!(empty(&gc, 10), 0);
        gc.attr = grid_attr::empty();
        gc.link = 3;
        assert_eq!(empty(&gc, 10), 0);
    }

    #[test]
    fn text_is_not_empty() {
        assert_eq!(empty(&cell(b"a", 1), 10), 0);
        assert_eq!(empty(&cell("全".as_bytes(), 2), 10), 0);
    }

    #[test]
    fn cleared_and_tab_cells_cover_their_width() {
        let mut gc = cell(b"", 1);
        gc.flags = grid_flag::CLEARED;
        assert_eq!(empty(&gc, 10), 1);
        let mut gc = cell(b"", 4);
        gc.flags = grid_flag::TAB;
        assert_eq!(empty(&gc, 10), 4);
    }

    #[test]
    fn wide_cell_that_does_not_fit_is_empty_for_the_rest_of_the_width() {
        assert_eq!(empty(&cell("全".as_bytes(), 2), 1), 1);
        assert_eq!(empty(&cell("全".as_bytes(), 2), 2), 0);
        // A one-cell character is judged by its content even with no width left.
        assert_eq!(empty(&cell(b" ", 1), 0), 1);
        assert_eq!(empty(&cell(b"a", 1), 0), 0);
        let mut gc = cell(b"", 4);
        gc.flags = grid_flag::TAB;
        assert_eq!(empty(&gc, 3), 3);
    }

    #[test]
    fn selected_cell_is_never_empty() {
        let mut gc = cell(b" ", 1);
        assert_eq!(empty(&gc, 10), 1);
        gc.flags = grid_flag::SELECTED;
        assert_eq!(empty(&gc, 10), 0);
        // Padding is skipped even when it is selected.
        gc.flags = grid_flag::SELECTED | grid_flag::PADDING;
        assert_eq!(empty(&gc, 10), 1);
    }

    #[test]
    fn padding_and_zero_width_cells_cover_one_cell() {
        let mut gc = cell(b"x", 0);
        assert_eq!(empty(&gc, 10), 1);
        gc = cell(b"x", 1);
        gc.flags = grid_flag::PADDING;
        gc.attr = grid_attr::GRID_ATTR_BRIGHT;
        assert_eq!(empty(&gc, 10), 1);
    }
}
