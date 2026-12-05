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
use crate::*;

/// Default grid cell data.
pub static GRID_DEFAULT_CELL: grid_cell = grid_cell::new(
    utf8_data::new(*b" ", 0, 1, 1),
    grid_attr::empty(),
    grid_flag::empty(),
    8,
    8,
    8,
    0,
);

/// Padding grid cell data. Padding cells are the only zero width cell that
/// appears in the grid - because of this, they are always extended cells.
pub static GRID_PADDING_CELL: grid_cell = grid_cell::new(
    utf8_data::new(*b"!", 0, 0, 0),
    grid_attr::empty(),
    grid_flag::PADDING,
    8,
    8,
    8,
    0,
);

/// Cleared grid cell data.
pub static GRID_CLEARED_CELL: grid_cell = grid_cell::new(
    utf8_data::new(*b" ", 0, 1, 1),
    grid_attr::empty(),
    grid_flag::CLEARED,
    8,
    8,
    8,
    0,
);

pub const GRID_CLEARED_ENTRY: grid_cell_entry =
    grid_cell_entry::new(0, 8, 8, b' ', grid_flag::CLEARED);

/// The entry of a new cell: all bytes zero.
const GRID_ZERO_ENTRY: grid_cell_entry = grid_cell_entry::new(0, 0, 0, 0, grid_flag::empty());

/// Grid line. The cells and the extended entries are owned by the line. The line is a few bytes
/// longer than the line of C (56 bytes, not 40); the format `history_bytes` counts the size of
/// C.
pub struct grid_line {
    /// The cells of the line. There are at least `cellsize` of them; reflow lowers `cellsize`
    /// and keeps the array, so the ones after it are not in use.
    cells: Box<[grid_cell_entry]>,
    /// The extended entries; a cell with the flag EXTENDED has the offset of its entry.
    extd: Box<[grid_extd_entry]>,

    pub(crate) cellused: u16,
    pub(crate) cellsize: u16,

    /// Seconds since the server start plus one; 0 is no time (see `grid_line_time`).
    pub(crate) time: u32,
    pub(crate) osc133_data: osc133_data,
    pub(crate) flags: grid_line_flag,
}

impl Default for grid_line {
    /// An empty line, as a line that was just cleared.
    fn default() -> Self {
        Self {
            cells: Box::default(),
            extd: Box::default(),
            cellused: 0,
            cellsize: 0,
            time: 0,
            osc133_data: osc133_data::default(),
            flags: grid_line_flag::empty(),
        }
    }
}

impl Clone for grid_line {
    /// Copy of the line for another grid: only the cells that are in use are copied.
    fn clone(&self) -> grid_line {
        grid_line {
            cells: self.cells[..self.cellsize as usize].into(),
            extd: self.extd.clone(),
            cellused: self.cellused,
            cellsize: self.cellsize,
            time: self.time,
            osc133_data: self.osc133_data,
            flags: self.flags,
        }
    }
}

impl grid_line {
    /// The number of extended entries.
    pub(crate) fn extdsize(&self) -> u32 {
        self.extd.len() as u32
    }

    /// The entry of the cell at `px`, if the cell is in use.
    pub(crate) fn cell_entry(&self, px: u32) -> Option<&grid_cell_entry> {
        self.cells[..self.cellsize as usize].get(px as usize)
    }

    /// The character of the extended entry with this offset.
    pub(crate) fn extd_data(&self, offset: u32) -> Option<utf8_char> {
        self.extd.get(offset as usize).map(|gee| gee.data)
    }

    /// Add an extended entry for the cell at `px`.
    fn get_extended_cell(&mut self, px: usize, flags: grid_flag) {
        let at = self.extdsize() + 1;

        // One allocation, as realloc of C: the new entry is set by the caller.
        let mut extd = std::mem::take(&mut self.extd).into_vec();
        extd.reserve_exact(1);
        extd.push(grid_extd_entry::default());
        self.extd = extd.into_boxed_slice();

        let gce = &mut self.cells[px];
        gce.set_offset(at - 1);
        gce.flags = flags | grid_flag::EXTENDED;
    }

    /// Set the cell at `px` as extended.
    fn extended_cell(&mut self, px: usize, gc: &grid_cell) -> &mut grid_extd_entry {
        let flags = gc.flags & !grid_flag::CLEARED;

        if !self.cells[px].flags.contains(grid_flag::EXTENDED) {
            self.get_extended_cell(px, flags);
        } else if self.cells[px].offset() >= self.extdsize() {
            fatalx("offset too big");
        }
        self.flags |= grid_line_flag::EXTENDED;
        if gc.link != 0 {
            self.flags |= grid_line_flag::HYPERLINK;
        }

        let uc = if gc.flags.intersects(grid_flag::TAB) {
            gc.data.width as utf8_char
        } else {
            utf8_from_data(&gc.data).1
        };

        let offset = self.cells[px].offset() as usize;
        let gee = &mut self.extd[offset];
        gee.data = uc;
        gee.attr = gc.attr.bits();
        gee.flags = flags.bits();
        gee.fg = gc.fg;
        gee.bg = gc.bg;
        gee.us = gc.us;
        gee.link = gc.link;
        gee
    }

    /// Free up unused extended cells.
    fn compact(&mut self) {
        if self.extd.is_empty() {
            return;
        }

        // Count extended cells
        let used = &mut self.cells[..self.cellsize as usize];
        let new_extdsize = used
            .iter()
            .filter(|gce| gce.flags.contains(grid_flag::EXTENDED))
            .count();

        if new_extdsize == 0 {
            self.extd = Box::default();
            return;
        }

        // Allocate new array
        let mut new_extd = Vec::with_capacity(new_extdsize);
        for gce in used {
            if gce.flags.contains(grid_flag::EXTENDED) {
                new_extd.push(self.extd[gce.offset() as usize]);
                gce.set_offset(new_extd.len() as u32 - 1);
            }
        }
        self.extd = new_extd.into_boxed_slice();
    }

    /// Make room for `sx` cells. The new entries are zero: `clear_cell` looks at the old entry.
    /// The cells after `cellsize` are not in use and are zero too (reflow does not reallocate
    /// when it lowers `cellsize`).
    fn grow_cells(&mut self, sx: usize) {
        // One allocation, as realloc of C.
        let mut cells = std::mem::take(&mut self.cells).into_vec();
        cells.truncate(self.cellsize as usize);
        cells.reserve_exact(sx.saturating_sub(cells.len()));
        cells.resize(sx, GRID_ZERO_ENTRY);
        self.cells = cells.into_boxed_slice();
    }

    /// Store a cell with the data byte `c` in the entry at `px`.
    fn store_cell(&mut self, px: usize, gc: &grid_cell, c: u8) {
        let gce = &mut self.cells[px];
        gce.flags = gc.flags & !grid_flag::CLEARED;

        gce.set_fg((gc.fg & 0xff) as u8);
        if gc.fg & COLOUR_FLAG_256 != 0 {
            gce.flags |= grid_flag::FG256;
        }

        gce.set_bg((gc.bg & 0xff) as u8);
        if gc.bg & COLOUR_FLAG_256 != 0 {
            gce.flags |= grid_flag::BG256;
        }

        gce.set_attr(gc.attr.bits() as u8);
        gce.set_data(c);
    }

    /// Check if the cell at `px` should be an extended cell for this cell.
    fn need_extended_cell(&self, px: usize, gc: &grid_cell) -> bool {
        if self.cells[px].flags.contains(grid_flag::EXTENDED) {
            return true;
        }
        if gc.attr.bits() > 0xff {
            return true;
        }
        if gc.data.size > 1 || gc.data.width > 1 {
            return true;
        }
        if (gc.fg & (COLOUR_FLAG_RGB | COLOUR_FLAG_THEME) != 0)
            || (gc.bg & (COLOUR_FLAG_RGB | COLOUR_FLAG_THEME) != 0)
        {
            return true;
        }
        if gc.us != 8 {
            // only supports 256 or RGB
            return true;
        }
        if gc.link != 0 {
            return true;
        }
        if gc.flags.intersects(grid_flag::TAB) {
            return true;
        }
        false
    }

    /// Copy default into the cell at `px`.
    fn clear_cell(&mut self, px: usize, bg: c_uint, moved: bool) {
        let gce = &mut self.cells[px];
        let old_offset = gce.offset();
        let had_extd = gce.flags.intersects(grid_flag::EXTENDED);

        *gce = GRID_CLEARED_ENTRY;
        if !moved && had_extd && old_offset < self.extdsize() {
            // Reuse the extended entry, so that cells which are cleared again and again do not
            // use more and more of them (they are only compacted when scrolled off screen). Not
            // for a cell that was moved: its extended entry is in use by the cell it moved to.
            self.cells[px].flags |= grid_flag::EXTENDED;
            self.cells[px].set_offset(old_offset);
            let gee = self.extended_cell(px, &GRID_CLEARED_CELL);
            if bg != 8 {
                gee.bg = bg as i32;
            }
        } else if bg != 8 {
            if (bg & (COLOUR_FLAG_RGB | COLOUR_FLAG_THEME) as u32) != 0 {
                let flags = self.cells[px].flags;
                self.get_extended_cell(px, flags);
                let gee = self.extended_cell(px, &GRID_CLEARED_CELL);
                gee.bg = bg as i32;
            } else {
                if (bg & COLOUR_FLAG_256 as u32) != 0 {
                    self.cells[px].flags |= grid_flag::BG256;
                }
                self.cells[px].set_bg(bg as c_uchar);
            }
        }
    }

    /// Get the cell at `px` (the cell must be in the array).
    fn get_cell1(&self, px: c_uint) -> grid_cell {
        let gce = &self.cells[px as usize];

        if gce.flags.contains(grid_flag::EXTENDED) {
            let Some(gee) = self.extd.get(gce.offset() as usize) else {
                return GRID_DEFAULT_CELL;
            };
            let mut gc = GRID_DEFAULT_CELL;
            // The bits were stored from valid flags and attributes, so no bit is lost.
            gc.flags = grid_flag::from_bits_retain(gee.flags);
            gc.attr = grid_attr::from_bits_retain(gee.attr);
            gc.fg = gee.fg;
            gc.bg = gee.bg;
            gc.us = gee.us;
            gc.link = gee.link;

            if gc.flags.intersects(grid_flag::TAB) {
                grid_set_tab(&mut gc, gee.data);
            } else {
                gc.data = utf8_to_data(gee.data);
            }
            return gc;
        }

        let mut fg = gce.fg() as i32;
        if gce.flags.contains(grid_flag::FG256) {
            fg |= COLOUR_FLAG_256;
        }
        let mut bg = gce.bg() as i32;
        if gce.flags.contains(grid_flag::BG256) {
            bg |= COLOUR_FLAG_256;
        }
        // One expression, so the cell is built in the caller's place: a copy of a cell built with
        // narrow stores waits for the stores (this is a hot path for pane output).
        grid_cell::new(
            utf8_data::new([gce.data()], 1, 1, 1),
            grid_attr::from_bits_retain(gce.attr() as u16),
            gce.flags & !(grid_flag::FG256 | grid_flag::BG256),
            fg,
            bg,
            8,
            0,
        )
    }
}

/// Get line data. This panics if there is no such line. The caller must use the line at once: a
/// call that adds, removes or moves lines moves the lines.
pub fn grid_get_line(gd: &mut grid, line: c_uint) -> &mut grid_line {
    &mut gd.linedata[line as usize]
}

/// Get line time.
pub fn grid_line_time(gl: &grid_line) -> time_t {
    if gl.time == 0 {
        return 0;
    }
    start_time().tv_sec + gl.time as time_t - 1
}

/// Set line time.
fn grid_line_set_time(gl: &mut grid_line) {
    // C stores the difference in a u_int, so it is cut to 32 bits.
    let now = current_time();
    gl.time = if now == 0 {
        0
    } else {
        (now - start_time().tv_sec + 1) as u32
    };
}

/// Adjust number of lines. The lines that are cut off are dropped, and new lines are empty.
pub fn grid_adjust_lines(gd: &mut grid, lines: c_uint) {
    gd.linedata.resize_with(lines as usize, grid_line::default);
}

/// Copy default into a cell.
fn grid_clear_cell(gd: &mut grid, px: c_uint, py: c_uint, bg: c_uint, moved: bool) {
    gd.linedata[py as usize].clear_cell(px as usize, bg, moved);
}

/// Check grid y position: true if there is no line at `py`.
fn grid_check_y(gd: &grid, from: &str, py: c_uint) -> bool {
    if py >= gd.hsize + gd.sy {
        log_debug!("{}: y out of range: {}", from, py);
        return true;
    }
    false
}

