// Copyright (c) 2008 Nicholas Marriott <nicholas.marriott@gmail.com>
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

fn grid_view_x(_gd: &grid, x: u32) -> u32 {
    x
}
fn grid_view_y(gd: &grid, y: u32) -> u32 {
    gd.hsize + (y)
}

#[inline]
pub fn grid_view_get_cell(gd: &grid, px: u32, py: u32) -> grid_cell {
    grid_get_cell(gd, grid_view_x(gd, px), grid_view_y(gd, py))
}

pub fn grid_view_set_cell(gd: &mut grid, px: u32, py: u32, gc: &grid_cell) {
    let (px, py) = (grid_view_x(gd, px), grid_view_y(gd, py));
    grid_set_cell(gd, px, py, gc);
}

pub fn grid_view_set_padding(gd: &mut grid, px: u32, py: u32, bg: i32) {
    let (px, py) = (grid_view_x(gd, px), grid_view_y(gd, py));
    grid_set_padding(gd, px, py, bg);
}

/// As `grid_set_cells`.
pub fn grid_view_set_cells(
    gd: &mut grid,
    px: u32,
    py: u32,
    gc: &grid_cell,
    s: &[u8],
    check: bool,
) -> Option<std::ops::Range<usize>> {
    let (px, py) = (grid_view_x(gd, px), grid_view_y(gd, py));
    grid_set_cells(gd, px, py, gc, s, check)
}

pub fn grid_view_clear_history(gd: &mut grid, bg: u32) {
    let mut last = 0u32;

    for yy in 0..gd.sy {
        let y = grid_view_y(gd, yy);
        let gl = grid_get_line(gd, y);
        if gl.cellused != 0 {
            last = yy + 1;
        }
        #[cfg(feature = "images")]
        if crate::image_grid::image_grid_line_has_images(gl) {
            last = yy + 1;
        }
    }
    let (sx, sy) = (gd.sx, gd.sy);
    if last == 0 {
        grid_view_clear(gd, 0, 0, sx, sy, bg);
        return;
    }

    for _ in 0..last {
        grid_collect_history(gd, false);
        grid_scroll_history(gd, bg);
    }
    if last < sy {
        grid_view_clear(gd, 0, 0, sx, sy - last, bg);
    }
    gd.hscrolled = 0;
}

pub fn grid_view_clear(gd: &mut grid, mut px: u32, mut py: u32, nx: u32, ny: u32, bg: u32) {
    px = grid_view_x(gd, px);
    py = grid_view_y(gd, py);

    grid_clear(gd, px, py, nx, ny, bg);
}

pub fn grid_view_scroll_region_up(gd: &mut grid, mut rupper: u32, mut rlower: u32, bg: u32) {
    if gd.flags & GRID_HISTORY != 0 {
        grid_collect_history(gd, false);
        if rupper == 0 && rlower == gd.sy - 1 {
            grid_scroll_history(gd, bg);
        } else {
            rupper = grid_view_y(gd, rupper);
            rlower = grid_view_y(gd, rlower);
            #[cfg(feature = "images")]
            let saved = crate::image_grid::image_grid_save_lines(
                gd,
                rupper,
                rupper + 1,
                rlower - rupper,
                true,
            );
            grid_scroll_history_region(gd, rupper, rlower, bg);
            #[cfg(feature = "images")]
            crate::image_grid::image_grid_restore_lines(gd, saved);
        }
    } else {
        rupper = grid_view_y(gd, rupper);
        rlower = grid_view_y(gd, rlower);
        if rupper == rlower {
            grid_view_discard_line(gd, rupper, bg);
            return;
        }
        grid_view_move_lines(gd, rupper, rupper + 1, rlower - rupper, bg, true);
    }
}

/// `grid_move_lines`, with the images of the lines.
fn grid_view_move_lines(gd: &mut grid, dy: u32, py: u32, ny: u32, bg: u32, scroll: bool) {
    #[cfg(feature = "images")]
    let saved = crate::image_grid::image_grid_save_lines(gd, dy, py, ny, scroll);
    #[cfg(not(feature = "images"))]
    let _ = scroll;
    grid_move_lines(gd, dy, py, ny, bg);
    #[cfg(feature = "images")]
    crate::image_grid::image_grid_restore_lines(gd, saved);
}

