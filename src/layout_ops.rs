// Copyright (c) 2009 Nicholas Marriott <nicholas.marriott@gmail.com>
// Copyright (c) 2016 Stephen Kent <smkent@smkent.net>
// Copyright (c) 2026 retmux authors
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
//! The operations of C `layout.c` that grow, shrink, split, spread and destroy the cells of a
//! layout tree. They work on the tree only. What they need to know about the window and the panes
//! is in a `LayoutEnv`, which the caller makes once, before it takes the tree.

use crate::*;

impl LayoutTree {
    /// Add `needed` to a cell, taken from the nearest cell after it that has room (or before it
    /// with `opposite`). Return the size that moved.
    pub fn resize_pane_grow(
        &mut self,
        lc: LayoutCellId,
        type_: layout_type,
        needed: c_int,
        opposite: bool,
        env: &LayoutEnv,
    ) -> c_int {
        let mut size: u32 = 0;

        // Growing. Always add to the current cell
        let lcadd = lc;

        // Look towards the tail for a suitable cell for reduction
        let mut lcremove = self.neighbour_dir(lc, true);
        while let Some(cell) = lcremove {
            size = self.resize_check(cell, type_, env);
            if size > 0 {
                break;
            }
            lcremove = self.neighbour_dir(cell, true);
        }

        // If none found, look towards the head
        if opposite && lcremove.is_none() {
            lcremove = self.neighbour_dir(lc, false);
            while let Some(cell) = lcremove {
                size = self.resize_check(cell, type_, env);
                if size > 0 {
                    break;
                }
                lcremove = self.neighbour_dir(cell, false);
            }
        }
        let Some(lcremove) = lcremove else {
            return 0;
        };

        // Change the cells
        if size > needed as u32 {
            size = needed as u32;
        }
        self.resize_adjust(lcadd, type_, size as c_int, env);
        self.resize_adjust(lcremove, type_, -(size as c_int), env);
        size as c_int
    }

    /// Take `-needed` from a cell, or from the nearest cell before it that has room, and give it
    /// to the cell after. Return the size that moved.
    pub fn resize_pane_shrink(
        &mut self,
        lc: LayoutCellId,
        type_: layout_type,
        needed: c_int,
        env: &LayoutEnv,
    ) -> c_int {
        let mut size: u32;

        // Shrinking. Find cell to remove from by walking towards head
        let mut cell = lc;
        let lcremove = loop {
            size = self.resize_check(cell, type_, env);
            if size != 0 {
                break Some(cell);
            }
            match self.neighbour_dir(cell, false) {
                Some(next) => cell = next,
                None => break None,
            }
        };
        let Some(lcremove) = lcremove else {
            return 0;
        };

        // And add onto the next cell (from the original cell)
        let Some(lcadd) = self.neighbour_dir(lc, true) else {
            return 0;
        };

        // Change the cells
        if size > (-needed) as u32 {
            size = (-needed) as u32;
        }
        self.resize_adjust(lcadd, type_, size as c_int, env);
        self.resize_adjust(lcremove, type_, -(size as c_int), env);
        size as c_int
    }

    /// Grow or shrink a cell by `change`, as far as the other cells allow (the loop of C
    /// `layout_resize_layout`). The caller fixes the offsets and the panes.
    pub fn resize_layout(
        &mut self,
        lc: LayoutCellId,
        type_: layout_type,
        change: c_int,
        opposite: bool,
        env: &LayoutEnv,
    ) {
        let mut needed = change;
        let mut size;

        // Grow or shrink the cell
        while needed != 0 {
            if change > 0 {
                size = self.resize_pane_grow(lc, type_, needed, opposite, env);
                needed -= size;
            } else {
                size = self.resize_pane_shrink(lc, type_, needed, env);
                needed += size;
            }

            if size == 0 {
                // no more change possible
                break;
            }
        }
    }

    /// Calculate the new pane size for resized parent.
    pub fn new_pane_size(
        &self,
        previous: u32,
        lc: LayoutCellId,
        type_: layout_type,
        size: u32,
        count_left: u32,
        size_left: u32,
        env: &LayoutEnv,
    ) -> u32 {
        // If this is the last cell, it can take all of the remaining size.
        if count_left == 1 {
            return size_left;
        }
        let Some(g) = self.get(lc).map(|lc| lc.g) else {
            return size_left;
        };

        // How much is available in this parent?
        let available: u32 = self.resize_check(lc, type_, env);

        // Work out the minimum size of this cell and the new size
        // proportionate to the previous size. The C sums are unsigned: cells that are smaller
        // than their borders make them wrap.
        let old = if type_ == layout_type::LAYOUT_LEFTRIGHT {
            g.sx
        } else {
            g.sy
        };
        let min = ((PANE_MINIMUM + 1) * (count_left - 1)).max(old.wrapping_sub(available));
        let new_size = old.wrapping_mul(size).checked_div(previous).unwrap_or(0);

        // Check against the maximum and minimum size.
        let max: u32 = size_left.wrapping_sub(min);
        new_size
            .min(max)
            .max(self.cell_minimum(lc, self.root(), type_, env))
    }

    /// Check if the cell and all its children can be resized to a specific size.
    pub fn set_size_check(
        &self,
        lc: LayoutCellId,
        type_: layout_type,
        size: c_int,
        env: &LayoutEnv,
    ) -> bool {
        let Some(cell) = self.get(lc) else {
            return false;
        };

        // Cells with no children must just be bigger than minimum
        if cell.type_ == layout_type::LAYOUT_WINDOWPANE {
            return size >= self.cell_minimum(lc, self.root(), type_, env) as i32;
        }
        let mut available = size as u32;

        // Count number of children
        let count: u32 = cell.cells.len() as u32;

        // Check new size will work for each child
        if cell.type_ == type_ {
            if available < (count * 2) - 1 {
                return false;
            }

            let previous = if type_ == layout_type::LAYOUT_LEFTRIGHT {
                cell.g.sx
            } else {
                cell.g.sy
            };

            for (idx, child) in (0_u32..).zip(&cell.cells) {
                let new_size = self.new_pane_size(
                    previous,
                    child.id,
                    type_,
                    size as u32,
                    count - idx,
                    available,
                    env,
                );
                if idx == count - 1 {
                    if new_size > available {
                        return false;
                    }
                    available -= new_size;
                } else {
                    if new_size + 1 > available {
                        return false;
                    }
                    available -= new_size + 1;
                }
                if !self.set_size_check(child.id, type_, new_size as i32, env) {
                    return false;
                }
            }
        } else {
            for child in &cell.cells {
                if self
                    .get(child.id)
                    .is_none_or(|c| c.type_ == layout_type::LAYOUT_WINDOWPANE)
                {
                    continue;
                }
                if !self.set_size_check(child.id, type_, size, env) {
                    return false;
                }
            }
        }

        true
    }

