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

use std::cell::Cell;
use std::ops::ControlFlow;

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
pub const GRID_CLEARED_ENTRY: grid_cell_entry =
    grid_cell_entry::new(0, 8, 8, b' ', grid_flag::CLEARED);

/// The entry of a new cell: all bytes zero.
const GRID_ZERO_ENTRY: grid_cell_entry = grid_cell_entry::new(0, 0, 0, 0, grid_flag::empty());

/// Grid line. The cells and the extended entries are owned by the line. The line is a few bytes
/// longer than the line of C (64 bytes, not 56, with images); the format `history_bytes` counts
/// the size of C.
pub struct grid_line {
    /// The cells of the line. There are at least `cellsize` of them; reflow lowers `cellsize`
    /// and keeps the array, so the ones after it are not in use.
    cells: Box<[grid_cell_entry]>,
    /// The extended entries; a cell with the flag EXTENDED has the offset of its entry. The array
    /// grows by doubling: `extdsize` entries of it are in use.
    extd: Box<[grid_extd_entry]>,
    extdsize: u32,

    pub(crate) cellused: u16,
    pub(crate) cellsize: u16,

    /// Seconds since the server start plus one; 0 is no time (see `grid_line_time`).
    pub(crate) time: u32,
    pub(crate) osc133_data: osc133_data,
    pub(crate) flags: grid_line_flag,

    /// The image spans of the line. They move with the line; a copy of the line has none.
    #[cfg(feature = "images")]
    pub(crate) images: Option<std::rc::Rc<std::cell::RefCell<crate::image_grid::ImageLine>>>,
}

impl Default for grid_line {
    /// An empty line, as a line that was just cleared.
    fn default() -> Self {
        Self {
            cells: Box::default(),
            extd: Box::default(),
            extdsize: 0,
            cellused: 0,
            cellsize: 0,
            time: 0,
            osc133_data: osc133_data::default(),
            flags: grid_line_flag::empty(),
            #[cfg(feature = "images")]
            images: None,
        }
    }
}

impl Clone for grid_line {
    /// Copy of the line for another grid: only the cells that are in use are copied.
    fn clone(&self) -> grid_line {
        grid_line {
            cells: self.cells[..self.cellsize as usize].into(),
            extd: self.extd[..self.extdsize as usize].into(),
            extdsize: self.extdsize,
            cellused: self.cellused,
            cellsize: self.cellsize,
            time: self.time,
            osc133_data: self.osc133_data,
            flags: self.flags,
            #[cfg(feature = "images")]
            images: None,
        }
    }
}

/// Does the cell need an extended entry?
fn grid_cell_needs_extended(gc: &grid_cell) -> bool {
    gc.attr.bits() > 0xff
        || gc.data.size > 1
        || gc.data.width > 1
        || (gc.fg & (COLOUR_FLAG_RGB | COLOUR_FLAG_THEME)) != 0
        || (gc.bg & (COLOUR_FLAG_RGB | COLOUR_FLAG_THEME)) != 0
        // Only supports 256 or RGB.
        || gc.us != 8
        || gc.link != 0
        || gc.flags.bits() > 0xff
        || gc.flags.intersects(grid_flag::TAB)
}

impl grid_cell_entry {
    /// The entry of a cell that needs no extended entry, with the byte `c`.
    fn compact(gc: &grid_cell, c: u8) -> Self {
        let mut flags = gc.flags & !grid_flag::CLEARED;
        if gc.fg & COLOUR_FLAG_256 != 0 {
            flags |= grid_flag::FG256;
        }
        if gc.bg & COLOUR_FLAG_256 != 0 {
            flags |= grid_flag::BG256;
        }
        Self::new(
            gc.attr.bits() as u8,
            (gc.fg & 0xff) as u8,
            (gc.bg & 0xff) as u8,
            c,
            flags,
        )
    }
}

impl grid_line {
    /// The number of extended entries.
    pub(crate) fn extdsize(&self) -> u32 {
        self.extdsize
    }