/// Check if two styles are (visibly) the same.
pub fn grid_cells_look_equal(gc1: &grid_cell, gc2: &grid_cell) -> bool {
    if gc1.fg != gc2.fg || gc1.bg != gc2.bg {
        return false;
    }
    if gc1.attr != gc2.attr {
        return false;
    }
    if (gc1.flags & !grid_flag::CLEARED) != (gc2.flags & !grid_flag::CLEARED) {
        return false;
    }
    if gc1.link != gc2.link {
        return false;
    }
    true
}

/// Compare grid cells.
pub fn grid_cells_equal(gc1: &grid_cell, gc2: &grid_cell) -> bool {
    if !grid_cells_look_equal(gc1, gc2) {
        return false;
    }
    if gc1.data.width != gc2.data.width {
        return false;
    }
    if gc1.data.size != gc2.data.size {
        return false;
    }
    let size = gc1.data.size as usize;
    gc1.data.data.get(..size) == gc2.data.data.get(..size)
}

/// Set grid cell to a tab.
pub fn grid_set_tab(gc: &mut grid_cell, width: u32) {
    gc.data = utf8_data::default();
    gc.flags |= grid_flag::TAB;
    gc.flags &= !grid_flag::PADDING;
    // A tab is never wider than the data buffer, clamp so a bad width cannot overrun it.
    let width = (width as usize).min(gc.data.data.len());
    gc.data.width = width as u8;
    gc.data.size = width as u8;
    gc.data.have = width as u8;
    gc.data.data[..width].fill(b' ');
}

/// Free one line: the line is empty after it.
fn grid_free_line(gd: &mut grid, py: c_uint) {
    gd.linedata[py as usize] = grid_line::default();
}

/// A new grid as a value (the container for the lines of a reflow).
fn grid_new(sx: u32, sy: u32, hlimit: u32) -> grid {
    let mut linedata = VecDeque::new();
    linedata.resize_with(sy as usize, grid_line::default);
    grid {
        sx,
        sy,
        flags: if hlimit != 0 { GRID_HISTORY } else { 0 },
        hscrolled: 0,
        hsize: 0,
        hlimit,
        scroll_added: 0,
        scroll_collected: 0,
        scroll_generation: 0,
        linedata,
    }
}

/// Create a new grid.
pub fn grid_create(sx: u32, sy: u32, hlimit: u32) -> *mut grid {
    Box::leak(Box::new(grid_new(sx, sy, hlimit)))
}

/// Destroy grid.
pub unsafe fn grid_destroy(gd: *mut grid) {
    unsafe {
        drop(Box::from_raw(gd));
    }
}

/// Compare grids: true if they have the same size and the same cells in the first `sy` lines.
pub fn grid_compare(ga: &grid, gb: &grid) -> bool {
    if ga.sx != gb.sx || ga.sy != gb.sy {
        return false;
    }

    for yy in 0..ga.sy {
        let gla = &ga.linedata[yy as usize];
        let glb = &gb.linedata[yy as usize];

        if gla.cellsize != glb.cellsize {
            return false;
        }

        for xx in 0..gla.cellsize as u32 {
            let gca = grid_get_cell(ga, xx, yy);
            let gcb = grid_get_cell(gb, xx, yy);

            if !grid_cells_equal(&gca, &gcb) {
                return false;
            }
        }
    }

    true
}

/// Trim lines from the history: the oldest `ny` lines are freed.
fn grid_trim_history(gd: &mut grid, ny: c_uint) {
    gd.linedata.drain(..ny as usize);
}

/// Collect lines from the history if at the limit. Free the top (oldest) 10% and shift up, or all
/// the lines over the limit if `all`.
pub fn grid_collect_history(gd: &mut grid, all: bool) {
    if gd.hsize == 0 || gd.hsize < gd.hlimit {
        return;
    }

    let mut ny = if all {
        gd.hsize - gd.hlimit
    } else {
        gd.hlimit / 10
    };
    if ny < 1 {
        ny = 1;
    }
    if ny > gd.hsize {
        ny = gd.hsize;
    }

    // Free the lines from 0 to ny then move the remaining lines over them.
    grid_trim_history(gd, ny);

    gd.hsize -= ny;
    gd.scroll_collected = gd.scroll_collected.wrapping_add(ny);
    if gd.hscrolled > gd.hsize {
        gd.hscrolled = gd.hsize;
    }
}

/// Free the `collected` oldest lines of a copy of the history, and give the copy `new_hsize` lines
/// of history: the new lines at the end are empty, and the caller fills them. The caller has
/// checked that `collected` is at most the old history size (copy mode keeps a copy of the
/// history of a pane and updates it with the counters of the pane).
pub fn grid_sync_history(gd: &mut grid, collected: c_uint, new_hsize: c_uint) {
    if collected > 0 {
        grid_trim_history(gd, collected);
    }
    grid_adjust_lines(gd, new_hsize + gd.sy);
    gd.hsize = new_hsize;
}

/// Remove lines from the bottom of the history.
pub fn grid_remove_history(gd: &mut grid, ny: c_uint) {
    if ny > gd.hsize {
        return;
    }
    let start = gd.hsize + gd.sy - ny;
    gd.linedata.truncate(start as usize);
    gd.hsize -= ny;
}

/// Scroll the entire visible screen, moving one line into the history. Just
/// allocate a new line at the bottom and move the history size indicator.
pub fn grid_scroll_history(gd: &mut grid, bg: c_uint) {
    let yy = gd.hsize + gd.sy;
    grid_adjust_lines(gd, yy + 1);

    grid_empty_line(gd, yy, bg);

    gd.hscrolled += 1;
    let hsize = gd.hsize as usize;
    gd.linedata[hsize].compact();
    grid_line_set_time(&mut gd.linedata[hsize]);
    gd.hsize += 1;
    gd.scroll_added = gd.scroll_added.wrapping_add(1);
}

/// Clear the history.
pub fn grid_clear_history(gd: &mut grid) {
    grid_trim_history(gd, gd.hsize);

    gd.hscrolled = 0;
    gd.hsize = 0;
    gd.scroll_generation = gd.scroll_generation.wrapping_add(1);

    grid_adjust_lines(gd, gd.sy);
    gd.linedata.shrink_to_fit();
}

/// Scroll a region up, moving the top line into the history.
pub fn grid_scroll_history_region(gd: &mut grid, upper: c_uint, lower: c_uint, bg: c_uint) {
    // The new empty line goes after the last line of the region, and the lines below it move
    // down by one. The first line of the region goes to the end of the history: the lines from
    // the history size to the line before it move down by one to make room, and the lines
    // of the region after it stay where they are.
    gd.linedata.insert(lower as usize + 1, grid_line::default());
    let hsize = gd.hsize as usize;
    for yy in (hsize + 1..=upper as usize).rev() {
        gd.linedata.swap(yy - 1, yy);
    }
    grid_line_set_time(&mut gd.linedata[hsize]);
    grid_empty_line(gd, lower + 1, bg);

    // Move history offset down
    gd.hscrolled += 1;
    gd.hsize += 1;
    gd.scroll_added = gd.scroll_added.wrapping_add(1);
}

/// Expand line to fit to cell.
fn grid_expand_line(gd: &mut grid, py: c_uint, mut sx: c_uint, bg: c_uint) {
    let gd_sx = gd.sx;
    let gl = &mut gd.linedata[py as usize];
    if sx <= gl.cellsize as u32 {
        return;
    }

    if sx < gd_sx / 4 {
        sx = gd_sx / 4;
    } else if sx < gd_sx / 2 {
        sx = gd_sx / 2;
    } else if gd_sx > sx {
        sx = gd_sx;
    }

    // The new entries must be zero: clear_cell looks at the old entry. The stored size may
    // have changed during reflow, so the old array may be longer than `cellsize`.
    gl.grow_cells(sx as usize);

    for xx in gl.cellsize as u32..sx {
        gl.clear_cell(xx as usize, bg, false);
    }
    gl.cellsize = sx as u16;
}

/// Empty a line and set background colour if needed.
pub fn grid_empty_line(gd: &mut grid, py: c_uint, bg: c_uint) {
    gd.linedata[py as usize] = grid_line::default();
    if !COLOUR_DEFAULT(bg as i32) {
        let sx = gd.sx;
        grid_expand_line(gd, py, sx, bg);
    }
}

/// Peek at grid line.
pub fn grid_peek_line(gd: &grid, py: c_uint) -> Option<&grid_line> {
    if grid_check_y(gd, "grid_peek_line", py) {
        return None;
    }
    gd.linedata.get(py as usize)
}

/// Get cell for reading: the default cell if there is no cell there.
pub fn grid_get_cell(gd: &grid, px: c_uint, py: c_uint) -> grid_cell {
    if grid_check_y(gd, "grid_get_cell", py) {
        return GRID_DEFAULT_CELL;
    }
    match gd.linedata.get(py as usize) {
        Some(gl) if px < gl.cellsize as u32 => gl.get_cell1(px),
        _ => GRID_DEFAULT_CELL,
    }
}

/// Set cell at position.
pub fn grid_set_cell(gd: &mut grid, px: c_uint, py: c_uint, gc: &grid_cell) {
    if grid_check_y(gd, "grid_set_cell", py) {
        return;
    }

    grid_expand_line(gd, py, px + 1, 8);

    let gl = &mut gd.linedata[py as usize];
    if px + 1 > gl.cellused as u32 {
        gl.cellused = (px + 1) as u16;
    }

    if gl.need_extended_cell(px as usize, gc) {
        gl.extended_cell(px as usize, gc);
    } else {
        gl.store_cell(px as usize, gc, gc.data.data[0]);
    }
}

/// Set padding at position.
pub fn grid_set_padding(gd: &mut grid, px: c_uint, py: c_uint, bg: i32) {
    let mut gc = GRID_PADDING_CELL;
    gc.bg = bg;
    grid_set_cell(&mut *gd, px, py, &gc);
}

/// Set cells at position.
pub fn grid_set_cells(gd: &mut grid, px: u32, py: u32, gc: &grid_cell, s: &[u8]) {
    if grid_check_y(gd, "grid_set_cells", py) {
        return;
    }

    let slen = s.len() as c_uint;
    grid_expand_line(gd, py, px + slen, 8);

    let gl = &mut gd.linedata[py as usize];
    if px + slen > gl.cellused as u32 {
        gl.cellused = (px + slen) as u16;
    }

    for (i, &byte) in s.iter().enumerate() {
        let cx = (px + i as c_uint) as usize;
        if gl.need_extended_cell(cx, gc) {
            let gee = gl.extended_cell(cx, gc);
            gee.data = utf8_build_one(byte);
        } else {
            gl.store_cell(cx, gc, byte);
        }
    }
}

/// Clear area.
pub fn grid_clear(gd: &mut grid, px: c_uint, py: c_uint, nx: c_uint, ny: c_uint, bg: c_uint) {
    if nx == 0 || ny == 0 {
        return;
    }

    if px == 0 && nx == gd.sx {
        grid_clear_lines(gd, py, ny, bg);
        return;
    }

    if grid_check_y(gd, "grid_clear", py) {
        return;
    }
    if grid_check_y(gd, "grid_clear", py + ny - 1) {
        return;
    }

    for yy in py..py + ny {
        let gl = &gd.linedata[yy as usize];

        let mut sx = gd.sx;
        if sx > gl.cellsize as u32 {
            sx = gl.cellsize as u32;
        }
        let mut ox = nx;
        if COLOUR_DEFAULT(bg as i32) {
            if px > sx {
                continue;
            }
            if px + nx > sx {
                ox = sx - px;
            }
        }

        grid_expand_line(gd, yy, px + ox, 8); // default bg first
        for xx in px..px + ox {
            grid_clear_cell(gd, xx, yy, bg, false);
        }
    }
}

/// Clear lines. This just frees and truncates the lines.
pub fn grid_clear_lines(gd: &mut grid, py: c_uint, ny: c_uint, bg: c_uint) {
    if ny == 0 {
        return;
    }

    if grid_check_y(gd, "grid_clear_lines", py) {
        return;
    }
    // As C: py + ny wraps in u_int for the count that grid_view_insert_lines_region and
    // grid_view_delete_lines_region pass when ny < ny2. The check is then for a line in the
    // grid and the loop runs for no line, but the flag of the line before is cleared.
    if grid_check_y(gd, "grid_clear_lines", py.wrapping_add(ny).wrapping_sub(1)) {
        return;
    }

    for yy in py..py.wrapping_add(ny) {
        grid_free_line(gd, yy);
        grid_empty_line(gd, yy, bg);
    }
    if py != 0 {
        gd.linedata[py as usize - 1].flags &= !grid_line_flag::WRAPPED;
    }
}