    /// Resize all child cells to fit within the current cell.
    pub fn resize_child_cells(&mut self, lc: LayoutCellId, env: &LayoutEnv) {
        let Some(cell) = self.get(lc) else {
            return;
        };
        if cell.type_ == layout_type::LAYOUT_WINDOWPANE {
            return;
        }
        // The cell itself does not change in the loops: only the cells below it.
        let (type_, g, n) = (cell.type_, cell.g, cell.cells.len());
        self.next_generation(lc);

        // What is the current size used?
        let mut count: u32 = 0;
        let mut previous: u32 = 0;
        for i in 0..n {
            let Some(child) = self.child_at(lc, i) else {
                break;
            };
            if !self.takes_part(child) {
                continue;
            }
            count += 1;
            let Some(child) = self.get(child) else {
                continue;
            };
            if type_ == layout_type::LAYOUT_LEFTRIGHT {
                previous += child.g.sx;
            } else if type_ == layout_type::LAYOUT_TOPBOTTOM {
                previous += child.g.sy;
            }
        }
        if count == 0 {
            return;
        }
        previous = previous.wrapping_add(count - 1);

        // And how much is available?
        let mut available: u32 = 0;
        if type_ == layout_type::LAYOUT_LEFTRIGHT {
            available = g.sx;
        } else if type_ == layout_type::LAYOUT_TOPBOTTOM {
            available = g.sy;
        }

        // Resize children into the new size.
        let mut idx: u32 = 0;
        for i in 0..n {
            let Some(child) = self.child_at(lc, i) else {
                break;
            };
            if !self.takes_part(child) {
                continue;
            }
            if type_ == layout_type::LAYOUT_TOPBOTTOM {
                if let Some(c) = self.get_mut(child) {
                    c.g.sx = g.sx;
                    c.g.xoff = g.xoff;
                }
            } else {
                let sx =
                    self.new_pane_size(previous, child, type_, g.sx, count - idx, available, env);
                if let Some(c) = self.get_mut(child) {
                    c.g.sx = sx;
                    available = available.wrapping_sub(c.g.sx + 1); // unused after the last child
                }
            }
            if type_ == layout_type::LAYOUT_LEFTRIGHT {
                if let Some(c) = self.get_mut(child) {
                    c.g.sy = g.sy;
                    c.g.yoff = g.yoff;
                }
            } else {
                let sy =
                    self.new_pane_size(previous, child, type_, g.sy, count - idx, available, env);
                if let Some(c) = self.get_mut(child) {
                    c.g.sy = sy;
                    available = available.wrapping_sub(c.g.sy + 1);
                }
            }
            self.resize_child_cells(child, env);
            idx += 1;
        }
    }

    /// Replace the cell with a new node of the type and insert the cell into it. Used when
    /// creating new cells needs a different layout type, or when the root layout is a window
    /// pane. Return the new node.
    pub fn replace_with_node(&mut self, lc: LayoutCellId, type_: layout_type) -> LayoutCellId {
        let (parent, g) = self
            .get(lc)
            .map_or((None, layout_geometry_init()), |c| (c.parent, c.g));
        let lcparent = self.create(parent);
        // A new cell has no pane, so there is no pane to take its cell from.
        self.make_node(lcparent, type_);
        self.set_size(lcparent, g.sx, g.sy, g.xoff, g.yoff);
        match parent {
            None => self.set_root(Some(lcparent)),
            Some(parent) => self.replace_in(parent, lc, lcparent),
        }

        // Insert the old cell.
        if let Some(parent) = parent {
            self.next_generation(parent);
        }
        self.forget_saved(lc);
        self.set_parent(lc, Some(lcparent));
        self.insert_head(lcparent, lc);

        lcparent
    }

    /// Check if there is enough space for two new panes. `env` is the one of the pane that is
    /// split: the size of its scrollbar.
    pub fn split_check_space(&self, lc: LayoutCellId, type_: layout_type, env: &LayoutEnv) -> bool {
        let Some(cell) = self.get(lc) else {
            return false;
        };
        let (sx, sy) = (cell.g.sx, cell.g.sy);

        if cell.flags & LAYOUT_CELL_FLOATING != 0 {
            fatalx("floating cells cannot be split");
        }

        let borders = self.separate_borders(self.root(), lc, type_, env);
        // With separate borders: two panes, the line between them, one more border and the
        // borders of the cell.
        let separate = (PANE_MINIMUM * 2 + 2).wrapping_add(borders);

        match type_ {
            layout_type::LAYOUT_LEFTRIGHT => {
                let scrollbar = env.sb_width.wrapping_add(env.sb_pad);
                let minimum = if borders != 0 {
                    if env.sb_always {
                        separate.wrapping_add(scrollbar.wrapping_mul(2))
                    } else {
                        separate
                    }
                } else if env.sb_always {
                    (PANE_MINIMUM * 2).wrapping_add(scrollbar)
                } else {
                    PANE_MINIMUM * 2 + 1
                };
                sx >= minimum
            }
            layout_type::LAYOUT_TOPBOTTOM => {
                let minimum = if borders != 0 {
                    separate
                } else if self.add_horizontal_border(self.root(), lc, env.status) {
                    PANE_MINIMUM * 2 + 2
                } else {
                    PANE_MINIMUM * 2 + 1
                };
                sy >= minimum
            }
            _ => fatalx("bad layout type"),
        }
    }

    /// Calculate the new cell sizes when splitting a cell of the type. size is the target size or
    /// -1 for a middle split. Return the size of the top/left cell, the size of the bottom/right
    /// cell and the size that is split.
    pub fn split_sizes(
        &self,
        lc: LayoutCellId,
        size: i32,
        before: bool,
        type_: layout_type,
        env: &LayoutEnv,
    ) -> (u32, u32, u32) {
        let ss = self.get(lc).map_or(0, |cell| {
            if type_ == layout_type::LAYOUT_LEFTRIGHT {
                cell.g.sx
            } else {
                cell.g.sy
            }
        });

        // A size larger than the cell wraps and is cut to the cell below, as in C.
        let mut s2 = if size < 0 {
            ss.div_ceil(2).saturating_sub(1)
        } else if before {
            ss.wrapping_sub(size as u32).wrapping_sub(1)
        } else {
            size as u32
        };
        let (mut min1, mut min2) = (PANE_MINIMUM, PANE_MINIMUM);
        let borders = self.separate_borders(self.root(), lc, type_, env);
        if borders != 0 {
            if type_ == layout_type::LAYOUT_LEFTRIGHT && env.sb_always {
                let room = env.scrollbar_room(self.get(lc).and_then(|c| c.wp));
                min1 = min1.wrapping_add(room);
                min2 = min2.wrapping_add(room);
            }
            // The size of -l is the size inside the borders.
            min1 = min1.wrapping_add(1);
            min2 = min2.wrapping_add(borders);
            if size >= 0 && before {
                s2 = ss.wrapping_sub(size as u32).wrapping_sub(2);
            } else if size >= 0 {
                s2 = (size as u32).wrapping_add(borders);
            }
        }
        if s2 < min2 {
            s2 = min2;
        } else if let Some(max) = ss.checked_sub(min1.wrapping_add(1)) {
            s2 = s2.min(max);
        }
        let s1 = ss.saturating_sub(1).saturating_sub(s2);

        (s1, s2, ss)
    }

