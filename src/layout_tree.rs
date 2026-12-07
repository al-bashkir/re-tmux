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
#![deny(clippy::undocumented_unsafe_blocks)]
//! The layout cells of a window, in an arena that the window owns.
//!
//! A cell has an ID from a counter that never repeats, so the ID of a freed cell never names a
//! new cell. The links between cells are IDs: the parent of a cell, the cells of a node (in
//! order) and the pane of a leaf cell. The tree keeps the root, and the root that is saved while
//! the window is zoomed. A pane keeps the ID of its cell.
//!
//! The layout algorithms of the other layout files still follow pointers. So each cell is a
//! `Box` that the tree owns, its address stays the same until the tree frees it, and the links of
//! a cell have a mirror pointer (`parent_ptr`, the `ptr` of a `LayoutItem`). The functions of
//! this file are the only code that writes a link. `check` tests that the mirrors are equal to
//! the IDs. A mirror is deleted when its last reader that follows pointers is rewritten.

use std::ptr::NonNull;

use crate::*;

/// A cell in the list of the cells of a node. The ID is the truth. `ptr` is the address of the
/// cell, a mirror for the code that follows pointers.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct LayoutItem {
    pub id: LayoutCellId,
    pub ptr: NonNull<layout_cell>,
}

/// The layout cells of a window, and the roots of its layout: the root of the layout that is
/// drawn, and the root that is saved while the window is zoomed.
pub struct LayoutTree {
    /// The cells in ID order. Each pointer comes from `Box::leak` in `create`, and `free_cell` or
    /// the drop of the tree makes the `Box` again. IDs come from a counter that only goes up, so
    /// `create` adds at the end.
    cells: Vec<(LayoutCellId, NonNull<layout_cell>)>,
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
            parent_ptr: parent.map_or(std::ptr::null_mut(), |p| self.ptr(p)),
            g: layout_geometry_init(),
            fg: layout_geometry_init(),
            wp: None,
            cells: Vec::new(),
        });
        let at = self.position(id).unwrap_or_else(|at| at);
        self.cells.insert(at, (id, NonNull::from(Box::leak(cell))));
        id
    }

    /// The cell with this ID.
    pub fn get(&self, id: LayoutCellId) -> Option<&layout_cell> {
        let i = self.position(id).ok()?;
        // SAFETY: the pointer is of a `Box` that the tree owns until `free_cell`, which needs
        // `&mut self`, so the cell lives as long as the borrow. The code that follows pointers
        // does not write a cell while a reference of this file lives.
        Some(unsafe { self.cells[i].1.as_ref() })
    }

    /// The cell with this ID, to change.
    pub fn get_mut(&mut self, id: LayoutCellId) -> Option<&mut layout_cell> {
        let i = self.position(id).ok()?;
        // SAFETY: as in `get`; `&mut self` allows no other reference to a cell of the tree.
        Some(unsafe { self.cells[i].1.as_mut() })
    }

    /// The address of the cell with this ID, or null (a mirror for the code that follows
    /// pointers). It reads nothing.
    pub fn ptr(&self, id: LayoutCellId) -> *mut layout_cell {
        self.position(id)
            .map_or(std::ptr::null_mut(), |i| self.cells[i].1.as_ptr())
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

    /// The cell before `id` in the list of its parent (C `TAILQ_PREV`).
    pub fn prev_sibling(&self, id: LayoutCellId) -> Option<LayoutCellId> {
        let cells = &self.get(self.get(id)?.parent?)?.cells;
        let at = cells.iter().position(|item| item.id == id)?;
        at.checked_sub(1).map(|at| cells[at].id)
    }

    /// The address of the root, or null.
    pub fn root_ptr(&self) -> *mut layout_cell {
        self.root.map_or(std::ptr::null_mut(), |id| self.ptr(id))
    }

    /// The address of the saved root, or null.
    pub fn saved_root_ptr(&self) -> *mut layout_cell {
        self.saved_root
            .map_or(std::ptr::null_mut(), |id| self.ptr(id))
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
                    } else {
                        self.free_cell(child, only_nodes, panes);
                    }
                }
            }
            layout_type::LAYOUT_WINDOWPANE => panes.extend(cell.wp),
        }

        if let Ok(i) = self.position(id) {
            let (_, ptr) = self.cells.remove(i);
            // SAFETY: the pointer is of a `Box` that `create` leaked. The entry is gone, so no
            // other `Box` is made from it. Raw pointers to the cell dangle after this, as after
            // the C free.
            drop(unsafe { Box::from_raw(ptr.as_ptr()) });
        }
    }

    /// The item of a cell, for the list of cells of a node.
    fn item(&self, id: LayoutCellId) -> Option<LayoutItem> {
        let i = self.position(id).ok()?;
        Some(LayoutItem {
            id,
            ptr: self.cells[i].1,
        })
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

    /// Set the size and the offsets of a cell.
    pub fn set_size(&mut self, id: LayoutCellId, sx: u32, sy: u32, xoff: i32, yoff: i32) {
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

    /// Set the parent of a cell and the mirror of it. The lists of the cells are not changed.
    pub fn set_parent(&mut self, id: LayoutCellId, parent: Option<LayoutCellId>) {
        let parent_ptr = parent.map_or(std::ptr::null_mut(), |p| self.ptr(p));
        if let Some(c) = self.get_mut(id) {
            c.parent = parent;
            c.parent_ptr = parent_ptr;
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

        log_debug!(
            "{}:{}{:p} type {} [parent {:p}] wp={:p} [{},{} {}x{}]",
            hdr,
            if n == 0 { "" } else { " " },
            lc as *const layout_cell,
            type_str,
            lc.parent_ptr,
            lc.wp.map_or(std::ptr::null_mut(), pane_ptr_any),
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

    /// Stop with a message if a mirror is not equal to its ID. `window` is for the message.
    #[cfg(debug_assertions)]
    pub fn check(&self, window: impl std::fmt::Display) {
        for (id, ptr) in &self.cells {
            let c = self.get(*id).expect("a cell in the list is in the tree");
            assert_eq!(c.id, *id, "window @{window}: cell {} has another ID", id.0);
            assert!(
                std::ptr::eq(
                    c.parent_ptr,
                    c.parent.map_or(std::ptr::null_mut(), |p| self.ptr(p))
                ),
                "window @{window}: cell {}: parent is not the mirror of its ID",
                id.0
            );
            assert!(
                std::ptr::eq(ptr.as_ptr(), c),
                "window @{window}: cell {} has another address",
                id.0
            );
            for item in &c.cells {
                assert!(
                    std::ptr::eq(item.ptr.as_ptr(), self.ptr(item.id)),
                    "window @{window}: cell {}: item {} is not the mirror of its ID",
                    id.0,
                    item.id.0
                );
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

impl Drop for LayoutTree {
    fn drop(&mut self) {
        for (_, ptr) in self.cells.drain(..) {
            // SAFETY: each pointer is of a `Box` that `create` leaked and no other `Box` owns.
            drop(unsafe { Box::from_raw(ptr.as_ptr()) });
        }
    }
}

// The functions below follow pointers, for the layout algorithms that are not rewritten yet. A
// cell pointer that is not null is of a cell in a live tree.

/// The cells of a node in order. The list must not change while the iterator lives.
pub unsafe fn layout_children(lc: *mut layout_cell) -> impl Iterator<Item = *mut layout_cell> {
    let mut i = 0;
    std::iter::from_fn(move || {
        // SAFETY: the caller keeps `lc` and its list while the iterator lives.
        let cells = unsafe { &(*lc).cells };
        let item = cells.get(i)?;
        i += 1;
        Some(item.ptr.as_ptr())
    })
}

/// The first cell of a node, or null (C `TAILQ_FIRST`).
pub unsafe fn layout_first_child(lc: *mut layout_cell) -> *mut layout_cell {
    // SAFETY: as the functions above.
    unsafe { (*lc).cells.first() }.map_or(std::ptr::null_mut(), |i| i.ptr.as_ptr())
}

/// The last cell of a node, or null (C `TAILQ_LAST`).
pub unsafe fn layout_last_child(lc: *mut layout_cell) -> *mut layout_cell {
    // SAFETY: as the functions above.
    unsafe { (*lc).cells.last() }.map_or(std::ptr::null_mut(), |i| i.ptr.as_ptr())
}

/// The cell after `lc` in the list of its parent, or null (C `TAILQ_NEXT`).
pub unsafe fn layout_next_cell(lc: *mut layout_cell) -> *mut layout_cell {
    // SAFETY: as the functions above; the parent of a cell is valid.
    unsafe {
        let parent = (*lc).parent_ptr;
        if parent.is_null() {
            return std::ptr::null_mut();
        }
        let cells = &(*parent).cells;
        let at = cells.iter().position(|i| i.id == (*lc).id);
        at.and_then(|at| cells.get(at + 1))
            .map_or(std::ptr::null_mut(), |i| i.ptr.as_ptr())
    }
}

/// The item of a cell, for a list of cells.
unsafe fn layout_item(lc: *mut layout_cell) -> LayoutItem {
    // SAFETY: the caller gives a cell that is not null.
    unsafe {
        LayoutItem {
            id: (*lc).id,
            ptr: NonNull::new_unchecked(lc),
        }
    }
}

/// Put a cell first in the list of a node (C `TAILQ_INSERT_HEAD`). The parent of the cell is not
/// changed.
pub unsafe fn layout_insert_head(parent: *mut layout_cell, lc: *mut layout_cell) {
    // SAFETY: the caller gives cells that are not null.
    unsafe { (*parent).cells.insert(0, layout_item(lc)) };
}

/// Put a cell last in the list of a node (C `TAILQ_INSERT_TAIL`).
pub unsafe fn layout_insert_tail(parent: *mut layout_cell, lc: *mut layout_cell) {
    // SAFETY: the caller gives cells that are not null.
    unsafe { (*parent).cells.push(layout_item(lc)) };
}

/// Put a cell after `at` in the list of a node (C `TAILQ_INSERT_AFTER`).
pub unsafe fn layout_insert_after(
    parent: *mut layout_cell,
    at: *mut layout_cell,
    lc: *mut layout_cell,
) {
    // SAFETY: the caller gives cells that are not null, and `at` is in the list.
    unsafe {
        let i = (*parent).cells.iter().position(|i| i.id == (*at).id);
        let i = i.map_or((*parent).cells.len(), |i| i + 1);
        (*parent).cells.insert(i, layout_item(lc));
    }
}

/// Take a cell out of the list of a node (C `TAILQ_REMOVE`). The parent of the cell is not
/// changed.
pub unsafe fn layout_remove_from(parent: *mut layout_cell, lc: *mut layout_cell) {
    // SAFETY: the caller gives cells that are not null.
    unsafe {
        let id = (*lc).id;
        (*parent).cells.retain(|i| i.id != id);
    }
}

/// Set the parent of a cell, and the mirror of it (null for none).
pub unsafe fn layout_set_parent(lc: *mut layout_cell, parent: *mut layout_cell) {
    // SAFETY: the caller gives a cell that is not null, and a parent that is null or a cell.
    unsafe {
        (*lc).parent = (!parent.is_null()).then(|| (*parent).id);
        (*lc).parent_ptr = parent;
    }
}

/// The pane of a cell, or null.
pub unsafe fn layout_cell_pane(lc: *mut layout_cell) -> *mut window_pane {
    // SAFETY: the caller gives a cell that is not null.
    unsafe { (*lc).wp }.map_or(std::ptr::null_mut(), pane_ptr_any)
}

/// The cell of a pane, or null. The cell is in the tree of the window of the pane.
pub unsafe fn pane_cell(wp: *mut window_pane) -> *mut layout_cell {
    // SAFETY: the caller gives a pane that is not null, with a window that is not freed.
    unsafe {
        match (*wp).layout_cell {
            Some(id) if !(*wp).window.is_null() => (*(*wp).window).layout.ptr(id),
            _ => std::ptr::null_mut(),
        }
    }
}

/// The cell that a pane had when its window was zoomed, or null.
pub unsafe fn pane_saved_cell(wp: *mut window_pane) -> *mut layout_cell {
    // SAFETY: as `pane_cell`.
    unsafe {
        match (*wp).saved_layout_cell {
            Some(id) if !(*wp).window.is_null() => (*(*wp).window).layout.ptr(id),
            _ => std::ptr::null_mut(),
        }
    }
}

/// Set the cell of a pane (null for none).
pub unsafe fn pane_set_cell(wp: *mut window_pane, lc: *mut layout_cell) {
    // SAFETY: the caller gives a pane that is not null, and a cell that is null or valid.
    unsafe { (*wp).layout_cell = (!lc.is_null()).then(|| (*lc).id) };
}

/// Set the pane of a cell (null for none).
pub unsafe fn layout_cell_set_pane(lc: *mut layout_cell, wp: *mut window_pane) {
    // SAFETY: the caller gives a cell that is not null, and a pane that is null or valid.
    unsafe { (*lc).wp = (!wp.is_null()).then(|| PaneId((*wp).id)) };
}

/// The root of the layout of a window, or null.
pub unsafe fn window_layout_root(w: *mut window) -> *mut layout_cell {
    // SAFETY: the caller gives a window that is not null.
    unsafe { (*w).layout.root_ptr() }
}

/// The root that is saved while the window is zoomed, or null.
pub unsafe fn window_layout_saved_root(w: *mut window) -> *mut layout_cell {
    // SAFETY: as `window_layout_root`.
    unsafe { (*w).layout.saved_root_ptr() }
}

/// Set the root of the layout of a window (null for none).
pub unsafe fn window_set_layout_root(w: *mut window, lc: *mut layout_cell) {
    // SAFETY: the caller gives a window that is not null, and a cell that is null or valid.
    unsafe { (*w).layout.set_root((!lc.is_null()).then(|| (*lc).id)) };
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
            // SAFETY: both cells are in the tree.
            unsafe { layout_insert_tail(t.ptr(root), t.ptr(k)) };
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

    #[test]
    fn a_cell_keeps_its_address_while_others_come_and_go() {
        let mut t = LayoutTree::new();
        let a = t.create(None);
        let p = t.ptr(a);
        let b = t.create(None);
        t.free_cell(b, false, &mut Vec::new());
        for _ in 0..20 {
            t.create(Some(a));
        }
        assert_eq!(t.ptr(a), p);
        assert!(t.ptr(b).is_null());
    }

    #[cfg(debug_assertions)]
    #[test]
    fn the_mirrors_are_equal_to_the_ids() {
        let (t, root, kids) = row();
        t.check(0);
        for k in kids {
            assert_eq!(t.get(k).unwrap().parent, Some(root));
            assert_eq!(t.get(k).unwrap().parent_ptr, t.ptr(root));
        }
        assert_eq!(t.root_ptr(), t.ptr(root));
        assert!(t.saved_root_ptr().is_null());
    }

    #[cfg(debug_assertions)]
    #[test]
    #[should_panic(expected = "is not the mirror of its ID")]
    fn check_stops_at_a_mirror_that_is_not_its_id() {
        let (mut t, _, [a, b, _]) = row();
        let pb = t.ptr(b);
        t.get_mut(a).unwrap().parent_ptr = pb;
        t.check(0);
    }

    #[test]
    fn the_list_functions_keep_the_c_order() {
        let (mut t, root, [a, b, c]) = row();
        let (pr, pa, pb, pc) = (t.ptr(root), t.ptr(a), t.ptr(b), t.ptr(c));
        assert_eq!(ids(&t, root), [a, b, c]);
        // SAFETY: the cells are in the tree.
        unsafe {
            assert_eq!(layout_next_cell(pa), pb);
            assert!(layout_next_cell(pc).is_null());
            assert_eq!((layout_first_child(pr), layout_last_child(pr)), (pa, pc));
            assert_eq!(layout_children(pr).collect::<Vec<_>>(), [pa, pb, pc]);
        }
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
        // The mirrors are the cells.
        assert_eq!(t.get(root).unwrap().cells[2].ptr.as_ptr(), t.ptr(d));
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
        // SAFETY: the cells are in the tree.
        unsafe { layout_insert_tail(t.ptr(root), t.ptr(node)) };
        let mut panes = Vec::new();
        t.free_cell(root, true, &mut panes);
        assert!(panes.is_empty());
        assert_eq!(t.cells.len(), 3);
        for k in [a, b, c] {
            assert_eq!(t.get(k).unwrap().parent, None);
            assert!(t.get(k).unwrap().parent_ptr.is_null());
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
