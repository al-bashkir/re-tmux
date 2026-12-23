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
//! The sizes and the offsets of the cells of a layout tree. These are the algorithms of C
//! `layout.c` that need no pane and no window: what they need to know about the window is in a
//! `LayoutEnv`, which the caller makes once.

use crate::*;

/// What the size code needs to know about the window of a tree.
#[derive(Clone)]
pub struct LayoutEnv {
    /// The setting `pane-border-status` of the window.
    pub status: pane_status,
    /// The scrollbars of the window are always there.
    pub sb_always: bool,
    /// Width and padding of the scrollbar of the active pane.
    pub sb_width: u32,
    pub sb_pad: u32,
    /// The room of the scrollbar (width and padding) of each pane of the window.
    pub pane_sb: Vec<(PaneId, u32)>,
}

impl LayoutEnv {
    /// The room that the scrollbar takes in a cell: the one of its pane, and for a node the one
    /// of the active pane.
    fn scrollbar_room(&self, wp: Option<PaneId>) -> u32 {
        wp.and_then(|wp| self.pane_sb.iter().find(|p| p.0 == wp))
            .map_or(self.sb_width.wrapping_add(self.sb_pad), |p| p.1)
    }
}

impl layout_cell {
    /// Is this cell a leaf that is drawn as part of the tiled layout?
    pub fn is_tiled(&self) -> bool {
        self.type_ == layout_type::LAYOUT_WINDOWPANE && self.flags & LAYOUT_CELL_FLOATING == 0
    }
}

impl LayoutTree {
    /// The cell at a place in the list of a node.
    pub(crate) fn child_at(&self, id: LayoutCellId, i: usize) -> Option<LayoutCellId> {
        self.get(id)?.cells.get(i).map(|item| item.id)
    }

    /// Is this cell a leaf that is drawn as part of the tiled layout?
    pub fn is_tiled(&self, id: LayoutCellId) -> bool {
        self.get(id).is_some_and(layout_cell::is_tiled)
    }

    /// Is this the first cell of its parent that is tiled or has a tiled child?
    pub fn is_first_tiled(&self, id: LayoutCellId) -> bool {
        let Some(parent) = self.get(id).and_then(|lc| lc.parent) else {
            return self.is_tiled(id);
        };
        let Some(parent) = self.get(parent) else {
            return false;
        };
        let first = parent.cells.iter().find(|child| self.takes_part(child.id));
        first.is_some_and(|child| child.id == id)
    }

    /// Is this the last cell of its parent that is tiled or has a tiled child?
    pub fn is_last_tiled(&self, id: LayoutCellId) -> bool {
        let Some(parent) = self.get(id).and_then(|lc| lc.parent) else {
            return self.is_tiled(id);
        };
        let Some(parent) = self.get(parent) else {
            return false;
        };
        let last = parent
            .cells
            .iter()
            .rev()
            .find(|child| self.takes_part(child.id));
        last.is_some_and(|child| child.id == id)
    }

    /// Find the first tiled leaf in the cell or below it.
    pub fn first_tiled(&self, id: LayoutCellId) -> Option<LayoutCellId> {
        let lc = self.get(id)?;
        if lc.is_tiled() {
            return Some(id);
        }
        if lc.type_ == layout_type::LAYOUT_WINDOWPANE {
            return None;
        }

        for child in &lc.cells {
            if self.is_tiled(child.id) {
                return Some(child.id);
            }
            if self
                .get(child.id)
                .is_some_and(|c| c.type_ != layout_type::LAYOUT_WINDOWPANE)
                && let Some(found) = self.first_tiled(child.id)
            {
                return Some(found);
            }
        }
        None
    }

    /// Fix the offsets of the cells below a node.
    fn fix_offsets1(&mut self, id: LayoutCellId) {
        let Some(lc) = self.get(id) else {
            return;
        };
        let (type_, g, n) = (lc.type_, lc.g, lc.cells.len());
        let (mut xoff, mut yoff) = (g.xoff, g.yoff);

        for i in 0..n {
            let Some(child) = self.child_at(id, i) else {
                break;
            };
            if !self.takes_part(child) {
                continue;
            }
            let Some(lcchild) = self.get_mut(child) else {
                continue;
            };
            if type_ == layout_type::LAYOUT_LEFTRIGHT {
                lcchild.g.xoff = xoff;
                lcchild.g.yoff = g.yoff;
            } else {
                lcchild.g.xoff = g.xoff;
                lcchild.g.yoff = yoff;
            }
            let (child_type, sx, sy) = (lcchild.type_, lcchild.g.sx, lcchild.g.sy);
            if child_type != layout_type::LAYOUT_WINDOWPANE {
                self.fix_offsets1(child);
            }
            if type_ == layout_type::LAYOUT_LEFTRIGHT {
                xoff += sx as i32 + 1;
            } else {
                yoff += sy as i32 + 1;
            }
        }
    }