    /// Split a cell into two (C `layout_split_pane`). `wp` is the pane of the cell. `size` is a
    /// hint, or -1 for default half/half split. `env` is the one of the window, `split_env` the
    /// one of the pane. Return the new cell, or none if there is not enough space. The caller must
    /// give the new cell a pane (`layout_assign_pane`) before much else happens, and with no
    /// `SPAWN_FULLSIZE` set the cell of `wp` as its leaf again.
    pub fn split_pane(
        &mut self,
        lc: LayoutCellId,
        type_: layout_type,
        size: i32,
        flags: spawn_flags,
        env: &LayoutEnv,
        split_env: &LayoutEnv,
    ) -> Option<LayoutCellId> {
        let mut resize_first: u32 = 0;
        let full_size = flags.intersects(SPAWN_FULLSIZE);
        let before = flags.intersects(SPAWN_BEFORE);

        // Copy the old cell size
        let cell = self.get(lc)?;
        let (sx, sy) = (cell.g.sx, cell.g.sy);
        let (xoff, yoff) = (cell.g.xoff, cell.g.yoff);

        // Check there is enough space for the two new panes
        if !self.split_check_space(lc, type_, split_env) {
            return None;
        }

        // Calculate new cell sizes. size is the target size or -1 for middle
        // split, size1 is the size of the top/left and size2 the bottom/right.
        let (size1, size2, saved_size) = self.split_sizes(lc, size, before, type_, env);

        // Which size are we using?
        let new_size = if before { size2 } else { size1 };

        // Confirm there is enough space for full size pane.
        if full_size && !self.set_size_check(lc, type_, new_size as i32, env) {
            return None;
        }

        let cell = self.get(lc)?;
        let (parent, cell_type) = (cell.parent, cell.type_);
        let parent_type = parent.and_then(|p| self.get(p)).map(|p| p.type_);
        let lcnew: LayoutCellId;

        if let (Some(lcparent), Some(parent_type)) = (parent, parent_type)
            && parent_type == type_
        {
            // If the parent exists and is of the same type as the split,
            // create a new cell and insert it after this one.
            lcnew = self.create(Some(lcparent));
            if before {
                self.insert_before(lc, lcnew);
            } else {
                self.insert_after(lcparent, lc, lcnew);
            }
        } else if full_size && parent.is_none() && cell_type == type_ {
            // If the new full size pane is the same type as the root
            // split, insert the new pane under the existing root cell
            // instead of creating a new root cell. The existing layout
            // must be resized before inserting the new cell.
            if cell_type == layout_type::LAYOUT_LEFTRIGHT {
                if let Some(c) = self.get_mut(lc) {
                    c.g.sx = new_size;
                }
                self.resize_child_cells(lc, env);
                if let Some(c) = self.get_mut(lc) {
                    c.g.sx = saved_size;
                }
            } else if cell_type == layout_type::LAYOUT_TOPBOTTOM {
                if let Some(c) = self.get_mut(lc) {
                    c.g.sy = new_size;
                }
                self.resize_child_cells(lc, env);
                if let Some(c) = self.get_mut(lc) {
                    c.g.sy = saved_size;
                }
            }
            resize_first = 1;

            // Create the new cell.
            lcnew = self.create(Some(lc));
            let size = saved_size - 1 - new_size;
            if cell_type == layout_type::LAYOUT_LEFTRIGHT {
                self.set_size(lcnew, size, sy, 0, 0);
            } else if cell_type == layout_type::LAYOUT_TOPBOTTOM {
                self.set_size(lcnew, sx, size, 0, 0);
            }
            if before {
                self.insert_head(lc, lcnew);
            } else {
                self.insert_tail(lc, lcnew);
            }
        } else {
            // Otherwise create a new parent and insert it.

            // Create and insert the replacement parent.
            let lcparent = self.replace_with_node(lc, type_);

            // Create the new child cell.
            lcnew = self.create(Some(lcparent));
            if before {
                self.insert_head(lcparent, lcnew);
            } else {
                self.insert_tail(lcparent, lcnew);
            }
        }

        let (lc1, lc2) = if before { (lcnew, lc) } else { (lc, lcnew) };

        // Set new cell sizes. size1 is the size of the top/left and size2 the
        // bottom/right.
        if resize_first == 0 && type_ == layout_type::LAYOUT_LEFTRIGHT {
            self.set_size(lc1, size1, sy, xoff, yoff);
            let sx1 = self.get(lc1).map_or(0, |c| c.g.sx);
            self.set_size(lc2, size2, sy, xoff + sx1 as i32 + 1, yoff);
        } else if resize_first == 0 && type_ == layout_type::LAYOUT_TOPBOTTOM {
            self.set_size(lc1, sx, size1, xoff, yoff);
            let sy1 = self.get(lc1).map_or(0, |c| c.g.sy);
            self.set_size(lc2, sx, size2, xoff, yoff + sy1 as i32 + 1);
        }

        if full_size {
            if resize_first == 0 {
                self.resize_child_cells(lc, env);
            }
            self.fix_offsets();
        }

        Some(lcnew)
    }

    /// The generation of a cell.
    fn generation_of(&self, id: LayoutCellId) -> u32 {
        self.get(id).map_or(0, |c| c.generation)
    }

    /// Save the tiled geometry of a cell and give its space to the nearest neighbour. Return
    /// false for a floating cell.
    pub fn remove_cell_tile(&mut self, lc: LayoutCellId, env: &LayoutEnv) -> bool {
        let Some(cell) = self.get(lc) else {
            return false;
        };
        if cell.flags & LAYOUT_CELL_FLOATING != 0 {
            return false;
        }
        let (g, parent, generation) = (cell.g, cell.parent, cell.generation);
        let previous = parent.map(|p| self.generation_of(p));
        if let Some(c) = self.get_mut(lc) {
            c.saved.g = g;
            if let Some(previous) = previous {
                c.saved.previous = previous;
            }
        }

        match self.neighbour(lc) {
            None => {
                if let Some(parent) = parent {
                    self.remove_cell_tile(parent, env);
                }
            }
            Some(lcneighbour) => {
                let type_ = parent.and_then(|p| self.get(p)).map(|p| p.type_);
                if let Some(type_) = type_ {
                    // Adding the size of the layout cell plus its border to the neighbour.
                    let change = if type_ == layout_type::LAYOUT_TOPBOTTOM {
                        g.sy as i32 + 1
                    } else {
                        g.sx as i32 + 1
                    };
                    self.resize_adjust(lcneighbour, type_, change, env);
                }
            }
        }

        // Zeroing out the cell geometry until the cell is retiled unless this is the top level
        // node.
        if let Some(parent) = parent {
            self.set_size(lc, 0, 0, 0, 0);
            let parent_generation = self.generation_of(parent);
            if let Some(c) = self.get_mut(lc) {
                c.generation = generation;
                c.saved.generation = parent_generation;
            }
        }
        true
    }

