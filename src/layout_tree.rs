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
//! The layout cells of a window, in an arena that the window owns.
//!
//! A cell has an ID from a counter that never repeats, so the ID of a freed cell never names a
//! new cell. The links between cells are IDs: the parent of a cell, the cells of a node (in
//! order) and the pane of a leaf cell. The tree keeps the root, and the root that is saved while
//! the window is zoomed. A pane keeps the ID of its cell. No code follows a pointer to a cell:
//! each cell is found by its ID, so a freed cell is a lookup that gives none.

use crate::*;

/// A cell in the list of the cells of a node.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct LayoutItem {
    pub id: LayoutCellId,
}

/// The layout cells of a window, and the roots of its layout: the root of the layout that is
/// drawn, and the root that is saved while the window is zoomed.
pub struct LayoutTree {
    /// The cells in ID order. IDs come from a counter that only goes up, so `create` adds at the
    /// end.
    cells: Vec<(LayoutCellId, Box<layout_cell>)>,
    root: Option<LayoutCellId>,
    saved_root: Option<LayoutCellId>,
}

impl Default for LayoutTree {
    fn default() -> Self {
        Self::new()
    }
}

impl LayoutTree {
    pub const fn new() -> Self {
        Self {
            cells: Vec::new(),
            root: None,
            saved_root: None,
        }
    }

    fn position(&self, id: LayoutCellId) -> Result<usize, usize> {
        self.cells.binary_search_by_key(&id, |e| e.0)
    }

    /// The root of the layout that is drawn.
    pub fn root(&self) -> Option<LayoutCellId> {
        self.root
    }

    /// The root of the layout that is saved while the window is zoomed.
    pub fn saved_root(&self) -> Option<LayoutCellId> {
        self.saved_root
    }

    pub fn set_root(&mut self, root: Option<LayoutCellId>) {
        self.root = root;
    }

    pub fn set_saved_root(&mut self, root: Option<LayoutCellId>) {
        self.saved_root = root;
    }

    /// Make a cell with a parent, or with none. The cell is not in the list of the cells of its
    /// parent: the caller puts it there (C `layout_create_cell`).
    pub fn create(&mut self, parent: Option<LayoutCellId>) -> LayoutCellId {
        let id = take_next_layout_cell_id();
        let cell = Box::new(layout_cell {
            id,
            type_: layout_type::LAYOUT_WINDOWPANE,
            flags: 0,
            parent,
            g: layout_geometry_init(),
            fg: layout_geometry_init(),
            saved: layout_saved {
                g: layout_geometry_init(),
                generation: 0,
                previous: 0,
            },
            generation: 0,
            wp: None,
            cells: Vec::new(),
        });
        let at = self.position(id).unwrap_or_else(|at| at);
        self.cells.insert(at, (id, cell));
        id
    }

    /// The cell with this ID.
    pub fn get(&self, id: LayoutCellId) -> Option<&layout_cell> {
        let i = self.position(id).ok()?;
        Some(&self.cells[i].1)
    }

    /// The cell with this ID, to change.
    pub fn get_mut(&mut self, id: LayoutCellId) -> Option<&mut layout_cell> {
        let i = self.position(id).ok()?;
        Some(&mut self.cells[i].1)
    }

    /// Does a tiled leaf lie below this cell of the tree? The walk finds each cell below by its
    /// ID: an item of a list can name a cell that `free_cell` freed, so its mirror pointer is not
    /// read here.
    fn cell_has_tiled_child(&self, lc: &layout_cell) -> bool {
        if lc.type_ == layout_type::LAYOUT_WINDOWPANE {
            return false;
        }
        lc.cells.iter().any(|item| {
            self.get(item.id)
                .is_some_and(|child| child.is_tiled() || self.cell_has_tiled_child(child))
        })
    }

    /// Does this node have a tiled leaf anywhere below it?
    pub fn has_tiled_child(&self, id: LayoutCellId) -> bool {
        self.get(id).is_some_and(|lc| self.cell_has_tiled_child(lc))
    }

    /// Is this cell tiled, or a node with a tiled cell below it?
    pub fn takes_part(&self, id: LayoutCellId) -> bool {
        self.get(id)
            .is_some_and(|lc| lc.is_tiled() || self.cell_has_tiled_child(lc))
    }

    /// The cell after `id` in the list of its parent (C `TAILQ_NEXT`).
    pub fn next_sibling(&self, id: LayoutCellId) -> Option<LayoutCellId> {
        let cells = &self.get(self.get(id)?.parent?)?.cells;
        let at = cells.iter().position(|item| item.id == id)?;
        cells.get(at + 1).map(|item| item.id)
    }