pub fn grid_view_scroll_region_down(gd: &mut grid, mut rupper: u32, mut rlower: u32, bg: u32) {
    rupper = grid_view_y(gd, rupper);
    rlower = grid_view_y(gd, rlower);

    if rupper == rlower {
        grid_view_discard_line(gd, rupper, bg);
        return;
    }
    grid_view_move_lines(gd, rupper + 1, rupper, rlower - rupper, bg, true);
}

/// Clear the line of a scroll region of one line: there is no line to move.
fn grid_view_discard_line(gd: &mut grid, py: u32, bg: u32) {
    grid_empty_line(gd, py, bg);
    if py != 0 {
        grid_get_line(gd, py - 1).flags &= !grid_line_flag::WRAPPED;
    }
}

/// Insert lines in region.
pub fn grid_view_insert_lines_region(
    gd: &mut grid,
    mut rlower: u32,
    mut py: u32,
    ny: u32,
    bg: u32,
) {
    rlower = grid_view_y(gd, rlower);

    py = grid_view_y(gd, py);

    let ny2 = rlower + 1 - py - ny;
    grid_view_move_lines(gd, rlower + 1 - ny2, py, ny2, bg, false);
    // As C: when ny < ny2 the count wraps in u_int. grid_clear_lines then clears no line,
    // but it clears the wrapped flag of the line before.
    let sx = gd.sx;
    grid_clear(gd, 0, py + ny2, sx, ny.wrapping_sub(ny2), bg);
}

/// Delete lines.
pub fn grid_view_delete_lines(gd: &mut grid, mut py: u32, ny: u32, bg: u32) {
    py = grid_view_y(gd, py);

    let sy = grid_view_y(gd, gd.sy);

    grid_view_move_lines(gd, py, py + ny, sy - py - ny, bg, false);
    let sx = gd.sx;
    grid_clear(gd, 0, sy.saturating_sub(ny), sx, ny, bg);
}

/// Delete lines inside scroll region.
pub fn grid_view_delete_lines_region(
    gd: &mut grid,
    mut rlower: u32,
    mut py: u32,
    ny: u32,
    bg: u32,
) {
    rlower = grid_view_y(gd, rlower);

    py = grid_view_y(gd, py);

    let ny2 = rlower + 1 - py - ny;
    grid_view_move_lines(gd, py, py + ny, ny2, bg, false);
    // As C: see grid_view_insert_lines_region.
    let sx = gd.sx;
    grid_clear(gd, 0, py + ny2, sx, ny.wrapping_sub(ny2), bg);
}

/// Insert characters.
pub fn grid_view_insert_cells(gd: &mut grid, mut px: u32, mut py: u32, nx: u32, bg: u32) {
    px = grid_view_x(gd, px);
    py = grid_view_y(gd, py);

    let sx = grid_view_x(gd, gd.sx);

    grid_move_cells(gd, px + nx, px, py, sx - px - nx, bg);
    grid_clear(gd, px, py, nx, 1, bg);
}

/// Delete characters.
pub fn grid_view_delete_cells(gd: &mut grid, mut px: u32, mut py: u32, nx: u32, bg: u32) {
    px = grid_view_x(gd, px);
    py = grid_view_y(gd, py);

    let sx = grid_view_x(gd, gd.sx);

    grid_move_cells(gd, px, px + nx, py, sx - px - nx, bg);
    grid_clear(gd, sx - nx, py, nx, 1, bg);
}