    /// Grow a tiled cell by `needed`, taking from its siblings and those of its parents before the
    /// root grows. Return true if the root grew.
    fn grow_cell(
        &mut self,
        lc: LayoutCellId,
        type_: layout_type,
        mut needed: u32,
        env: &LayoutEnv,
    ) -> bool {
        let mut grew = false;
        while needed != 0 {
            let Some(parent) = self.get(lc).and_then(|c| c.parent) else {
                self.resize_adjust(lc, type_, needed as i32, env);
                return true;
            };
            if self.get(parent).is_some_and(|p| p.type_ == type_) {
                let change = self.resize_pane_grow(lc, type_, needed as i32, true, env);
                if change != 0 {
                    needed = needed.saturating_sub(change as u32);
                    continue;
                }
            }
            let before = self.size_of(lc, type_);
            grew |= self.grow_cell(parent, type_, needed, env);
            needed = needed.saturating_sub(self.size_of(lc, type_).saturating_sub(before));
        }
        grew
    }

    /// Put a cell back into the tiled layout: at its saved place if nothing changed, else by
    /// taking half the space from its nearest neighbour, which grows first if it is too small.
    /// `wsize` is the size of the window. `scrollbar` gives the width and the padding of the
    /// scrollbar of a pane. Return true if the root grew.
    pub fn insert_cell_tile(
        &mut self,
        lc: LayoutCellId,
        env: &LayoutEnv,
        wsize: (u32, u32),
        scrollbar: &dyn Fn(PaneId) -> (u32, u32),
    ) -> bool {
        let Some(cell) = self.get(lc) else {
            return false;
        };
        if cell.is_tiled() {
            return false;
        }

        let (parent, generation, saved) = (cell.parent, cell.generation, cell.saved);
        let Some(lcparent) = parent else {
            // Only pane in the layout.
            self.set_floating(lc, false);
            self.set_size(lc, wsize.0, wsize.1, 0, 0);
            self.forget_saved(lc);
            return false;
        };

        let Some(type_) = self.get(lcparent).map(|p| p.type_) else {
            return false;
        };
        let mut changed =
            saved.g.sx == u32::MAX || saved.generation != self.generation_of(lcparent);
        let mut grew = false;
        if let Some(lcneighbour) = self.neighbour(lc) {
            // If the neighbour is a node, a tiled child in the subtree of the neighbour is needed
            // to check for space.
            let Some(lctiled) = self.first_tiled(lcneighbour) else {
                return false;
            };
            let (sb_width, sb_pad) = self.get(lctiled).and_then(|c| c.wp).map_or(
                (
                    PANE_SCROLLBARS_DEFAULT_WIDTH as u32,
                    PANE_SCROLLBARS_DEFAULT_PADDING as u32,
                ),
                scrollbar,
            );
            let split_env = LayoutEnv {
                sb_width,
                sb_pad,
                ..env.clone()
            };
            while !env.separate && !self.split_check_space(lcneighbour, type_, &split_env) {
                grew |= self.grow_cell(lcneighbour, type_, 1, env);
            }
            let mut size = if type_ == layout_type::LAYOUT_LEFTRIGHT {
                saved.g.sx
            } else {
                saved.g.sy
            };
            let minimum = self.pane_minimum(lc, self.root(), type_, env);
            let mut available = self.resize_check(lcneighbour, type_, env);
            if env.separate {
                // Fit both panes with their borders and scrollbars.
                if changed {
                    size = self.size_of(lcneighbour, type_) / 2;
                }
                if size < available {
                    available = size + 1;
                }
                self.resize_adjust(lcneighbour, type_, (available as i32).wrapping_neg(), env);
            } else if changed || size < minimum || size >= available {
                let (size1, size2, _) = self.split_sizes(lcneighbour, -1, false, type_, env);
                size = size1;
                self.resize_set_size(lcneighbour, type_, size2, env);
                changed = true;
            } else {
                self.resize_adjust(lcneighbour, type_, (size as i32 + 1).wrapping_neg(), env);
            }
            let g = self.get(lcparent).map_or(layout_geometry_init(), |p| p.g);
            if type_ == layout_type::LAYOUT_LEFTRIGHT {
                self.set_size(lc, size, g.sy, 0, 0);
            } else {
                self.set_size(lc, g.sx, size, 0, 0);
            }
        } else {
            // This will become the only visible cell in the parent. Tile the parent, then take its
            // size.
            grew |= self.insert_cell_tile(lcparent, env, wsize, scrollbar);
            let g = self.get(lcparent).map_or(layout_geometry_init(), |p| p.g);
            self.set_size(lc, g.sx, g.sy, 0, 0);
        }
        self.set_floating(lc, false);

        if changed {
            self.next_generation(lcparent);
        } else {
            // The split of a node that has its old size again did not change.
            let same = self.get(lc).is_some_and(|c| {
                (c.type_ == layout_type::LAYOUT_LEFTRIGHT && c.g.sx == saved.g.sx)
                    || (c.type_ == layout_type::LAYOUT_TOPBOTTOM && c.g.sy == saved.g.sy)
            });
            if same && let Some(c) = self.get_mut(lc) {
                c.generation = generation;
            }
            if let Some(p) = self.get_mut(lcparent) {
                p.generation = saved.previous;
            }
        }
        self.forget_saved(lc);
        grew
    }