    /// Call `f` for each cell below `id` that is not floating and has a cell after it in its node
    /// that is not floating: with the type of the node, the geometry of the node and the geometry
    /// of the cell. The cells below a cell come before the cell, and the cells of a node are in
    /// list order.
    pub fn each_tiled_gap(
        &self,
        id: LayoutCellId,
        f: &mut impl FnMut(layout_type, &layout_geometry, &layout_geometry),
    ) {
        let Some(lc) = self.get(id) else {
            return;
        };
        if lc.type_ == layout_type::LAYOUT_WINDOWPANE {
            return;
        }
        for (i, item) in lc.cells.iter().enumerate() {
            self.each_tiled_gap(item.id, f);
            let Some(child) = self.get(item.id) else {
                continue;
            };
            if child.flags & LAYOUT_CELL_FLOATING != 0 {
                continue;
            }
            let has_next = lc.cells[i + 1..].iter().any(|next| {
                self.get(next.id)
                    .is_some_and(|c| c.flags & LAYOUT_CELL_FLOATING == 0)
            });
            if has_next {
                f(lc.type_, &lc.g, &child.g);
            }
        }
    }

    /// The cell before `id` in the list of its parent (C `TAILQ_PREV`).
    pub fn prev_sibling(&self, id: LayoutCellId) -> Option<LayoutCellId> {
        let cells = &self.get(self.get(id)?.parent?)?.cells;
        let at = cells.iter().position(|item| item.id == id)?;
        at.checked_sub(1).map(|at| cells[at].id)
    }

    /// Free a cell and the cells below it (C `layout_free_cell`). With `only_nodes` only the
    /// nodes are freed: the leaf cells (the ones of the panes) are kept, with no parent. C
    /// leaves the parent of such a cell as a pointer to the freed node, and it is not read
    /// before it is set again. The panes of the leaf cells that are freed go in `panes`: the
    /// caller unlinks their cell. The cell is not taken out of the list of its parent.
    pub fn free_cell(&mut self, id: LayoutCellId, only_nodes: bool, panes: &mut Vec<PaneId>) {
        let Some(cell) = self.get(id) else {
            return;
        };
        let type_ = cell.type_;
        if only_nodes && type_ == layout_type::LAYOUT_WINDOWPANE {
            return;
        }

        match type_ {
            layout_type::LAYOUT_LEFTRIGHT | layout_type::LAYOUT_TOPBOTTOM => {
                // The list of this node is not changed in the loop, so an index is enough.
                for i in 0..cell.cells.len() {
                    let Some(child) = self.get(id).and_then(|c| c.cells.get(i)).map(|c| c.id)
                    else {
                        break;
                    };
                    let is_leaf = self
                        .get(child)
                        .is_some_and(|c| c.type_ == layout_type::LAYOUT_WINDOWPANE);
                    if only_nodes && is_leaf {
                        self.set_parent(child, None);
                        self.forget_saved(child);
                    } else {
                        self.free_cell(child, only_nodes, panes);
                    }
                }
            }
            layout_type::LAYOUT_WINDOWPANE => panes.extend(cell.wp),
        }

        if let Ok(i) = self.position(id) {
            self.cells.remove(i);
        }
    }

    /// The item of a cell, for the list of cells of a node.
    fn item(&self, id: LayoutCellId) -> Option<LayoutItem> {
        self.position(id).ok().map(|_| LayoutItem { id })
    }

    /// Put a cell first in the list of a node (C `TAILQ_INSERT_HEAD`). The parent of the cell is
    /// not changed.
    pub fn insert_head(&mut self, parent: LayoutCellId, child: LayoutCellId) {
        if let (Some(item), Some(p)) = (self.item(child), self.get_mut(parent)) {
            p.cells.insert(0, item);
        }
    }

    /// Put a cell last in the list of a node (C `TAILQ_INSERT_TAIL`).
    pub fn insert_tail(&mut self, parent: LayoutCellId, child: LayoutCellId) {
        if let (Some(item), Some(p)) = (self.item(child), self.get_mut(parent)) {
            p.cells.push(item);
        }
    }

    /// Put a cell after `at` in the list of a node (C `TAILQ_INSERT_AFTER`).
    pub fn insert_after(&mut self, parent: LayoutCellId, at: LayoutCellId, child: LayoutCellId) {
        if let (Some(item), Some(p)) = (self.item(child), self.get_mut(parent)) {
            let i = p.cells.iter().position(|i| i.id == at);
            p.cells.insert(i.map_or(p.cells.len(), |i| i + 1), item);
        }
    }