    /// Update cell offsets for the layout of the window.
    pub fn fix_offsets(&mut self) {
        if let Some(root) = self.root() {
            self.fix_offsets_from(root);
        }
    }

    /// Update cell offsets based on their sizes, in the tree of the root `root`.
    fn fix_offsets_from(&mut self, root: LayoutCellId) {
        let Some(lc) = self.get_mut(root) else {
            return;
        };

        // Root consists of a single floating cell.
        if lc.flags & LAYOUT_CELL_FLOATING != 0 {
            return;
        }

        lc.g.xoff = 0;
        lc.g.yoff = 0;
        self.fix_offsets1(root);
    }

    /// Is this a top cell?
    fn is_top(&self, root: Option<LayoutCellId>, mut id: LayoutCellId) -> bool {
        while Some(id) != root {
            let Some(next) = self.get(id).and_then(|lc| lc.parent) else {
                return false;
            };
            let topbottom = self
                .get(next)
                .is_some_and(|p| p.type_ == layout_type::LAYOUT_TOPBOTTOM);
            if topbottom && !self.is_first_tiled(id) {
                return false;
            }
            id = next;
        }
        true
    }

    /// Is this a bottom cell?
    fn is_bottom(&self, root: Option<LayoutCellId>, mut id: LayoutCellId) -> bool {
        while Some(id) != root {
            let Some(next) = self.get(id).and_then(|lc| lc.parent) else {
                return false;
            };
            let topbottom = self
                .get(next)
                .is_some_and(|p| p.type_ == layout_type::LAYOUT_TOPBOTTOM);
            if topbottom && !self.is_last_tiled(id) {
                return false;
            }
            id = next;
        }
        true
    }

    /// Is an extra line needed for the pane status line? This is the case for the most upper or
    /// lower panes only. `root` is the root of the layout that is drawn.
    pub fn add_horizontal_border(
        &self,
        root: Option<LayoutCellId>,
        id: LayoutCellId,
        status: pane_status,
    ) -> bool {
        match status {
            pane_status::PANE_STATUS_TOP => self.is_top(root, id),
            pane_status::PANE_STATUS_BOTTOM => self.is_bottom(root, id),
            _ => false,
        }
    }

    /// Count the number of available cells in a layout, with the floating cells if
    /// `with_floating` is set.
    pub fn count_cells(&self, id: LayoutCellId, with_floating: bool) -> u32 {
        let Some(lc) = self.get(id) else {
            return 0;
        };
        match lc.type_ {
            layout_type::LAYOUT_WINDOWPANE => {
                if lc.flags & LAYOUT_CELL_FLOATING != 0 && !with_floating {
                    return 0;
                }
                1
            }
            layout_type::LAYOUT_LEFTRIGHT | layout_type::LAYOUT_TOPBOTTOM => lc
                .cells
                .iter()
                .map(|child| self.count_cells(child.id, with_floating))
                .sum(),
        }
    }

    /// The smallest size of a pane cell, with its scrollbar and its status line. `root` is the
    /// root of the layout that is drawn.
    pub(crate) fn pane_minimum(
        &self,
        id: LayoutCellId,
        root: Option<LayoutCellId>,
        type_: layout_type,
        env: &LayoutEnv,
    ) -> u32 {
        let mut minimum = PANE_MINIMUM;
        if type_ == layout_type::LAYOUT_LEFTRIGHT {
            if env.sb_always {
                minimum =
                    minimum.wrapping_add(env.scrollbar_room(self.get(id).and_then(|lc| lc.wp)));
            }
        } else if self.add_horizontal_border(root, id, env.status) {
            minimum += 1;
        }
        minimum
    }

    /// Calculate how much size is available to be removed from a cell.
    pub fn resize_check(&self, id: LayoutCellId, type_: layout_type, env: &LayoutEnv) -> u32 {
        let Some(lc) = self.get(id) else {
            return 0;
        };

        // Floating cells do not take space from the tiled layout.
        if !self.takes_part(id) {
            return 0;
        }

        if lc.type_ == layout_type::LAYOUT_WINDOWPANE {
            // Space available in this cell only.
            let available = if type_ == layout_type::LAYOUT_LEFTRIGHT {
                lc.g.sx
            } else {
                lc.g.sy
            };
            available.saturating_sub(self.pane_minimum(id, self.root(), type_, env))
        } else if lc.type_ == type_ {
            // Same type: total of available space in all child cells.
            lc.cells
                .iter()
                .map(|child| self.resize_check(child.id, type_, env))
                .sum()
        } else {
            // Different type: minimum of available space in child cells.
            let mut minimum = u32::MAX;
            for child in &lc.cells {
                if !self.takes_part(child.id) {
                    continue;
                }
                let available = self.resize_check(child.id, type_, env);
                if available < minimum {
                    minimum = available;
                }
            }
            minimum
        }
    }