    /// Destroy a cell and redistribute the space (C `layout_destroy_cell`). `root` is the root of
    /// the layout that the cell is in: it changes if the cell was the root, or if its parent had
    /// no other cell. It can be another cell than the root of the tree, for a layout that is not
    /// made yet. The panes of the leaf cells that are freed go in `panes`: the caller unlinks
    /// their cell.
    pub fn destroy_cell(
        &mut self,
        lc: LayoutCellId,
        root: &mut Option<LayoutCellId>,
        env: &LayoutEnv,
        panes: &mut Vec<PaneId>,
    ) {
        let Some(cell) = self.get(lc) else {
            return;
        };
        let (lcparent, tiled) = (cell.parent, cell.is_tiled());

        // If no parent, this is the last pane in a window.
        let Some(lcparent) = lcparent else {
            if *root == Some(lc) {
                *root = None;
            }
            self.free_cell(lc, false, panes);
            return;
        };

        if tiled || self.has_tiled_child(lc) {
            self.next_generation(lcparent);
        }
        if !tiled {
            self.remove_from(lcparent, lc);
            self.free_cell(lc, false, panes);
        } else {
            let lcother = self.neighbour(lc);
            if let Some(lcother) = lcother {
                let g = self.get(lc).map_or(layout_geometry_init(), |c| c.g);
                let parent_type = self
                    .get(lcparent)
                    .map_or(layout_type::LAYOUT_LEFTRIGHT, |p| p.type_);
                let change = if parent_type == layout_type::LAYOUT_LEFTRIGHT {
                    g.sx as i32 + 1
                } else {
                    g.sy as i32 + 1
                };
                self.resize_adjust(lcother, parent_type, change, env);
            } else {
                self.remove_cell_tile(lcparent, env);
            }

            // Remove this from the parent's list
            self.remove_from(lcparent, lc);
            self.free_cell(lc, false, panes);
        }

        // If the parent now has one cell, remove the parent from the tree and
        // replace it by that cell
        let Some(parent) = self.get(lcparent) else {
            return;
        };
        let (first, only) = (parent.cells.first().map(|i| i.id), parent.cells.len() == 1);
        let grandparent = parent.parent;
        if let Some(lc) = first
            && only
        {
            self.remove_from(lcparent, lc);

            self.forget_saved(lc);
            self.set_parent(lc, grandparent);
            match grandparent {
                None => {
                    if self.is_tiled(lc)
                        && let Some(c) = self.get_mut(lc)
                    {
                        c.g.xoff = 0;
                        c.g.yoff = 0;
                    }
                    *root = Some(lc);
                }
                Some(grandparent) => self.replace_in(grandparent, lcparent, lc),
            }

            self.free_cell(lcparent, false, panes);
        }
    }

    /// The smallest size of a cell that is spread; from top to bottom it counts the status line.
    fn spread_minimum(&self, lc: LayoutCellId, type_: layout_type, env: &LayoutEnv) -> u32 {
        if env.separate {
            return self.tree_minimum(lc, self.root(), type_, env);
        }
        if type_ == layout_type::LAYOUT_LEFTRIGHT {
            return PANE_MINIMUM;
        }
        self.pane_minimum(lc, self.root(), type_, env)
    }

    /// Spread cells evenly within a parent cell. Return true if a cell changed its size.
    pub fn spread_cell(&mut self, parent: LayoutCellId, env: &LayoutEnv) -> bool {
        let Some(cell) = self.get(parent) else {
            return false;
        };
        let (type_, g) = (cell.type_, cell.g);
        let cells: Vec<LayoutCellId> = cell
            .cells
            .iter()
            .map(|child| child.id)
            .filter(|&child| self.takes_part(child))
            .collect();
        let number = cells.len() as u32;
        if number <= 1 {
            return false;
        }

        let size = match type_ {
            layout_type::LAYOUT_LEFTRIGHT => g.sx,
            layout_type::LAYOUT_TOPBOTTOM => g.sy,
            _ => return false,
        };
        if size < number - 1 {
            return false;
        }

        // Keep every cell at its smallest size, then share the space that is left.
        let available = size - (number - 1);
        let total: u32 = cells
            .iter()
            .map(|&lc| self.spread_minimum(lc, type_, env))
            .fold(0, u32::wrapping_add);
        if available < total {
            return false;
        }
        let extra = (available - total) / number;
        let mut remainder = (available - total) % number;

        let mut changed = false;
        for lc in cells {
            let minimum = self.spread_minimum(lc, type_, env);
            let Some(lcg) = self.get(lc).map(|c| c.g) else {
                continue;
            };
            let mut this = minimum + extra;
            if remainder > 0 {
                this += 1;
                remainder -= 1;
            }
            let old = if type_ == layout_type::LAYOUT_LEFTRIGHT {
                lcg.sx
            } else {
                lcg.sy
            };
            let change = this.wrapping_sub(old) as i32;
            if change != 0 {
                self.resize_adjust(lc, type_, change, env);
                changed = true;
            }
        }

        changed
    }

    /// Make a floating cell with a geometry, the next cell after `lc` (the cell of a pane, or the
    /// root). A new root is made if `lc` has no parent. Return the new cell.
    pub fn floating_cell(&mut self, lc: LayoutCellId, g: layout_geometry) -> Option<LayoutCellId> {
        let parent = self.get(lc)?.parent;
        let lcparent = match parent {
            Some(parent) => parent,
            // Adding a pane to a root that isn't a node. Must create and insert a new root.
            None => self.replace_with_node(lc, layout_type::LAYOUT_TOPBOTTOM),
        };

        let lcnew = self.create(Some(lcparent));
        self.insert_after(lcparent, lc, lcnew);
        if let Some(cell) = self.get_mut(lcnew) {
            cell.flags |= LAYOUT_CELL_FLOATING;
        }
        self.set_size(lcnew, g.sx, g.sy, g.xoff, g.yoff);
        Some(lcnew)
    }
}

