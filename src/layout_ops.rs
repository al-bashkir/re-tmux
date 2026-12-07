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
        // proportionate to the previous size.
        let mut min: u32 = (PANE_MINIMUM + 1) * (count_left - 1);
        let mut new_size: u32 = if type_ == layout_type::LAYOUT_LEFTRIGHT {
            if g.sx - available > min {
                min = g.sx - available;
            }
            (g.sx * size) / previous
        } else {
            if g.sy - available > min {
                min = g.sy - available;
            }
            (g.sy * size) / previous
        };

        // Check against the maximum and minimum size.
        let max: u32 = size_left - min;
        if new_size > max {
            new_size = max;
        }
        if new_size < PANE_MINIMUM {
            new_size = PANE_MINIMUM;
        }
        new_size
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
            return size >= PANE_MINIMUM as i32;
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
        previous = previous.wrapping_add(count.wrapping_sub(1));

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

        match type_ {
            layout_type::LAYOUT_LEFTRIGHT => {
                let minimum = if env.sb_always {
                    (PANE_MINIMUM * 2)
                        .wrapping_add(env.sb_width)
                        .wrapping_add(env.sb_pad)
                } else {
                    PANE_MINIMUM * 2 + 1
                };
                sx >= minimum
            }
            layout_type::LAYOUT_TOPBOTTOM => {
                let minimum = if self.add_horizontal_border(self.root(), lc, env.status) {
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
        if s2 < PANE_MINIMUM {
            s2 = PANE_MINIMUM;
        } else if s2 > ss.saturating_sub(2) {
            s2 = ss.saturating_sub(2);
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
        let (size1, size2, saved_size) = self.split_sizes(lc, size, before, type_);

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

    /// Remove a cell from the tiled layout by giving the space of the cell to the nearest
    /// neighbour. Return false for a floating cell.
    pub fn remove_cell_tile(&mut self, lc: LayoutCellId, env: &LayoutEnv) -> bool {
        let Some(cell) = self.get(lc) else {
            return false;
        };
        if cell.flags & LAYOUT_CELL_FLOATING != 0 {
            return false;
        }
        let (g, parent) = (cell.g, cell.parent);

        match self.neighbour(lc) {
            None => {
                if let Some(parent) = parent {
                    self.remove_cell_tile(parent, env);
                }
            }
            Some(lcneighbour) => {
                let type_ = self
                    .get(lcneighbour)
                    .and_then(|n| n.parent)
                    .and_then(|p| self.get(p))
                    .map(|p| p.type_);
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
        if parent.is_some() {
            self.set_size(lc, 0, 0, 0, 0);
        }
        true
    }

    /// Insert a cell back into the tiled layout by taking half the space from its nearest
    /// neighbour. `wsize` is the size of the window. `scrollbar` gives the width and the padding
    /// of the scrollbar of a pane. Return false if the cell is tiled already or there is no space.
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

        let Some(lcparent) = cell.parent else {
            // Only pane in the layout.
            self.set_size(lc, wsize.0, wsize.1, 0, 0);
            return true;
        };

        let Some(mut type_) = self.get(lcparent).map(|p| p.type_) else {
            return false;
        };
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
                ..*env
            };
            if !self.split_check_space(lcneighbour, type_, &split_env) {
                return false;
            }
            let (size1, size2, _) = self.split_sizes(lcneighbour, -1, false, type_);
            self.resize_set_size(lc, type_, size1, env);
            self.resize_set_size(lcneighbour, type_, size2, env);
        } else {
            // This will become the only visible cell in the parent. Tile the parent, then set the
            // child's 'split' size.
            self.insert_cell_tile(lcparent, env, wsize, scrollbar);
            let g = self.get(lcparent).map_or(layout_geometry_init(), |p| p.g);
            let size1 = if type_ == layout_type::LAYOUT_LEFTRIGHT {
                g.sx
            } else {
                g.sy
            };
            self.resize_set_size(lc, type_, size1, env);
        }

        // Setting opposite of the 'split' size to that of the parent.
        let g = self.get(lcparent).map_or(layout_geometry_init(), |p| p.g);
        let parent_type = self.get(lcparent).map_or(type_, |p| p.type_);
        let size1 = if parent_type == layout_type::LAYOUT_LEFTRIGHT {
            type_ = layout_type::LAYOUT_TOPBOTTOM;
            g.sy
        } else {
            type_ = layout_type::LAYOUT_LEFTRIGHT;
            g.sx
        };
        self.resize_set_size(lc, type_, size1, env);

        true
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

    /// Spread cells evenly within a parent cell. Return true if a cell changed its size.
    pub fn spread_cell(&mut self, parent: LayoutCellId, env: &LayoutEnv) -> bool {
        let Some(cell) = self.get(parent) else {
            return false;
        };
        let (type_, g, n) = (cell.type_, cell.g, cell.cells.len());

        // Count number of tiled cells
        let number = cell
            .cells
            .iter()
            .filter(|child| self.is_tiled(child.id))
            .count() as u32;
        if number <= 1 {
            return false;
        }

        // Calculate available size
        let size = match type_ {
            layout_type::LAYOUT_LEFTRIGHT => g.sx,
            layout_type::LAYOUT_TOPBOTTOM => {
                if self.add_horizontal_border(self.root(), parent, env.status) {
                    g.sy - 1
                } else {
                    g.sy
                }
            }
            _ => return false,
        };

        if size < number - 1 {
            return false;
        }

        let each = (size - (number - 1)) / number;
        if each == 0 {
            return false;
        }
        // Remaining space after assigning that which can be evenly distributed.
        // (C relies on unsigned wrap here: the first subtraction can go below zero.)
        let mut remainder = size.wrapping_sub(number * (each + 1)).wrapping_add(1);

        let mut changed = false;
        for i in 0..n {
            let Some(lc) = self.child_at(parent, i) else {
                break;
            };
            if !self.is_tiled(lc) {
                continue;
            }
            let Some(lcg) = self.get(lc).map(|c| c.g) else {
                continue;
            };
            let change = match type_ {
                layout_type::LAYOUT_LEFTRIGHT => {
                    let mut change = each as i32 - lcg.sx as i32;
                    if remainder > 0 {
                        change += 1;
                        remainder -= 1;
                    }
                    self.resize_adjust(lc, layout_type::LAYOUT_LEFTRIGHT, change, env);
                    change
                }
                layout_type::LAYOUT_TOPBOTTOM => {
                    let mut this = if self.add_horizontal_border(self.root(), lc, env.status) {
                        each + 1
                    } else {
                        each
                    };
                    if remainder > 0 {
                        this += 1;
                        remainder -= 1;
                    }
                    let change = this as i32 - lcg.sy as i32;
                    self.resize_adjust(lc, layout_type::LAYOUT_TOPBOTTOM, change, env);
                    change
                }
                _ => 0,
            };

            if change != 0 {
                changed = true;
            }
        }

        changed
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const ENV: LayoutEnv = LayoutEnv {
        status: pane_status::PANE_STATUS_OFF,
        sb_always: false,
        sb_width: 0,
        sb_pad: 0,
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
}