    /// Adjust cell size evenly, including altering its children. This function expects the
    /// change to have already been bounded to the space available.
    pub fn resize_adjust(
        &mut self,
        id: LayoutCellId,
        type_: layout_type,
        mut change: i32,
        env: &LayoutEnv,
    ) {
        let Some(lc) = self.get_mut(id) else {
            return;
        };

        // Adjust the cell size
        if type_ == layout_type::LAYOUT_LEFTRIGHT {
            lc.g.sx = (lc.g.sx as i32 + change) as u32;
        } else {
            lc.g.sy = (lc.g.sy as i32 + change) as u32;
        }

        // If this is a leaf cell, that is all that is necessary
        let lc_type = lc.type_;
        if lc_type == layout_type::LAYOUT_WINDOWPANE {
            return;
        }
        let n = lc.cells.len();

        // Child cell runs in a different direction
        if lc_type != type_ {
            for i in 0..n {
                let Some(child) = self.child_at(id, i) else {
                    break;
                };
                if !self.takes_part(child) {
                    continue;
                }
                self.resize_adjust(child, type_, change, env);
            }
            return;
        }

        // If a node does not contain any tiled cells, there is nothing to do.
        if !self.has_tiled_child(id) {
            return;
        }

        // Child cell runs in the same direction. Adjust each child equally until no further
        // change is possible.
        while change != 0 {
            let mut changed = false;
            for i in 0..n {
                if change == 0 {
                    break;
                }
                let Some(child) = self.child_at(id, i) else {
                    break;
                };
                if !self.takes_part(child) {
                    continue;
                }
                if change > 0 {
                    self.resize_adjust(child, type_, 1, env);
                    change -= 1;
                    changed = true;
                    continue;
                }
                if self.resize_check(child, type_, env) > 0 {
                    self.resize_adjust(child, type_, -1, env);
                    change += 1;
                    changed = true;
                }
            }
            if !changed {
                break;
            }
        }
    }

    /// Resize a cell to a specified size.
    pub fn resize_set_size(
        &mut self,
        id: LayoutCellId,
        type_: layout_type,
        size: u32,
        env: &LayoutEnv,
    ) {
        let Some(lc) = self.get(id) else {
            return;
        };
        let change = if type_ == layout_type::LAYOUT_LEFTRIGHT {
            size.wrapping_sub(lc.g.sx)
        } else {
            size.wrapping_sub(lc.g.sy)
        };
        self.resize_adjust(id, type_, change as i32, env);
    }

    /// Find the nearest neighbour to a cell in a specific direction: after it if `direction` is
    /// set, otherwise before it.
    pub fn neighbour_dir(&self, id: LayoutCellId, direction: bool) -> Option<LayoutCellId> {
        let mut cur = id;
        loop {
            let next = if direction {
                self.next_sibling(cur)
            } else {
                self.prev_sibling(cur)
            };
            match next {
                Some(n) if !self.takes_part(n) => cur = n,
                other => return other,
            }
        }
    }

    /// Find a tiled sibling, preferring the preceding cell.
    pub fn neighbour(&self, id: LayoutCellId) -> Option<LayoutCellId> {
        self.get(id)?.parent?;
        self.neighbour_dir(id, false)
            .or_else(|| self.neighbour_dir(id, true))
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
        pane_sb: Vec::new(),
    };