/// Work out the geometry of a new floating cell that splits the floating cell with the geometry
/// `old`: next to it, before it with `SPAWN_BEFORE`, to the right (or before) with
/// `SPAWN_HORIZONTAL`, as large as the window with `SPAWN_FULLSIZE`. The cell is moved inside the
/// window first. If the new cell would not fit, the space is shared by both cells. The offsets are
/// the start of the pane contents, so the borders are taken from the space. The sums are done in
/// 64 bits and cut to the width of the C `int` (what C gets for the wrap of unsigned numbers).
/// `wsx` and `wsy` are the size of the window, and `bordered` is true if the pane has border
/// lines. Return the geometry of the old cell and of the new cell, or the text of the error.
pub fn split_floating_geometry(
    mut old: layout_geometry,
    wsx: u32,
    wsy: u32,
    bordered: bool,
    flags: spawn_flags,
) -> Result<(layout_geometry, layout_geometry), &'static str> {
    // The unsigned size as C reads it, an int.
    fn int(v: u32) -> i64 {
        v as i32 as i64
    }

    let tborder: i64 = 1;
    let bborder = wsy as i32 as i64 - 1;
    let lborder: i64 = 3;
    let rborder = wsx as i32 as i64 - 3;
    let border = i64::from(bordered);
    let horizontal = flags.intersects(spawn_flags::SPAWN_HORIZONTAL);
    let before = flags.intersects(SPAWN_BEFORE);

    // First, move the target cell in-bounds.
    if lborder > old.xoff as i64 - border {
        old.xoff = (lborder + border) as i32;
    }
    if rborder < old.xoff as i64 + int(old.sx) + border {
        old.xoff = (rborder - int(old.sx) - border) as i32;
    }
    if tborder > old.yoff as i64 - border {
        old.yoff = (tborder + border) as i32;
    }
    if bborder < old.yoff as i64 + int(old.sy) + border {
        old.yoff = (bborder - int(old.sy) - border) as i32;
    }

    // Move the new cell to its ideal position.
    let mut new = old;
    if horizontal {
        let step = old.sx as i64 + 2 * border;
        new.xoff = (new.xoff as i64 + if before { -step } else { step }) as i32;
    } else {
        let step = old.sy as i64 + 2 * border;
        new.yoff = (new.yoff as i64 + if before { -step } else { step }) as i32;
    }

    // The position of the new cell is checked to see if it is in bounds. If it is not, the
    // available space is split and given equally to both cells. Only one border is checked
    // because the target cell is in bounds already. One is added to the space in case it is
    // odd; if the space was even, the cell that is last in the window is one smaller.
    if lborder > new.xoff as i64 - border {
        let space = (old.xoff as i64 + old.sx as i64 - lborder - 3 * border + 1) as i32 as i64;
        let size = space / 2;
        new.sx = size as u32;
        old.sx = size as u32;
        new.xoff = (lborder + border) as i32;
        old.xoff = (new.xoff as i64 + new.sx as i64 + 2 * border) as i32;
        if space % 2 == 0 {
            old.sx = old.sx.wrapping_sub(1);
        }
    } else if rborder < new.xoff as i64 + int(new.sx) + border {
        let space = (rborder - old.xoff as i64 - 3 * border + 1) as i32 as i64;
        let size = space / 2;
        new.sx = size as u32;
        old.sx = size as u32;
        new.xoff = (old.xoff as i64 + old.sx as i64 + 2 * border) as i32;
        if space % 2 == 0 {
            new.sx = new.sx.wrapping_sub(1);
        }
    } else if tborder > new.yoff as i64 - border {
        let space = (old.sy as i64 + old.yoff as i64 - tborder - 3 * border + 1) as i32 as i64;
        let size = space / 2;
        new.sy = size as u32;
        old.sy = size as u32;
        new.yoff = (tborder + border) as i32;
        old.yoff = (new.yoff as i64 + new.sy as i64 + 2 * border) as i32;
        if space % 2 == 0 {
            old.sy = old.sy.wrapping_sub(1);
        }
    } else if bborder < new.yoff as i64 + int(new.sy) + border {
        let space = (bborder - old.yoff as i64 - 3 * border + 1) as i32 as i64;
        let size = space / 2;
        new.sy = size as u32;
        old.sy = size as u32;
        new.yoff = (old.yoff as i64 + old.sy as i64 + 2 * border) as i32;
        if space % 2 == 0 {
            new.sy = new.sy.wrapping_sub(1);
        }
    }

    // Expand the cell to occupy the whole available space where it was spawned.
    if flags.intersects(SPAWN_FULLSIZE) {
        if horizontal {
            new.yoff = (tborder + border) as i32;
            new.sy = (bborder - tborder - 2 * border) as u32;
            if before {
                new.xoff = (lborder + border) as i32;
                new.sx = (old.xoff as i64 - new.xoff as i64 - 2 * border) as u32;
            } else {
                new.sx = (rborder - new.xoff as i64 - border) as u32;
            }
        } else {
            new.xoff = (lborder + border) as i32;
            new.sx = (rborder - lborder - 2 * border) as u32;
            if before {
                new.yoff = (tborder + border) as i32;
                new.sy = (old.yoff as i64 - new.yoff as i64 - 2 * border) as u32;
            } else {
                new.sy = (bborder - new.yoff as i64 - border) as u32;
            }
        }
    }

    // A size can be negative here (C compares it unsigned, so it passes as a very large one).
    if [new.sx, new.sy, old.sx, old.sy]
        .iter()
        .any(|&size| (size as i32) < PANE_MINIMUM as i32)
    {
        return Err("no space for a new pane");
    }
    Ok((old, new))
}

/// What the code that reads the size and the position of a new cell asks of the arguments of a
/// command (a size can be a percentage).
pub trait LayoutArgs {
    /// Is the flag given?
    fn has(&self, flag: u8) -> bool;
    /// The value of a flag as a number from `min` to `max`, or as a percentage of `curval`. The
    /// error is the text of the message.
    fn percentage(&mut self, flag: u8, min: i64, max: i64, curval: i64) -> Result<i64, String>;
    /// The value of a flag as a number from `min` to `max`.
    fn number(&mut self, flag: u8, min: i64, max: i64) -> Result<i64, String>;
}

/// The size of the new cell of a tiled split from the arguments (-l and -p), or -1 for none.
/// `curval` is the size that a percentage is a part of.
pub fn tiled_size(args: &mut dyn LayoutArgs, curval: u32) -> Result<i32, String> {
    let mut size: i32 = -1;
    if args.has(b'l') {
        size = args
            .percentage(b'l', 0, i32::MAX as i64, curval as i64)
            .map_err(|e| format!("invalid tiled geometry {e}"))? as i32;
    } else if args.has(b'p') {
        size = args
            .number(b'p', 0, 100)
            .map_err(|e| format!("invalid tiled geometry {e}"))? as i32;
        size = (curval as i64 * size as i64 / 100) as i32;
    }
    Ok(size)
}

/// What the code that reads the geometry of a floating cell needs to know about the window, and
/// changes: the position of the last new pane.
pub struct FloatingWindow {
    pub sx: u32,
    pub sy: u32,
    pub last_new_pane_x: u32,
    pub last_new_pane_y: u32,
    pub has_floating_panes: bool,
}