/// Move a group of lines.
pub fn grid_move_lines(gd: &mut grid, dy: c_uint, py: c_uint, ny: c_uint, bg: c_uint) {
    if ny == 0 || py == dy {
        return;
    }

    if grid_check_y(gd, "grid_move_lines", py) {
        return;
    }
    if grid_check_y(gd, "grid_move_lines", py + ny - 1) {
        return;
    }
    if grid_check_y(gd, "grid_move_lines", dy) {
        return;
    }
    if grid_check_y(gd, "grid_move_lines", dy + ny - 1) {
        return;
    }

    // Free any lines which are being replaced
    for yy in dy..dy + ny {
        if yy >= py && yy < py + ny {
            continue;
        }
        grid_free_line(gd, yy);
    }
    if dy != 0 {
        gd.linedata[dy as usize - 1].flags &= !grid_line_flag::WRAPPED;
    }

    // Move the lines
    grid_shift_lines(&mut gd.linedata, dy as usize, py as usize, ny as usize);

    // Wipe any lines that have been moved (without freeing them - they are still present)
    for yy in py..py + ny {
        if yy < dy || yy >= dy + ny {
            grid_empty_line(gd, yy, bg);
        }
    }
    if py != 0 && (py < dy || py >= dy + ny) {
        gd.linedata[py as usize - 1].flags &= !grid_line_flag::WRAPPED;
    }
}

/// Put the `ny` lines from `py` at `dy`. Each slot of the new range gets the line that C copies
/// into it. The slots that were only in the source range, and the lines that the move replaces,
/// swap places: the caller clears them. The lines outside both ranges do not move.
fn grid_shift_lines(lines: &mut VecDeque<grid_line>, dy: usize, py: usize, ny: usize) {
    let (first, by) = if dy < py {
        (dy, py - dy)
    } else {
        (py, dy - py)
    };
    if by < ny {
        // The ranges overlap: this is a rotation of the lines from `first` to the end of both.
        let end = first + ny + by;
        if first == 0 && end == lines.len() {
            // All the lines of the grid (a scroll of the whole alternate screen): the deque
            // rotates without a copy of the lines.
            if dy < py {
                lines.rotate_left(by);
            } else {
                lines.rotate_right(by);
            }
            return;
        }
        let (head, tail) = lines.as_mut_slices();
        let part = if end <= head.len() {
            Some(&mut head[first..end])
        } else if first >= head.len() {
            Some(&mut tail[first - head.len()..end - head.len()])
        } else {
            None
        };
        if let Some(part) = part {
            if dy < py {
                part.rotate_left(by);
            } else {
                part.rotate_right(by);
            }
            return;
        }
    }
    // The ranges do not overlap, or the lines are in both parts of the deque. Swap in the order in
    // which no swap reads a line that an earlier swap changed: the first line first when the
    // lines go up, and the last line first when they go down.
    if dy < py {
        for i in 0..ny {
            lines.swap(dy + i, py + i);
        }
    } else {
        for i in (0..ny).rev() {
            lines.swap(dy + i, py + i);
        }
    }
}

/// Move a group of cells.
pub fn grid_move_cells(gd: &mut grid, dx: c_uint, px: c_uint, py: c_uint, nx: c_uint, bg: c_uint) {
    if nx == 0 || px == dx {
        return;
    }

    if grid_check_y(gd, "grid_move_cells", py) {
        return;
    }

    grid_expand_line(gd, py, px + nx, 8);
    grid_expand_line(gd, py, dx + nx, 8);

    let gl = &mut gd.linedata[py as usize];
    gl.cells
        .copy_within(px as usize..(px + nx) as usize, dx as usize);

    if dx + nx > gl.cellused as u32 {
        gl.cellused = (dx + nx) as u16;
    }

    // Wipe any cells that have been moved
    for xx in px..px + nx {
        if xx >= dx && xx < dx + nx {
            continue;
        }
        gl.clear_cell(xx as usize, bg, true);
    }
}

/// Get ANSI foreground sequence.
unsafe fn grid_string_cells_fg(gc: *const grid_cell, values: *mut c_int) -> usize {
    unsafe {
        let mut n: usize = 0;

        if (*gc).fg & COLOUR_FLAG_THEME != 0 {
            let c = colour_theme_terminal_colour(((*gc).fg & 0xff) as u32);
            *values.add(n) = if c == 8 { 39 } else { c + 30 };
            n += 1;
        } else if (*gc).fg & COLOUR_FLAG_256 != 0 {
            *values.add(n) = 38;
            n += 1;
            *values.add(n) = 5;
            n += 1;
            *values.add(n) = ((*gc).fg & 0xff) as c_int;
            n += 1;
        } else if (*gc).fg & COLOUR_FLAG_RGB != 0 {
            *values.add(n) = 38;
            n += 1;
            *values.add(n) = 2;
            n += 1;
            let (r, g, b) = colour_split_rgb((*gc).fg);
            *values.add(n) = r as c_int;
            n += 1;
            *values.add(n) = g as c_int;
            n += 1;
            *values.add(n) = b as c_int;
            n += 1;
        } else {
            match (*gc).fg {
                0..=7 => {
                    *values.add(n) = (*gc).fg + 30;
                    n += 1;
                }
                8 => {
                    *values.add(n) = 39;
                    n += 1;
                }
                90..=97 => {
                    *values.add(n) = (*gc).fg;
                    n += 1;
                }
                _ => {}
            }
        }
        n
    }
}

/// Get ANSI background sequence.
unsafe fn grid_string_cells_bg(gc: *const grid_cell, values: *mut c_int) -> usize {
    unsafe {
        let mut n: usize = 0;

        if (*gc).bg & COLOUR_FLAG_THEME != 0 {
            let c = colour_theme_terminal_colour(((*gc).bg & 0xff) as u32);
            *values.add(n) = if c == 8 { 49 } else { c + 40 };
            n += 1;
        } else if (*gc).bg & COLOUR_FLAG_256 != 0 {
            *values.add(n) = 48;
            n += 1;
            *values.add(n) = 5;
            n += 1;
            *values.add(n) = ((*gc).bg & 0xff) as c_int;
            n += 1;
        } else if (*gc).bg & COLOUR_FLAG_RGB != 0 {
            *values.add(n) = 48;
            n += 1;
            *values.add(n) = 2;
            n += 1;
            let (r, g, b) = colour_split_rgb((*gc).bg);
            *values.add(n) = r as c_int;
            n += 1;
            *values.add(n) = g as c_int;
            n += 1;
            *values.add(n) = b as c_int;
            n += 1;
        } else {
            match (*gc).bg {
                0..=7 => {
                    *values.add(n) = (*gc).bg + 40;
                    n += 1;
                }
                8 => {
                    *values.add(n) = 49;
                    n += 1;
                }
                90..=97 => {
                    *values.add(n) = (*gc).bg + 10;
                    n += 1;
                }
                _ => {}
            }
        }
        n
    }
}

/// Get underscore colour sequence.
unsafe fn grid_string_cells_us(gc: *const grid_cell, values: *mut c_int) -> usize {
    unsafe {
        let mut n: usize = 0;
        if (*gc).us & COLOUR_FLAG_THEME != 0 {
            let c = colour_theme_terminal_colour(((*gc).us & 0xff) as u32);
            if c == 8 {
                *values.add(n) = 59;
                n += 1;
            } else {
                *values.add(n) = 58;
                n += 1;
                *values.add(n) = 5;
                n += 1;
                *values.add(n) = c;
                n += 1;
            }
        } else if (*gc).us & COLOUR_FLAG_256 != 0 {
            *values.add(n) = 58;
            n += 1;
            *values.add(n) = 5;
            n += 1;
            *values.add(n) = ((*gc).us & 0xff) as c_int;
            n += 1;
        } else if (*gc).us & COLOUR_FLAG_RGB != 0 {
            *values.add(n) = 58;
            n += 1;
            *values.add(n) = 2;
            n += 1;
            let (r, g, b) = colour_split_rgb((*gc).us);
            *values.add(n) = r as c_int;
            n += 1;
            *values.add(n) = g as c_int;
            n += 1;
            *values.add(n) = b as c_int;
            n += 1;
        }
        n
    }
}

/// Add on SGR code.
unsafe fn grid_string_cells_add_code(
    buf: *mut u8,
    len: usize,
    n: c_uint,
    s: *mut c_int,
    newc: *mut c_int,
    oldc: *mut c_int,
    nnewc: usize,
    noldc: usize,
    flags: grid_string_flags,
) {
    unsafe {
        let mut tmp: [u8; 64] = [0; 64];
        let reset = n != 0 && *s == 0;

        if nnewc == 0 {
            return; // no code to add
        }
        if !reset
            && nnewc == noldc
            && libc::memcmp(
                newc as *const c_void,
                oldc as *const c_void,
                nnewc * std::mem::size_of::<c_int>(),
            ) == 0
        {
            return; // no reset and colour unchanged
        }
        if reset && (*newc == 49 || *newc == 39) {
            return; // reset and colour default
        }

        if flags.intersects(grid_string_flags::GRID_STRING_ESCAPE_SEQUENCES) {
            strlcat(buf, c!("\\033["), len);
        } else {
            strlcat(buf, c!("\x1b["), len);
        }

        for i in 0..nnewc {
            if i + 1 < nnewc {
                _ = xsnprintf_!(tmp.as_mut_ptr(), tmp.len(), "{};", *newc.add(i));
            } else {
                _ = xsnprintf_!(tmp.as_mut_ptr(), tmp.len(), "{}", *newc.add(i));
            }
            strlcat(buf, tmp.as_ptr(), len);
        }
        strlcat(buf, c!("m"), len);
    }
}

unsafe fn grid_string_cells_add_hyperlink(
    buf: *mut u8,
    len: usize,
    id: *const u8,
    uri: *const u8,
    flags: grid_string_flags,
) -> bool {
    unsafe {
        if strlen(uri) + strlen(id) + 17 >= len {
            return false;
        }

        if flags.intersects(grid_string_flags::GRID_STRING_ESCAPE_SEQUENCES) {
            strlcat(buf, c!("\\033]8;"), len);
        } else {
            strlcat(buf, c!("\x1b]8;"), len);
        }

        if *id != 0 {
            let tmp = format_nul!("id={};", _s(id));
            strlcat(buf, tmp, len);
            free_(tmp);
        } else {
            strlcat(buf, c!(";"), len);
        }

        strlcat(buf, uri, len);

        if flags.intersects(grid_string_flags::GRID_STRING_ESCAPE_SEQUENCES) {
            strlcat(buf, c!("\\033\\\\"), len);
        } else {
            strlcat(buf, c!("\x1b\\"), len);
        }

        true
    }
}