/// Convert cells into a string (bytes, with no codes).
pub fn grid_view_string_cells(gd: &grid, mut px: u32, mut py: u32, nx: u32) -> Vec<u8> {
    px = grid_view_x(gd, px);
    py = grid_view_y(gd, py);

    grid_string_cells(gd, px, py, nx, &mut None, grid_string_flags::empty(), None)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A grid of 6 lines. Line `y` has the character `b'a' + y`, and the lines in `wrapped` have
    /// the wrapped flag.
    fn grid_with_lines(wrapped: &[u32]) -> Box<grid> {
        let mut gd = grid_create(10, 6, 0);
        let mut gc = GRID_DEFAULT_CELL;
        for y in 0..6 {
            utf8_set(&mut gc.data, b'a' + y as u8);
            grid_set_cell(&mut gd, 0, y, &gc);
        }
        for &y in wrapped {
            grid_get_line(&mut gd, y).flags |= grid_line_flag::WRAPPED;
        }
        gd
    }

    /// The first character of each line ('.' for an empty line) and the lines that have the
    /// wrapped flag.
    fn lines_and_flags(gd: &mut grid) -> (String, Vec<u32>) {
        let mut text = String::new();
        let mut flags = Vec::new();
        for y in 0..6 {
            let gc = grid_get_cell(gd, 0, y);
            text.push(if gc.data.size == 0 || gc.data.data[0] == b' ' {
                '.'
            } else {
                gc.data.data[0] as char
            });
            if grid_get_line(gd, y)
                .flags
                .intersects(grid_line_flag::WRAPPED)
            {
                flags.push(y);
            }
        }
        (text, flags)
    }

    /// As C: the count of lines to clear, `ny - ny2`, wraps in `u_int` when ny < ny2. No line is
    /// cleared, but the wrapped flag of the line before the range is.
    #[test]
    fn insert_lines_region_clears_the_wrapped_flag_before_the_range() {
        // Lines 2 and 3 are one wrapped line. A region of lines 0-4 gets one line at 0.
        let mut gd = grid_with_lines(&[2]);
        grid_view_insert_lines_region(&mut gd, 4, 0, 1, 8);
        // The lines 0-3 moved to 1-4; the line 0 is empty. The flag moved with line 2 to
        // line 3, and it is cleared there.
        assert_eq!(lines_and_flags(&mut gd), (".abcdf".to_string(), vec![]));
        grid_destroy(gd);

        // The flag of a line that is not next to the cleared range stays.
        let mut gd = grid_with_lines(&[1]);
        grid_view_insert_lines_region(&mut gd, 4, 0, 1, 8);
        assert_eq!(lines_and_flags(&mut gd), (".abcdf".to_string(), vec![2]));
        grid_destroy(gd);
    }

    /// As for insert: the same count that wraps, the same flag.
    #[test]
    fn delete_lines_region_clears_the_wrapped_flag_before_the_range() {
        // Line 4 is wrapped. A region of lines 0-4 loses its line 0: line 4 moves to 3.
        let mut gd = grid_with_lines(&[4]);
        grid_view_delete_lines_region(&mut gd, 4, 0, 1, 8);
        assert_eq!(lines_and_flags(&mut gd), ("bcde.f".to_string(), vec![]));
        grid_destroy(gd);

        let mut gd = grid_with_lines(&[2]);
        grid_view_delete_lines_region(&mut gd, 4, 0, 1, 8);
        assert_eq!(lines_and_flags(&mut gd), ("bcde.f".to_string(), vec![1]));
        grid_destroy(gd);
    }

    /// A cell of the view is read from the line that is below the history, and a cell outside the
    /// line is the default cell.
    #[test]
    fn view_cells_are_read_below_the_history() {
        let mut gd = grid_with_lines(&[]);
        grid_scroll_history(&mut gd, 8);
        grid_scroll_history(&mut gd, 8);

        for (py, ch) in [(0, b'c'), (3, b'f'), (4, b' ')] {
            let gc = grid_view_get_cell(&gd, 0, py);
            assert_eq!(gc.data.data[0], ch, "line {py}");
        }
        let gc = grid_view_get_cell(&gd, 7, 0);
        assert!(grid_cells_equal(&gc, &GRID_DEFAULT_CELL));
        grid_destroy(gd);
    }

    /// A count that is more than one line still clears lines: ny > ny2 does not wrap.
    #[test]
    fn region_lines_with_more_lines_than_the_rest_clear_lines() {
        // ny = 3, ny2 = 2: the lines 0 and 1 move to 3 and 4, and one line is cleared at 2.
        let mut gd = grid_with_lines(&[]);
        grid_view_insert_lines_region(&mut gd, 4, 0, 3, 8);
        assert_eq!(lines_and_flags(&mut gd), ("...abf".to_string(), vec![]));
        grid_destroy(gd);
    }
}