/// Work out the size and the position of a floating cell from the arguments (-x -y -X -Y). A size
/// or position that is `u32::MAX` / `i32::MAX` in `lg` is not set (the size is half the window
/// width and a quarter of the height, the position steps right and down from the last new
/// pane); a value that is set is the default for an argument that is not given. `bordered` is
/// true if the pane has border lines. `lg` changes only when the result is right. Return the text
/// of the error if an argument is not valid.
pub fn floating_args_parse(
    args: &mut dyn LayoutArgs,
    bordered: bool,
    w: &mut FloatingWindow,
    lg: &mut layout_geometry,
) -> Result<(), String> {
    // A pane of no cells would stop the server when it gets output (C allows 0 here), so the
    // size is at least PANE_MINIMUM, as for a tiled pane or a mouse resize.
    let mut sx = if lg.sx == u32::MAX {
        (w.sx / 2).max(PANE_MINIMUM) as i32
    } else {
        i32::try_from(lg.sx).unwrap_or(i32::MAX)
    };
    let mut sy = if lg.sy == u32::MAX {
        (w.sy / 4).max(PANE_MINIMUM) as i32
    } else {
        i32::try_from(lg.sy).unwrap_or(i32::MAX)
    };
    let mut ox = lg.xoff;
    let mut oy = lg.yoff;
    let position = |e: String| format!("position {e}");

    // The results are at most PANE_MAXIMUM, so they fit an int. The size given is the size
    // with the border, which is outside the cell: the invalid sizes are refused below.
    if args.has(b'x') {
        sx = args
            .percentage(b'x', 0, PANE_MAXIMUM as i64, w.sx as i64)
            .map_err(position)? as i32;
        if bordered {
            sx -= 2;
        }
    }
    if args.has(b'y') {
        sy = args
            .percentage(b'y', 0, PANE_MAXIMUM as i64, w.sy as i64)
            .map_err(position)? as i32;
        if bordered {
            sy -= 2;
        }
    }
    if args.has(b'X') {
        ox = args
            .percentage(b'X', -(sx as i64), w.sx as i64, w.sx as i64)
            .map_err(position)? as i32;
    }
    if args.has(b'Y') {
        oy = args
            .percentage(b'Y', -(sy as i64), w.sy as i64, w.sy as i64)
            .map_err(position)? as i32;
    }

    // A position that is not given is a step right and down from the last new pane, which
    // starts again when there is no floating pane or when the step would put any part of the
    // new pane outside the window.
    if !w.has_floating_panes {
        w.last_new_pane_x = 0;
        w.last_new_pane_y = 0;
    }
    if ox == i32::MAX {
        if w.last_new_pane_x == 0 {
            ox = 4;
        } else {
            let pad = i32::from(bordered);
            ox = w.last_new_pane_x as i32 + 4;
            if ox.wrapping_add(sx).wrapping_add(pad) > w.sx as i32 {
                ox = 4;
            }
        }
        w.last_new_pane_x = ox as u32;
    } else if args.has(b'X') && bordered {
        // The position given is the position of the border.
        ox = ox.saturating_add(1);
    }
    if oy == i32::MAX {
        if w.last_new_pane_y == 0 {
            oy = 2;
        } else {
            let pad = i32::from(bordered);
            oy = w.last_new_pane_y as i32 + 2;
            if oy.wrapping_add(sy).wrapping_add(pad) > w.sy as i32 {
                oy = 2;
            }
        }
        w.last_new_pane_y = oy as u32;
    } else if args.has(b'Y') && bordered {
        oy = oy.saturating_add(1);
    }

    if !(PANE_MINIMUM as i32..=PANE_MAXIMUM as i32).contains(&sx) {
        return Err("invalid width".to_string());
    }
    if !(PANE_MINIMUM as i32..=PANE_MAXIMUM as i32).contains(&sy) {
        return Err("invalid height".to_string());
    }

    lg.sx = sx as u32;
    lg.sy = sy as u32;
    lg.xoff = ox;
    lg.yoff = oy;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    const ENV: LayoutEnv = LayoutEnv {
        status: pane_status::PANE_STATUS_OFF,
        sb_always: false,
        sb_width: 0,
        sb_pad: 0,
        pane_sb: Vec::new(),
        separate: false,
    };

    /// A tree with a root that is a node of the type, and tiled leaves of the widths and heights.
    fn tree(
        type_: layout_type,
        sizes: &[(u32, u32)],
    ) -> (LayoutTree, LayoutCellId, Vec<LayoutCellId>) {
        let mut t = LayoutTree::new();
        let root = t.create(None);
        t.set_root(Some(root));
        t.make_node(root, type_);
        let mut kids = Vec::new();
        for (i, &(sx, sy)) in sizes.iter().enumerate() {
            let k = t.create(Some(root));
            t.get_mut(k).unwrap().wp = Some(PaneId(i as u32));
            t.set_size(k, sx, sy, 0, 0);
            t.insert_tail(root, k);
            kids.push(k);
        }
        let (sx, sy) = if type_ == layout_type::LAYOUT_LEFTRIGHT {
            (sizes.iter().map(|s| s.0 + 1).sum::<u32>() - 1, sizes[0].1)
        } else {
            (sizes[0].0, sizes.iter().map(|s| s.1 + 1).sum::<u32>() - 1)
        };
        t.set_size(root, sx, sy, 0, 0);
        (t, root, kids)
    }

    fn widths(t: &LayoutTree, kids: &[LayoutCellId]) -> Vec<u32> {
        kids.iter().map(|&k| t.get(k).unwrap().g.sx).collect()
    }

    #[test]
    fn a_grow_takes_the_size_from_the_next_cell() {
        let (mut t, _, kids) = tree(layout_type::LAYOUT_LEFTRIGHT, &[(10, 5), (10, 5), (10, 5)]);
        let moved = t.resize_pane_grow(kids[0], layout_type::LAYOUT_LEFTRIGHT, 3, false, &ENV);
        assert_eq!(moved, 3);
        assert_eq!(widths(&t, &kids), [13, 7, 10]);
        // One step takes from the first cell that has room, and leaves it the minimum.
        let moved = t.resize_pane_grow(kids[0], layout_type::LAYOUT_LEFTRIGHT, 100, false, &ENV);
        assert_eq!(moved, 6);
        let moved = t.resize_pane_grow(kids[0], layout_type::LAYOUT_LEFTRIGHT, 94, false, &ENV);
        assert_eq!(moved, 9);
        assert_eq!(widths(&t, &kids), [28, 1, 1]);
        // No room is left after the cell: nothing moves, unless it may take from before it.
        let last = kids[2];
        assert_eq!(
            t.resize_pane_grow(last, layout_type::LAYOUT_LEFTRIGHT, 2, false, &ENV),
            0
        );
        assert_eq!(
            t.resize_pane_grow(last, layout_type::LAYOUT_LEFTRIGHT, 2, true, &ENV),
            2
        );
        assert_eq!(widths(&t, &kids), [26, 1, 3]);
    }

    #[test]
    fn a_shrink_gives_the_size_to_the_next_cell() {
        let (mut t, _, kids) = tree(layout_type::LAYOUT_LEFTRIGHT, &[(10, 5), (10, 5), (10, 5)]);
        let moved = t.resize_pane_shrink(kids[0], layout_type::LAYOUT_LEFTRIGHT, -4, &ENV);
        assert_eq!(moved, 4);
        assert_eq!(widths(&t, &kids), [6, 14, 10]);
        // The last cell has no cell after it.
        assert_eq!(
            t.resize_pane_shrink(kids[2], layout_type::LAYOUT_LEFTRIGHT, -4, &ENV),
            0
        );
    }

    #[test]
    fn a_spread_makes_the_cells_equal() {
        let (mut t, root, kids) = tree(layout_type::LAYOUT_LEFTRIGHT, &[(20, 5), (4, 5), (4, 5)]);
        assert!(t.spread_cell(root, &ENV));
        assert_eq!(widths(&t, &kids), [10, 9, 9]);
        assert!(!t.spread_cell(root, &ENV));
    }

    #[test]
    fn a_destroy_gives_the_space_to_the_neighbour_and_the_last_cell_becomes_the_root() {
        let (mut t, root, kids) = tree(layout_type::LAYOUT_LEFTRIGHT, &[(10, 5), (10, 5)]);
        let mut root_id = t.root();
        let mut panes = Vec::new();
        t.destroy_cell(kids[1], &mut root_id, &ENV, &mut panes);
        assert_eq!(panes, [PaneId(1)]);
        assert_eq!(root_id, Some(kids[0]));
        assert!(t.get(root).is_none() && t.get(kids[1]).is_none());
        let first = t.get(kids[0]).unwrap();
        assert_eq!((first.g.sx, first.parent), (21, None));
    }

    #[test]
    fn a_split_makes_a_node_and_cuts_the_cell() {
        let mut t = LayoutTree::new();
        let lc = t.create(None);
        t.set_root(Some(lc));
        t.get_mut(lc).unwrap().wp = Some(PaneId(0));
        t.set_size(lc, 80, 24, 0, 0);
        let new = t
            .split_pane(
                lc,
                layout_type::LAYOUT_TOPBOTTOM,
                -1,
                spawn_flags::empty(),
                &ENV,
                &ENV,
            )
            .unwrap();
        let node = t.root().unwrap();
        assert_eq!(t.get(node).unwrap().type_, layout_type::LAYOUT_TOPBOTTOM);
        let ids: Vec<_> = t.get(node).unwrap().cells.iter().map(|i| i.id).collect();
        assert_eq!(ids, [lc, new]);
        let (a, b) = (t.get(lc).unwrap().g, t.get(new).unwrap().g);
        assert_eq!((a.sy, b.sy, b.yoff), (12, 11, 13));
        // A cell that is too small has no room for two panes.
        t.set_size(lc, 80, 2, 0, 0);
        assert!(!t.split_check_space(lc, layout_type::LAYOUT_TOPBOTTOM, &ENV));
    }

    fn geometry(sx: u32, sy: u32, xoff: i32, yoff: i32) -> layout_geometry {
        layout_geometry { sx, sy, xoff, yoff }
    }

    #[test]
    fn a_floating_split_puts_the_new_cell_next_to_the_old_one() {
        let old = geometry(18, 6, 11, 6);
        let (o, n) = split_floating_geometry(old, 100, 30, true, spawn_flags::empty()).unwrap();
        assert_eq!((o.yoff, n.sy, n.yoff), (6, 6, 14));
        let (_, n) = split_floating_geometry(old, 100, 30, true, SPAWN_BEFORE).unwrap();
        assert_eq!((n.sy, n.yoff), (4, 2));
    }

    #[test]
    fn a_floating_split_at_an_edge_shares_the_space() {
        // A cell that ends below the window is moved up first.
        let (o, n) =
            split_floating_geometry(geometry(18, 8, 41, 26), 100, 30, true, spawn_flags::empty())
                .unwrap();
        assert_eq!((o.yoff, n.yoff, o.sy, n.sy), (20, 25, 3, 3));
        // An even space at the top: the old cell is one line smaller.
        let (o, n) =
            split_floating_geometry(geometry(18, 7, 11, 2), 100, 30, true, SPAWN_BEFORE).unwrap();
        assert_eq!((n.sy, o.sy, n.yoff, o.yoff), (3, 2, 2, 7));
        // No room: the error.
        let r = split_floating_geometry(geometry(2, 1, 1, 1), 100, 30, true, SPAWN_BEFORE);
        assert_eq!(r.err(), Some("no space for a new pane"));
    }

    /// Arguments from a list of flags with the values that they give.
    struct Given(Vec<(u8, Result<i64, &'static str>)>);

    impl LayoutArgs for Given {
        fn has(&self, flag: u8) -> bool {
            self.0.iter().any(|g| g.0 == flag)
        }
        fn percentage(&mut self, flag: u8, _: i64, _: i64, _: i64) -> Result<i64, String> {
            self.number(flag, 0, 0)
        }
        fn number(&mut self, flag: u8, _: i64, _: i64) -> Result<i64, String> {
            let g = self.0.iter().find(|g| g.0 == flag).unwrap();
            g.1.map_err(str::to_string)
        }
    }

    fn window() -> FloatingWindow {
        FloatingWindow {
            sx: 100,
            sy: 40,
            last_new_pane_x: 0,
            last_new_pane_y: 0,
            has_floating_panes: true,
        }
    }

    #[test]
    fn the_arguments_of_a_floating_cell_give_the_geometry() {
        let mut lg = geometry(u32::MAX, u32::MAX, i32::MAX, i32::MAX);
        let mut w = window();
        let mut args = Given(vec![(b'x', Ok(20)), (b'y', Ok(10)), (b'X', Ok(5))]);
        floating_args_parse(&mut args, true, &mut w, &mut lg).unwrap();
        // The size is the size with the border; the position is the position of the border.
        assert_eq!((lg.sx, lg.sy, lg.xoff, lg.yoff), (18, 8, 6, 2));
        assert_eq!((w.last_new_pane_x, w.last_new_pane_y), (0, 2));
        // The next pane steps right and down.
        let mut lg = geometry(u32::MAX, u32::MAX, i32::MAX, i32::MAX);
        floating_args_parse(&mut Given(vec![]), false, &mut w, &mut lg).unwrap();
        assert_eq!((lg.sx, lg.sy, lg.xoff, lg.yoff), (50, 10, 4, 4));
    }

    #[test]
    fn the_errors_of_a_floating_cell_keep_the_geometry() {
        let mut lg = geometry(u32::MAX, u32::MAX, i32::MAX, i32::MAX);
        let mut w = window();
        let mut args = Given(vec![(b'x', Err("too large"))]);
        let r = floating_args_parse(&mut args, true, &mut w, &mut lg);
        assert_eq!(r, Err("position too large".to_string()));
        let mut args = Given(vec![(b'y', Ok(2))]);
        let r = floating_args_parse(&mut args, true, &mut w, &mut lg);
        assert_eq!(r, Err("invalid height".to_string()));
        assert_eq!((lg.sx, lg.sy), (u32::MAX, u32::MAX));
    }

    #[test]
    fn the_size_of_a_tiled_split_is_a_number_or_a_percentage() {
        let size = |given| tiled_size(&mut Given(given), 80);
        assert_eq!(size(vec![]), Ok(-1));
        assert_eq!(size(vec![(b'l', Ok(30))]), Ok(30));
        assert_eq!(size(vec![(b'p', Ok(25))]), Ok(20));
        assert_eq!(
            size(vec![(b'p', Err("too large"))]),
            Err("invalid tiled geometry too large".to_string())
        );
    }
}