/// Returns ANSI code to set particular attributes (colour, bold and so on) given a current state.
unsafe fn grid_string_cells_code(
    lastgc: *const grid_cell,
    gc: *const grid_cell,
    buf: *mut u8,
    len: usize,
    flags: grid_string_flags,
    sc: *mut screen,
    has_link: &mut bool,
) {
    unsafe {
        let mut oldc: [c_int; 64] = [0; 64];
        let mut newc: [c_int; 64] = [0; 64];
        let mut s: [c_int; 128] = [0; 128];
        let mut noldc: usize;
        let mut nnewc: usize;
        let mut n: u32 = 0;
        let attr = (*gc).attr;
        let mut lastattr = (*lastgc).attr;
        let mut tmp: [u8; 64] = [0; 64];

        static ATTRS: [(grid_attr, c_uint); 13] = [
            (grid_attr::GRID_ATTR_BRIGHT, 1),
            (grid_attr::GRID_ATTR_DIM, 2),
            (grid_attr::GRID_ATTR_ITALICS, 3),
            (grid_attr::GRID_ATTR_UNDERSCORE, 4),
            (grid_attr::GRID_ATTR_BLINK, 5),
            (grid_attr::GRID_ATTR_REVERSE, 7),
            (grid_attr::GRID_ATTR_HIDDEN, 8),
            (grid_attr::GRID_ATTR_STRIKETHROUGH, 9),
            (grid_attr::GRID_ATTR_UNDERSCORE_2, 42),
            (grid_attr::GRID_ATTR_UNDERSCORE_3, 43),
            (grid_attr::GRID_ATTR_UNDERSCORE_4, 44),
            (grid_attr::GRID_ATTR_UNDERSCORE_5, 45),
            (grid_attr::GRID_ATTR_OVERLINE, 53),
        ];

        // If any attribute is removed, begin with 0
        for &(mask, _) in &ATTRS {
            if !attr.intersects(mask) && lastattr.intersects(mask)
                || ((*lastgc).us != 8 && (*gc).us == 8)
            {
                s[n as usize] = 0;
                n += 1;
                lastattr &= grid_attr::GRID_ATTR_CHARSET;
                break;
            }
        }

        // For each attribute that is newly set, add its code
        for &(mask, code) in &ATTRS {
            if attr.intersects(mask) && !lastattr.intersects(mask) {
                s[n as usize] = code as c_int;
                n += 1;
            }
        }

        // Write the attributes
        *buf = 0;
        if n > 0 {
            if flags.intersects(grid_string_flags::GRID_STRING_ESCAPE_SEQUENCES) {
                strlcat(buf, c!("\\033["), len);
            } else {
                strlcat(buf, c!("\x1b["), len);
            }

            for i in 0..n {
                if s[i as usize] < 10 {
                    _ = xsnprintf_!(tmp.as_mut_ptr(), tmp.len(), "{}", s[i as usize],);
                } else {
                    _ = xsnprintf_!(
                        tmp.as_mut_ptr(),
                        tmp.len(),
                        "{}:{}",
                        s[i as usize] / 10,
                        s[i as usize] % 10,
                    );
                }
                strlcat(buf, tmp.as_ptr(), len);
                if i + 1 < n {
                    strlcat(buf, c!(";"), len);
                }
            }
            strlcat(buf, c!("m"), len);
        }

        // If the foreground colour changed, write its parameters
        nnewc = grid_string_cells_fg(gc, newc.as_mut_ptr());
        noldc = grid_string_cells_fg(lastgc, oldc.as_mut_ptr());
        grid_string_cells_add_code(
            buf,
            len,
            n,
            s.as_mut_ptr(),
            newc.as_mut_ptr(),
            oldc.as_mut_ptr(),
            nnewc,
            noldc,
            flags,
        );

        // If the background colour changed, append its parameters
        nnewc = grid_string_cells_bg(gc, newc.as_mut_ptr());
        noldc = grid_string_cells_bg(lastgc, oldc.as_mut_ptr());
        grid_string_cells_add_code(
            buf,
            len,
            n,
            s.as_mut_ptr(),
            newc.as_mut_ptr(),
            oldc.as_mut_ptr(),
            nnewc,
            noldc,
            flags,
        );

        // If the underscore colour changed, append its parameters
        nnewc = grid_string_cells_us(gc, newc.as_mut_ptr());
        noldc = grid_string_cells_us(lastgc, oldc.as_mut_ptr());
        grid_string_cells_add_code(
            buf,
            len,
            n,
            s.as_mut_ptr(),
            newc.as_mut_ptr(),
            oldc.as_mut_ptr(),
            nnewc,
            noldc,
            flags,
        );

        // Append shift in/shift out if needed
        if attr.intersects(grid_attr::GRID_ATTR_CHARSET)
            && !lastattr.intersects(grid_attr::GRID_ATTR_CHARSET)
        {
            if flags.intersects(grid_string_flags::GRID_STRING_ESCAPE_SEQUENCES) {
                strlcat(buf, c!("\\016"), len); // SO
            } else {
                strlcat(buf, c!("\x0e"), len); // SO
            }
        }
        if !attr.intersects(grid_attr::GRID_ATTR_CHARSET)
            && lastattr.intersects(grid_attr::GRID_ATTR_CHARSET)
        {
            if flags.intersects(grid_string_flags::GRID_STRING_ESCAPE_SEQUENCES) {
                strlcat(buf, c!("\\017"), len); // SI
            } else {
                strlcat(buf, c!("\x0f"), len); // SI
            }
        }

        // Add hyperlink if changed
        if !sc.is_null()
            && let Some(hl) = (*sc).hyperlinks
            && (*lastgc).link != (*gc).link
        {
            if let Some(link) = hyperlinks_get(hl, (*gc).link) {
                *has_link = grid_string_cells_add_hyperlink(
                    buf,
                    len,
                    link.internal_id.as_ptr().cast(),
                    link.uri.as_ptr().cast(),
                    flags,
                );
            } else if *has_link {
                grid_string_cells_add_hyperlink(buf, len, c!(""), c!(""), flags);
                *has_link = false;
            }
        }
    }
}

/// Convert cells into a string.
pub unsafe fn grid_string_cells(
    gd: *mut grid,
    px: c_uint,
    py: c_uint,
    nx: c_uint,
    lastgc: *mut *mut grid_cell,
    flags: grid_string_flags,
    s: *mut screen,
) -> *mut u8 {
    static mut LASTGC1: grid_cell = unsafe { zeroed() };
    unsafe {
        let mut gc: grid_cell;
        let mut data: *const u8;
        let mut code: [u8; 8192] = [0; 8192];
        let mut len: usize = 128;
        let mut off: usize = 0;
        let mut size: usize = 0;
        let mut codelen: usize;
        let mut has_link: bool = false;

        if !lastgc.is_null() && (*lastgc).is_null() {
            std::ptr::copy(&GRID_DEFAULT_CELL, &raw mut LASTGC1, 1);
            *lastgc = &raw mut LASTGC1;
        }

        let mut buf: *mut u8 = xmalloc(len).as_ptr() as *mut u8;

        let Some(gl) = grid_peek_line(&*gd, py) else {
            *buf = b'\0';
            return buf;
        };
        let end = if flags.intersects(grid_string_flags::GRID_STRING_EMPTY_CELLS) {
            gl.cellsize as u32
        } else {
            gl.cellused as u32
        };

        for xx in px..px + nx {
            if xx >= end {
                break;
            }
            gc = grid_get_cell(&*gd, xx, py);
            if gc.flags.intersects(grid_flag::PADDING) {
                continue;
            }

            if !lastgc.is_null() && flags.intersects(grid_string_flags::GRID_STRING_WITH_SEQUENCES)
            {
                grid_string_cells_code(
                    *lastgc,
                    &gc,
                    code.as_mut_ptr(),
                    code.len(),
                    flags,
                    s,
                    &mut has_link,
                );
                codelen = strlen(code.as_ptr());
                std::ptr::copy(&gc, *lastgc, 1);
            } else {
                codelen = 0;
            }

            if gc.flags.intersects(grid_flag::TAB) {
                data = c!("\t");
                size = 1;
            } else {
                data = &raw const gc.data.data as *const u8;
                size = gc.data.size as usize;
                if flags.intersects(grid_string_flags::GRID_STRING_ESCAPE_SEQUENCES)
                    && size == 1
                    && *data == b'\\'
                {
                    data = c!("\\\\");
                    size = 2;
                }
            }

            while len < off + size + codelen + 1 {
                buf = xreallocarray(buf.cast(), 2, len).as_ptr() as *mut u8;
                len *= 2;
            }

            if codelen != 0 {
                std::ptr::copy(code.as_ptr(), buf.add(off), codelen);
                off += codelen;
            }
            std::ptr::copy(data, buf.add(off), size);
            off += size;
        }

        if has_link {
            grid_string_cells_add_hyperlink(code.as_mut_ptr(), code.len(), c!(""), c!(""), flags);
            codelen = strlen(code.as_ptr());
            while len < off + size + codelen + 1 {
                buf = xreallocarray(buf.cast(), 2, len).as_ptr() as *mut u8;
                len *= 2;
            }
            std::ptr::copy(code.as_ptr(), buf.add(off), codelen);
            off += codelen;
        }

        if flags.intersects(grid_string_flags::GRID_STRING_TRIM_SPACES) {
            while off > 0 && *buf.add(off - 1) == b' ' {
                off -= 1;
            }
        }
        *buf.add(off) = 0;

        buf
    }
}

/// Duplicate a set of lines between two grids. Both source and destination should be big enough.
pub fn grid_duplicate_lines(
    dst: &mut grid,
    mut dy: c_uint,
    src: &grid,
    mut sy: c_uint,
    mut ny: c_uint,
) {
    if dy + ny > dst.hsize + dst.sy {
        ny = dst.hsize + dst.sy - dy;
    }
    if sy + ny > src.hsize + src.sy {
        ny = src.hsize + src.sy - sy;
    }
    for _ in 0..ny {
        // The old line of the destination is freed by the assignment.
        dst.linedata[dy as usize] = src.linedata[sy as usize].clone();

        sy += 1;
        dy += 1;
    }
}

/// Mark line as dead. The old content of the line is freed.
fn grid_reflow_dead(gl: &mut grid_line) {
    *gl = grid_line {
        flags: grid_line_flag::DEAD,
        ..grid_line::default()
    };
}

/// Add lines, return the index of the first new one.
fn grid_reflow_add(gd: &mut grid, n: c_uint) -> c_uint {
    let sy = gd.sy + n;

    // The new lines are empty. This grid is only a container, so it has no history.
    grid_adjust_lines(gd, sy);
    let first = gd.sy;
    gd.sy = sy;
    first
}

/// Move a line across, return its index in the target.
fn grid_reflow_move(target: &mut grid, from: &mut grid_line) -> c_uint {
    let to = grid_reflow_add(target, 1);
    target.linedata[to as usize] = std::mem::take(from);
    grid_reflow_dead(from);
    to
}

/// Join line below onto this one.
fn grid_reflow_join(
    target: &mut grid,
    gd: &mut grid,
    sx: c_uint,
    yy: c_uint,
    mut width: c_uint,
    already: bool,
) {
    // The index of the line of `gd` that the last cells came from.
    let mut from = None;
    let mut lines = 0;
    let mut wrapped = true;
    let mut want = 0;

    // Add a new target line
    let to = if already {
        target.sy - 1
    } else {
        let to = target.sy;
        grid_reflow_move(target, &mut gd.linedata[yy as usize]);
        to
    };
    let mut at = target.linedata[to as usize].cellused as u32;

    // Loop until no more to consume or target line is full
    loop {
        // If this is now the last line, nothing more to do
        if yy + 1 + lines == gd.hsize + gd.sy {
            break;
        }
        let line = yy + 1 + lines;
        let next = &gd.linedata[line as usize];

        // If next line is empty, skip it
        if !next.flags.intersects(grid_line_flag::WRAPPED) {
            wrapped = false;
        }
        if next.cellused == 0 {
            if !wrapped {
                break;
            }
            lines += 1;
            continue;
        }

        // Is destination line now full? Copy first char separately
        let mut gc = next.get_cell1(0);
        if width + gc.data.width as u32 > sx {
            break;
        }
        width += gc.data.width as u32;
        grid_set_cell(target, at, to, &gc);
        at += 1;

        // Join as much more as possible onto current line
        from = Some(line);
        want = 1;
        while want < next.cellused as u32 {
            gc = next.get_cell1(want);
            if width + gc.data.width as u32 > sx {
                break;
            }
            width += gc.data.width as u32;

            grid_set_cell(target, at, to, &gc);
            at += 1;
            want += 1;
        }
        lines += 1;

        // If line wasn't wrapped or we didn't consume entire line,
        // don't try to join further lines
        if !wrapped || want != next.cellused as u32 || width == sx {
            break;
        }
    }
    // Nothing was joined (a line is joined only when `from` is set, and then `lines` is not 0).
    let Some(from) = from else {
        return;
    };

    // If we didn't consume entire final line, remove what we did consume.
    // If we consumed entire line and it wasn't wrapped, remove wrap flag.
    let left = gd.linedata[from as usize].cellused as u32 - want;
    if left != 0 {
        grid_move_cells(gd, 0, want, yy + lines, left, 8);
        let from = &mut gd.linedata[from as usize];
        from.cellsize = left as u16;
        from.cellused = left as u16;
        lines -= 1;
    } else if !wrapped {
        target.linedata[to as usize].flags &= !grid_line_flag::WRAPPED;
    }

    // Remove lines that were completely consumed
    for i in (yy + 1)..(yy + 1 + lines) {
        grid_reflow_dead(&mut gd.linedata[i as usize]);
    }

    // Adjust scroll position
    if gd.hscrolled > to + lines {
        gd.hscrolled -= lines;
    } else if gd.hscrolled > to {
        gd.hscrolled = to;
    }
}