    /// The number of extended entries that the line has room for.
    pub(crate) fn extdalloc(&self) -> u32 {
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

    /// Is the extended entry with this offset the one that a write of `gc` makes? Only for a
    /// character that is not a tab.
    pub(crate) fn extd_matches(&self, offset: u32, gc: &grid_cell) -> bool {
        offset < self.extdsize
            && self.extd.get(offset as usize).is_some_and(|gee| {
                gee.data == utf8_from_data(&gc.data).1
                    && gee.attr == gc.attr.bits()
                    && gee.flags == gc.flags.bits()
                    && gee.fg == gc.fg
                    && gee.bg == gc.bg
                    && gee.us == gc.us
                    && gee.link == gc.link
            })
    }

    /// Make room for more extended entries in a line that has none left. As C, the room starts at
    /// 8 entries and doubles, so most new entries take no allocation. A line that has room for 4
    /// entries for each cell gets no more: a cell has one entry at most, so the unused ones go.
    #[cold]
    #[inline(never)]
    fn make_extended_room(&mut self) {
        let room = self.extd.len();
        if room / 4 >= self.cells.len() {
            self.keep_used_entries(room);
            return;
        }
        let alloc = if room == 0 { 8 } else { room * 2 };
        let mut extd = std::mem::take(&mut self.extd).into_vec();
        extd.reserve_exact(alloc - extd.len());
        extd.resize(alloc, grid_extd_entry::default());
        self.extd = extd.into_boxed_slice();
    }

    /// Add an extended entry for the cell at `px`.
    fn get_extended_cell(&mut self, px: usize, flags: grid_flag) {
        if self.extdsize == self.extdalloc() {
            self.make_extended_room();
        }
        // The new entry is set by the caller.
        let at = self.extdsize + 1;
        self.extdsize = at;

        let gce = &mut self.cells[px];
        gce.set_offset(at - 1);
        gce.set_flags(flags | grid_flag::EXTENDED);
    }

    /// Set the cell at `px` as extended.
    fn extended_cell(&mut self, px: usize, gc: &grid_cell) -> &mut grid_extd_entry {
        let uc = if gc.flags.intersects(grid_flag::TAB) {
            gc.data.width as utf8_char
        } else {
            utf8_from_data(&gc.data).1
        };
        self.store_extended_cell(px, gc, uc)
    }

    /// Set the cell at `px` as extended, with the encoded character `uc`.
    fn store_extended_cell(
        &mut self,
        px: usize,
        gc: &grid_cell,
        uc: utf8_char,
    ) -> &mut grid_extd_entry {
        let flags = gc.flags & !grid_flag::CLEARED;

        if !self.cells[px].flags().contains(grid_flag::EXTENDED) {
            self.get_extended_cell(px, flags);
        } else if self.cells[px].offset() >= self.extdsize() {
            fatalx("offset too big");
        }
        self.flags |= grid_line_flag::EXTENDED;
        if gc.link != 0 {
            self.flags |= grid_line_flag::HYPERLINK;
        }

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

    /// Free up unused cells and extended cells of a history line. A wrapped line keeps its size
    /// for copy mode; another line loses the cells at its end that were cleared with the default
    /// background.
    fn compact(&mut self) {
        let mut sx = usize::from(self.cellsize);
        if !self.flags.contains(grid_line_flag::WRAPPED) {
            let used = usize::from(self.cellused);
            while sx > used && self.cells[sx - 1] == GRID_CLEARED_ENTRY {
                sx -= 1;
            }
        }
        if self.cells.len() != sx {
            self.cells = self.cells[..sx].into();
            self.cellsize = sx as u16;
        }
        if self.extdsize == 0 {
            return;
        }

        // The entries are counted only if some can be unused.
        let used = &self.cells[..self.cellsize as usize];
        let new_extdsize = if self.flags.contains(grid_line_flag::NEEDS_COMPACT) {
            used.iter()
                .filter(|gce| gce.flags().contains(grid_flag::EXTENDED))
                .count()
        } else {
            self.extdsize as usize
        };
        self.flags.remove(grid_line_flag::NEEDS_COMPACT);

        if new_extdsize == self.extdsize as usize {
            if self.extd.len() != new_extdsize {
                let mut extd = std::mem::take(&mut self.extd).into_vec();
                extd.truncate(new_extdsize);
                self.extd = extd.into_boxed_slice();
            }
            return;
        }
        self.keep_used_entries(new_extdsize);
    }

    /// Keep only the extended entries that a cell uses, in a new array with room for `alloc`.
    fn keep_used_entries(&mut self, alloc: usize) {
        let mut extd = Vec::with_capacity(alloc);
        for gce in &mut self.cells[..self.cellsize as usize] {
            if gce.flags().contains(grid_flag::EXTENDED) {
                extd.push(self.extd[gce.offset() as usize]);
                gce.set_offset(extd.len() as u32 - 1);
            }
        }
        self.extdsize = extd.len() as u32;
        extd.resize(alloc, grid_extd_entry::default());
        self.extd = extd.into_boxed_slice();
    }

    /// Make room for `sx` cells, with `new` in the entries from `cellsize` on (reflow lowers
    /// `cellsize` without a new array, so the old entries after it are not kept).
    fn grow_cells(&mut self, sx: usize, new: grid_cell_entry) {
        // One allocation, as realloc of C.
        let mut cells = std::mem::take(&mut self.cells).into_vec();
        cells.truncate(self.cellsize as usize);
        cells.reserve_exact(sx.saturating_sub(cells.len()));
        cells.resize(sx, new);
        self.cells = cells.into_boxed_slice();
    }

    /// Store a cell with the data byte `c` in the entry at `px`.
    fn store_cell(&mut self, px: usize, gc: &grid_cell, c: u8) {
        self.cells[px] = grid_cell_entry::compact(gc, c);
    }

    /// Check if the cell at `px` should be an extended cell for this cell (an extended entry
    /// stays one).
    fn need_extended_cell(&self, px: usize, gc: &grid_cell) -> bool {
        self.cells[px].flags().contains(grid_flag::EXTENDED) || grid_cell_needs_extended(gc)
    }

    /// Does the cell at `px` hold the byte `c` with the style of `gc`? `compact` is the entry
    /// of `gc`, None if it needs an extended entry.
    fn cell_matches(
        &self,
        px: usize,
        gc: &grid_cell,
        compact: Option<grid_cell_entry>,
        c: u8,
    ) -> bool {
        let old = self.cells[px];
        if old.flags().contains(grid_flag::EXTENDED) {
            let flags = (gc.flags & !grid_flag::CLEARED).bits();
            self.extd.get(old.offset() as usize).is_some_and(|gee| {
                gee.data == utf8_build_one(c)
                    && gee.attr == gc.attr.bits()
                    && gee.flags == flags
                    && gee.fg == gc.fg
                    && gee.bg == gc.bg
                    && gee.us == gc.us
                    && gee.link == gc.link
            })
        } else {
            compact.is_some_and(|new| {
                old.data() == c
                    && old.flags == new.flags
                    && old.attr() == new.attr()
                    && old.fg() == new.fg()
                    && old.bg() == new.bg()
            })
        }
    }

    /// Put into `buf` the printable ASCII of the cells from `px` to `end` (not included) that
    /// have the style of the cell at `px - 1`, which is itself one such character. A space with
    /// no attribute ends the run. Returns the number of bytes.
    pub(crate) fn collect_ascii(&self, px: usize, end: usize, buf: &mut [u8]) -> usize {
        let Some([first, rest @ ..]) = self.cells.get(px - 1..end) else {
            return 0;
        };
        if first.flags().intersects(grid_flag::EXTENDED) {
            return self.collect_extended(*first, rest, buf);
        }
        let palette_flags = grid_flag::FG256 | grid_flag::BG256 | grid_flag::NOPALETTE;
        if !(first.flags() - palette_flags).is_empty()
            || u16::from(first.attr()) & grid_attr::GRID_ATTR_CHARSET.bits() != 0
            || !(0x20..=0x7e).contains(&first.data())
        {
            return 0;
        }
        let mut n = 0;
        for (next, slot) in rest.iter().zip(buf) {
            if next.flags != first.flags
                || next.attr() != first.attr()
                || next.fg() != first.fg()
                || next.bg() != first.bg()
            {
                break;
            }
            let ch = next.data();
            if !(0x20..=0x7e).contains(&ch) || (ch == b' ' && first.attr() == 0) {
                break;
            }
            *slot = ch;
            n += 1;
        }
        n
    }

    /// `collect_ascii` for a first cell with an extended entry.
    fn collect_extended(
        &self,
        first: grid_cell_entry,
        rest: &[grid_cell_entry],
        buf: &mut [u8],
    ) -> usize {
        let Some(gee) = self.extd.get(first.offset() as usize) else {
            return 0;
        };
        if gee.flags & !grid_flag::NOPALETTE.bits() != 0
            || gee.attr & grid_attr::GRID_ATTR_CHARSET.bits() != 0
            || !utf8_get_one(gee.data).is_some_and(|ch| (0x20..=0x7e).contains(&ch))
        {
            return 0;
        }
        let mut n = 0;
        for (gce, slot) in rest.iter().zip(buf) {
            if !gce.flags().intersects(grid_flag::EXTENDED) {
                break;
            }
            let Some(next) = self.extd.get(gce.offset() as usize) else {
                break;
            };
            if next.flags != gee.flags
                || next.attr != gee.attr
                || next.fg != gee.fg
                || next.bg != gee.bg
                || next.us != gee.us
                || next.link != gee.link
            {
                break;
            }
            let Some(ch) = utf8_get_one(next.data).filter(|ch| (0x20..=0x7e).contains(ch)) else {
                break;
            };
            if ch == b' ' && gee.attr == 0 && gee.link == 0 {
                break;
            }
            *slot = ch;
            n += 1;
        }
        n
    }

    /// The number of blank cells from `px` to `end` (not included) that look as the blank cell
    /// `gc`, without making a cell of each.
    pub(crate) fn count_blanks(&self, px: usize, end: usize, gc: &grid_cell) -> usize {
        let own = grid_flag::NOPALETTE | grid_flag::CLEARED;
        if !gc.attr.is_empty() || gc.link != 0 || !(gc.flags - own).is_empty() {
            return 0;
        }
        let nopalette = gc.flags & grid_flag::NOPALETTE;
        let Some(cells) = self.cells.get(px..end) else {
            return 0;
        };
        cells
            .iter()
            .take_while(|gce| {
                if gce.flags().intersects(grid_flag::EXTENDED) {
                    return self.extd.get(gce.offset() as usize).is_some_and(|gee| {
                        gee.flags == nopalette.bits()
                            && gee.attr == 0
                            && gee.link == 0
                            && gee.bg == gc.bg
                            && utf8_get_one(gee.data) == Some(b' ')
                    });
                }
                let compact = own | grid_flag::FG256 | grid_flag::BG256;
                let mut bg = i32::from(gce.bg());
                if gce.flags().intersects(grid_flag::BG256) {
                    bg |= COLOUR_FLAG_256;
                }
                (gce.flags() - compact).is_empty()
                    && gce.attr() == 0
                    && gce.flags() & grid_flag::NOPALETTE == nopalette
                    && bg == gc.bg
                    && (gce.flags().intersects(grid_flag::CLEARED) || gce.data() == b' ')
            })
            .count()
    }

    /// Clear the cells of `range` with the background `bg`. With `keep`, a cell that has an
    /// extended entry keeps it, so that cells which are cleared again and again do not use more
    /// and more of them (they are only compacted when scrolled off screen). Not for cells that
    /// were moved: their entries are in use by the cells they moved to.
    fn clear_cells(&mut self, range: std::ops::Range<usize>, bg: c_uint, keep: bool) {
        let keep = keep && self.extdsize != 0;
        let rgb = bg & (COLOUR_FLAG_RGB | COLOUR_FLAG_THEME) as u32 != 0;

        let mut blank = GRID_CLEARED_ENTRY;
        if bg & COLOUR_FLAG_256 as u32 != 0 {
            blank.set_flags(blank.flags() | grid_flag::BG256);
        }
        blank.set_bg(bg as c_uchar);
        if !rgb && !keep {
            self.cells[range].fill(blank);
            return;
        }

        let gee = grid_extd_entry {
            data: utf8_build_one(b' '),
            attr: 0,
            flags: 0,
            fg: 8,
            bg: bg as i32,
            us: 8,
            link: 0,
        };
        for px in range {
            let gce = &mut self.cells[px];
            if keep && gce.flags().contains(grid_flag::EXTENDED) && gce.offset() < self.extdsize {
                gce.set_flags(grid_flag::CLEARED | grid_flag::EXTENDED);
            } else if rgb {
                self.get_extended_cell(px, grid_flag::CLEARED);
            } else {
                *gce = blank;
                continue;
            }
            self.flags |= grid_line_flag::EXTENDED;
            let offset = self.cells[px].offset() as usize;
            self.extd[offset] = gee;
        }
    }

    /// Get the cell at `px` (the cell must be in the array).
    fn get_cell1(&self, px: c_uint) -> grid_cell {
        let gce = &self.cells[px as usize];

        if gce.flags().contains(grid_flag::EXTENDED) {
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
        if gce.flags().contains(grid_flag::FG256) {
            fg |= COLOUR_FLAG_256;
        }
        let mut bg = gce.bg() as i32;
        if gce.flags().contains(grid_flag::BG256) {
            bg |= COLOUR_FLAG_256;
        }
        // One expression, so the cell is built in the caller's place: a copy of a cell built with
        // narrow stores waits for the stores (this is a hot path for pane output).
        grid_cell::new(
            // A compact padding cell has no width.
            if gce.flags().contains(grid_flag::PADDING) {
                GRID_PADDING_CELL.data
            } else {
                utf8_data::new([gce.data()], 1, 1, 1)
            },
            grid_attr::from_bits_retain(gce.attr() as u16),
            gce.flags() & !(grid_flag::FG256 | grid_flag::BG256),
            fg,
            bg,
            8,
            0,
        )
    }
}

/// How long in milliseconds one pass of the compaction goes on.
const GRID_COMPACT_TIME: u64 = 5;

thread_local! {
    /// True if a grid can have history lines that wait to be compacted.
    static COMPACT_WAITS: Cell<bool> = const { Cell::new(false) };
}

/// Check if any grids need to be compacted. This can be true for a grid that is gone: the next
/// pass finds nothing and ends that.
pub fn grid_needs_compact() -> bool {
    COMPACT_WAITS.get()
}

/// One pass of the compaction over the grids that `server_compact_grids` walks. The clock is read
/// each 100 lines.
pub struct CompactPass {
    start: u64,
    lines: u32,
    expired: bool,
}

impl CompactPass {
    pub fn new() -> Self {
        Self {
            start: get_timer(),
            lines: 0,
            expired: false,
        }
    }

    /// Compact the history lines of `gd` that wait, until the time of the pass is over.
    pub fn compact(&mut self, gd: &mut grid) -> ControlFlow<()> {
        // Lines are added to the history at the end, so the lines that wait are always the newest.
        gd.compact_lines = gd.compact_lines.min(gd.hsize);
        while gd.compact_lines != 0 && !self.expired {
            gd.linedata[(gd.hsize - gd.compact_lines) as usize].compact();
            gd.compact_lines -= 1;

            self.lines += 1;
            self.expired = self.lines.is_multiple_of(100)
                && get_timer().saturating_sub(self.start) >= GRID_COMPACT_TIME;
        }
        if self.expired {
            ControlFlow::Break(())
        } else {
            ControlFlow::Continue(())
        }
    }

    /// End a pass that got all the grids: if its time was not over, no line waits now.
    pub fn finish(self) {
        COMPACT_WAITS.set(self.expired);
    }
}

/// Leave the newest `ny` lines of the history to be compacted when the server is idle.
pub fn grid_compact_history(gd: &mut grid, ny: u32) {
    if ny == 0 {
        return;
    }
    gd.compact_lines = gd.compact_lines.saturating_add(ny).min(gd.hsize);
    COMPACT_WAITS.set(true);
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
    #[cfg(feature = "images")]
    grid_free_images(gd, lines as usize..gd.linedata.len());
    gd.linedata.resize_with(lines as usize, grid_line::default);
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
    if gc1.fg != gc2.fg || gc1.bg != gc2.bg || gc1.us != gc2.us {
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
    #[cfg(feature = "images")]
    if gd.linedata[py as usize].images.is_some() {
        crate::image_grid::image_grid_free_line(gd, py);
    }
    gd.linedata[py as usize] = grid_line::default();
}

/// Free the images of lines that are about to be dropped.
#[cfg(feature = "images")]
pub(crate) fn grid_free_images(gd: &mut grid, lines: std::ops::Range<usize>) {
    if gd.images.is_none() {
        return;
    }
    for py in lines {
        crate::image_grid::image_grid_free_line(gd, py as u32);
    }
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
        resize_generation: 0,
        compact_lines: 0,
        linedata,
        #[cfg(feature = "images")]
        images: None,
    }
}

/// Create a new grid.
pub fn grid_create(sx: u32, sy: u32, hlimit: u32) -> Box<grid> {
    Box::new(grid_new(sx, sy, hlimit))
}

/// Destroy grid.
pub fn grid_destroy(gd: Box<grid>) {
    drop(gd);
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
    #[cfg(feature = "images")]
    grid_free_images(gd, 0..ny as usize);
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
    #[cfg(feature = "images")]
    grid_free_images(gd, start as usize..(start + ny) as usize);
    gd.linedata.truncate(start as usize);
    gd.hsize -= ny;
    gd.hscrolled = gd.hscrolled.saturating_sub(ny);
}

/// Scroll the entire visible screen, moving one line into the history. Just
/// allocate a new line at the bottom and move the history size indicator.
pub fn grid_scroll_history(gd: &mut grid, bg: c_uint) {
    let yy = gd.hsize + gd.sy;
    grid_adjust_lines(gd, yy + 1);

    grid_empty_line(gd, yy, bg);

    gd.hscrolled += 1;
    let hsize = gd.hsize as usize;
    grid_line_set_time(&mut gd.linedata[hsize]);
    gd.hsize += 1;
    gd.scroll_added = gd.scroll_added.wrapping_add(1);
    grid_compact_history(gd, 1);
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
    grid_compact_history(gd, 1);
}

/// The count of the `nx` cells from `px` that a line can hold: its size is a `u16`.
fn grid_clamp_cells(px: u32, nx: u32) -> u32 {
    nx.min(u32::from(u16::MAX).saturating_sub(px))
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
    sx = sx.min(u32::from(u16::MAX));

    gl.grow_cells(sx as usize, GRID_ZERO_ENTRY);
    gl.clear_cells(gl.cellsize as usize..sx as usize, bg, false);
    gl.cellsize = sx as u16;
}

/// Empty a line and set background colour if needed.
pub fn grid_empty_line(gd: &mut grid, py: c_uint, bg: c_uint) {
    grid_free_line(gd, py);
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
    if px >= u32::from(u16::MAX) || grid_check_y(gd, "grid_set_cell", py) {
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

/// Set cells at position. With `check`, cells at both ends that already hold their byte with
/// this style are not written. Gives the part of `s` that was written, None if no cell changed.
pub fn grid_set_cells(
    gd: &mut grid,
    px: u32,
    py: u32,
    gc: &grid_cell,
    s: &[u8],
    check: bool,
) -> Option<std::ops::Range<usize>> {
    let (mut start, mut end) = (0, s.len());
    if grid_check_y(gd, "grid_set_cells", py) {
        return Some(start..end);
    }
    end = grid_clamp_cells(px, u32::try_from(end).unwrap_or(u32::MAX)) as usize;
    if end == 0 {
        return None;
    }

    // The entry of a cell that needs no extended entry, without its byte.
    let compact = (!grid_cell_needs_extended(gc)).then(|| grid_cell_entry::compact(gc, 0));

    let gl = &gd.linedata[py as usize];
    // A line that is part of a wrapped line is written in full: the terminal needs all of it.
    if check
        && px as usize + end <= gl.cellused as usize
        && !gl.flags.intersects(grid_line_flag::WRAPPED)
        && (py <= gd.hsize
            || !gd.linedata[py as usize - 1]
                .flags
                .intersects(grid_line_flag::WRAPPED))
    {
        let same = |i: usize| gl.cell_matches(px as usize + i, gc, compact, s[i]);
        while start < end && same(start) {
            start += 1;
        }
        if start == end {
            return None;
        }
        while end > start + 1 && same(end - 1) {
            end -= 1;
        }
    }

    let last = px + end as c_uint;
    grid_expand_line(gd, py, last, 8);

    let gl = &mut gd.linedata[py as usize];
    if last > gl.cellused as u32 {
        gl.cellused = last as u16;
    }

    for (i, &byte) in s.iter().enumerate().take(end).skip(start) {
        let cx = px as usize + i;
        match compact {
            Some(mut entry) if !gl.cells[cx].flags().contains(grid_flag::EXTENDED) => {
                entry.set_data(byte);
                gl.cells[cx] = entry;
            }
            _ => {
                gl.store_extended_cell(cx, gc, utf8_build_one(byte));
            }
        }
    }
    Some(start..end)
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

    let nx = grid_clamp_cells(px, nx);
    if nx == 0 || grid_check_y(gd, "grid_clear", py) {
        return;
    }
    if grid_check_y(gd, "grid_clear", py + ny - 1) {
        return;
    }
    #[cfg(feature = "images")]
    crate::image_grid::image_grid_overwrite(gd, px, py, nx, ny);

    for yy in py..py + ny {
        let gl = &mut gd.linedata[yy as usize];
        // A line that is cleared to its end does not go on into the next one.
        if px + nx >= gd.sx {
            gl.flags &= !grid_line_flag::WRAPPED;
        }

        let mut sx = gd.sx;
        if sx > gl.cellsize as u32 {
            sx = gl.cellsize as u32;
        }
        let mut ox = nx;
        if COLOUR_DEFAULT(bg as i32) {
            if px >= sx {
                continue;
            }
            if px + nx > sx {
                ox = sx - px;
            }
        }

        grid_expand_line(gd, yy, px + ox, 8); // default bg first
        gd.linedata[yy as usize].clear_cells(px as usize..(px + ox) as usize, bg, true);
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
        // The images that text does not overwrite stay on the cleared line.
        #[cfg(feature = "images")]
        let images = {
            crate::image_grid::image_grid_overwrite(gd, 0, yy, gd.sx, 1);
            gd.linedata[yy as usize].images.take()
        };
        grid_empty_line(gd, yy, bg);
        #[cfg(feature = "images")]
        {
            gd.linedata[yy as usize].images = images;
        }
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
    let nx = grid_clamp_cells(px.max(dx), nx);
    if nx == 0 || px == dx {
        return;
    }

    if grid_check_y(gd, "grid_move_cells", py) {
        return;
    }

    grid_expand_line(gd, py, px + nx, 8);
    grid_expand_line(gd, py, dx + nx, 8);
    #[cfg(feature = "images")]
    crate::image_grid::image_grid_move_cells(gd, dx, px, py, nx);

    let gl = &mut gd.linedata[py as usize];
    if gl.extdsize != 0 {
        gl.flags |= grid_line_flag::NEEDS_COMPACT;
    }
    gl.cells
        .copy_within(px as usize..(px + nx) as usize, dx as usize);

    if dx + nx > gl.cellused as u32 {
        gl.cellused = (dx + nx) as u16;
    }

    // Clear the source cells outside the destination.
    let (mut from, mut end) = (px, px + nx);
    if dx > px {
        end = end.min(dx);
    } else if px < dx + nx {
        from = dx + nx;
    }
    gl.clear_cells(from as usize..end as usize, bg, false);
}

/// Get ANSI foreground sequence.
fn grid_string_cells_fg(gc: &grid_cell, values: &mut [c_int]) -> usize {
    let mut n: usize = 0;

    if gc.fg & COLOUR_FLAG_THEME != 0 {
        let c = colour_theme_terminal_colour((gc.fg & 0xff) as u32);
        values[n] = if c == 8 { 39 } else { c + 30 };
        n += 1;
    } else if gc.fg & COLOUR_FLAG_256 != 0 {
        values[n] = 38;
        n += 1;
        values[n] = 5;
        n += 1;
        values[n] = (gc.fg & 0xff) as c_int;
        n += 1;
    } else if gc.fg & COLOUR_FLAG_RGB != 0 {
        values[n] = 38;
        n += 1;
        values[n] = 2;
        n += 1;
        let (r, g, b) = colour_split_rgb(gc.fg);
        values[n] = r as c_int;
        n += 1;
        values[n] = g as c_int;
        n += 1;
        values[n] = b as c_int;
        n += 1;
    } else {
        match gc.fg {
            0..=7 => {
                values[n] = gc.fg + 30;
                n += 1;
            }
            8 => {
                values[n] = 39;
                n += 1;
            }
            90..=97 => {
                values[n] = gc.fg;
                n += 1;
            }
            _ => {}
        }
    }
    n
}

/// Get ANSI background sequence.
fn grid_string_cells_bg(gc: &grid_cell, values: &mut [c_int]) -> usize {
    let mut n: usize = 0;

    if gc.bg & COLOUR_FLAG_THEME != 0 {
        let c = colour_theme_terminal_colour((gc.bg & 0xff) as u32);
        values[n] = if c == 8 { 49 } else { c + 40 };
        n += 1;
    } else if gc.bg & COLOUR_FLAG_256 != 0 {
        values[n] = 48;
        n += 1;
        values[n] = 5;
        n += 1;
        values[n] = (gc.bg & 0xff) as c_int;
        n += 1;
    } else if gc.bg & COLOUR_FLAG_RGB != 0 {
        values[n] = 48;
        n += 1;
        values[n] = 2;
        n += 1;
        let (r, g, b) = colour_split_rgb(gc.bg);
        values[n] = r as c_int;
        n += 1;
        values[n] = g as c_int;
        n += 1;
        values[n] = b as c_int;
        n += 1;
    } else {
        match gc.bg {
            0..=7 => {
                values[n] = gc.bg + 40;
                n += 1;
            }
            8 => {
                values[n] = 49;
                n += 1;
            }
            90..=97 => {
                values[n] = gc.bg + 10;
                n += 1;
            }
            _ => {}
        }
    }
    n
}

/// Get underscore colour sequence.
fn grid_string_cells_us(gc: &grid_cell, values: &mut [c_int]) -> usize {
    let mut n: usize = 0;
    if gc.us & COLOUR_FLAG_THEME != 0 {
        let c = colour_theme_terminal_colour((gc.us & 0xff) as u32);
        if c == 8 {
            values[n] = 59;
            n += 1;
        } else {
            values[n] = 58;
            n += 1;
            values[n] = 5;
            n += 1;
            values[n] = c;
            n += 1;
        }
    } else if gc.us & COLOUR_FLAG_256 != 0 {
        values[n] = 58;
        n += 1;
        values[n] = 5;
        n += 1;
        values[n] = (gc.us & 0xff) as c_int;
        n += 1;
    } else if gc.us & COLOUR_FLAG_RGB != 0 {
        values[n] = 58;
        n += 1;
        values[n] = 2;
        n += 1;
        let (r, g, b) = colour_split_rgb(gc.us);
        values[n] = r as c_int;
        n += 1;
        values[n] = g as c_int;
        n += 1;
        values[n] = b as c_int;
        n += 1;
    }
    n
}

/// The size of the buffer for the codes of one cell, as in C: the codes are cut at one byte less.
const GRID_CODE_SIZE: usize = 16384;

/// Add bytes to the codes of a cell, cut at the size of the buffer as C `strlcat` does.
fn grid_string_cells_push(code: &mut Vec<u8>, bytes: &[u8]) {
    let room = (GRID_CODE_SIZE - 1).saturating_sub(code.len());
    code.extend_from_slice(&bytes[..bytes.len().min(room)]);
}

/// Add formatted text to the codes of a cell, cut as `grid_string_cells_push` does.
fn grid_string_cells_push_fmt(code: &mut Vec<u8>, args: std::fmt::Arguments) {
    struct Code<'a>(&'a mut Vec<u8>);
    impl std::fmt::Write for Code<'_> {
        fn write_str(&mut self, s: &str) -> std::fmt::Result {
            grid_string_cells_push(self.0, s.as_bytes());
            Ok(())
        }
    }
    _ = std::fmt::Write::write_fmt(&mut Code(code), args);
}

/// The start of a code: `ESC [` or its text.
fn grid_string_cells_csi(code: &mut Vec<u8>, flags: grid_string_flags) {
    if flags.intersects(grid_string_flags::GRID_STRING_ESCAPE_SEQUENCES) {
        grid_string_cells_push(code, b"\\033[");
    } else {
        grid_string_cells_push(code, b"\x1b[");
    }
}

/// Add on SGR code. `s` is the attribute codes of the cell, `newc` and `oldc` the values of the
/// colour of the cell and of the last cell.
fn grid_string_cells_add_code(
    code: &mut Vec<u8>,
    s: &[c_int],
    newc: &[c_int],
    oldc: &[c_int],
    flags: grid_string_flags,
) {
    let reset = s.first() == Some(&0);

    if newc.is_empty() {
        return; // no code to add
    }
    if !reset && newc == oldc {
        return; // no reset and colour unchanged
    }
    if reset && matches!(newc.first(), Some(49 | 39)) {
        return; // reset and colour default
    }

    grid_string_cells_csi(code, flags);

    for (i, value) in newc.iter().enumerate() {
        if i + 1 < newc.len() {
            grid_string_cells_push_fmt(code, format_args!("{value};"));
        } else {
            grid_string_cells_push_fmt(code, format_args!("{value}"));
        }
    }
    grid_string_cells_push(code, b"m");
}

fn grid_string_cells_add_hyperlink(
    code: &mut Vec<u8>,
    id: &[u8],
    uri: &[u8],
    flags: grid_string_flags,
) -> bool {
    if code.len() + uri.len() + id.len() + 17 >= GRID_CODE_SIZE {
        return false;
    }

    let (start, end): (&[u8], &[u8]) =
        if flags.intersects(grid_string_flags::GRID_STRING_ESCAPE_SEQUENCES) {
            (b"\\033]8;", b"\\033\\\\")
        } else {
            (b"\x1b]8;", b"\x1b\\")
        };
    grid_string_cells_push(code, start);

    if !id.is_empty() {
        grid_string_cells_push_fmt(code, format_args!("id={};", _b(id)));
    } else {
        grid_string_cells_push(code, b";");
    }

    grid_string_cells_push(code, uri);

    grid_string_cells_push(code, end);

    true
}

/// Returns ANSI code to set particular attributes (colour, bold and so on) given a current state.
///
/// The text goes in `code`, which is cleared first. `links` is the set of hyperlinks of the screen.
fn grid_string_cells_code(
    lastgc: &grid_cell,
    gc: &grid_cell,
    code: &mut Vec<u8>,
    flags: grid_string_flags,
    links: Option<HyperlinksId>,
    has_link: &mut bool,
) {
    let mut oldc: [c_int; 64] = [0; 64];
    let mut newc: [c_int; 64] = [0; 64];
    let mut s: [c_int; 128] = [0; 128];
    let mut n: usize = 0;
    let attr = gc.attr;
    let mut lastattr = lastgc.attr;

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
        if !attr.intersects(mask) && lastattr.intersects(mask) || (lastgc.us != 8 && gc.us == 8) {
            s[n] = 0;
            n += 1;
            lastattr &= grid_attr::GRID_ATTR_CHARSET;
            break;
        }
    }

    // For each attribute that is newly set, add its code
    for &(mask, value) in &ATTRS {
        if attr.intersects(mask) && !lastattr.intersects(mask) {
            s[n] = value as c_int;
            n += 1;
        }
    }

    // Write the attributes
    code.clear();
    if n > 0 {
        grid_string_cells_csi(code, flags);

        for (i, &value) in s[..n].iter().enumerate() {
            if value < 10 {
                grid_string_cells_push_fmt(code, format_args!("{value}"));
            } else {
                grid_string_cells_push_fmt(code, format_args!("{}:{}", value / 10, value % 10));
            }
            if i + 1 < n {
                grid_string_cells_push(code, b";");
            }
        }
        grid_string_cells_push(code, b"m");
    }

    // If the foreground colour changed, write its parameters
    let nnewc = grid_string_cells_fg(gc, &mut newc);
    let noldc = grid_string_cells_fg(lastgc, &mut oldc);
    grid_string_cells_add_code(code, &s[..n], &newc[..nnewc], &oldc[..noldc], flags);

    // If the background colour changed, append its parameters
    let nnewc = grid_string_cells_bg(gc, &mut newc);
    let noldc = grid_string_cells_bg(lastgc, &mut oldc);
    grid_string_cells_add_code(code, &s[..n], &newc[..nnewc], &oldc[..noldc], flags);

    // If the underscore colour changed, append its parameters
    let nnewc = grid_string_cells_us(gc, &mut newc);
    let noldc = grid_string_cells_us(lastgc, &mut oldc);
    grid_string_cells_add_code(code, &s[..n], &newc[..nnewc], &oldc[..noldc], flags);

    // Append shift in/shift out if needed
    let (so, si): (&[u8], &[u8]) =
        if flags.intersects(grid_string_flags::GRID_STRING_ESCAPE_SEQUENCES) {
            (b"\\016", b"\\017")
        } else {
            (b"\x0e", b"\x0f")
        };
    if attr.intersects(grid_attr::GRID_ATTR_CHARSET)
        && !lastattr.intersects(grid_attr::GRID_ATTR_CHARSET)
    {
        grid_string_cells_push(code, so);
    }
    if !attr.intersects(grid_attr::GRID_ATTR_CHARSET)
        && lastattr.intersects(grid_attr::GRID_ATTR_CHARSET)
    {
        grid_string_cells_push(code, si);
    }

    // Add hyperlink if changed
    if let Some(hl) = links
        && lastgc.link != gc.link
    {
        if let Some(link) = hyperlinks_get(hl, gc.link) {
            *has_link = grid_string_cells_add_hyperlink(
                code,
                link.internal_id.to_bytes(),
                link.uri.to_bytes(),
                flags,
            );
        } else if *has_link {
            grid_string_cells_add_hyperlink(code, b"", b"", flags);
            *has_link = false;
        }
    }
}

/// Convert cells into a string. `lastgc` is the last cell that was written with its codes (the
/// codes are the change from it); it is set to the default cell when it is `None`, and the caller
/// keeps it from line to line. `links` is the set of hyperlinks of the screen. The text is bytes:
/// it keeps a NUL byte of a cell, and the caller that wants a C string cuts it there.
pub fn grid_string_cells(
    gd: &grid,
    px: c_uint,
    py: c_uint,
    nx: c_uint,
    lastgc: &mut Option<grid_cell>,
    flags: grid_string_flags,
    links: Option<HyperlinksId>,
) -> Vec<u8> {
    let mut buf: Vec<u8> = Vec::new();
    // The codes of the last cell: the next cell clears them, the end of the line adds to them.
    let mut code: Vec<u8> = Vec::new();
    let mut has_link: bool = false;

    let last = lastgc.get_or_insert(GRID_DEFAULT_CELL);

    let Some(gl) = grid_peek_line(gd, py) else {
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
        let gc = grid_get_cell(gd, xx, py);
        if gc.flags.intersects(grid_flag::PADDING) {
            continue;
        }

        if flags.intersects(grid_string_flags::GRID_STRING_WITH_SEQUENCES) {
            grid_string_cells_code(last, &gc, &mut code, flags, links, &mut has_link);
            buf.extend_from_slice(&code);
            *last = gc;
        }

        if gc.flags.intersects(grid_flag::TAB) {
            buf.push(b'\t');
        } else {
            let size = (gc.data.size as usize).min(gc.data.data.len());
            let data = &gc.data.data[..size];
            if flags.intersects(grid_string_flags::GRID_STRING_ESCAPE_SEQUENCES) && data == b"\\" {
                buf.extend_from_slice(b"\\\\");
            } else {
                buf.extend_from_slice(data);
            }
        }
    }

    // With empty cells and no trim, the line has its full width: spaces with the default codes.
    if flags.intersects(grid_string_flags::GRID_STRING_EMPTY_CELLS)
        && !flags.intersects(grid_string_flags::GRID_STRING_TRIM_SPACES)
        && end < px + nx
    {
        if flags.intersects(grid_string_flags::GRID_STRING_WITH_SEQUENCES) {
            let gc = GRID_DEFAULT_CELL;
            grid_string_cells_code(last, &gc, &mut code, flags, links, &mut has_link);
            buf.extend_from_slice(&code);
            *last = gc;
        }
        buf.resize(buf.len() + (px + nx - end.max(px)) as usize, b' ');
    }

    if has_link {
        code.clear();
        grid_string_cells_add_hyperlink(&mut code, b"", b"", flags);
        // The next line opens the link again.
        last.link = 0;
        buf.extend_from_slice(&code);
    }

    if flags.intersects(grid_string_flags::GRID_STRING_TRIM_SPACES) {
        while buf.last() == Some(&b' ') {
            buf.pop();
        }
    }

    buf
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
    #[cfg(feature = "images")]
    let (ody, osy) = (dy, sy);
    for _ in 0..ny {
        grid_free_line(dst, dy);
        dst.linedata[dy as usize] = src.linedata[sy as usize].clone();

        sy += 1;
        dy += 1;
    }
    #[cfg(feature = "images")]
    crate::image_grid::image_grid_duplicate_lines(dst, ody, src, osy, ny);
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

/// Move the OSC 133 markers of the first `count` columns of `from` to column `to_col` of `to`
/// (all of them if `last`). The columns of the markers that stay move back by `count`.
fn grid_reflow_move_osc133(
    to: &mut grid_line,
    from: &mut grid_line,
    to_col: u32,
    count: u32,
    last: bool,
) {
    if !from.flags.intersects(grid_line_flag::OSC133_FLAGS) {
        return;
    }
    let src = &mut from.osc133_data;
    let dst = &mut to.osc133_data;
    for (mask, src_col, dst_col) in [
        (
            grid_line_flag::START_PROMPT | grid_line_flag::SECOND_PROMPT,
            &mut src.prompt_col,
            &mut dst.prompt_col,
        ),
        (
            grid_line_flag::START_COMMAND,
            &mut src.cmd_col,
            &mut dst.cmd_col,
        ),
        (
            grid_line_flag::START_OUTPUT,
            &mut src.out_start_col,
            &mut dst.out_start_col,
        ),
        (
            grid_line_flag::END_OUTPUT,
            &mut src.out_end_col,
            &mut dst.out_end_col,
        ),
    ] {
        let flag = from.flags & mask;
        if flag.is_empty() {
            continue;
        }
        if !last && u32::from(*src_col) >= count {
            *src_col -= count as u16;
            continue;
        }
        *dst_col = (to_col + u32::from(*src_col)) as u16;
        to.flags |= flag;
        from.flags &= !flag;
        *src_col = 0;
        if flag == grid_line_flag::END_OUTPUT {
            to.flags.remove(grid_line_flag::END_OUTPUT_STATUS);
            to.flags |= from.flags & grid_line_flag::END_OUTPUT_STATUS;
            from.flags.remove(grid_line_flag::END_OUTPUT_STATUS);
            dst.exit_status = src.exit_status;
            src.exit_status = 0;
        }
    }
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

        // A line with images is not joined.
        #[cfg(feature = "images")]
        if crate::image_grid::image_grid_line_has_images(next) {
            break;
        }

        // Consume empty lines, including any markers
        if !next.flags.intersects(grid_line_flag::WRAPPED) {
            wrapped = false;
        }
        if next.cellused == 0 {
            if !wrapped && !next.flags.intersects(grid_line_flag::OSC133_FLAGS) {
                break;
            }
            from = Some(line);
            want = 0;
            let next = &mut gd.linedata[line as usize];
            grid_reflow_move_osc133(&mut target.linedata[to as usize], next, at, 0, true);
            lines += 1;
            if !wrapped {
                break;
            }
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
        let next = &mut gd.linedata[line as usize];
        let all = want == next.cellused as u32;
        grid_reflow_move_osc133(
            &mut target.linedata[to as usize],
            next,
            at - want,
            want,
            all,
        );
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
    } else if !gd.linedata[from as usize]
        .flags
        .intersects(grid_line_flag::WRAPPED)
    {
        // Not `wrapped`: that is also false when the next character did not fit.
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
    let mut gl = std::mem::take(&mut gd.linedata[yy as usize]);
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

    // The first line keeps only the markers within its first `at` cells.
    let mut markers = grid_line::default();
    grid_reflow_move_osc133(&mut markers, &mut gl, 0, at, false);

    // Copy sections from original line
    let mut width = 0;
    let mut xx = 0;
    for i in at..used {
        let gc = gl.get_cell1(i);
        if width + gc.data.width as u32 > sx {
            target.linedata[line as usize].flags |= grid_line_flag::WRAPPED;
            grid_reflow_move_osc133(&mut target.linedata[line as usize], &mut gl, 0, xx, false);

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

    grid_reflow_move_osc133(&mut target.linedata[line as usize], &mut gl, 0, xx, true);

    // Move remainder of original line
    gl.cellsize = at as u16;
    gl.cellused = at as u16;
    if gl.extdsize != 0 {
        gl.flags |= grid_line_flag::NEEDS_COMPACT;
    }
    gl.flags &= !grid_line_flag::OSC133_FLAGS;
    gl.flags |= markers.flags | grid_line_flag::WRAPPED;
    gl.osc133_data = markers.osc133_data;
    target.linedata[first as usize] = gl;
    grid_reflow_dead(&mut gd.linedata[yy as usize]);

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

        // A line with images keeps its width.
        #[cfg(feature = "images")]
        if crate::image_grid::image_grid_line_has_images(gl) {
            grid_reflow_move(&mut target, gl);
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
    // Every line of the history is new, so all of them wait.
    gd.compact_lines = 0;
    grid_compact_history(gd, gd.hsize);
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
        (
            flags.intersects(grid_line_flag::NEEDS_COMPACT),
            "NEEDS_COMPACT",
        ),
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
        (
            flags.intersects(grid_line_flag::END_OUTPUT_STATUS),
            "END_OUTPUT_STATUS",
        ),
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
        (flags.intersects(grid_flag::NOERASE), "NOERASE"),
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
            "START_PROMPT,SECOND_PROMPT,START_COMMAND,START_OUTPUT,END_OUTPUT,END_OUTPUT_STATUS"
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
        assert_eq!(std::mem::size_of::<grid_extd_entry>(), 24);
        assert_eq!(std::mem::size_of::<grid_cell>(), 56);
    }

    /// A flag above 0xff does not fit in a compact entry: the cell is an extended cell.
    #[test]
    fn a_noerase_cell_is_extended_and_keeps_the_flag() {
        let mut gd = grid_create(10, 1, 0);
        let mut gc = GRID_DEFAULT_CELL;
        gc.flags |= grid_flag::NOERASE;
        grid_set_cell(&mut gd, 0, 0, &gc);
        let gce = *grid_get_line(&mut gd, 0).cell_entry(0).unwrap();
        assert!(gce.flags().contains(grid_flag::EXTENDED));
        assert!(grid_get_cell(&gd, 0, 0).flags.contains(grid_flag::NOERASE));
        assert_eq!(grid_cell_flags_string(grid_flag::NOERASE), "NOERASE");
    }

    /// The line is one pointer longer with images, and the time counts from the server start.
    #[test]
    fn line_size_and_time() {
        let images = if cfg!(feature = "images") { 8 } else { 0 };
        assert_eq!(std::mem::size_of::<grid_line>(), 56 + images);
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
        let mut gd = grid_create(10, 3, 0);
        let mut gc = GRID_DEFAULT_CELL;
        utf8_set(&mut gc.data, b'a');
        grid_set_cell(&mut gd, 0, 0, &gc);
        grid_get_line(&mut gd, 0).flags |= grid_line_flag::WRAPPED;
        grid_get_line(&mut gd, 1).flags |= grid_line_flag::WRAPPED;

        grid_reflow(&mut gd, 20);

        grid_destroy(gd);
    }

    /// Trimming the history leaves no entry behind: the line array has only the lines that stay.
    #[test]
    fn trim_history_clears_the_vacated_lines() {
        let mut gd = grid_create(10, 2, 100);
        let mut gc = GRID_DEFAULT_CELL;
        utf8_set(&mut gc.data, b'a');
        for _ in 0..4 {
            grid_scroll_history(&mut gd, 8);
        }
        for y in 0..gd.hsize + gd.sy {
            grid_set_cell(&mut gd, 0, y, &gc);
        }

        let total = gd.hsize + gd.sy;
        grid_trim_history(&mut gd, 3);
        gd.hsize -= 3;

        assert_eq!(gd.linedata.len(), (total - 3) as usize);
        for y in 0..total - 3 {
            let line = grid_get_line(&mut gd, y);
            assert_ne!(line.cellsize, 0, "line {y} lost its cells");
        }
        grid_destroy(gd);
    }

    /// A grid of `history` lines of history and `sy` lines on the screen. The first cell of line
    /// `y` is the letter `a + y`, and the lines in `wrapped` have the flag WRAPPED.
    fn lettered_grid(sy: u32, history: u32, wrapped: &[u32]) -> Box<grid> {
        lettered_grid_at(sy, history, wrapped, 0)
    }

    /// The same as `lettered_grid`, with the lines of the deque moved `start` places round
    /// before the letters are set, so that the lines are in two parts of the deque.
    fn lettered_grid_at(sy: u32, history: u32, wrapped: &[u32], start: u32) -> Box<grid> {
        let mut gd = grid_create(5, sy, 100);
        for _ in 0..history {
            grid_scroll_history(&mut gd, 8);
        }
        for _ in 0..start {
            let line = gd.linedata.pop_front().unwrap();
            gd.linedata.push_back(line);
        }
        let mut gc = GRID_DEFAULT_CELL;
        for y in 0..gd.hsize + gd.sy {
            utf8_set(&mut gc.data, b'a' + y as u8);
            grid_set_cell(&mut gd, 0, y, &gc);
        }
        for &y in wrapped {
            grid_get_line(&mut gd, y).flags |= grid_line_flag::WRAPPED;
        }
        gd
    }

    /// The lines of the grid in order: the letter of the first cell (`_` for a line that is empty)
    /// and `w` if the line is WRAPPED.
    fn line_letters(gd: &mut grid) -> String {
        let mut out = Vec::new();
        for y in 0..gd.hsize + gd.sy {
            let gc = grid_get_cell(gd, 0, y);
            let mut line = match gc.data.data[0] {
                b' ' => "_".to_string(),
                c => (c as char).to_string(),
            };
            if grid_get_line(gd, y)
                .flags
                .intersects(grid_line_flag::WRAPPED)
            {
                line.push('w');
            }
            out.push(line);
        }
        out.join(" ")
    }

    /// A region that scrolls up in a grid with history moves its first line to the end of the
    /// history, shifts the rest of the region up and clears the last line of the region. The lines
    /// above and below the region and the history keep their order and flags.
    #[test]
    fn scroll_history_region_moves_the_first_line_into_history() {
        // Lines a to h; a and b are history; the screen is c to h; the region is d to g.
        let mut gd = lettered_grid(6, 2, &[1, 3, 5]);
        assert_eq!(line_letters(&mut gd), "a bw c dw e fw g h");
        grid_scroll_history_region(&mut gd, 3, 6, 8);
        assert_eq!(gd.hsize, 3);
        assert_eq!(line_letters(&mut gd), "a bw dw c e fw g _ h");
        assert_eq!(gd.hscrolled, 3);
        grid_destroy(gd);

        // A region of one line at the top of the screen, and a region down to the last line.
        let mut gd = lettered_grid(4, 1, &[]);
        grid_scroll_history_region(&mut gd, 1, 1, 8);
        assert_eq!(line_letters(&mut gd), "a b _ c d e");
        grid_scroll_history_region(&mut gd, 3, 5, 8);
        assert_eq!(line_letters(&mut gd), "a b c _ d e _");
        grid_destroy(gd);

        // A region that starts lower on the screen.
        let mut gd = lettered_grid(6, 2, &[]);
        grid_scroll_history_region(&mut gd, 5, 6, 8);
        assert_eq!(line_letters(&mut gd), "a b f c d e g _ h");
        grid_destroy(gd);
    }

    /// Moving lines frees the lines that the move replaces, moves the lines, empties the lines
    /// that the move leaves, and clears the flag WRAPPED of the line above each end of the move.
    #[test]
    fn move_lines_gives_the_same_lines_for_every_overlap() {
        let all: Vec<u32> = (0..8).collect();

        // Up, with the ranges overlapping.
        let mut gd = lettered_grid(8, 0, &all);
        grid_move_lines(&mut gd, 2, 3, 4, 8);
        assert_eq!(line_letters(&mut gd), "aw b dw ew fw gw _ hw");
        grid_destroy(gd);

        // Down, with the ranges overlapping.
        let mut gd = lettered_grid(8, 0, &all);
        grid_move_lines(&mut gd, 3, 2, 4, 8);
        assert_eq!(line_letters(&mut gd), "aw b _ c dw ew fw hw");
        grid_destroy(gd);

        // The ranges do not overlap.
        let mut gd = lettered_grid(8, 0, &all);
        grid_move_lines(&mut gd, 5, 1, 2, 8);
        assert_eq!(line_letters(&mut gd), "a _ _ dw e bw cw hw");
        grid_destroy(gd);

        // The same, with a history above the screen.
        let mut gd = lettered_grid(6, 2, &all);
        grid_move_lines(&mut gd, 5, 3, 3, 8);
        assert_eq!(line_letters(&mut gd), "aw bw c _ _ dw e fw");
        grid_destroy(gd);

        // Nothing to do.
        let mut gd = lettered_grid(4, 0, &[0, 1, 2, 3]);
        grid_move_lines(&mut gd, 1, 1, 2, 8);
        grid_move_lines(&mut gd, 1, 2, 0, 8);
        assert_eq!(line_letters(&mut gd), "aw bw cw dw");
        grid_destroy(gd);
    }

    /// The lines of a grid can be in two parts of the deque, and a move of all the lines can rotate
    /// the deque: the result does not depend on where the deque starts.
    #[test]
    fn move_lines_does_not_depend_on_where_the_deque_starts() {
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
                let mut gd = lettered_grid_at(8, 0, &all, start);
                grid_move_lines(&mut gd, dy, py, ny, 8);
                assert_eq!(
                    line_letters(&mut gd),
                    expected,
                    "start {start}, move {dy} {py} {ny}"
                );
                grid_destroy(gd);
            }
        }
    }

    /// A cell which is cleared again and again keeps its extended entry (they are only
    /// compacted when a line scrolls off), with every kind of background.
    #[test]
    fn clearing_cells_reuses_the_extended_entries() {
        let mut gd = grid_create(10, 2, 0);
        let rgb = COLOUR_FLAG_RGB as u32 | 0x102030;
        let mut gc: grid_cell;

        for _ in 0..50 {
            grid_clear(&mut gd, 2, 0, 3, 1, rgb);
        }
        assert_eq!(grid_get_line(&mut gd, 0).extdsize(), 3);
        gc = grid_get_cell(&gd, 3, 0);
        assert_eq!(gc.bg, rgb as i32);

        grid_clear(&mut gd, 2, 0, 3, 1, 4);
        assert_eq!(grid_get_line(&mut gd, 0).extdsize(), 3);
        gc = grid_get_cell(&gd, 3, 0);
        assert_eq!(gc.bg, 4);

        grid_clear(&mut gd, 2, 0, 3, 1, 8);
        assert_eq!(grid_get_line(&mut gd, 0).extdsize(), 3);
        gc = grid_get_cell(&gd, 3, 0);
        assert_eq!(gc.bg, 8);

        grid_clear(&mut gd, 2, 0, 3, 1, rgb);
        assert_eq!(grid_get_line(&mut gd, 0).extdsize(), 3);
        grid_destroy(gd);
    }

    /// Run passes until no line of the grid waits, as the idle server does. Gives the passes.
    fn compact_all(gd: &mut grid) -> u32 {
        let mut passes = 0;
        while grid_needs_compact() {
            let mut pass = CompactPass::new();
            let _ = pass.compact(gd);
            pass.finish();
            passes += 1;
        }
        assert_eq!(gd.compact_lines, 0);
        passes
    }

    /// The size, the used cells and the allocated cells of a line.
    fn sizes(gd: &grid, py: usize) -> (u16, u16, usize) {
        let gl = &gd.linedata[py];
        (gl.cellsize, gl.cellused, gl.cells.len())
    }

    /// A history line loses the cells at its end that were cleared with the default background,
    /// when the server is idle and not before. A wrapped line, and cells with a colour, stay.
    #[test]
    fn an_idle_pass_cuts_the_cleared_end_of_history_lines() {
        let mut gd = grid_create(40, 5, 100);
        let gc = GRID_DEFAULT_CELL;
        for py in 0..3 {
            grid_set_cells(&mut gd, 0, py, &gc, b"abcdefghijkl", false);
        }
        grid_get_line(&mut gd, 1).flags |= grid_line_flag::WRAPPED;
        // Coloured cells from 20 to 29 with default ones after them, and an empty line with cells.
        grid_clear(&mut gd, 20, 2, 10, 1, 1);
        grid_clear(&mut gd, 30, 2, 9, 1, 8);
        grid_get_line(&mut gd, 3).grow_cells(10, GRID_CLEARED_ENTRY);
        grid_get_line(&mut gd, 3).cellsize = 10;
        assert_eq!(sizes(&gd, 0), (20, 12, 20));
        assert_eq!(sizes(&gd, 2), (40, 12, 40));

        for _ in 0..5 {
            grid_scroll_history(&mut gd, 8);
        }
        assert_eq!(gd.compact_lines, 5);
        assert_eq!(sizes(&gd, 0), (20, 12, 20));

        assert_eq!(compact_all(&mut gd), 1);
        assert_eq!(sizes(&gd, 0), (12, 12, 12));
        assert_eq!(sizes(&gd, 1), (20, 12, 20));
        assert_eq!(sizes(&gd, 2), (30, 12, 30));
        assert_eq!(grid_get_cell(&gd, 29, 2).bg, 1);
        assert_eq!(sizes(&gd, 3), (0, 0, 0));
        assert_eq!(sizes(&gd, 4), (0, 0, 0));
    }

    /// The cut is before the unused extended entries go, and the cells that stay read the same.
    #[test]
    fn a_cut_line_keeps_its_extended_cells() {
        let mut gd = grid_create(40, 1, 100);
        let rgb = grid_cell {
            fg: COLOUR_FLAG_RGB | 0x010203,
            ..GRID_DEFAULT_CELL
        };
        grid_set_cells(&mut gd, 0, 0, &rgb, b"abcdef", false);
        // The cells a and b go: two entries are not used any more.
        grid_move_cells(&mut gd, 0, 2, 0, 4, 8);
        grid_get_line(&mut gd, 0).cellused = 4;
        assert_eq!(grid_get_line(&mut gd, 0).extdsize(), 6);
        grid_clear(&mut gd, 4, 0, 36, 1, 8);
        grid_scroll_history(&mut gd, 8);
        compact_all(&mut gd);
        let gl = grid_get_line(&mut gd, 0);
        assert_eq!((gl.extdsize(), gl.extdalloc()), (4, 4));
        let text: Vec<u8> = (0..4)
            .map(|px| grid_get_cell(&gd, px, 0).data.data[0])
            .collect();
        assert_eq!(text, b"cdef");
        assert_eq!(grid_get_cell(&gd, 3, 0).fg, rgb.fg);
    }

    /// The count of the lines that wait stays right when lines leave the history while they
    /// wait, and a pass goes on where the last one stopped.
    #[test]
    fn lines_that_wait_can_leave_the_history() {
        let mut gd = grid_create(8, 1, 10);
        let scroll = |gd: &mut grid, n: u32| {
            for _ in 0..n {
                let hsize = gd.hsize;
                grid_set_cells(gd, 0, hsize, &GRID_DEFAULT_CELL, b"abc", false);
                grid_scroll_history(gd, 8);
            }
        };
        let cut = |gd: &grid| {
            (0..gd.hsize as usize)
                .filter(|&py| sizes(gd, py).0 == 3)
                .count()
        };
        scroll(&mut gd, 12);
        grid_collect_history(&mut gd, true);
        assert_eq!((gd.hsize, gd.compact_lines), (10, 12));
        scroll(&mut gd, 1);
        assert_eq!((gd.hsize, gd.compact_lines), (11, 11));
        assert_eq!(cut(&gd), 0);
        compact_all(&mut gd);
        assert_eq!(cut(&gd), 11);

        // Only the new lines wait.
        scroll(&mut gd, 2);
        assert_eq!((cut(&gd), gd.compact_lines), (11, 2));
        grid_clear_history(&mut gd);
        compact_all(&mut gd);
        assert!(!grid_needs_compact());

        // A pass that has no time left stops after 100 lines.
        gd.hlimit = 1000;
        scroll(&mut gd, 250);
        let mut pass = CompactPass::new();
        pass.start = pass.start.saturating_sub(GRID_COMPACT_TIME);
        assert!(pass.compact(&mut gd).is_break());
        assert!(pass.compact(&mut gd).is_break());
        pass.finish();
        assert!(grid_needs_compact());
        assert_eq!((cut(&gd), gd.compact_lines), (100, 150));
        assert_eq!(sizes(&gd, 99).0, 3);
        assert_ne!(sizes(&gd, 100).0, 3);
        compact_all(&mut gd);
        assert_eq!(cut(&gd), 250);
    }

    /// A reflow makes every line of the history wait.
    #[test]
    fn a_reflow_leaves_its_history_to_the_idle_pass() {
        let mut gd = grid_create(8, 1, 100);
        grid_set_cells(&mut gd, 0, 0, &GRID_DEFAULT_CELL, b"abcdefgh", false);
        for _ in 0..3 {
            grid_scroll_history(&mut gd, 8);
        }
        compact_all(&mut gd);
        grid_reflow(&mut gd, 4);
        assert_eq!((gd.hsize, gd.compact_lines), (4, 4));
        assert_eq!(sizes(&gd, 0), (4, 4, 8));
        compact_all(&mut gd);
        assert_eq!(sizes(&gd, 0), (4, 4, 4));
    }

    /// A line in the history keeps only the extended entries that its cells use after an idle
    /// pass, the cells read the same after it, and a copy of the line has the same cells and entries.
    #[test]
    fn compact_and_duplicate_keep_the_extended_cells() {
        let mut gd = grid_create(10, 2, 100);
        let rgb = COLOUR_FLAG_RGB as u32 | 0x102030;
        let mut gc: grid_cell;

        // Cells 2 to 4 are extended. A plain cell moved over cell 2 leaves its entry unused.
        grid_clear(&mut gd, 2, 0, 3, 1, rgb);
        grid_move_cells(&mut gd, 2, 6, 0, 1, 8);
        assert_eq!(grid_get_line(&mut gd, 0).extdsize(), 3);

        grid_scroll_history(&mut gd, 8);
        assert_eq!(gd.hsize, 1);
        assert_eq!(grid_get_line(&mut gd, 0).extdsize(), 3);
        compact_all(&mut gd);
        assert_eq!(grid_get_line(&mut gd, 0).extdsize(), 2);
        for (px, bg) in [(2, 8), (3, rgb as i32), (4, rgb as i32), (5, 8)] {
            gc = grid_get_cell(&gd, px, 0);
            assert_eq!(gc.bg, bg, "cell {px}");
        }

        let mut copy = grid_create(10, 2, 100);
        grid_duplicate_lines(&mut copy, 0, &gd, 0, 1);
        let original = grid_get_line(&mut gd, 0);
        let original = (original.cellsize, original.cellused);
        let copied = grid_get_line(&mut copy, 0);
        assert_eq!(copied.extdsize(), 2);
        assert_eq!((copied.cellsize, copied.cellused), original);
        gc = grid_get_cell(&copy, 3, 0);
        assert_eq!(gc.bg, rgb as i32);
        grid_destroy(copy);
        grid_destroy(gd);
    }

    /// A move of cells that have extended entries marks the line, and the compaction of the line
    /// takes the mark away with the unused entries and the unused cells.
    #[test]
    fn moved_extended_cells_mark_the_line_until_it_is_compacted() {
        let mut gd = grid_create(10, 1, 100);
        let rgb = COLOUR_FLAG_RGB as u32 | 0x102030;
        grid_clear(&mut gd, 2, 0, 3, 1, rgb);
        assert_eq!(
            grid_line_flags_string(grid_get_line(&mut gd, 0).flags),
            "EXTENDED"
        );
        grid_move_cells(&mut gd, 2, 6, 0, 1, 8);
        let gl = grid_get_line(&mut gd, 0);
        assert_eq!(grid_line_flags_string(gl.flags), "EXTENDED,NEEDS_COMPACT");
        // A reflow leaves cells past the size of the line.
        gl.cellsize = 5;
        gl.compact();
        assert_eq!((gl.extdsize(), gl.extdalloc()), (2, 2));
        assert_eq!(gl.cells.len(), 5);
        assert_eq!(grid_line_flags_string(gl.flags), "EXTENDED");
    }

    /// Cells that are written and moved again and again use the room of the entries that no cell
    /// has any more, and the cells that stay read the same.
    #[test]
    fn a_line_uses_the_room_of_unused_entries_again() {
        let mut gd = grid_create(10, 1, 100);
        let rgb = grid_cell {
            fg: COLOUR_FLAG_RGB | 0x010203,
            ..GRID_DEFAULT_CELL
        };
        for i in 0..500 {
            let text: [u8; 10] = std::array::from_fn(|px| b'a' + ((i + px) % 26) as u8);
            grid_set_cells(&mut gd, 0, 0, &rgb, &text, false);
            grid_move_cells(&mut gd, 0, 7, 0, 3, 8);
            for px in 0..3 {
                let gc = grid_get_cell(&gd, px, 0);
                assert_eq!((gc.data.data[0], gc.fg), (text[px as usize + 7], rgb.fg));
            }
            assert!(grid_get_line(&mut gd, 0).extdalloc() <= 80, "round {i}");
        }
        grid_scroll_history(&mut gd, 8);
        compact_all(&mut gd);
        // The 3 cells that moved and the 4 between them and their old place.
        assert_eq!(grid_get_line(&mut gd, 0).extdsize(), 7);
    }

    #[test]
    fn removed_history_takes_its_lines_from_the_scrolled_count() {
        let mut gd = grid_create(10, 2, 100);
        for _ in 0..3 {
            grid_scroll_history(&mut gd, 8);
        }
        grid_remove_history(&mut gd, 1);
        assert_eq!((gd.hsize, gd.hscrolled), (2, 2));
        gd.hscrolled = 1;
        grid_remove_history(&mut gd, 2);
        assert_eq!((gd.hsize, gd.hscrolled), (0, 0));
    }

    /// A line holds no more cells than its `u16` size can count.
    #[test]
    fn a_write_past_the_largest_line_is_cut() {
        let max = u32::from(u16::MAX);
        let mut gd = grid_create(10, 1, 0);
        let gc = GRID_DEFAULT_CELL;
        grid_set_cell(&mut gd, max, 0, &gc);
        assert_eq!(grid_get_line(&mut gd, 0).cellsize, 0);
        assert_eq!(
            grid_set_cells(&mut gd, max - 1, 0, &gc, b"ab", false),
            Some(0..1)
        );
        let gl = grid_get_line(&mut gd, 0);
        assert_eq!((gl.cellsize, gl.cellused), (u16::MAX, u16::MAX));
        assert_eq!(grid_set_cells(&mut gd, max, 0, &gc, b"ab", false), None);
        grid_move_cells(&mut gd, max - 1, 0, 0, 5, 8);
        grid_clear(&mut gd, max - 2, 0, u32::MAX - max, 1, 4);
        assert_eq!(grid_get_line(&mut gd, 0).cellsize, u16::MAX);
    }

    /// The read calls give the default cell or no line for a place outside the grid, the length
    /// of a line leaves out the spaces at its end, and the set call and the compare calls work on
    /// the cell values.
    #[test]
    fn reads_give_defaults_outside_the_grid() {
        let mut gd = grid_create(6, 1, 0);
        let mut gc = GRID_DEFAULT_CELL;
        for (px, ch) in [(0, b'a'), (1, b'b'), (2, b' '), (3, b' ')] {
            utf8_set(&mut gc.data, ch);
            grid_set_cell(&mut gd, px, 0, &gc);
        }

        assert!(grid_peek_line(&gd, 0).is_some());
        assert!(grid_peek_line(&gd, 1).is_none());
        assert_eq!(
            grid_get_cell(&gd, 9, 0).data.size,
            GRID_DEFAULT_CELL.data.size
        );
        assert!(grid_cells_equal(
            &grid_get_cell(&gd, 0, 5),
            &GRID_DEFAULT_CELL
        ));

        assert_eq!(grid_line_length(&gd, 0), 2);
        assert_eq!(grid_line_limit(&gd, 0), 1);
        assert_eq!(grid_in_set(&gd, 0, 0, b"a"), 1);
        assert_eq!(grid_in_set(&gd, 1, 0, b"a"), 0);
        assert_eq!(grid_in_set(&gd, 2, 0, WHITESPACE), 1);
        assert_eq!(grid_in_set(&gd, 0, 0, WHITESPACE), 0);

        let a = grid_get_cell(&gd, 0, 0);
        let b = grid_get_cell(&gd, 1, 0);
        assert!(grid_cells_equal(&a, &a));
        assert!(!grid_cells_equal(&a, &b));
        assert!(grid_cells_look_equal(&a, &b));
        grid_destroy(gd);
    }

    /// The history calls on a reference keep the line array at hsize + sy lines and the counters of
    /// the grid right, and clearing a line takes the wrapped flag from the line above.
    #[test]
    fn history_calls_keep_the_counters() {
        let mut owned = grid_create(4, 2, 10);
        let gd = &mut *owned;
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
        grid_destroy(owned);
    }

    /// The write calls on a reference: a run of bytes, a padding cell and a tab are set, and a
    /// write outside the grid does nothing.
    #[test]
    fn writes_set_cells_padding_and_tabs() {
        let mut owned = grid_create(8, 1, 0);
        let gd = &mut *owned;
        let gc = GRID_DEFAULT_CELL;

        grid_set_cells(gd, 1, 0, &gc, b"abc", false);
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
        grid_set_cells(gd, 0, 3, &gc, b"x", false);
        grid_clear(gd, 1, 3, 2, 1, 8);
        grid_move_cells(gd, 0, 1, 3, 2, 8);
        assert_eq!(grid_get_line(gd, 0).cellsize, before);
        grid_destroy(owned);
    }

    #[test]
    fn a_clear_to_the_end_of_a_line_resets_the_wrapped_flag() {
        let mut owned = grid_create(8, 1, 0);
        let gd = &mut *owned;
        grid_set_cells(gd, 0, 0, &GRID_DEFAULT_CELL, b"abcdefgh", false);
        let wrapped = |gd: &mut grid| {
            let flags = grid_get_line(gd, 0).flags;
            flags.intersects(grid_line_flag::WRAPPED)
        };
        grid_get_line(gd, 0).flags |= grid_line_flag::WRAPPED;
        grid_clear(gd, 2, 0, 3, 1, 8);
        assert!(wrapped(gd));
        grid_clear(gd, 5, 0, 3, 1, 8);
        assert!(!wrapped(gd));
        grid_destroy(owned);
    }

    /// With `check`, only the cells that change are written, and none for the same content.
    #[test]
    fn set_cells_skips_unchanged_cells_at_both_ends() {
        let mut owned = grid_create(8, 2, 0);
        let gd = &mut *owned;
        let gc = GRID_DEFAULT_CELL;
        assert_eq!(grid_set_cells(gd, 0, 0, &gc, b"abcdef", true), Some(0..6));
        assert_eq!(grid_set_cells(gd, 0, 0, &gc, b"abcdef", true), None);
        assert_eq!(grid_set_cells(gd, 0, 0, &gc, b"abXYef", true), Some(2..4));
        assert_eq!(grid_get_cell(gd, 3, 0).data.data[0], b'Y');
        // Another style is a change, also for an extended entry.
        let rgb = grid_cell {
            fg: COLOUR_FLAG_RGB | 0x010203,
            ..gc
        };
        assert_eq!(grid_set_cells(gd, 0, 0, &rgb, b"a", true), Some(0..1));
        assert_eq!(grid_set_cells(gd, 0, 0, &rgb, b"a", true), None);
        // A wrapped line is written in full, and so is the line after it.
        grid_get_line(gd, 0).flags |= grid_line_flag::WRAPPED;
        assert_eq!(grid_set_cells(gd, 0, 0, &rgb, b"a", true), Some(0..1));
        grid_set_cells(gd, 0, 1, &gc, b"z", false);
        assert_eq!(grid_set_cells(gd, 0, 1, &gc, b"z", true), Some(0..1));
        grid_destroy(owned);
    }

    /// A cell that fits a compact entry reads back as it was written: the character, the
    /// attributes, and a 256 colour or a plain colour in the foreground and background.
    #[test]
    fn a_compact_cell_reads_back_as_written() {
        let mut owned = grid_create(4, 1, 0);
        let gd = &mut *owned;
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
        grid_destroy(owned);
    }

    /// A theme colour does not fit a compact cell: the cell keeps it in an extended entry, in the
    /// foreground, background, underscore and cleared background, and prints as the colour that the
    /// theme has on a terminal with no theme.
    #[test]
    fn theme_colours_are_kept_and_print_as_default() {
        let mut gd = grid_create(10, 2, 0);
        let mut gc = GRID_DEFAULT_CELL;
        utf8_set(&mut gc.data, b'a');
        gc.fg = 6 | COLOUR_FLAG_THEME;
        gc.bg = 4 | COLOUR_FLAG_THEME;
        gc.us = 5 | COLOUR_FLAG_THEME;
        grid_set_cell(&mut gd, 0, 0, &gc);

        let mut out = grid_get_cell(&gd, 0, 0);
        assert_eq!((out.fg, out.bg, out.us), (gc.fg, gc.bg, gc.us));

        let theme_bg = (3 | COLOUR_FLAG_THEME) as u32;
        grid_clear(&mut gd, 2, 0, 3, 1, theme_bg);
        out = grid_get_cell(&gd, 3, 0);
        assert_eq!(out.bg, theme_bg as i32);

        // The colours print as the colour that the theme has on a terminal with no theme:
        // red (6), green (4) and yellow (5).
        let mut values = [0; 8];
        assert_eq!(grid_string_cells_fg(&gc, &mut values), 1);
        assert_eq!(values[0], 31);
        assert_eq!(grid_string_cells_bg(&gc, &mut values), 1);
        assert_eq!(values[0], 42);
        assert_eq!(grid_string_cells_us(&gc, &mut values), 3);
        assert_eq!(values[..3], [58, 5, 3]);

        // Light grey is the same as white; a theme colour with no terminal colour is the
        // default colour.
        gc.fg = 2 | COLOUR_FLAG_THEME;
        assert_eq!(grid_string_cells_fg(&gc, &mut values), 1);
        assert_eq!(values[0], 37);
        gc.fg = 200 | COLOUR_FLAG_THEME;
        gc.bg = 200 | COLOUR_FLAG_THEME;
        gc.us = 200 | COLOUR_FLAG_THEME;
        assert_eq!(grid_string_cells_fg(&gc, &mut values), 1);
        assert_eq!(values[0], 39);
        assert_eq!(grid_string_cells_bg(&gc, &mut values), 1);
        assert_eq!(values[0], 49);
        assert_eq!(grid_string_cells_us(&gc, &mut values), 1);
        assert_eq!(values[0], 59);
        grid_destroy(gd);
    }

    /// A grid with one line for each entry of `lines` (the history first, then `sy` lines of the
    /// screen). A line has one cell for each byte of its text, and the flag WRAPPED if its entry
    /// is true.
    fn text_grid(sx: u32, sy: u32, lines: &[(&str, bool)]) -> Box<grid> {
        let mut gd = grid_create(sx, sy, 100);
        for _ in sy..lines.len() as u32 {
            grid_scroll_history(&mut gd, 8);
        }
        let mut gc = GRID_DEFAULT_CELL;
        for (y, &(text, wrapped)) in (0..).zip(lines) {
            for (x, ch) in (0..).zip(text.bytes()) {
                utf8_set(&mut gc.data, ch);
                grid_set_cell(&mut gd, x, y, &gc);
            }
            if wrapped {
                grid_get_line(&mut gd, y).flags |= grid_line_flag::WRAPPED;
            }
        }
        gd
    }

    /// The lines of the grid in order: the first byte of each cell in use (`_` for a line with no
    /// cell in use), and `w` if the line is WRAPPED.
    fn line_texts(gd: &mut grid) -> String {
        let mut out = Vec::new();
        for y in 0..gd.hsize + gd.sy {
            let used = grid_get_line(gd, y).cellused as u32;
            let mut text: String = (0..used)
                .map(|x| grid_get_cell(gd, x, y).data.data[0] as char)
                .collect();
            if text.is_empty() {
                text.push('_');
            }
            if grid_get_line(gd, y)
                .flags
                .intersects(grid_line_flag::WRAPPED)
            {
                text.push('w');
            }
            out.push(text);
        }
        out.join(" ")
    }

    /// A reflow joins the wrapped lines that fit, splits the lines that are too long, and moves the
    /// scroll position of the history with the lines.
    #[test]
    fn reflow_moves_the_scroll_position_with_the_lines() {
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
        let mut gd = text_grid(5, 4, &join);
        gd.hscrolled = 4;
        grid_reflow(&mut gd, 5);
        assert_eq!(line_texts(&mut gd), "abc d e f g h");
        assert_eq!((gd.hsize, gd.hscrolled), (2, 2));
        grid_destroy(gd);

        // The scroll position is inside the lines that are joined.
        let mut gd = text_grid(5, 4, &join);
        gd.hscrolled = 1;
        grid_reflow(&mut gd, 5);
        assert_eq!((gd.hsize, gd.hscrolled), (2, 0));
        grid_destroy(gd);

        // A long line is split above the scroll position, and the rest joins the next line.
        let mut gd = text_grid(
            8,
            3,
            &[("xy", false), ("abcdefg", true), ("h", false), ("i", false)],
        );
        gd.hscrolled = 1;
        grid_reflow(&mut gd, 3);
        assert_eq!(line_texts(&mut gd), "xy abcw defw gh i");
        assert_eq!((gd.hsize, gd.hscrolled), (2, 2));
        grid_destroy(gd);

        // The same below the scroll position.
        let mut gd = text_grid(
            8,
            3,
            &[("xy", false), ("abcdefg", true), ("h", false), ("i", false)],
        );
        gd.hscrolled = 0;
        grid_reflow(&mut gd, 3);
        assert_eq!((gd.hsize, gd.hscrolled), (2, 0));
        grid_destroy(gd);
    }

    /// Duplicating lines stops at the end of the destination or of the source, and the copy has
    /// the cells of the line.
    #[test]
    fn duplicate_lines_stops_at_the_end_of_either_grid() {
        let mut src = text_grid(
            5,
            4,
            &[("a", false), ("bb", true), ("ccc", false), ("d", false)],
        );
        let mut dst = text_grid(5, 2, &[("x", false), ("y", false)]);

        grid_duplicate_lines(&mut dst, 0, &src, 1, 4);
        assert_eq!(line_texts(&mut dst), "bbw ccc");
        grid_duplicate_lines(&mut dst, 1, &src, 3, 5);
        assert_eq!(line_texts(&mut dst), "bbw d");
        grid_duplicate_lines(&mut dst, 0, &src, 3, 2);
        assert_eq!(line_texts(&mut dst), "d d");
        assert_eq!(line_texts(&mut src), "a bbw ccc d");
        grid_destroy(dst);
        grid_destroy(src);
    }

    /// The text of line `py` of the grid from `grid_string_cells`. `last` keeps the state of the
    /// last cell between lines, as capture-pane does.
    fn string_cells(
        gd: &grid,
        py: u32,
        flags: grid_string_flags,
        last: &mut Option<grid_cell>,
        links: Option<HyperlinksId>,
    ) -> Vec<u8> {
        grid_string_cells(gd, 0, py, gd.sx, last, flags, links)
    }

    /// Set the cell at `px` to the default cell with the character `ch`, changed by `edit`.
    fn put(gd: &mut grid, px: u32, py: u32, ch: u8, edit: impl FnOnce(&mut grid_cell)) {
        let mut gc = GRID_DEFAULT_CELL;
        utf8_set(&mut gc.data, ch);
        edit(&mut gc);
        grid_set_cell(gd, px, py, &gc);
    }

    /// The text of a line has the codes for the changes between its cells: attributes, the
    /// colours of the foreground, the background and the underline, the reset, and shift out and
    /// in. The codes can be written as text, and the state of the last cell goes on to the next
    /// line.
    #[test]
    fn string_cells_write_the_codes_between_cells() {
        let mut gd = grid_create(12, 4, 0);
        let seq = grid_string_flags::GRID_STRING_WITH_SEQUENCES;
        let esc = seq | grid_string_flags::GRID_STRING_ESCAPE_SEQUENCES;
        let rgb = COLOUR_FLAG_RGB | 0x102030;

        put(&mut gd, 0, 0, b'a', |_| {});
        put(&mut gd, 1, 0, b'b', |gc| {
            gc.attr = grid_attr::GRID_ATTR_BRIGHT | grid_attr::GRID_ATTR_ITALICS;
            gc.fg = 1;
        });
        put(&mut gd, 2, 0, b'c', |gc| {
            gc.fg = 91;
            gc.bg = 92;
        });
        put(&mut gd, 3, 0, b'd', |gc| {
            gc.fg = 200 | COLOUR_FLAG_256;
            gc.bg = rgb;
        });
        put(&mut gd, 4, 0, b'e', |gc| {
            gc.fg = rgb;
            gc.bg = 3 | COLOUR_FLAG_256;
            gc.us = 33 | COLOUR_FLAG_256;
        });
        put(&mut gd, 5, 0, b'f', |gc| gc.us = rgb);
        put(&mut gd, 6, 0, b'g', |_| {});
        put(&mut gd, 7, 0, b'h', |gc| {
            gc.attr = grid_attr::GRID_ATTR_CHARSET;
        });
        put(&mut gd, 8, 0, b'i', |_| {});
        let mut last = None;
        let got = string_cells(&gd, 0, seq, &mut last, None);
        assert_eq!(
            got,
            b"a\x1b[1;3m\x1b[31mb\x1b[0m\x1b[91m\x1b[102mc\
              \x1b[38;5;200m\x1b[48;2;16;32;48md\
              \x1b[38;2;16;32;48m\x1b[48;5;3m\x1b[58;5;33me\
              \x1b[39m\x1b[49m\x1b[58;2;16;32;48mf\x1b[0mg\x0eh\x0fi"
        );

        // Without the flag there are no codes.
        let got = string_cells(&gd, 0, grid_string_flags::empty(), &mut last, None);
        assert_eq!(got, b"abcdefghi");

        // The codes as text, and a backslash that is doubled.
        put(&mut gd, 0, 1, b'x', |gc| {
            gc.attr = grid_attr::GRID_ATTR_BRIGHT;
        });
        put(&mut gd, 1, 1, b'\\', |gc| {
            gc.attr = grid_attr::GRID_ATTR_BRIGHT;
        });
        put(&mut gd, 2, 1, b'y', |_| {});
        let got = string_cells(&gd, 1, esc, &mut None, None);
        assert_eq!(got, b"\\033[1mx\\\\\\033[0my");

        // The state of the last cell goes on to the next call: a cell with the same
        // attributes as the last one has no code.
        put(&mut gd, 0, 2, b'p', |gc| {
            gc.attr = grid_attr::GRID_ATTR_BRIGHT;
        });
        let mut last = None;
        assert_eq!(string_cells(&gd, 2, seq, &mut last, None), b"\x1b[1mp");
        assert_eq!(string_cells(&gd, 2, seq, &mut last, None), b"p");
        grid_destroy(gd);
    }

    /// A tab is a tab character, the padding cells after a wide character are not in the text, the
    /// cells that are not in use are in the text only with the flag for empty cells, and the flag
    /// for trim cuts the spaces at the end.
    #[test]
    fn string_cells_end_where_the_flags_say() {
        let mut gd = grid_create(12, 2, 0);
        let none = grid_string_flags::empty();
        let mut last = None;

        let mut tab = GRID_DEFAULT_CELL;
        grid_set_tab(&mut tab, 4);
        grid_set_cell(&mut gd, 0, 0, &tab);
        for px in 1..4 {
            grid_set_padding(&mut gd, px, 0, 8);
        }
        put(&mut gd, 4, 0, b'q', |_| {});
        assert_eq!(string_cells(&gd, 0, none, &mut last, None), b"\tq");

        put(&mut gd, 0, 1, b'a', |_| {});
        put(&mut gd, 1, 1, b'b', |_| {});
        put(&mut gd, 2, 1, b' ', |_| {});
        put(&mut gd, 3, 1, b' ', |_| {});
        // The line grew to 6 cells when the cells were set: two are not in use.
        assert_eq!(grid_get_line(&mut gd, 1).cellsize, 6);
        let (used, empty) = (none, grid_string_flags::GRID_STRING_EMPTY_CELLS);
        let trim = grid_string_flags::GRID_STRING_TRIM_SPACES;
        assert_eq!(string_cells(&gd, 1, used, &mut last, None), b"ab  ");
        // With empty cells and no trim, the text has the full width.
        assert_eq!(
            string_cells(&gd, 1, empty, &mut last, None),
            b"ab          "
        );
        assert_eq!(string_cells(&gd, 1, empty | trim, &mut last, None), b"ab");
        assert_eq!(string_cells(&gd, 1, used | trim, &mut last, None), b"ab");
        // A line that is not in the grid has no text.
        assert_eq!(string_cells(&gd, 2, used, &mut last, None), b"");
        grid_destroy(gd);
    }

    /// A hyperlink is opened with its ID and URI before the cell that starts it, and closed before
    /// the cell with no link, or after the last cell, without the codes of that cell.
    #[test]
    fn string_cells_open_and_close_hyperlinks() {
        let mut gd = grid_create(12, 6, 0);
        let hl = hyperlinks_init();
        let links = Some(hl);
        let seq = grid_string_flags::GRID_STRING_WITH_SEQUENCES;
        let a = hyperlinks_put(hl, b"http://a", Some(b"idA"));
        let b = hyperlinks_put(hl, b"http://b", None);

        // The last cell starts the link: the line ends with the closing code only.
        put(&mut gd, 0, 0, b'x', |_| {});
        put(&mut gd, 1, 0, b'y', |gc| gc.link = a);
        let got = string_cells(&gd, 0, seq, &mut None, links);
        assert_eq!(got, b"x\x1b]8;id=idA;http://a\x1b\\y\x1b]8;;\x1b\\");

        // A link, another link with no ID, then a cell with no link: the link is closed
        // before it, and there is no code after the last cell.
        put(&mut gd, 0, 1, b'p', |gc| gc.link = a);
        put(&mut gd, 1, 1, b'q', |gc| gc.link = b);
        put(&mut gd, 2, 1, b'r', |_| {});
        let got = string_cells(&gd, 1, seq, &mut None, links);
        assert_eq!(
            got,
            b"\x1b]8;id=idA;http://a\x1b\\p\x1b]8;;http://b\x1b\\q\x1b]8;;\x1b\\r"
        );

        // The codes as text.
        let esc = seq | grid_string_flags::GRID_STRING_ESCAPE_SEQUENCES;
        let got = string_cells(&gd, 1, esc, &mut None, links);
        assert_eq!(
            got,
            b"\\033]8;id=idA;http://a\\033\\\\p\\033]8;;http://b\\033\\\\q\
              \\033]8;;\\033\\\\r"
        );

        // The links are not looked for in a screen that has no set of links.
        let got = string_cells(&gd, 1, seq, &mut None, None);
        assert_eq!(got, b"pqr");

        hyperlinks_free(hl);
        grid_destroy(gd);
    }
}