    /// A tree with a root of the type and tiled leaves of the sizes. Return the IDs of the
    /// leaves.
    fn tree(
        type_: layout_type,
        sizes: &[(u32, u32)],
    ) -> (LayoutTree, LayoutCellId, Vec<LayoutCellId>) {
        let mut t = LayoutTree::new();
        let root = t.create(None);
        t.set_root(Some(root));
        t.get_mut(root).unwrap().type_ = type_;
        let mut kids = Vec::new();
        for (i, &(sx, sy)) in sizes.iter().enumerate() {
            let k = t.create(Some(root));
            let lc = t.get_mut(k).unwrap();
            lc.wp = Some(PaneId(i as u32));
            lc.g.sx = sx;
            lc.g.sy = sy;
            t.insert_tail(root, k);
            kids.push(k);
        }
        let total = sizes
            .iter()
            .map(|s| {
                if type_ == layout_type::LAYOUT_LEFTRIGHT {
                    s.0 + 1
                } else {
                    s.1 + 1
                }
            })
            .sum::<u32>()
            - 1;
        let lc = t.get_mut(root).unwrap();
        if type_ == layout_type::LAYOUT_LEFTRIGHT {
            (lc.g.sx, lc.g.sy) = (total, sizes[0].1);
        } else {
            (lc.g.sx, lc.g.sy) = (sizes[0].0, total);
        }
        (t, root, kids)
    }

    #[test]
    fn offsets_follow_the_sizes_and_borders() {
        let (mut t, _, kids) = tree(layout_type::LAYOUT_LEFTRIGHT, &[(10, 5), (20, 5), (7, 5)]);
        t.fix_offsets();
        let xoffs: Vec<i32> = kids.iter().map(|&k| t.get(k).unwrap().g.xoff).collect();
        assert_eq!(xoffs, [0, 11, 32]);
        let (mut t, _, kids) = tree(layout_type::LAYOUT_TOPBOTTOM, &[(10, 5), (10, 6)]);
        t.fix_offsets();
        let yoffs: Vec<i32> = kids.iter().map(|&k| t.get(k).unwrap().g.yoff).collect();
        assert_eq!(yoffs, [0, 6]);
    }

    #[test]
    fn a_floating_cell_takes_no_space() {
        let (mut t, root, kids) = tree(layout_type::LAYOUT_LEFTRIGHT, &[(10, 5), (20, 5), (7, 5)]);
        t.get_mut(kids[1]).unwrap().flags |= LAYOUT_CELL_FLOATING;
        t.fix_offsets();
        assert_eq!(t.get(kids[2]).unwrap().g.xoff, 11);
        assert_eq!(t.count_cells(root, false), 2);
        assert_eq!(t.count_cells(root, true), 3);
        assert!(t.is_first_tiled(kids[0]) && !t.is_first_tiled(kids[2]));
        assert!(t.is_last_tiled(kids[2]) && !t.is_last_tiled(kids[0]));
        assert_eq!(t.neighbour_dir(kids[0], true), Some(kids[2]));
        assert_eq!(t.first_tiled(root), Some(kids[0]));
    }

    #[test]
    fn a_resize_check_gives_the_room_above_the_minimum() {
        let (t, root, kids) = tree(layout_type::LAYOUT_LEFTRIGHT, &[(10, 5), (20, 5)]);
        assert_eq!(
            t.resize_check(kids[0], layout_type::LAYOUT_LEFTRIGHT, &ENV),
            10 - PANE_MINIMUM
        );
        assert_eq!(
            t.resize_check(root, layout_type::LAYOUT_LEFTRIGHT, &ENV),
            30 - 2 * PANE_MINIMUM
        );
        // The other direction: the least of the cells below.
        assert_eq!(
            t.resize_check(root, layout_type::LAYOUT_TOPBOTTOM, &ENV),
            5 - PANE_MINIMUM
        );
    }

    #[test]
    fn a_resize_check_uses_the_scrollbar_of_the_pane_of_the_cell() {
        let (t, _, kids) = tree(layout_type::LAYOUT_LEFTRIGHT, &[(20, 5), (20, 5)]);
        let env = LayoutEnv {
            sb_always: true,
            sb_width: 1,
            pane_sb: vec![(PaneId(0), 1), (PaneId(1), 10)],
            ..ENV.clone()
        };
        let room = |k| t.resize_check(k, layout_type::LAYOUT_LEFTRIGHT, &env);
        assert_eq!((room(kids[0]), room(kids[1])), (18, 9));
    }

    #[test]
    fn an_adjust_shares_the_change_between_the_cells() {
        let (mut t, root, kids) = tree(layout_type::LAYOUT_LEFTRIGHT, &[(10, 5), (10, 5)]);
        t.resize_adjust(root, layout_type::LAYOUT_LEFTRIGHT, 4, &ENV);
        assert_eq!(t.get(root).unwrap().g.sx, 25);
        assert_eq!(t.get(kids[0]).unwrap().g.sx, 12);
        assert_eq!(t.get(kids[1]).unwrap().g.sx, 12);
        t.resize_set_size(kids[0], layout_type::LAYOUT_LEFTRIGHT, 5, &ENV);
        assert_eq!(t.get(kids[0]).unwrap().g.sx, 5);
    }
}