/// Split this line into several new ones
fn grid_reflow_split(target: &mut grid, gd: &mut grid, sx: u32, yy: u32, at: u32) {
    let gl = &gd.linedata[yy as usize];
    let used = gl.cellused as u32;
    let flags = gl.flags;

    // How many lines do we need to insert? We know we need at least two.
    let lines = if !gl.flags.intersects(grid_line_flag::EXTENDED) {
        1 + (gl.cellused as u32 - 1) / sx
    } else {
        let mut lines = 2;
        let mut width = 0;
        for i in at..used {
            let gc = gl.get_cell1(i);
            if width + gc.data.width as u32 > sx {
                lines += 1;
                width = 0;
            }
            width += gc.data.width as u32;
        }
        lines
    };

    // Insert new lines
    let mut line = target.sy + 1;
    let first = grid_reflow_add(target, lines);

    // Copy sections from original line
    let mut width = 0;
    let mut xx = 0;
    for i in at..used {
        let gc = gl.get_cell1(i);
        if width + gc.data.width as u32 > sx {
            target.linedata[line as usize].flags |= grid_line_flag::WRAPPED;

            line += 1;
            width = 0;
            xx = 0;
        }
        width += gc.data.width as u32;
        grid_set_cell(target, xx, line, &gc);
        xx += 1;
    }
    if flags.intersects(grid_line_flag::WRAPPED) {
        target.linedata[line as usize].flags |= grid_line_flag::WRAPPED;
    }

    // Move remainder of original line
    let gl = &mut gd.linedata[yy as usize];
    gl.cellsize = at as u16;
    gl.cellused = at as u16;
    gl.flags |= grid_line_flag::WRAPPED;
    target.linedata[first as usize] = std::mem::take(gl);
    grid_reflow_dead(gl);

    // Adjust scroll position
    if yy <= gd.hscrolled {
        gd.hscrolled += lines - 1;
    }

    // If original line had wrapped flag and there is still space in last new line,
    // try to join with next lines
    if width < sx && flags.intersects(grid_line_flag::WRAPPED) {
        grid_reflow_join(target, gd, sx, yy, width, true);
    }
}

/// Reflow lines on grid to new width
pub fn grid_reflow(gd: &mut grid, sx: u32) {
    // Create destination grid - just used as container for line data
    let mut target = grid_new(gd.sx, 0, 0);

    // Loop over each source line
    for yy in 0..(gd.hsize + gd.sy) {
        let gl = &mut gd.linedata[yy as usize];
        if gl.flags.intersects(grid_line_flag::DEAD) {
            continue;
        }

        // Work out width of this line. at is point where available width is hit,
        // width is full line width
        let mut at = 0;
        let mut width = 0;

        if !gl.flags.intersects(grid_line_flag::EXTENDED) {
            width = gl.cellused as u32;
            if width > sx {
                at = sx;
            } else {
                at = width;
            }
        } else {
            for i in 0..gl.cellused as u32 {
                let gc = gl.get_cell1(i);
                if at == 0 && width + gc.data.width as u32 > sx {
                    at = i;
                }
                width += gc.data.width as u32;
            }
        }

        // If line exactly right, move across unchanged
        if width == sx {
            grid_reflow_move(&mut target, gl);
            continue;
        }

        // If line too big, needs to be split
        if width > sx {
            grid_reflow_split(&mut target, gd, sx, yy, at);
            continue;
        }

        // If line was previously wrapped, join as much as possible of next line
        if gl.flags.intersects(grid_line_flag::WRAPPED) {
            grid_reflow_join(&mut target, gd, sx, yy, width, false);
        } else {
            grid_reflow_move(&mut target, gl);
        }
    }

    // Replace old grid with new
    if target.sy < gd.sy {
        let missing = gd.sy - target.sy;
        grid_reflow_add(&mut target, missing);
    }
    gd.hsize = target.sy - gd.sy;
    if gd.hscrolled > gd.hsize {
        gd.hscrolled = gd.hsize;
    }
    gd.linedata = std::mem::take(&mut target.linedata);
    gd.scroll_generation = gd.scroll_generation.wrapping_add(1);
}

/// Convert to position based on wrapped lines: the result is the position in the lines that are
/// joined (`u32::MAX` for a position after the end of its line) and the number of the joined line.
pub fn grid_wrap_position(gd: &grid, px: u32, py: u32) -> (u32, u32) {
    let mut ax = 0;
    let mut ay = 0;

    for yy in 0..py {
        let gl = &gd.linedata[yy as usize];
        if gl.flags.intersects(grid_line_flag::WRAPPED) {
            ax += gl.cellused as u32;
        } else {
            ax = 0;
            ay += 1;
        }
    }

    if px >= gd.linedata[py as usize].cellused as u32 {
        ax = u32::MAX;
    } else {
        ax += px;
    }
    (ax, ay)
}

/// Convert position based on wrapped lines back: the result is the x and y position.
pub fn grid_unwrap_position(gd: &grid, mut wx: u32, wy: u32) -> (u32, u32) {
    let mut ay = 0;
    let mut yy = 0;
    let ey = gd.hsize + gd.sy - 1;

    while yy < gd.hsize + gd.sy - 1 {
        if ay == wy {
            break;
        }
        if !gd.linedata[yy as usize]
            .flags
            .intersects(grid_line_flag::WRAPPED)
        {
            ay += 1;
        }
        yy += 1;
    }

    // yy is now 0 on unwrapped line containing wx
    // Walk forwards until we find end or line now containing wx
    if wx == u32::MAX {
        while yy < ey
            && gd.linedata[yy as usize]
                .flags
                .intersects(grid_line_flag::WRAPPED)
        {
            yy += 1;
        }
        wx = gd.linedata[yy as usize].cellused as u32;
    } else {
        while gd.linedata[yy as usize]
            .flags
            .intersects(grid_line_flag::WRAPPED)
        {
            let used = gd.linedata[yy as usize].cellused as u32;
            if wx < used {
                break;
            }
            wx -= used;
            yy += 1;
        }
    }
    (wx, yy)
}

/// Check if character is in set. For a tab (when the set has a tab) this is the number of cells left in the tab.
pub fn grid_in_set(gd: &grid, px: u32, py: u32, set: &[u8]) -> u32 {
    let has_tab = set.contains(&b'\t');
    let has_space = set.contains(&b' ');

    let gc = grid_get_cell(gd, px, py);
    if gc.flags.intersects(grid_flag::PADDING) {
        if !has_tab && !has_space {
            return 0;
        }
        let mut pxx = px;
        let mut tmp_gc;
        loop {
            pxx = pxx.saturating_sub(1);
            tmp_gc = grid_get_cell(gd, pxx, py);
            if !(pxx > 0 && tmp_gc.flags.intersects(grid_flag::PADDING)) {
                break;
            }
        }
        if ((has_tab || has_space) && tmp_gc.flags.intersects(grid_flag::TAB))
            || (has_space && utf8_has_whitespace(&tmp_gc.data))
        {
            return (tmp_gc.data.width as u32).wrapping_sub(px - pxx);
        }
        return 0;
    }
    if (has_tab || has_space) && gc.flags.intersects(grid_flag::TAB) {
        return gc.data.width as u32;
    }
    if has_space && utf8_has_whitespace(&gc.data) {
        return if gc.data.width == 0 {
            1
        } else {
            gc.data.width as u32
        };
    }
    utf8_cstrhas(set, &gc.data) as u32
}

/// Get length of line. This panics if there is no such line.
pub fn grid_line_length(gd: &grid, py: u32) -> u32 {
    let mut px = gd.linedata[py as usize].cellsize as u32;
    if px > gd.sx {
        px = gd.sx;
    }
    while px > 0 {
        let gc = grid_get_cell(gd, px - 1, py);
        if (gc.flags.intersects(grid_flag::PADDING)) || gc.data.size != 1 || gc.data.data[0] != b' '
        {
            break;
        }
        px -= 1;
    }
    px
}

/// Get last position on line, not including padding.
pub fn grid_line_limit(gd: &grid, py: u32) -> u32 {
    let mut px = grid_line_length(gd, py);
    if px == 0 {
        return 0;
    }
    px -= 1;
    while px > 0 {
        let gc = grid_get_cell(gd, px, py);
        if !gc.flags.intersects(grid_flag::PADDING) {
            break;
        }
        px -= 1;
    }
    px
}

/// Join the names of the flags that are set, or give NONE.
fn grid_flags_string(names: &[(bool, &str)]) -> String {
    let list: Vec<&str> = names
        .iter()
        .filter(|(set, _)| *set)
        .map(|(_, name)| *name)
        .collect();
    if list.is_empty() {
        "NONE".to_string()
    } else {
        list.join(",")
    }
}

/// Line flags to string.
pub fn grid_line_flags_string(flags: grid_line_flag) -> String {
    grid_flags_string(&[
        (flags.intersects(grid_line_flag::WRAPPED), "WRAPPED"),
        (flags.intersects(grid_line_flag::EXTENDED), "EXTENDED"),
        (flags.intersects(grid_line_flag::DEAD), "DEAD"),
        (
            flags.intersects(grid_line_flag::START_PROMPT),
            "START_PROMPT",
        ),
        (
            flags.intersects(grid_line_flag::SECOND_PROMPT),
            "SECOND_PROMPT",
        ),
        (
            flags.intersects(grid_line_flag::START_COMMAND),
            "START_COMMAND",
        ),
        (
            flags.intersects(grid_line_flag::START_OUTPUT),
            "START_OUTPUT",
        ),
        (flags.intersects(grid_line_flag::END_OUTPUT), "END_OUTPUT"),
        (flags.intersects(grid_line_flag::HYPERLINK), "HYPERLINK"),
    ])
}

/// Cell flags to string.
pub fn grid_cell_flags_string(flags: grid_flag) -> String {
    grid_flags_string(&[
        (flags.intersects(grid_flag::FG256), "FG256"),
        (flags.intersects(grid_flag::BG256), "BG256"),
        (flags.intersects(grid_flag::PADDING), "PADDING"),
        (flags.intersects(grid_flag::EXTENDED), "EXTENDED"),
        (flags.intersects(grid_flag::SELECTED), "SELECTED"),
        (flags.intersects(grid_flag::CLEARED), "CLEARED"),
        (flags.intersects(grid_flag::TAB), "TAB"),
        (flags.intersects(grid_flag::NOPALETTE), "NOPALETTE"),
    ])
}

