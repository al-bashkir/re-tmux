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
#![forbid(unsafe_code)]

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

/// Is this cell empty? Return the number of cells of the line it covers: 0 if the cell is not
/// empty. A cell is not empty unless the background colour stays the same as that of the cell
/// before it (`last_bg`); a selected cell is never empty.
fn tty_draw_line_get_empty(gc: &grid_cell, last_bg: i32, nx: u32) -> u32 {
    let width = gc.data.width as u32;

    if width != 1 && width > nx {
        nx
    } else if gc.flags.intersects(grid_flag::PADDING) || width == 0 {
        // Padding or a cell with no width cannot be drawn so it must not stop the line from
        // advancing.
        1
    } else if gc
        .flags
        .intersects(grid_flag::SELECTED | grid_flag::NOERASE)
    {
        0
    } else if gc.bg == last_bg && gc.attr.is_empty() && gc.link == 0 {
        if gc.flags.intersects(grid_flag::CLEARED) {
            1
        } else if gc.flags.intersects(grid_flag::TAB) {
            width
        } else {
            u32::from(gc.data.size == 1 && gc.data.data[0] == b' ')
        }
    } else {
        0
    }
}

/// Draw a line from screen to tty. No `style_ctx` means the default cell, no palette and the
/// hyperlinks of the screen.
pub fn tty_draw_line(
    tty: &mut tty,
    s: &screen,
    mut px: u32,
    py: u32,
    mut nx: u32,
    mut atx: u32,
    aty: u32,
    style_ctx: Option<&tty_style_ctx>,
) {
    // The default context is made only when the caller gives none.
    let default_style_ctx;
    let style_ctx = match style_ctx {
        Some(style_ctx) => style_ctx,
        None => {
            default_style_ctx = tty_style_ctx {
                defaults: GRID_DEFAULT_CELL,
                palette: None,
                dim: 0,
                hyperlinks: s.hyperlinks,
            };
            &default_style_ctx
        }
    };
    let defaults = &style_ctx.defaults;

    let gd = s.grid();
    let mut gc;
    let mut ngc;
    // The cell that `tty_check_codeset` makes when the terminal cannot show a cell.
    let mut codeset = GRID_DEFAULT_CELL;
    let mut last = GRID_DEFAULT_CELL;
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
    if atx >= tty.sx {
        return;
    }
    if atx.saturating_add(nx) >= tty.sx {
        nx = tty.sx - atx;
    }
    if nx == 0 {
        return;
    }

    // Clamp the width to cellsize - note this is not cellused, because there may be empty
    // background cells after it (from BCE).
    let y = gd.hsize + py;
    let cellsize = gd.linedata[y as usize].cellsize as u32;
    let ex = if gd.sx > cellsize { cellsize } else { gd.sx };
    let gl = &gd.linedata[y as usize];

    // A line with images is taken cell by cell: the fallback backend makes text of the images.
    #[cfg(feature = "images")]
    let images = gl.images.is_some();
    #[cfg(not(feature = "images"))]
    let images = false;
    #[cfg(feature = "images")]
    if images {
        crate::image_draw::image_tty_update(tty);
    }

    // Turn off cursor while redrawing and reset region and margins.
    let flags = tty.flags & tty_flags::TTY_NOCURSOR;
    tty.flags |= tty_flags::TTY_NOCURSOR;
    tty_update_mode(tty, tty.mode, Some(s));
    tty_region_off(tty);
    tty_margin_off(tty);

    // Start with the default cell as the last cell.
    last.bg = defaults.bg;

    'out: {
        // If there is padding at the start, we must have truncated a wide character. Clear
        // it.
        let mut cx = 0;
        for i in px..px + nx {
            gc = grid_view_get_cell(gd, i, py);
            if !gc.flags.intersects(grid_flag::PADDING) {
                break;
            }
            #[cfg(feature = "images")]
            if images
                && matches!(
                    crate::image_grid::image_grid_get_at(gd, i, y),
                    crate::image_grid::ImageAt::Image(..)
                )
            {
                break;
            }
            cx += 1;
        }
        if cx != 0 {
            // Use the style of the cell that starts this character.
            let mut lead = *defaults;
            for i in (1..=px + 1).rev() {
                gc = grid_view_get_cell(gd, i - 1, py);
                if !gc.flags.intersects(grid_flag::PADDING) {
                    lead = gc;
                    break;
                }
            }
            if lead.flags.intersects(grid_flag::SELECTED) {
                ngc = lead;
                if screen_select_cell(s, &mut ngc, &lead) {
                    lead = ngc;
                }
            }
            log_debug!("tty_draw_line: clearing {} padding cells", cx);
            tty_clear_line(tty, &lead, style_ctx, aty, atx, cx, false);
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
            && tty.cx >= tty.sx
            && tty.cy != u32::MAX
            && tty.cy.wrapping_add(1) == aty
            && nx == tty.sx
        {
            let y = gd.hsize + py - 1;
            if gd.linedata[y as usize]
                .flags
                .intersects(grid_line_flag::WRAPPED)
            {
                wrapped = true;
            }
        }

        // Loop over each character in the range.
        let end = (px + nx).min(ex) as usize;
        let mut last_i = 0u32;
        let mut i = 0u32;
        let mut len = 0usize;
        let mut width = 0u32;
        let mut current_state = tty_draw_line_state::First;
        let mut gcp: &grid_cell = &GRID_DEFAULT_CELL;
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
                    gcp = &GRID_DEFAULT_CELL;
                    #[cfg_attr(not(feature = "images"), expect(unused_mut))]
                    let mut blank = nx - i;
                    // An image can reach past the text of the line.
                    #[cfg(feature = "images")]
                    if images {
                        use crate::image_draw::{MappedCell, image_map_cell};
                        match image_map_cell(tty, gd, px + i, y, gcp) {
                            MappedCell::Keep => (),
                            MappedCell::Empty => blank = 1,
                            MappedCell::Image(cell) => {
                                gc = cell;
                                gcp = &gc;
                                blank = 0;
                            }
                        }
                    }
                    // Flush the background before clearing.
                    empty = if gcp.bg == last.bg { blank } else { 0 };
                } else {
                    // Get the current cell.
                    gc = grid_view_get_cell(gd, px + i, py);
                    #[cfg(feature = "images")]
                    if images
                        && let crate::image_draw::MappedCell::Image(cell) =
                            crate::image_draw::image_map_cell(tty, gd, px + i, y, &gc)
                    {
                        gc = cell;
                    }

                    // Work out empty cells.
                    empty = tty_draw_line_get_empty(&gc, last.bg, nx - i);
                    if empty != 0 {
                        gcp = &gc;
                    } else {
                        // Update for codeset if needed.
                        gcp = tty_check_codeset(tty, &gc, &mut codeset);
                    }

                    // And for selection (a clipped cell keeps its style too).
                    if gcp.flags.intersects(grid_flag::SELECTED) {
                        ngc = *gcp;
                        if screen_select_cell(s, &mut ngc, gcp) {
                            gcp = &ngc;
                        }
                    }
                }

                // Work out the next state.
                next_state = if empty != 0 {
                    tty_draw_line_state::Empty
                } else if current_state == tty_draw_line_state::First {
                    tty_draw_line_state::Same
                } else if grid_cells_look_equal(gcp, &last) {
                    if gcp.data.size as usize > buf.len() - len {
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

            // If the state has changed, flush any collected data. A clipped character also ends
            // the run of blanks before it, which has another style.
            if next_state != current_state || (empty != 0 && gcp.data.width as u32 > nx - i) {
                if current_state == tty_draw_line_state::Empty {
                    tty_clear_line(
                        tty,
                        &last,
                        style_ctx,
                        aty,
                        atx + last_i,
                        i - last_i,
                        wrapped,
                    );
                    wrapped = false;
                } else if next_state != tty_draw_line_state::Same && len != 0 {
                    tty_attributes(tty, &last, Some(style_ctx));
                    if atx + i - width != 0 || !wrapped {
                        tty_cursor(tty, atx + i - width, aty);
                    }
                    if !last.attr.intersects(grid_attr::GRID_ATTR_CHARSET) {
                        tty_putn(tty, &buf[..len], width);
                    } else {
                        for &b in without_c1(&buf[..len]).iter() {
                            tty_putc(tty, b);
                        }
                    }
                    len = 0;
                    width = 0;
                    wrapped = false;
                }
                last_i = i;
            }

            // Append the cell if it is not empty.
            if next_state != tty_draw_line_state::Empty && next_state != tty_draw_line_state::Done {
                let size = gcp.data.size as usize;
                buf[len..len + size].copy_from_slice(&gcp.data.data[..size]);
                len += size;
                width += gcp.data.width as u32;
            }

            // If this is the last cell, we are done.
            if next_state == tty_draw_line_state::Done {
                break;
            }

            // Otherwise move to the next.
            current_state = next_state;
            last = *gcp;
            if empty != 0 {
                i += empty;
                // Take the blanks that follow with no cell made of each.
                let n = if images {
                    0
                } else {
                    gl.count_blanks((px + i) as usize, end, gcp) as u32
                };
                if n != 0 {
                    i += n;
                    last = grid_view_get_cell(gd, px + i - 1, py);
                }
            } else {
                i += gcp.data.width as u32;
                // Take the run of ASCII of the same style that follows this character.
                if !images && gcp.data.size == 1 && gcp.data.width == 1 {
                    let n = gl.collect_ascii((px + i) as usize, end, &mut buf[len..]);
                    if n != 0 {
                        len += n;
                        width += n as u32;
                        i += n as u32;
                        last.data.data[0] = buf[len - 1];
                        current_state = tty_draw_line_state::Same;
                    }
                }
            }
        }
    }

    tty.flags = (tty.flags & !tty_flags::TTY_NOCURSOR) | flags;
    tty_update_mode(tty, tty.mode, Some(s));
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cell(data: &[u8], width: u8) -> grid_cell {
        let mut gc = GRID_DEFAULT_CELL;
        gc.data.data[..data.len()].copy_from_slice(data);
        gc.data.size = data.len() as u8;
        gc.data.width = width;
        gc
    }

    /// The empty width of `gc` after a cell with the same background.
    fn empty(gc: &grid_cell, nx: u32) -> u32 {
        tty_draw_line_get_empty(gc, gc.bg, nx)
    }

    #[test]
    fn space_is_not_empty_when_the_background_changes() {
        let gc = cell(b" ", 1);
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