    /// Put a cell before `at`, in the list of the parent of `at` (C `TAILQ_INSERT_BEFORE`).
    pub fn insert_before(&mut self, at: LayoutCellId, child: LayoutCellId) {
        let Some(parent) = self.get(at).and_then(|lc| lc.parent) else {
            return;
        };
        if let (Some(item), Some(p)) = (self.item(child), self.get_mut(parent)) {
            let i = p.cells.iter().position(|i| i.id == at);
            p.cells.insert(i.unwrap_or(0), item);
        }
    }

    /// Take a cell out of the list of a node (C `TAILQ_REMOVE`). The parent of the cell is not
    /// changed, and the cell does not need to be in the tree.
    pub fn remove_from(&mut self, parent: LayoutCellId, child: LayoutCellId) {
        if let Some(p) = self.get_mut(parent) {
            p.cells.retain(|i| i.id != child);
        }
    }

    /// Put a cell in the place of another cell in the list of a node (C `TAILQ_REPLACE`).
    pub fn replace_in(&mut self, parent: LayoutCellId, old: LayoutCellId, new: LayoutCellId) {
        if let (Some(item), Some(p)) = (self.item(new), self.get_mut(parent))
            && let Some(i) = p.cells.iter().position(|i| i.id == old)
        {
            p.cells[i] = item;
        }
    }

    /// Make a cell floating or tiled.
    pub fn set_floating(&mut self, id: LayoutCellId, floating: bool) {
        if let Some(lc) = self.get_mut(id) {
            if floating {
                lc.flags |= LAYOUT_CELL_FLOATING;
            } else {
                lc.flags &= !LAYOUT_CELL_FLOATING;
            }
        }
    }

    /// Drop the tiled geometry that a cell saved.
    pub fn forget_saved(&mut self, id: LayoutCellId) {
        if let Some(lc) = self.get_mut(id) {
            lc.saved.g.sx = u32::MAX;
        }
    }

    /// Count a size change of the split of a node.
    pub fn next_generation(&mut self, id: LayoutCellId) {
        if let Some(lc) = self.get_mut(id) {
            lc.generation = lc.generation.wrapping_add(1);
        }
    }

    /// Set the size and the offsets of a cell, and count the change for the splits it is in (C
    /// `layout_set_size`).
    pub fn set_size(&mut self, id: LayoutCellId, sx: u32, sy: u32, xoff: i32, yoff: i32) {
        let Some(lc) = self.get(id) else {
            return;
        };
        // Did the size change in the direction of a split of this type?
        let (sx_changed, sy_changed) = (lc.g.sx != sx, lc.g.sy != sy);
        let along = |type_| match type_ {
            layout_type::LAYOUT_LEFTRIGHT => sx_changed,
            layout_type::LAYOUT_TOPBOTTOM => sy_changed,
            layout_type::LAYOUT_WINDOWPANE => false,
        };
        let split = along(lc.type_);
        let parent = lc
            .parent
            .filter(|&p| self.get(p).is_some_and(|p| along(p.type_)) && self.takes_part(id));
        if split {
            self.next_generation(id);
        }
        if let Some(parent) = parent {
            self.next_generation(parent);
        }
        if let Some(lc) = self.get_mut(id) {
            lc.g = layout_geometry { sx, sy, xoff, yoff };
        }
    }

    /// Make a cell the leaf of a pane (C `layout_make_leaf`, the cell side). The caller sets the
    /// cell of the pane. Return false if there is no such cell.
    pub fn make_leaf(&mut self, id: LayoutCellId, wp: PaneId) -> bool {
        let Some(lc) = self.get_mut(id) else {
            return false;
        };
        lc.type_ = layout_type::LAYOUT_WINDOWPANE;
        lc.cells.clear();
        lc.wp = Some(wp);
        true
    }

    /// Make a cell a node of a type (C `layout_make_node`, the cell side). Return the pane that
    /// the cell had: the caller takes the cell from the pane.
    pub fn make_node(&mut self, id: LayoutCellId, type_: layout_type) -> Option<PaneId> {
        if type_ == layout_type::LAYOUT_WINDOWPANE {
            fatalx("bad layout type");
        }
        let lc = self.get_mut(id)?;
        lc.type_ = type_;
        lc.cells.clear();
        lc.wp.take()
    }

    /// Go up from a cell to the child of the nearest parent that has this type.
    pub fn child_of_type(&self, id: LayoutCellId, type_: layout_type) -> Option<LayoutCellId> {
        let mut lc = id;
        let mut parent = self.get(lc)?.parent;
        while let Some(p) = parent {
            let pc = self.get(p)?;
            if pc.type_ == type_ {
                return Some(lc);
            }
            lc = p;
            parent = pc.parent;
        }
        None
    }