/// Cell attributes to string.
pub fn grid_cell_attr_string(attr: grid_attr) -> String {
    grid_flags_string(&[
        (attr.intersects(grid_attr::GRID_ATTR_CHARSET), "CHARSET"),
        (attr.intersects(grid_attr::GRID_ATTR_BRIGHT), "BRIGHT"),
        (attr.intersects(grid_attr::GRID_ATTR_DIM), "DIM"),
        (
            attr.intersects(grid_attr::GRID_ATTR_UNDERSCORE),
            "UNDERSCORE",
        ),
        (attr.intersects(grid_attr::GRID_ATTR_BLINK), "BLINK"),
        (attr.intersects(grid_attr::GRID_ATTR_REVERSE), "REVERSE"),
        (attr.intersects(grid_attr::GRID_ATTR_HIDDEN), "HIDDEN"),
        (attr.intersects(grid_attr::GRID_ATTR_ITALICS), "ITALICS"),
        (
            attr.intersects(grid_attr::GRID_ATTR_STRIKETHROUGH),
            "STRIKETHROUGH",
        ),
        (
            attr.intersects(grid_attr::GRID_ATTR_UNDERSCORE_2),
            "UNDERSCORE_2",
        ),
        (
            attr.intersects(grid_attr::GRID_ATTR_UNDERSCORE_3),
            "UNDERSCORE_3",
        ),
        (
            attr.intersects(grid_attr::GRID_ATTR_UNDERSCORE_4),
            "UNDERSCORE_4",
        ),
        (
            attr.intersects(grid_attr::GRID_ATTR_UNDERSCORE_5),
            "UNDERSCORE_5",
        ),
        (attr.intersects(grid_attr::GRID_ATTR_OVERLINE), "OVERLINE"),
    ])
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn flag_strings_list_the_set_flags_in_order() {
        assert_eq!(grid_line_flags_string(grid_line_flag::empty()), "NONE");
        assert_eq!(
            grid_line_flags_string(grid_line_flag::HYPERLINK | grid_line_flag::WRAPPED),
            "WRAPPED,HYPERLINK"
        );
        assert_eq!(
            grid_line_flags_string(grid_line_flag::OSC133_FLAGS),
            "START_PROMPT,SECOND_PROMPT,START_COMMAND,START_OUTPUT,END_OUTPUT"
        );
        assert_eq!(grid_cell_flags_string(grid_flag::empty()), "NONE");
        assert_eq!(
            grid_cell_flags_string(grid_flag::TAB | grid_flag::FG256 | grid_flag::CLEARED),
            "FG256,CLEARED,TAB"
        );
        assert_eq!(grid_cell_attr_string(grid_attr::empty()), "NONE");
        assert_eq!(
            grid_cell_attr_string(grid_attr::GRID_ATTR_OVERLINE | grid_attr::GRID_ATTR_CHARSET),
            "CHARSET,OVERLINE"
        );
    }

    /// Cell entries are packed as in tmux, so the history byte formats give the same sizes.
    #[test]
    fn cell_entry_sizes() {
        assert_eq!(std::mem::size_of::<grid_cell_entry>(), 5);
        assert_eq!(std::mem::size_of::<grid_extd_entry>(), 23);
    }

    /// The line is 56 bytes (the formats count the 40 bytes of C), and the time counts from the
    /// server start.
    #[test]
    fn line_size_and_time() {
        assert_eq!(std::mem::size_of::<grid_line>(), 56);
        // The times are only used by this test (they are per thread).
        let mut gl = grid_line::default();
        assert_eq!(grid_line_time(&gl), 0);
        set_start_time(timeval {
            tv_sec: 1000,
            tv_usec: 0,
        });
        set_current_time(0);
        grid_line_set_time(&mut gl);
        assert_eq!(gl.time, 0);
        set_current_time(1000);
        grid_line_set_time(&mut gl);
        assert_eq!((gl.time, grid_line_time(&gl)), (1, 1000));
        set_current_time(1000 + (1 << 32));
        grid_line_set_time(&mut gl);
        assert_eq!(gl.time, 1);
        set_start_time(timeval {
            tv_sec: 0,
            tv_usec: 0,
        });
        set_current_time(0);
    }

    /// A wrapped line followed only by empty wrapped lines has nothing to join.
    #[test]
    fn reflow_join_with_only_empty_wrapped_lines() {
        // SAFETY: the grid is created and destroyed here, and the line data is
        // inside the 3 lines of the grid.
        unsafe {
            let gd = grid_create(10, 3, 0);
            let mut gc: grid_cell = zeroed();
            memcpy__(&raw mut gc, &raw const GRID_DEFAULT_CELL);
            utf8_set(&mut gc.data, b'a');
            grid_set_cell(&mut *gd, 0, 0, &gc);
            grid_get_line(&mut *gd, 0).flags |= grid_line_flag::WRAPPED;
            grid_get_line(&mut *gd, 1).flags |= grid_line_flag::WRAPPED;

            grid_reflow(&mut *gd, 20);

            grid_destroy(gd);
        }
    }

    /// Trimming the history leaves no entry behind: the line array has only the lines that stay.
    #[test]
    fn trim_history_clears_the_vacated_lines() {
        // SAFETY: the grid is created and destroyed here; every index used is
        // inside the hsize + sy lines of the grid.
        unsafe {
            let gd = grid_create(10, 2, 100);
            let mut gc: grid_cell = zeroed();
            memcpy__(&raw mut gc, &raw const GRID_DEFAULT_CELL);
            utf8_set(&mut gc.data, b'a');
            for _ in 0..4 {
                grid_scroll_history(&mut *gd, 8);
            }
            for y in 0..(*gd).hsize + (*gd).sy {
                grid_set_cell(&mut *gd, 0, y, &gc);
            }

            let total = (*gd).hsize + (*gd).sy;
            grid_trim_history(&mut *gd, 3);
            (*gd).hsize -= 3;

            assert_eq!((*gd).linedata.len(), (total - 3) as usize);
            for y in 0..total - 3 {
                let line = grid_get_line(&mut *gd, y);
                assert_ne!(line.cellsize, 0, "line {y} lost its cells");
            }
            grid_destroy(gd);
        }
    }

    /// A grid of `history` lines of history and `sy` lines on the screen. The first cell of line
    /// `y` is the letter `a + y`, and the lines in `wrapped` have the flag WRAPPED.
    unsafe fn lettered_grid(sy: u32, history: u32, wrapped: &[u32]) -> *mut grid {
        // SAFETY: the grid is made here; every index used is inside its hsize + sy lines.
        unsafe { lettered_grid_at(sy, history, wrapped, 0) }
    }

    /// The same as `lettered_grid`, with the lines of the deque moved `start` places round
    /// before the letters are set, so that the lines are in two parts of the deque.
    unsafe fn lettered_grid_at(sy: u32, history: u32, wrapped: &[u32], start: u32) -> *mut grid {
        // SAFETY: the grid is made here; every index used is inside its hsize + sy lines.
        unsafe {
            let gd = grid_create(5, sy, 100);
            for _ in 0..history {
                grid_scroll_history(&mut *gd, 8);
            }
            for _ in 0..start {
                let line = (*gd).linedata.pop_front().unwrap();
                (*gd).linedata.push_back(line);
            }
            let mut gc: grid_cell = zeroed();
            memcpy__(&raw mut gc, &raw const GRID_DEFAULT_CELL);
            for y in 0..(*gd).hsize + (*gd).sy {
                utf8_set(&mut gc.data, b'a' + y as u8);
                grid_set_cell(&mut *gd, 0, y, &gc);
            }
            for &y in wrapped {
                grid_get_line(&mut *gd, y).flags |= grid_line_flag::WRAPPED;
            }
            gd
        }
    }

    /// The lines of the grid in order: the letter of the first cell (`_` for a line that is empty)
    /// and `w` if the line is WRAPPED.
    unsafe fn line_letters(gd: *mut grid) -> String {
        // SAFETY: the caller gives a valid grid; every index used is inside its hsize + sy lines.
        unsafe {
            let mut out = Vec::new();
            for y in 0..(*gd).hsize + (*gd).sy {
                let gc = grid_get_cell(&*gd, 0, y);
                let mut line = match gc.data.data[0] {
                    b' ' => "_".to_string(),
                    c => (c as char).to_string(),
                };
                if grid_get_line(&mut *gd, y)
                    .flags
                    .intersects(grid_line_flag::WRAPPED)
                {
                    line.push('w');
                }
                out.push(line);
            }
            out.join(" ")
        }
    }

    /// A region that scrolls up in a grid with history moves its first line to the end of the
    /// history, shifts the rest of the region up and clears the last line of the region. The lines
    /// above and below the region and the history keep their order and flags.
    #[test]
    fn scroll_history_region_moves_the_first_line_into_history() {
        // SAFETY: the grids are made and destroyed here; the indexes are inside the grid.
        unsafe {
            // Lines a to h; a and b are history; the screen is c to h; the region is d to g.
            let gd = lettered_grid(6, 2, &[1, 3, 5]);
            assert_eq!(line_letters(gd), "a bw c dw e fw g h");
            grid_scroll_history_region(&mut *gd, 3, 6, 8);
            assert_eq!((*gd).hsize, 3);
            assert_eq!(line_letters(gd), "a bw dw c e fw g _ h");
            assert_eq!((*gd).hscrolled, 3);
            grid_destroy(gd);

            // A region of one line at the top of the screen, and a region down to the last line.
            let gd = lettered_grid(4, 1, &[]);
            grid_scroll_history_region(&mut *gd, 1, 1, 8);
            assert_eq!(line_letters(gd), "a b _ c d e");
            grid_scroll_history_region(&mut *gd, 3, 5, 8);
            assert_eq!(line_letters(gd), "a b c _ d e _");
            grid_destroy(gd);

            // A region that starts lower on the screen.
            let gd = lettered_grid(6, 2, &[]);
            grid_scroll_history_region(&mut *gd, 5, 6, 8);
            assert_eq!(line_letters(gd), "a b f c d e g _ h");
            grid_destroy(gd);
        }
    }

    /// Moving lines frees the lines that the move replaces, moves the lines, empties the lines
    /// that the move leaves, and clears the flag WRAPPED of the line above each end of the move.
    #[test]
    fn move_lines_gives_the_same_lines_for_every_overlap() {
        // SAFETY: the grids are made and destroyed here; the indexes are inside the grid.
        unsafe {
            let all: Vec<u32> = (0..8).collect();

            // Up, with the ranges overlapping.
            let gd = lettered_grid(8, 0, &all);
            grid_move_lines(&mut *gd, 2, 3, 4, 8);
            assert_eq!(line_letters(gd), "aw b dw ew fw gw _ hw");
            grid_destroy(gd);

            // Down, with the ranges overlapping.
            let gd = lettered_grid(8, 0, &all);
            grid_move_lines(&mut *gd, 3, 2, 4, 8);
            assert_eq!(line_letters(gd), "aw b _ c dw ew fw hw");
            grid_destroy(gd);

            // The ranges do not overlap.
            let gd = lettered_grid(8, 0, &all);
            grid_move_lines(&mut *gd, 5, 1, 2, 8);
            assert_eq!(line_letters(gd), "a _ _ dw e bw cw hw");
            grid_destroy(gd);

            // The same, with a history above the screen.
            let gd = lettered_grid(6, 2, &all);
            grid_move_lines(&mut *gd, 5, 3, 3, 8);
            assert_eq!(line_letters(gd), "aw bw c _ _ dw e fw");
            grid_destroy(gd);

            // Nothing to do.
            let gd = lettered_grid(4, 0, &[0, 1, 2, 3]);
            grid_move_lines(&mut *gd, 1, 1, 2, 8);
            grid_move_lines(&mut *gd, 1, 2, 0, 8);
            assert_eq!(line_letters(gd), "aw bw cw dw");
            grid_destroy(gd);
        }
    }

    /// The lines of a grid can be in two parts of the deque, and a move of all the lines can rotate
    /// the deque: the result does not depend on where the deque starts.
    #[test]
    fn move_lines_does_not_depend_on_where_the_deque_starts() {
        // SAFETY: the grids are made and destroyed here; the indexes are inside the grid.
        unsafe {
            let all: Vec<u32> = (0..8).collect();
            let moves: [(u32, u32, u32, &str); 5] = [
                (2, 3, 4, "aw b dw ew fw gw _ hw"),
                (3, 2, 4, "aw b _ c dw ew fw hw"),
                (5, 1, 2, "a _ _ dw e bw cw hw"),
                (0, 1, 7, "bw cw dw ew fw gw hw _"),
                (1, 0, 7, "_ a bw cw dw ew fw gw"),
            ];
            for start in 0..8 {
                for (dy, py, ny, expected) in moves {
                    let gd = lettered_grid_at(8, 0, &all, start);
                    grid_move_lines(&mut *gd, dy, py, ny, 8);
                    assert_eq!(
                        line_letters(gd),
                        expected,
                        "start {start}, move {dy} {py} {ny}"
                    );
                    grid_destroy(gd);
                }
            }
        }
    }

    /// A cell which is cleared again and again keeps its extended entry (they are only
    /// compacted when a line scrolls off), with every kind of background.
    #[test]
    fn clearing_cells_reuses_the_extended_entries() {
        // SAFETY: the grid is created and destroyed here; the cells used are inside its line.
        unsafe {
            let gd = grid_create(10, 2, 0);
            let gl: *mut grid_line = grid_get_line(&mut *gd, 0);
            let rgb = COLOUR_FLAG_RGB as u32 | 0x102030;
            let mut gc: grid_cell;

            for _ in 0..50 {
                grid_clear(&mut *gd, 2, 0, 3, 1, rgb);
            }
            assert_eq!((*gl).extdsize(), 3);
            gc = grid_get_cell(&*gd, 3, 0);
            assert_eq!(gc.bg, rgb as i32);

            grid_clear(&mut *gd, 2, 0, 3, 1, 4);
            assert_eq!((*gl).extdsize(), 3);
            gc = grid_get_cell(&*gd, 3, 0);
            assert_eq!(gc.bg, 4);

            grid_clear(&mut *gd, 2, 0, 3, 1, 8);
            assert_eq!((*gl).extdsize(), 3);
            gc = grid_get_cell(&*gd, 3, 0);
            assert_eq!(gc.bg, 8);

            grid_clear(&mut *gd, 2, 0, 3, 1, rgb);
            assert_eq!((*gl).extdsize(), 3);
            grid_destroy(gd);
        }
    }

    /// A line that scrolls into the history keeps only the extended entries that its cells use,
    /// the cells read the same after it, and a copy of the line has the same cells and entries.
    #[test]
    fn compact_and_duplicate_keep_the_extended_cells() {
        // SAFETY: the grids are created and destroyed here; the cells used are inside the lines.
        unsafe {
            let gd = grid_create(10, 2, 100);
            let rgb = COLOUR_FLAG_RGB as u32 | 0x102030;
            let mut gc: grid_cell;

            // Cells 2 to 4 are extended. A plain cell moved over cell 2 leaves its entry unused.
            grid_clear(&mut *gd, 2, 0, 3, 1, rgb);
            grid_move_cells(&mut *gd, 2, 6, 0, 1, 8);
            assert_eq!((*grid_get_line(&mut *gd, 0)).extdsize(), 3);

            grid_scroll_history(&mut *gd, 8);
            assert_eq!((*gd).hsize, 1);
            assert_eq!((*grid_get_line(&mut *gd, 0)).extdsize(), 2);
            for (px, bg) in [(2, 8), (3, rgb as i32), (4, rgb as i32), (5, 8)] {
                gc = grid_get_cell(&*gd, px, 0);
                assert_eq!(gc.bg, bg, "cell {px}");
            }

            let copy = grid_create(10, 2, 100);
            grid_duplicate_lines(&mut *copy, 0, &*gd, 0, 1);
            let (original, copied): (*mut grid_line, *mut grid_line) =
                (grid_get_line(&mut *gd, 0), grid_get_line(&mut *copy, 0));
            assert_eq!((*copied).extdsize(), 2);
            assert_eq!(
                ((*copied).cellsize, (*copied).cellused),
                ((*original).cellsize, (*original).cellused)
            );
            gc = grid_get_cell(&*copy, 3, 0);
            assert_eq!(gc.bg, rgb as i32);
            grid_destroy(copy);
            grid_destroy(gd);
        }
    }

    /// The read calls give the default cell or no line for a place outside the grid, the length
    /// of a line leaves out the spaces at its end, and the set call and the compare calls work on
    /// the cell values.
    #[test]
    fn reads_give_defaults_outside_the_grid() {
        // SAFETY: the grid is created and destroyed here; the cells used are inside its line.
        unsafe {
            let gd = grid_create(6, 1, 0);
            let mut gc = GRID_DEFAULT_CELL;
            for (px, ch) in [(0, b'a'), (1, b'b'), (2, b' '), (3, b' ')] {
                utf8_set(&mut gc.data, ch);
                grid_set_cell(&mut *gd, px, 0, &gc);
            }

            assert!(grid_peek_line(&*gd, 0).is_some());
            assert!(grid_peek_line(&*gd, 1).is_none());
            assert_eq!(
                grid_get_cell(&*gd, 9, 0).data.size,
                GRID_DEFAULT_CELL.data.size
            );
            assert!(grid_cells_equal(
                &grid_get_cell(&*gd, 0, 5),
                &GRID_DEFAULT_CELL
            ));

            assert_eq!(grid_line_length(&*gd, 0), 2);
            assert_eq!(grid_line_limit(&*gd, 0), 1);
            assert_eq!(grid_in_set(&*gd, 0, 0, b"a"), 1);
            assert_eq!(grid_in_set(&*gd, 1, 0, b"a"), 0);
            assert_eq!(grid_in_set(&*gd, 2, 0, WHITESPACE), 1);
            assert_eq!(grid_in_set(&*gd, 0, 0, WHITESPACE), 0);

            let a = grid_get_cell(&*gd, 0, 0);
            let b = grid_get_cell(&*gd, 1, 0);
            assert!(grid_cells_equal(&a, &a));
            assert!(!grid_cells_equal(&a, &b));
            assert!(grid_cells_look_equal(&a, &b));
            grid_destroy(gd);
        }
    }

    /// The history calls on a reference keep the line array at hsize + sy lines and the counters of
    /// the grid right, and clearing a line takes the wrapped flag from the line above.
    #[test]
    fn history_calls_keep_the_counters() {
        // SAFETY: the grid is created and destroyed here.
        unsafe {
            let gd = &mut *grid_create(4, 2, 10);
            for _ in 0..3 {
                grid_scroll_history(gd, 8);
            }
            assert_eq!((gd.hsize, gd.linedata.len(), gd.scroll_added), (3, 5, 3));

            grid_remove_history(gd, 9);
            assert_eq!((gd.hsize, gd.linedata.len()), (3, 5));
            grid_remove_history(gd, 1);
            assert_eq!((gd.hsize, gd.linedata.len()), (2, 4));

            gd.hlimit = 1;
            grid_collect_history(gd, true);
            assert_eq!((gd.hsize, gd.scroll_collected, gd.hscrolled), (1, 1, 1));
            assert_eq!(gd.linedata.len(), 3);

            grid_get_line(gd, 1).flags |= grid_line_flag::WRAPPED;
            grid_clear_lines(gd, 2, 1, 8);
            assert!(
                !grid_get_line(gd, 1)
                    .flags
                    .intersects(grid_line_flag::WRAPPED)
            );

            let generation = gd.scroll_generation;
            grid_clear_history(gd);
            assert_eq!((gd.hsize, gd.hscrolled, gd.linedata.len()), (0, 0, 2));
            assert_eq!(gd.scroll_generation, generation.wrapping_add(1));
            grid_destroy(gd);
        }
    }

    /// The write calls on a reference: a run of bytes, a padding cell and a tab are set, and a
    /// write outside the grid does nothing.
    #[test]
    fn writes_set_cells_padding_and_tabs() {
        // SAFETY: the grid is created and destroyed here; the cells used are inside its line.
        unsafe {
            let gd = &mut *grid_create(8, 1, 0);
            let gc = GRID_DEFAULT_CELL;

            grid_set_cells(gd, 1, 0, &gc, b"abc");
            assert_eq!(grid_get_line(gd, 0).cellused, 4);
            assert_eq!(grid_get_cell(gd, 1, 0).data.data[0], b'a');
            assert_eq!(grid_get_cell(gd, 3, 0).data.data[0], b'c');

            grid_set_padding(gd, 5, 0, 4);
            let pad = grid_get_cell(gd, 5, 0);
            assert!(pad.flags.intersects(grid_flag::PADDING));
            assert_eq!(pad.bg, 4);

            let mut tab = GRID_DEFAULT_CELL;
            grid_set_tab(&mut tab, 4);
            assert!(tab.flags.intersects(grid_flag::TAB));
            assert_eq!((tab.data.width, tab.data.size), (4, 4));
            assert_eq!(&tab.data.data[..4], b"    ");

            let before = grid_get_line(gd, 0).cellsize;
            grid_set_cell(gd, 0, 3, &gc);
            grid_set_cells(gd, 0, 3, &gc, b"x");
            grid_clear(gd, 1, 3, 2, 1, 8);
            grid_move_cells(gd, 0, 1, 3, 2, 8);
            assert_eq!(grid_get_line(gd, 0).cellsize, before);
            grid_destroy(gd);
        }
    }

    /// A cell that fits a compact entry reads back as it was written: the character, the
    /// attributes, and a 256 colour or a plain colour in the foreground and background.
    #[test]
    fn a_compact_cell_reads_back_as_written() {
        // SAFETY: the grid is created and destroyed here; the cells used are inside its line.
        unsafe {
            let gd = &mut *grid_create(4, 1, 0);
            let mut gc = GRID_DEFAULT_CELL;
            utf8_set(&mut gc.data, b'x');
            gc.attr = grid_attr::GRID_ATTR_BRIGHT | grid_attr::GRID_ATTR_UNDERSCORE;
            let colours = [
                (200 | COLOUR_FLAG_256, 3),
                (2, 17 | COLOUR_FLAG_256),
                (8, 8),
            ];
            for (px, (fg, bg)) in (0..).zip(colours) {
                gc.fg = fg;
                gc.bg = bg;
                grid_set_cell(gd, px, 0, &gc);
                let out = grid_get_cell(gd, px, 0);
                assert!(grid_cells_equal(&out, &gc), "cell {px}");
                assert_eq!((out.fg, out.bg, out.us, out.link), (fg, bg, 8, 0));
                assert!(out.flags.is_empty(), "cell {px}");
            }
            assert_eq!(grid_get_line(gd, 0).extdsize(), 0);
            grid_destroy(gd);
        }
    }

    /// A theme colour does not fit a compact cell: the cell keeps it in an extended entry, in the
    /// foreground, background, underscore and cleared background, and prints as the colour that the
    /// theme has on a terminal with no theme.
    #[test]
    fn theme_colours_are_kept_and_print_as_default() {
        // SAFETY: the grid is created and destroyed here; the cells used are inside its line, and
        // the value arrays are large enough for the 5 values of one colour.
        unsafe {
            let gd = grid_create(10, 2, 0);
            let mut gc: grid_cell = zeroed();
            memcpy__(&raw mut gc, &raw const GRID_DEFAULT_CELL);
            utf8_set(&mut gc.data, b'a');
            gc.fg = 6 | COLOUR_FLAG_THEME;
            gc.bg = 4 | COLOUR_FLAG_THEME;
            gc.us = 5 | COLOUR_FLAG_THEME;
            grid_set_cell(&mut *gd, 0, 0, &gc);

            let mut out = grid_get_cell(&*gd, 0, 0);
            assert_eq!((out.fg, out.bg, out.us), (gc.fg, gc.bg, gc.us));

            let theme_bg = (3 | COLOUR_FLAG_THEME) as u32;
            grid_clear(&mut *gd, 2, 0, 3, 1, theme_bg);
            out = grid_get_cell(&*gd, 3, 0);
            assert_eq!(out.bg, theme_bg as i32);

            // The colours print as the colour that the theme has on a terminal with no theme:
            // red (6), green (4) and yellow (5).
            let mut values = [0; 8];
            assert_eq!(grid_string_cells_fg(&raw const gc, values.as_mut_ptr()), 1);
            assert_eq!(values[0], 31);
            assert_eq!(grid_string_cells_bg(&raw const gc, values.as_mut_ptr()), 1);
            assert_eq!(values[0], 42);
            assert_eq!(grid_string_cells_us(&raw const gc, values.as_mut_ptr()), 3);
            assert_eq!(values[..3], [58, 5, 3]);

            // Light grey is the same as white; a theme colour with no terminal colour is the
            // default colour.
            gc.fg = 2 | COLOUR_FLAG_THEME;
            assert_eq!(grid_string_cells_fg(&raw const gc, values.as_mut_ptr()), 1);
            assert_eq!(values[0], 37);
            gc.fg = 200 | COLOUR_FLAG_THEME;
            gc.bg = 200 | COLOUR_FLAG_THEME;
            gc.us = 200 | COLOUR_FLAG_THEME;
            assert_eq!(grid_string_cells_fg(&raw const gc, values.as_mut_ptr()), 1);
            assert_eq!(values[0], 39);
            assert_eq!(grid_string_cells_bg(&raw const gc, values.as_mut_ptr()), 1);
            assert_eq!(values[0], 49);
            assert_eq!(grid_string_cells_us(&raw const gc, values.as_mut_ptr()), 1);
            assert_eq!(values[0], 59);
            grid_destroy(gd);
        }
    }

    /// A grid with one line for each entry of `lines` (the history first, then `sy` lines of the
    /// screen). A line has one cell for each byte of its text, and the flag WRAPPED if its entry
    /// is true.
    unsafe fn text_grid(sx: u32, sy: u32, lines: &[(&str, bool)]) -> *mut grid {
        // SAFETY: the grid is made here; every index used is inside its hsize + sy lines.
        unsafe {
            let gd = grid_create(sx, sy, 100);
            for _ in sy..lines.len() as u32 {
                grid_scroll_history(&mut *gd, 8);
            }
            let mut gc = GRID_DEFAULT_CELL;
            for (y, &(text, wrapped)) in (0..).zip(lines) {
                for (x, ch) in (0..).zip(text.bytes()) {
                    utf8_set(&mut gc.data, ch);
                    grid_set_cell(&mut *gd, x, y, &gc);
                }
                if wrapped {
                    grid_get_line(&mut *gd, y).flags |= grid_line_flag::WRAPPED;
                }
            }
            gd
        }
    }

    /// The lines of the grid in order: the first byte of each cell in use (`_` for a line with no
    /// cell in use), and `w` if the line is WRAPPED.
    unsafe fn line_texts(gd: *mut grid) -> String {
        // SAFETY: the caller gives a valid grid; every index used is inside its hsize + sy lines.
        unsafe {
            let mut out = Vec::new();
            for y in 0..(*gd).hsize + (*gd).sy {
                let used = grid_get_line(&mut *gd, y).cellused as u32;
                let mut text: String = (0..used)
                    .map(|x| grid_get_cell(&*gd, x, y).data.data[0] as char)
                    .collect();
                if text.is_empty() {
                    text.push('_');
                }
                if grid_get_line(&mut *gd, y)
                    .flags
                    .intersects(grid_line_flag::WRAPPED)
                {
                    text.push('w');
                }
                out.push(text);
            }
            out.join(" ")
        }
    }

    /// A reflow joins the wrapped lines that fit, splits the lines that are too long, and moves the
    /// scroll position of the history with the lines.
    #[test]
    fn reflow_moves_the_scroll_position_with_the_lines() {
        // SAFETY: the grids are made and destroyed here; the indexes are inside the grid.
        unsafe {
            let join: [(&str, bool); 8] = [
                ("a", true),
                ("b", true),
                ("c", false),
                ("d", false),
                ("e", false),
                ("f", false),
                ("g", false),
                ("h", false),
            ];
            // Two lines are joined into the first line, which is above the scroll position.
            let gd = text_grid(5, 4, &join);
            (*gd).hscrolled = 4;
            grid_reflow(&mut *gd, 5);
            assert_eq!(line_texts(gd), "abc d e f g h");
            assert_eq!(((*gd).hsize, (*gd).hscrolled), (2, 2));
            grid_destroy(gd);

            // The scroll position is inside the lines that are joined.
            let gd = text_grid(5, 4, &join);
            (*gd).hscrolled = 1;
            grid_reflow(&mut *gd, 5);
            assert_eq!(((*gd).hsize, (*gd).hscrolled), (2, 0));
            grid_destroy(gd);

            // A long line is split above the scroll position, and the rest joins the next line.
            let gd = text_grid(
                8,
                3,
                &[("xy", false), ("abcdefg", true), ("h", false), ("i", false)],
            );
            (*gd).hscrolled = 1;
            grid_reflow(&mut *gd, 3);
            assert_eq!(line_texts(gd), "xy abcw defw gh i");
            assert_eq!(((*gd).hsize, (*gd).hscrolled), (2, 2));
            grid_destroy(gd);

            // The same below the scroll position.
            let gd = text_grid(
                8,
                3,
                &[("xy", false), ("abcdefg", true), ("h", false), ("i", false)],
            );
            (*gd).hscrolled = 0;
            grid_reflow(&mut *gd, 3);
            assert_eq!(((*gd).hsize, (*gd).hscrolled), (2, 0));
            grid_destroy(gd);
        }
    }

    /// Duplicating lines stops at the end of the destination or of the source, and the copy has
    /// the cells of the line.
    #[test]
    fn duplicate_lines_stops_at_the_end_of_either_grid() {
        // SAFETY: the grids are made and destroyed here; the indexes are inside the grids.
        unsafe {
            let src = text_grid(
                5,
                4,
                &[("a", false), ("bb", true), ("ccc", false), ("d", false)],
            );
            let dst = text_grid(5, 2, &[("x", false), ("y", false)]);

            grid_duplicate_lines(&mut *dst, 0, &*src, 1, 4);
            assert_eq!(line_texts(dst), "bbw ccc");
            grid_duplicate_lines(&mut *dst, 1, &*src, 3, 5);
            assert_eq!(line_texts(dst), "bbw d");
            grid_duplicate_lines(&mut *dst, 0, &*src, 3, 2);
            assert_eq!(line_texts(dst), "d d");
            assert_eq!(line_texts(src), "a bbw ccc d");
            grid_destroy(dst);
            grid_destroy(src);
        }
    }

    /// The text of line `py` of the grid from `grid_string_cells`. `last` keeps the state of the
    /// last cell between lines, as capture-pane does.
    unsafe fn string_cells(
        gd: *mut grid,
        py: u32,
        flags: grid_string_flags,
        last: &mut *mut grid_cell,
        s: *mut screen,
    ) -> Vec<u8> {
        // SAFETY: the caller gives a valid grid, and a valid screen or null.
        unsafe {
            let line = grid_string_cells(gd, 0, py, (*gd).sx, last, flags, s);
            let out = CStr::from_ptr(line.cast()).to_bytes().to_vec();
            free_(line);
            out
        }
    }

    /// Set the cell at `px` to the default cell with the character `ch`, changed by `edit`.
    unsafe fn put(gd: *mut grid, px: u32, py: u32, ch: u8, edit: impl FnOnce(&mut grid_cell)) {
        // SAFETY: the caller gives a valid grid and a cell inside it.
        unsafe {
            let mut gc = GRID_DEFAULT_CELL;
            utf8_set(&mut gc.data, ch);
            edit(&mut gc);
            grid_set_cell(&mut *gd, px, py, &gc);
        }
    }

    /// The text of a line has the codes for the changes between its cells: attributes, the
    /// colours of the foreground, the background and the underline, the reset, and shift out and
    /// in. The codes can be written as text, and the state of the last cell goes on to the next
    /// line.
    #[test]
    fn string_cells_write_the_codes_between_cells() {
        // SAFETY: the grid is made and destroyed here; the cells are inside its lines.
        unsafe {
            let gd = grid_create(12, 4, 0);
            let seq = grid_string_flags::GRID_STRING_WITH_SEQUENCES;
            let esc = seq | grid_string_flags::GRID_STRING_ESCAPE_SEQUENCES;
            let rgb = COLOUR_FLAG_RGB | 0x102030;

            put(gd, 0, 0, b'a', |_| {});
            put(gd, 1, 0, b'b', |gc| {
                gc.attr = grid_attr::GRID_ATTR_BRIGHT | grid_attr::GRID_ATTR_ITALICS;
                gc.fg = 1;
            });
            put(gd, 2, 0, b'c', |gc| {
                gc.fg = 91;
                gc.bg = 92;
            });
            put(gd, 3, 0, b'd', |gc| {
                gc.fg = 200 | COLOUR_FLAG_256;
                gc.bg = rgb;
            });
            put(gd, 4, 0, b'e', |gc| {
                gc.fg = rgb;
                gc.bg = 3 | COLOUR_FLAG_256;
                gc.us = 33 | COLOUR_FLAG_256;
            });
            put(gd, 5, 0, b'f', |gc| gc.us = rgb);
            put(gd, 6, 0, b'g', |_| {});
            put(gd, 7, 0, b'h', |gc| gc.attr = grid_attr::GRID_ATTR_CHARSET);
            put(gd, 8, 0, b'i', |_| {});
            let mut last = null_mut();
            let got = string_cells(gd, 0, seq, &mut last, null_mut());
            assert_eq!(
                got,
                b"a\x1b[1;3m\x1b[31mb\x1b[0m\x1b[91m\x1b[102mc\
                  \x1b[38;5;200m\x1b[48;2;16;32;48md\
                  \x1b[38;2;16;32;48m\x1b[48;5;3m\x1b[58;5;33me\
                  \x1b[39m\x1b[49m\x1b[58;2;16;32;48mf\x1b[0mg\x0eh\x0fi"
            );

            // Without the flag there are no codes.
            let got = string_cells(gd, 0, grid_string_flags::empty(), &mut last, null_mut());
            assert_eq!(got, b"abcdefghi");

            // The codes as text, and a backslash that is doubled.
            put(gd, 0, 1, b'x', |gc| gc.attr = grid_attr::GRID_ATTR_BRIGHT);
            put(gd, 1, 1, b'\\', |gc| gc.attr = grid_attr::GRID_ATTR_BRIGHT);
            put(gd, 2, 1, b'y', |_| {});
            let got = string_cells(gd, 1, esc, &mut null_mut(), null_mut());
            assert_eq!(got, b"\\033[1mx\\\\\\033[0my");

            // The state of the last cell goes on to the next call: a cell with the same
            // attributes as the last one has no code.
            put(gd, 0, 2, b'p', |gc| gc.attr = grid_attr::GRID_ATTR_BRIGHT);
            let mut last = null_mut();
            assert_eq!(string_cells(gd, 2, seq, &mut last, null_mut()), b"\x1b[1mp");
            assert_eq!(string_cells(gd, 2, seq, &mut last, null_mut()), b"p");
            grid_destroy(gd);
        }
    }

    /// A tab is a tab character, the padding cells after a wide character are not in the text, the
    /// cells that are not in use are in the text only with the flag for empty cells, and the flag
    /// for trim cuts the spaces at the end.
    #[test]
    fn string_cells_end_where_the_flags_say() {
        // SAFETY: the grid is made and destroyed here; the cells are inside its lines.
        unsafe {
            let gd = grid_create(12, 2, 0);
            let none = grid_string_flags::empty();
            let mut last = null_mut();

            let mut tab = GRID_DEFAULT_CELL;
            grid_set_tab(&mut tab, 4);
            grid_set_cell(&mut *gd, 0, 0, &tab);
            for px in 1..4 {
                grid_set_padding(&mut *gd, px, 0, 8);
            }
            put(gd, 4, 0, b'q', |_| {});
            assert_eq!(string_cells(gd, 0, none, &mut last, null_mut()), b"\tq");

            put(gd, 0, 1, b'a', |_| {});
            put(gd, 1, 1, b'b', |_| {});
            put(gd, 2, 1, b' ', |_| {});
            put(gd, 3, 1, b' ', |_| {});
            // The line grew to 6 cells when the cells were set: two are not in use.
            assert_eq!(grid_get_line(&mut *gd, 1).cellsize, 6);
            let (used, empty) = (none, grid_string_flags::GRID_STRING_EMPTY_CELLS);
            let trim = grid_string_flags::GRID_STRING_TRIM_SPACES;
            assert_eq!(string_cells(gd, 1, used, &mut last, null_mut()), b"ab  ");
            assert_eq!(string_cells(gd, 1, empty, &mut last, null_mut()), b"ab    ");
            assert_eq!(
                string_cells(gd, 1, empty | trim, &mut last, null_mut()),
                b"ab"
            );
            assert_eq!(
                string_cells(gd, 1, used | trim, &mut last, null_mut()),
                b"ab"
            );
            // A line that is not in the grid has no text.
            assert_eq!(string_cells(gd, 2, used, &mut last, null_mut()), b"");
            grid_destroy(gd);
        }
    }

    /// A hyperlink is opened with its ID and URI before the cell that starts it, and closed before
    /// the cell with no link, or after the last cell. The text of a line ends with the code of its
    /// last cell again (the code buffer is not cleared), and a code is cut at 8191 bytes.
    #[test]
    fn string_cells_open_and_close_hyperlinks() {
        // SAFETY: the grid and the set of links are made and freed here; the cells are inside the
        // lines of the grid. The screen is all zero bytes, which is a screen with no links.
        unsafe {
            let gd = grid_create(12, 6, 0);
            let mut s: screen = zeroed();
            let hl = hyperlinks_init();
            s.hyperlinks = Some(hl);
            let seq = grid_string_flags::GRID_STRING_WITH_SEQUENCES;
            let a = hyperlinks_put(hl, b"http://a", Some(b"idA"));
            let b = hyperlinks_put(hl, b"http://b", None);

            // The last cell starts the link: the line ends with its code and the closing code.
            put(gd, 0, 0, b'x', |_| {});
            put(gd, 1, 0, b'y', |gc| gc.link = a);
            let got = string_cells(gd, 0, seq, &mut null_mut(), &raw mut s);
            assert_eq!(
                got,
                b"x\x1b]8;id=idA;http://a\x1b\\y\x1b]8;id=idA;http://a\x1b\\\x1b]8;;\x1b\\"
            );

            // A link, another link with no ID, then a cell with no link: the link is closed
            // before it, and there is no code after the last cell.
            put(gd, 0, 1, b'p', |gc| gc.link = a);
            put(gd, 1, 1, b'q', |gc| gc.link = b);
            put(gd, 2, 1, b'r', |_| {});
            let got = string_cells(gd, 1, seq, &mut null_mut(), &raw mut s);
            assert_eq!(
                got,
                b"\x1b]8;id=idA;http://a\x1b\\p\x1b]8;;http://b\x1b\\q\x1b]8;;\x1b\\r"
            );

            // The codes as text.
            let esc = seq | grid_string_flags::GRID_STRING_ESCAPE_SEQUENCES;
            let got = string_cells(gd, 1, esc, &mut null_mut(), &raw mut s);
            assert_eq!(
                got,
                b"\\033]8;id=idA;http://a\\033\\\\p\\033]8;;http://b\\033\\\\q\
                  \\033]8;;\\033\\\\r"
            );

            // The links are not looked for in a screen that is not given.
            let got = string_cells(gd, 1, seq, &mut null_mut(), null_mut());
            assert_eq!(got, b"pqr");

            // An ID of 8170 bytes: the code of the cell with its attribute and colour is cut at
            // 8191 bytes, and so is the closing code that is added to it after the last cell.
            let long = hyperlinks_put(hl, b"u", Some(&[b'k'; 8170]));
            put(gd, 0, 2, b'a', |_| {});
            put(gd, 1, 2, b'b', |gc| {
                gc.attr = grid_attr::GRID_ATTR_BRIGHT;
                gc.fg = COLOUR_FLAG_RGB | 0x010203;
                gc.link = long;
            });
            let got = string_cells(gd, 2, seq, &mut null_mut(), &raw mut s);
            assert_eq!(got.len(), 1 + 8191 + 1 + 8191);
            assert_eq!(&got[1..4], b"\x1b[1");
            assert_eq!(got[1 + 8191], b'b');
            assert_eq!(got[2 + 8191..], got[1..1 + 8191]);
            assert_eq!(got[1 + 8191 - 3..1 + 8191], *b"kkk");

            hyperlinks_free(hl);
            grid_destroy(gd);
        }
    }
}