    /// Set the parent of a cell. The lists of the cells are not changed.
    pub fn set_parent(&mut self, id: LayoutCellId, parent: Option<LayoutCellId>) {
        if let Some(c) = self.get_mut(id) {
            c.parent = parent;
        }
    }

    /// Write the cell and the cells below it to the log (C `layout_print_cell`).
    pub fn print(&self, id: LayoutCellId, hdr: &dyn std::fmt::Display, n: u32) {
        // The pane of a cell is looked up for the line, so do nothing when there is no log.
        if !crate::log::log_is_open() {
            return;
        }
        let Some(lc) = self.get(id) else {
            return;
        };

        let type_str = match lc.type_ {
            layout_type::LAYOUT_LEFTRIGHT => "LEFTRIGHT",
            layout_type::LAYOUT_TOPBOTTOM => "TOPBOTTOM",
            layout_type::LAYOUT_WINDOWPANE => "WINDOWPANE",
        };

        let parent = lc
            .parent
            .and_then(|p| self.get(p))
            .map_or(std::ptr::null(), std::ptr::from_ref::<layout_cell>);
        log_debug!(
            "{}:{}{:p} type {} [parent {:p}] wp={:p} [{},{} {}x{}]",
            hdr,
            if n == 0 { "" } else { " " },
            std::ptr::from_ref(lc),
            type_str,
            parent,
            lc.wp.map_or(std::ptr::null_mut(), id_bits),
            lc.g.xoff,
            lc.g.yoff,
            lc.g.sx,
            lc.g.sy,
        );

        match lc.type_ {
            layout_type::LAYOUT_LEFTRIGHT | layout_type::LAYOUT_TOPBOTTOM => {
                for child in &lc.cells {
                    self.print(child.id, hdr, n + 1);
                }
            }
            layout_type::LAYOUT_WINDOWPANE => (),
        }
    }

    /// Find the cell below `id` that has the border at a position (C `layout_search_by_border`).
    pub fn search_by_border(&self, id: LayoutCellId, x: u32, y: u32) -> Option<LayoutCellId> {
        let lc = self.get(id)?;
        let mut last: Option<&layout_cell> = None;

        for item in &lc.cells {
            let child = self.get(item.id)?;
            // A floating pane lies over the tiled cells: it has no border with them.
            if child.flags & LAYOUT_CELL_FLOATING != 0 {
                continue;
            }

            if x as i32 >= child.g.xoff
                && (x as i32) < child.g.xoff + child.g.sx as i32
                && y as i32 >= child.g.yoff
                && (y as i32) < child.g.yoff + child.g.sy as i32
            {
                // Inside the cell - recurse
                return self.search_by_border(item.id, x, y);
            }

            let Some(prev) = last else {
                last = Some(child);
                continue;
            };

            match lc.type_ {
                layout_type::LAYOUT_LEFTRIGHT => {
                    if (x as i32) < child.g.xoff && x as i32 >= prev.g.xoff + prev.g.sx as i32 {
                        return Some(prev.id);
                    }
                }
                layout_type::LAYOUT_TOPBOTTOM => {
                    if (y as i32) < child.g.yoff && y as i32 >= prev.g.yoff + prev.g.sy as i32 {
                        return Some(prev.id);
                    }
                }
                layout_type::LAYOUT_WINDOWPANE => (),
            }

            last = Some(child);
        }

        None
    }

    /// Stop with a message if a cell has another ID than its key, or a cell of a list has another
    /// parent than the node of the list. `window` is for the message.
    #[cfg(debug_assertions)]
    pub fn check(&self, window: impl std::fmt::Display) {
        for (id, c) in &self.cells {
            assert_eq!(c.id, *id, "window @{window}: cell {} has another ID", id.0);
            for item in &c.cells {
                assert_eq!(
                    self.get(item.id).and_then(|k| k.parent),
                    Some(*id),
                    "window @{window}: cell {}: item {} has another parent",
                    id.0,
                    item.id.0
                );
            }
        }
        for root in [self.root, self.saved_root].into_iter().flatten() {
            assert!(
                self.get(root).is_some(),
                "window @{window}: root {} is not in the tree",
                root.0
            );
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ids(t: &LayoutTree, parent: LayoutCellId) -> Vec<LayoutCellId> {
        t.get(parent).unwrap().cells.iter().map(|i| i.id).collect()
    }

    /// A root that is a row of three leaves.
    fn row() -> (LayoutTree, LayoutCellId, [LayoutCellId; 3]) {
        let mut t = LayoutTree::new();
        let root = t.create(None);
        t.set_root(Some(root));
        t.get_mut(root).unwrap().type_ = layout_type::LAYOUT_LEFTRIGHT;
        let kids = [0; 3].map(|_| t.create(Some(root)));
        for k in kids {
            t.insert_tail(root, k);
        }
        (t, root, kids)
    }

    #[test]
    fn the_ids_of_cells_never_repeat() {
        let mut t = LayoutTree::new();
        let a = t.create(None);
        t.free_cell(a, false, &mut Vec::new());
        let b = t.create(None);
        assert_ne!(a, b);
        assert!(t.get(a).is_none());
        assert!(t.get(b).is_some());
    }

    #[cfg(debug_assertions)]
    #[test]
    fn check_passes_for_a_row_of_cells() {
        let (t, root, kids) = row();
        t.check(0);
        for k in kids {
            assert_eq!(t.get(k).unwrap().parent, Some(root));
        }
        assert_eq!(t.root(), Some(root));
        assert_eq!(t.saved_root(), None);
    }

    #[cfg(debug_assertions)]
    #[test]
    #[should_panic(expected = "has another parent")]
    fn check_stops_at_a_cell_in_a_list_with_another_parent() {
        let (mut t, _, [a, b, _]) = row();
        t.get_mut(a).unwrap().parent = Some(b);
        t.check(0);
    }

    #[test]
    fn the_list_functions_keep_the_c_order() {
        let (mut t, root, [a, b, c]) = row();
        assert_eq!(ids(&t, root), [a, b, c]);
        assert_eq!(t.prev_sibling(a), None);
        assert_eq!(t.prev_sibling(c), Some(b));
        assert_eq!(t.next_sibling(a), Some(b));
        assert_eq!(t.next_sibling(c), None);
        let d = t.create(Some(root));
        t.insert_after(root, a, d);
        assert_eq!(ids(&t, root), [a, d, b, c]);
        t.remove_from(root, d);
        t.insert_before(c, d);
        assert_eq!(ids(&t, root), [a, b, d, c]);
        t.remove_from(root, c);
        t.insert_head(root, c);
        assert_eq!(ids(&t, root), [c, a, b, d]);
        t.replace_in(root, b, d);
        assert_eq!(ids(&t, root), [c, a, d, d]);
    }

    #[test]
    fn free_removes_the_cells_below_and_gives_the_panes() {
        let (mut t, root, [a, b, c]) = row();
        for (k, p) in [(a, 1), (b, 2), (c, 3)] {
            t.get_mut(k).unwrap().wp = Some(PaneId(p));
        }
        let mut panes = Vec::new();
        t.free_cell(root, false, &mut panes);
        assert_eq!(panes, [PaneId(1), PaneId(2), PaneId(3)]);
        assert_eq!(t.cells.len(), 0);
    }

    #[test]
    fn free_of_the_nodes_keeps_the_leaf_cells_without_a_parent() {
        let (mut t, root, [a, b, c]) = row();
        let node = t.create(Some(root));
        t.get_mut(node).unwrap().type_ = layout_type::LAYOUT_TOPBOTTOM;
        t.insert_tail(root, node);
        let mut panes = Vec::new();
        t.free_cell(root, true, &mut panes);
        assert!(panes.is_empty());
        assert_eq!(t.cells.len(), 3);
        for k in [a, b, c] {
            assert_eq!(t.get(k).unwrap().parent, None);
        }
        assert!(t.get(root).is_none() && t.get(node).is_none());
    }

    #[test]
    fn a_freed_cell_in_the_list_of_a_node_is_not_a_tiled_child() {
        let (mut t, root, kids) = row();
        assert!(t.has_tiled_child(root));
        // free_cell leaves a freed cell in the list of its parent, as C does, until the caller
        // takes it out. The walk below the node must not read it.
        for k in kids {
            t.free_cell(k, false, &mut Vec::new());
        }
        assert_eq!(ids(&t, root), kids);
        assert!(!t.has_tiled_child(root));
        assert!(!t.takes_part(root));
    }

    #[test]
    fn the_search_by_border_finds_the_cell_before_the_border() {
        let (mut t, root, [a, b, c]) = row();
        for (k, xoff) in [(a, 0), (b, 4), (c, 8)] {
            t.get_mut(k).unwrap().g = layout_geometry {
                sx: 3,
                sy: 5,
                xoff,
                yoff: 0,
            };
        }
        // x 3 is the border between a and b.
        assert_eq!(t.search_by_border(root, 3, 2), Some(a));
        assert_eq!(t.search_by_border(root, 7, 2), Some(b));
        assert_eq!(t.search_by_border(root, 1, 2), None);
    }
}
