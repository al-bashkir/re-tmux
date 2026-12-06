// Copyright (c) 2009 Nicholas Marriott <nicholas.marriott@gmail.com>
// Copyright (c) 2016 Stephen Kent <smkent@smkent.net>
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

/// Width and padding of the scrollbar of a pane (the active pane of a window,
/// in most callers). A window without a pane gets the default sizes.
unsafe fn layout_scrollbar_size(wp: *mut window_pane) -> (u32, u32) {
    unsafe {
        let (width, pad) = if wp.is_null() {
            (
                PANE_SCROLLBARS_DEFAULT_WIDTH,
                PANE_SCROLLBARS_DEFAULT_PADDING,
            )
        } else {
            ((*wp).scrollbar_style.width, (*wp).scrollbar_style.pad)
        };
        (width as u32, pad as u32)
    }
}

/// Initialize cell geometry to the sentinel values (none).
pub fn layout_geometry_init() -> layout_geometry {
    layout_geometry {
        sx: u32::MAX,
        sy: u32::MAX,
        xoff: i32::MAX,
        yoff: i32::MAX,
    }
}

pub unsafe fn layout_create_cell(lcparent: *mut layout_cell) -> *mut layout_cell {
    unsafe {
        let lc = Box::leak(Box::new(layout_cell {
            type_: layout_type::LAYOUT_WINDOWPANE,
            flags: 0,
            parent: lcparent,
            g: layout_geometry_init(),
            fg: layout_geometry_init(),
            wp: null_mut(),
            cells: tailq_head {
                tqh_first: null_mut(),
                tqh_last: null_mut(),
            },
            entry: tailq_entry::default(),
        }));
        tailq_init(&raw mut lc.cells);

        lc
    }
}

/// Free a layout cell and the cells below it. With `only_nodes` only the nodes are freed: the
/// leaf cells (the ones of the panes) are kept, but are no longer in the lists of the nodes.
pub unsafe fn layout_free_cell(lc: *mut layout_cell, only_nodes: bool) {
    unsafe {
        if lc.is_null() || (only_nodes && (*lc).type_ == layout_type::LAYOUT_WINDOWPANE) {
            return;
        }

        match (*lc).type_ {
            layout_type::LAYOUT_LEFTRIGHT | layout_type::LAYOUT_TOPBOTTOM => {
                let mut lcchild = tailq_first(&raw mut (*lc).cells);
                while !lcchild.is_null() {
                    let lcnext = tailq_next(lcchild);
                    if !only_nodes || (*lcchild).type_ != layout_type::LAYOUT_WINDOWPANE {
                        tailq_remove(&raw mut (*lc).cells, lcchild);
                        layout_free_cell(lcchild, only_nodes);
                    }
                    lcchild = lcnext;
                }
            }
            layout_type::LAYOUT_WINDOWPANE => {
                if !(*lc).wp.is_null() {
                    if !(*(*lc).wp).layout_cell.is_null() {
                        (*(*(*lc).wp).layout_cell).parent = null_mut();
                    }
                    (*(*lc).wp).layout_cell = null_mut();
                }
            }
        }

        free_(lc);
    }
}

pub unsafe fn layout_print_cell(lc: *mut layout_cell, hdr: *const u8, n: u32) {
    unsafe {
        if lc.is_null() {
            return;
        }

        let type_str = match (*lc).type_ {
            layout_type::LAYOUT_LEFTRIGHT => c"LEFTRIGHT",
            layout_type::LAYOUT_TOPBOTTOM => c"TOPBOTTOM",
            layout_type::LAYOUT_WINDOWPANE => c"WINDOWPANE",
        };

        log_debug!(
            "{}:{}{:p} type {} [parent {:p}] wp={:p} [{},{} {}x{}]",
            _s(hdr),
            if n == 0 { "" } else { " " },
            lc as *mut c_void,
            type_str.to_string_lossy(),
            (*lc).parent as *mut c_void,
            (*lc).wp as *mut c_void,
            (*lc).g.xoff,
            (*lc).g.yoff,
            (*lc).g.sx,
            (*lc).g.sy,
        );

        match (*lc).type_ {
            layout_type::LAYOUT_LEFTRIGHT | layout_type::LAYOUT_TOPBOTTOM => {
                for lcchild in tailq_foreach(&raw mut (*lc).cells) {
                    layout_print_cell(lcchild.as_ptr(), hdr, n + 1);
                }
            }
            layout_type::LAYOUT_WINDOWPANE => (),
        }
    }
}

/// The cell of the layout of a window that has the border at a position (null if there is none).
pub fn layout_search_by_border(w: WindowId, x: u32, y: u32) -> *mut layout_cell {
    assert_no_scope("layout_search_by_border");
    let w = window_ptr(w);
    if w.is_null() {
        return null_mut();
    }
    // SAFETY: the table gives the pointer of a live window, and the cells of its layout are valid.
    unsafe {
        let root = (*w).layout_root;
        if root.is_null() {
            return null_mut();
        }
        layout_search_cell_by_border(root, x, y)
    }
}

unsafe fn layout_search_cell_by_border(lc: *mut layout_cell, x: u32, y: u32) -> *mut layout_cell {
    unsafe {
        let mut last: *mut layout_cell = null_mut();

        for lcchild in tailq_foreach(&raw mut (*lc).cells) {
            let lcchild = lcchild.as_ptr();

            if x as i32 >= (*lcchild).g.xoff
                && (x as i32) < (*lcchild).g.xoff + (*lcchild).g.sx as i32
                && y as i32 >= (*lcchild).g.yoff
                && (y as i32) < (*lcchild).g.yoff + (*lcchild).g.sy as i32
            {
                // Inside the cell - recurse
                return layout_search_cell_by_border(lcchild, x, y);
            }

            if last.is_null() {
                last = lcchild;
                continue;
            }

            match (*lc).type_ {
                layout_type::LAYOUT_LEFTRIGHT => {
                    if (x as i32) < (*lcchild).g.xoff
                        && x as i32 >= (*last).g.xoff + (*last).g.sx as i32
                    {
                        return last;
                    }
                }
                layout_type::LAYOUT_TOPBOTTOM => {
                    if (y as i32) < (*lcchild).g.yoff
                        && y as i32 >= (*last).g.yoff + (*last).g.sy as i32
                    {
                        return last;
                    }
                }
                layout_type::LAYOUT_WINDOWPANE => (),
            }

            last = lcchild;
        }

        null_mut()
    }
}

pub unsafe fn layout_set_size(lc: *mut layout_cell, sx: u32, sy: u32, xoff: i32, yoff: i32) {
    unsafe {
        (*lc).g.sx = sx;
        (*lc).g.sy = sy;
        (*lc).g.xoff = xoff;
        (*lc).g.yoff = yoff;
    }
}

pub unsafe fn layout_make_leaf(lc: *mut layout_cell, wp: *mut window_pane) {
    unsafe {
        (*lc).type_ = layout_type::LAYOUT_WINDOWPANE;
        tailq_init(&raw mut (*lc).cells);
        (*wp).layout_cell = lc;
        (*lc).wp = wp;
    }
}

pub unsafe fn layout_make_node(lc: *mut layout_cell, type_: layout_type) {
    unsafe {
        if type_ == layout_type::LAYOUT_WINDOWPANE {
            fatalx("bad layout type");
        }
        (*lc).type_ = type_;
        tailq_init(&raw mut (*lc).cells);

        if !(*lc).wp.is_null() {
            (*(*lc).wp).layout_cell = null_mut();
        }
        (*lc).wp = null_mut();
    }
}

/// Is this cell a leaf that is drawn as part of the tiled layout?
pub unsafe fn layout_cell_is_tiled(lc: *mut layout_cell) -> bool {
    unsafe {
        (*lc).type_ == layout_type::LAYOUT_WINDOWPANE && (*lc).flags & LAYOUT_CELL_FLOATING == 0
    }
}

/// Does this node have a tiled leaf anywhere below it?
pub unsafe fn layout_cell_has_tiled_child(lc: *mut layout_cell) -> bool {
    unsafe {
        if (*lc).type_ == layout_type::LAYOUT_WINDOWPANE {
            return false;
        }
        tailq_foreach(&raw mut (*lc).cells).any(|lcchild| {
            let lcchild = lcchild.as_ptr();
            layout_cell_is_tiled(lcchild) || layout_cell_has_tiled_child(lcchild)
        })
    }
}

/// Is this cell tiled, or a node with a tiled cell below it?
pub unsafe fn layout_cell_takes_part(lc: *mut layout_cell) -> bool {
    unsafe { layout_cell_is_tiled(lc) || layout_cell_has_tiled_child(lc) }
}

/// Is this the first cell of its parent that is tiled or has a tiled child?
unsafe fn layout_cell_is_first_tiled(lc: *mut layout_cell) -> bool {
    unsafe {
        let lcparent = (*lc).parent;
        if lcparent.is_null() {
            return layout_cell_is_tiled(lc);
        }

        let first = tailq_foreach(&raw mut (*lcparent).cells)
            .map(NonNull::as_ptr)
            .find(|&lcchild| layout_cell_takes_part(lcchild));
        first == Some(lc)
    }
}

/// Is this the last cell of its parent that is tiled or has a tiled child?
unsafe fn layout_cell_is_last_tiled(lc: *mut layout_cell) -> bool {
    unsafe {
        let lcparent = (*lc).parent;
        if lcparent.is_null() {
            return layout_cell_is_tiled(lc);
        }

        let last = tailq_foreach_reverse(&raw mut (*lcparent).cells)
            .map(NonNull::as_ptr)
            .find(|&lcchild| layout_cell_takes_part(lcchild));
        last == Some(lc)
    }
}

/// Find the first tiled leaf in the cell or below it.
unsafe fn layout_cell_get_first_tiled(lc: *mut layout_cell) -> *mut layout_cell {
    unsafe {
        if layout_cell_is_tiled(lc) {
            return lc;
        }
        if (*lc).type_ == layout_type::LAYOUT_WINDOWPANE {
            return null_mut();
        }

        for lcchild in tailq_foreach(&raw mut (*lc).cells).map(NonNull::as_ptr) {
            if layout_cell_is_tiled(lcchild) {
                return lcchild;
            }
            if (*lcchild).type_ != layout_type::LAYOUT_WINDOWPANE {
                let lcchild2 = layout_cell_get_first_tiled(lcchild);
                if !lcchild2.is_null() {
                    return lcchild2;
                }
            }
        }
        null_mut()
    }
}

/// Fix cell offsets for a child cell.
unsafe fn layout_fix_offsets1(lc: *mut layout_cell) {
    unsafe {
        if (*lc).type_ == layout_type::LAYOUT_LEFTRIGHT {
            let mut xoff = (*lc).g.xoff;
            for lcchild in tailq_foreach(&raw mut (*lc).cells) {
                let lcchild = lcchild.as_ptr();
                if !layout_cell_takes_part(lcchild) {
                    continue;
                }
                (*lcchild).g.xoff = xoff;
                (*lcchild).g.yoff = (*lc).g.yoff;
                if (*lcchild).type_ != layout_type::LAYOUT_WINDOWPANE {
                    layout_fix_offsets1(lcchild);
                }
                xoff += (*lcchild).g.sx as i32 + 1;
            }
        } else {
            let mut yoff = (*lc).g.yoff;
            for lcchild in tailq_foreach(&raw mut (*lc).cells) {
                let lcchild = lcchild.as_ptr();
                if !layout_cell_takes_part(lcchild) {
                    continue;
                }
                (*lcchild).g.xoff = (*lc).g.xoff;
                (*lcchild).g.yoff = yoff;
                if (*lcchild).type_ != layout_type::LAYOUT_WINDOWPANE {
                    layout_fix_offsets1(lcchild);
                }
                yoff += (*lcchild).g.sy as i32 + 1;
            }
        }
    }
}

/// Update cell offsets based on their sizes.
pub fn layout_fix_offsets(w: WindowId) {
    assert_no_scope("layout_fix_offsets");
    let w = window_ptr_any(w);
    if w.is_null() {
        return;
    }
    // SAFETY: the table gives the pointer of a window, and the cells of its layout are valid.
    unsafe {
        let lc = (*w).layout_root;
        if lc.is_null() {
            return;
        }

        // Root consists of a single floating cell.
        if (*lc).flags & LAYOUT_CELL_FLOATING != 0 {
            return;
        }

        (*lc).g.xoff = 0;
        (*lc).g.yoff = 0;
        layout_fix_offsets1(lc);
    }
}

/// Is this a top cell?
unsafe fn layout_cell_is_top(root: *mut layout_cell, mut lc: *mut layout_cell) -> c_int {
    unsafe {
        while lc != root {
            let next = (*lc).parent;
            if next.is_null() {
                return 0;
            }
            if (*next).type_ == layout_type::LAYOUT_TOPBOTTOM && !layout_cell_is_first_tiled(lc) {
                return 0;
            }
            lc = next;
        }
        1
    }
}

/// Is this a bottom cell?
unsafe fn layout_cell_is_bottom(root: *mut layout_cell, mut lc: *mut layout_cell) -> c_int {
    unsafe {
        while lc != root {
            let next = (*lc).parent;
            if next.is_null() {
                return 0;
            }
            if (*next).type_ == layout_type::LAYOUT_TOPBOTTOM && !layout_cell_is_last_tiled(lc) {
                return 0;
            }
            lc = next;
        }
        1
    }
}

/// Returns 1 if we need to add an extra line for the pane status line. This is
/// the case for the most upper or lower panes only.
pub unsafe fn layout_add_horizontal_border(
    root: *mut layout_cell,
    lc: *mut layout_cell,
    status: pane_status,
) -> bool {
    unsafe {
        if status == pane_status::PANE_STATUS_TOP {
            return layout_cell_is_top(root, lc) != 0;
        }
        if status == pane_status::PANE_STATUS_BOTTOM {
            return layout_cell_is_bottom(root, lc) != 0;
        }
        false
    }
}

/// Update pane offsets and sizes based on their cells.
pub fn layout_fix_panes(w: WindowId, skip: Option<PaneId>) {
    assert_no_scope("layout_fix_panes");
    let w = window_ptr_any(w);
    if w.is_null() {
        return;
    }
    let skip = skip.map_or(null_mut(), pane_ptr_any);
    // SAFETY: the table gives the pointer of a window and of the pane, and the cells of the
    // layout are valid.
    unsafe {
        let root = (*w).layout_root;
        let mut changed = false;

        for wp in window_panes(w) {
            let wp = wp.as_ptr();
            let lc = (*wp).layout_cell;
            if lc.is_null() || wp == skip {
                continue;
            }

            let (old_xoff, old_yoff, old_sx, old_sy) = ((*wp).xoff, (*wp).yoff, (*wp).sx, (*wp).sy);

            (*wp).xoff = (*lc).g.xoff;
            (*wp).yoff = (*lc).g.yoff;
            let mut sx = (*lc).g.sx;
            let mut sy = (*lc).g.sy;

            let status: pane_status =
                pane_status::try_from(window_pane_get_pane_status(wp)).unwrap();
            if !window_pane_is_floating(wp) && layout_add_horizontal_border(root, lc, status) {
                if status == pane_status::PANE_STATUS_TOP {
                    (*wp).yoff += 1;
                }
                if sy > 1 {
                    sy -= 1;
                }
            }

            if window_pane_scrollbar_reserve(wp) {
                let sb_w = (*wp).scrollbar_style.width.max(1);
                let sb_pad = (*wp).scrollbar_style.pad.max(0);
                if (*w).sb_pos == PANE_SCROLLBARS_LEFT {
                    if (sx as i32).wrapping_sub(sb_w).wrapping_sub(sb_pad) < PANE_MINIMUM as i32 {
                        (*wp).xoff = (*wp).xoff.wrapping_add(sx as i32 - PANE_MINIMUM as i32);
                        sx = PANE_MINIMUM;
                    } else {
                        sx = sx.wrapping_sub(sb_w as u32).wrapping_sub(sb_pad as u32);
                        (*wp).xoff += sb_w + sb_pad;
                    }
                } else if (sx as i32).wrapping_sub(sb_w).wrapping_sub(sb_pad) < PANE_MINIMUM as i32
                {
                    // sb_pos == PANE_SCROLLBARS_RIGHT
                    sx = PANE_MINIMUM;
                } else {
                    sx = sx.wrapping_sub(sb_w as u32).wrapping_sub(sb_pad as u32);
                }
                (*wp).flags |= window_pane_flags::PANE_REDRAWSCROLLBAR;
            }

            window_pane_resize(wp, sx, sy);

            if (*wp).xoff != old_xoff
                || (*wp).yoff != old_yoff
                || (*wp).sx != old_sx
                || (*wp).sy != old_sy
            {
                changed = true;
            }
        }
        if changed {
            redraw_invalidate_scene(w);
        }
    }
}

/// Count the number of available cells in a layout, with the floating cells if `with_floating` is set.
pub unsafe fn layout_count_cells(lc: *mut layout_cell, with_floating: bool) -> u32 {
    unsafe {
        match (*lc).type_ {
            layout_type::LAYOUT_WINDOWPANE => {
                if (*lc).flags & LAYOUT_CELL_FLOATING != 0 && !with_floating {
                    return 0;
                }
                1
            }
            layout_type::LAYOUT_LEFTRIGHT | layout_type::LAYOUT_TOPBOTTOM => {
                let mut count = 0;
                for lcchild in tailq_foreach(&raw mut (*lc).cells) {
                    count += layout_count_cells(lcchild.as_ptr(), with_floating);
                }
                count
            }
        }
    }
}

/// Calculate how much size is available to be removed from a cell.
pub unsafe fn layout_resize_check(w: *mut window, lc: *mut layout_cell, type_: layout_type) -> u32 {
    unsafe {
        let mut available: u32;
        let mut minimum: u32;

        let status: pane_status = pane_status::try_from(window_get_pane_status(w)).unwrap();

        // Floating cells do not take space from the tiled layout.
        if !layout_cell_takes_part(lc) {
            return 0;
        }

        if (*lc).type_ == layout_type::LAYOUT_WINDOWPANE {
            // Space available in this cell only.
            if type_ == layout_type::LAYOUT_LEFTRIGHT {
                available = (*lc).g.sx;
                if (*w).sb == PANE_SCROLLBARS_ALWAYS {
                    let (sb_w, sb_pad) = layout_scrollbar_size((*w).active);
                    minimum = PANE_MINIMUM.wrapping_add(sb_w).wrapping_add(sb_pad);
                } else {
                    minimum = PANE_MINIMUM;
                }
            } else {
                available = (*lc).g.sy;
                if layout_add_horizontal_border((*w).layout_root, lc, status) {
                    minimum = PANE_MINIMUM + 1;
                } else {
                    minimum = PANE_MINIMUM;
                }
            }
            if available > minimum {
                available -= minimum;
            } else {
                available = 0;
            }
        } else if (*lc).type_ == type_ {
            // Same type: total of available space in all child cells.
            available = 0;
            for lcchild in tailq_foreach(&raw mut (*lc).cells) {
                available += layout_resize_check(w, lcchild.as_ptr(), type_);
            }
        } else {
            // Different type: minimum of available space in child cells.
            minimum = u32::MAX;
            for lcchild in tailq_foreach(&raw mut (*lc).cells) {
                if !layout_cell_takes_part(lcchild.as_ptr()) {
                    continue;
                }
                available = layout_resize_check(w, lcchild.as_ptr(), type_);
                if available < minimum {
                    minimum = available;
                }
            }
            available = minimum;
        }

        available
    }
}

/// Adjust cell size evenly, including altering its children. This function
/// expects the change to have already been bounded to the space available.
pub unsafe fn layout_resize_adjust(
    w: *mut window,
    lc: *mut layout_cell,
    type_: layout_type,
    mut change: i32,
) {
    unsafe {
        // Adjust the cell size
        if type_ == layout_type::LAYOUT_LEFTRIGHT {
            (*lc).g.sx = ((*lc).g.sx as i32 + change) as u32;
        } else {
            (*lc).g.sy = ((*lc).g.sy as i32 + change) as u32;
        }

        // If this is a leaf cell, that is all that is necessary
        if (*lc).type_ == layout_type::LAYOUT_WINDOWPANE {
            return;
        }

        // Child cell runs in a different direction
        if (*lc).type_ != type_ {
            for lcchild in tailq_foreach(&raw mut (*lc).cells) {
                if !layout_cell_takes_part(lcchild.as_ptr()) {
                    continue;
                }
                layout_resize_adjust(w, lcchild.as_ptr(), type_, change);
            }
            return;
        }

        // If a node does not contain any tiled cells, there is nothing to do.
        if !layout_cell_has_tiled_child(lc) {
            return;
        }

        // Child cell runs in the same direction. Adjust each child equally
        // until no further change is possible.
        while change != 0 {
            let mut changed = false;
            for lcchild in tailq_foreach(&raw mut (*lc).cells) {
                if change == 0 {
                    break;
                }
                if !layout_cell_takes_part(lcchild.as_ptr()) {
                    continue;
                }
                if change > 0 {
                    layout_resize_adjust(w, lcchild.as_ptr(), type_, 1);
                    change -= 1;
                    changed = true;
                    continue;
                }
                if layout_resize_check(w, lcchild.as_ptr(), type_) > 0 {
                    layout_resize_adjust(w, lcchild.as_ptr(), type_, -1);
                    change += 1;
                    changed = true;
                }
            }
            if !changed {
                break;
            }
        }
    }
}

/// Resize a cell to a specified size.
pub unsafe fn layout_resize_set_size(
    w: *mut window,
    lc: *mut layout_cell,
    type_: layout_type,
    size: u32,
) {
    unsafe {
        let change = if type_ == layout_type::LAYOUT_LEFTRIGHT {
            size.wrapping_sub((*lc).g.sx)
        } else {
            size.wrapping_sub((*lc).g.sy)
        };
        layout_resize_adjust(w, lc, type_, change as i32);
    }
}

/// Find and return the nearest neighbour to a cell in a specific direction.
unsafe fn layout_cell_get_neighbour_dir(lc: *mut layout_cell, direction: bool) -> *mut layout_cell {
    unsafe {
        let mut lcn = lc;

        loop {
            lcn = if direction {
                tailq_next(lcn)
            } else {
                tailq_prev(lcn)
            };

            if lcn.is_null() || layout_cell_takes_part(lcn) {
                return lcn;
            }
        }
    }
}

/// Find and return the nearest neighbour. Prefers cells "after" the specified cell. This behavior
/// defines how cell dimensions are redistributed when a cell is hidden/shown and floated/tiled.
pub unsafe fn layout_cell_get_neighbour(lc: *mut layout_cell) -> *mut layout_cell {
    unsafe {
        let lcparent = (*lc).parent;
        let mut direction = true;

        if lcparent.is_null() {
            return null_mut();
        }

        if lc == tailq_last(&raw mut (*lcparent).cells) {
            direction = !direction;
        }

        let mut lcother = layout_cell_get_neighbour_dir(lc, direction);
        if lcother.is_null() {
            lcother = layout_cell_get_neighbour_dir(lc, !direction);
        }

        lcother
    }
}

/// Destroy a cell and redistribute the space.
pub unsafe fn layout_destroy_cell(
    w: *mut window,
    lc: *mut layout_cell,
    lcroot: *mut *mut layout_cell,
) {
    unsafe {
        let lcparent = (*lc).parent;

        // If no parent, this is the last pane in a window.
        if lcparent.is_null() {
            if *lcroot == lc {
                *lcroot = std::ptr::null_mut();
            }
            layout_free_cell(lc, false);
            return;
        }

        if !layout_cell_is_tiled(lc) {
            tailq_remove(&mut (*lcparent).cells, lc);
            layout_free_cell(lc, false);
        } else {
            let lcother = layout_cell_get_neighbour(lc);
            if !lcother.is_null() {
                let change = if (*lcparent).type_ == layout_type::LAYOUT_LEFTRIGHT {
                    (*lc).g.sx as i32 + 1
                } else {
                    (*lc).g.sy as i32 + 1
                };
                layout_resize_adjust(w, lcother, (*lcparent).type_, change);
            } else {
                layout_remove_cell_tile(w, lcparent);
            }

            // Remove this from the parent's list
            tailq_remove(&mut (*lcparent).cells, lc);
            layout_free_cell(lc, false);
        }

        // If the parent now has one cell, remove the parent from the tree and
        // replace it by that cell
        let lc = tailq_first(&raw mut (*lcparent).cells);
        if !lc.is_null() && tailq_next(lc).is_null() {
            tailq_remove(&raw mut (*lcparent).cells, lc);

            (*lc).parent = (*lcparent).parent;
            if (*lc).parent.is_null() {
                if layout_cell_is_tiled(lc) {
                    (*lc).g.xoff = 0;
                    (*lc).g.yoff = 0;
                }
                *lcroot = lc;
            } else {
                tailq_replace(&mut (*(*lc).parent).cells, lcparent, lc);
            }

            layout_free_cell(lcparent, false);
        }
    }
}

pub fn layout_init(w: WindowId, wp: PaneId) {
    assert_no_scope("layout_init");
    let (wptr, wpptr) = (window_ptr_any(w), pane_ptr_any(wp));
    if wptr.is_null() || wpptr.is_null() {
        return;
    }
    // SAFETY: the table gives the pointers of a window and of a pane.
    unsafe {
        let lc = layout_create_cell(std::ptr::null_mut());
        (*wptr).layout_root = lc;
        layout_set_size(lc, (*wptr).sx, (*wptr).sy, 0, 0);
        layout_make_leaf(lc, wpptr);
    }
    layout_fix_panes(w, None);
}

pub fn layout_free(w: WindowId, only_nodes: bool) {
    assert_no_scope("layout_free");
    let w = window_ptr_any(w);
    if w.is_null() {
        return;
    }
    // SAFETY: the table gives the pointer of a window, and the cells of its layout are valid.
    unsafe {
        layout_free_cell((*w).layout_root, only_nodes);
    }
}

/// Move and resize floating panes so they stay inside the window.
unsafe fn layout_clamp_floating_panes(w: *mut window, sx: u32, sy: u32) {
    unsafe {
        for wp in window_z_panes(w).map(NonNull::as_ptr) {
            let lc = (*wp).layout_cell;
            if lc.is_null() || (*lc).flags & LAYOUT_CELL_FLOATING == 0 {
                continue;
            }
            let pad = u32::from(window_pane_get_pane_lines(wp) != pane_lines::PANE_LINES_NONE);

            let mut csx = (*lc).g.sx;
            let mut avail = sx.saturating_sub(2 * pad);
            if csx > avail {
                csx = avail.max(PANE_MINIMUM);
            }
            let mut csy = (*lc).g.sy;
            avail = sy.saturating_sub(2 * pad);
            if csy > avail {
                csy = avail.max(PANE_MINIMUM);
            }
            if csx != (*lc).g.sx || csy != (*lc).g.sy {
                layout_set_size(lc, csx, csy, (*lc).g.xoff, (*lc).g.yoff);
            }

            // The sums are C unsigned (an offset below zero wraps and so is outside the window).
            if ((*lc).g.xoff as u32)
                .wrapping_add((*lc).g.sx)
                .wrapping_add(pad)
                > sx
            {
                if (*lc).g.sx.wrapping_add(2 * pad) >= sx {
                    (*lc).g.xoff = pad as i32;
                } else {
                    (*lc).g.xoff = sx.wrapping_sub((*lc).g.sx).wrapping_sub(pad) as i32;
                }
            }
            if ((*lc).g.yoff as u32)
                .wrapping_add((*lc).g.sy)
                .wrapping_add(pad)
                > sy
            {
                if (*lc).g.sy.wrapping_add(2 * pad) >= sy {
                    (*lc).g.yoff = pad as i32;
                } else {
                    (*lc).g.yoff = sy.wrapping_sub((*lc).g.sy).wrapping_sub(pad) as i32;
                }
            }
        }
    }
}

/// Resize the entire layout after window resize.
pub fn layout_resize(wid: WindowId, sx: c_uint, sy: c_uint) {
    assert_no_scope("layout_resize");
    let w = window_ptr_any(wid);
    if w.is_null() {
        return;
    }
    // SAFETY: the table gives the pointer of a window, and the cells of its layout are valid.
    unsafe {
        let lc = (*w).layout_root;
        if lc.is_null() {
            return;
        }

        // Adjust horizontally. Do not attempt to reduce the layout lower than
        // the minimum (more than the amount returned by layout_resize_check).
        //
        // This can mean that the window size is smaller than the total layout
        // size: redrawing this is handled at a higher level, but it does leave
        // a problem with growing the window size here: if the current size is
        // < the minimum, growing proportionately by adding to each pane is
        // wrong as it would keep the layout size larger than the window size.
        // Instead, spread the difference between the minimum and the new size
        // out proportionately - this should leave the layout fitting the new
        // window size.
        if (*lc).type_ == layout_type::LAYOUT_WINDOWPANE && (*lc).flags & LAYOUT_CELL_FLOATING != 0
        {
            layout_clamp_floating_panes(w, sx, sy);
            layout_fix_panes(wid, None);
            return;
        }
        let mut xchange = sx as c_int - (*lc).g.sx as c_int;
        let xlimit = layout_resize_check(w, lc, layout_type::LAYOUT_LEFTRIGHT) as i32;
        if xchange < 0 && xchange < -xlimit {
            xchange = -xlimit;
        }
        if xlimit == 0 {
            if sx <= (*lc).g.sx {
                // lc->sx is minimum possible
                xchange = 0;
            } else {
                xchange = sx as c_int - (*lc).g.sx as c_int;
            }
        }
        if xchange != 0 {
            layout_resize_adjust(w, lc, layout_type::LAYOUT_LEFTRIGHT, xchange);
        }

        // Adjust vertically in a similar fashion.
        let mut ychange = sy as c_int - (*lc).g.sy as c_int;
        let ylimit = layout_resize_check(w, lc, layout_type::LAYOUT_TOPBOTTOM) as i32;
        if ychange < 0 && ychange < -ylimit {
            ychange = -ylimit;
        }
        if ylimit == 0 {
            if sy <= (*lc).g.sy {
                // lc->sy is minimum possible
                ychange = 0;
            } else {
                ychange = sy as c_int - (*lc).g.sy as c_int;
            }
        }
        if ychange != 0 {
            layout_resize_adjust(w, lc, layout_type::LAYOUT_TOPBOTTOM, ychange);
        }

        // Fix cell offsets.
        layout_fix_offsets(wid);
        layout_clamp_floating_panes(w, sx, sy);
        layout_fix_panes(wid, None);
    }
}

/// Resize a pane to an absolute size.
pub fn layout_resize_pane_to(wp: PaneId, type_: layout_type, new_size: u32) {
    assert_no_scope("layout_resize_pane_to");
    let wp = pane_ptr_any(wp);
    if wp.is_null() {
        return;
    }
    // SAFETY: the table gives the pointer of a pane, and the cells of its layout are valid.
    unsafe {
        let mut lc = (*wp).layout_cell;
        if lc.is_null() {
            return;
        }
        let mut lcparent;

        // Find next parent of the same type
        lcparent = (*lc).parent;
        while !lcparent.is_null() && (*lcparent).type_ != type_ {
            lc = lcparent;
            lcparent = (*lc).parent;
        }
        if lcparent.is_null() {
            return;
        }

        // Work out the size adjustment
        let size = if type_ == layout_type::LAYOUT_LEFTRIGHT {
            (*lc).g.sx
        } else {
            (*lc).g.sy
        };

        let change = if layout_cell_is_last_tiled(lc) {
            size as i32 - new_size as i32
        } else {
            new_size as i32 - size as i32
        };

        // Resize the pane
        layout_resize_pane(pane_id_of(wp), type_, change, 1);
    }
}

/// Resize a floating pane to an absolute size. Return -1 with `cause` set (the caller frees it)
/// if the pane cannot be resized.
///
/// # Safety
/// `cause` is valid for a write.
pub unsafe fn layout_resize_floating_pane_to(
    wp: PaneId,
    type_: layout_type,
    size: u32,
    cause: *mut *mut u8,
) -> i32 {
    assert_no_scope("layout_resize_floating_pane_to");
    let wp = pane_ptr_any(wp);
    // SAFETY: the table gives the pointer of a pane, and the caller gives a valid `cause`.
    unsafe {
        let lc = if wp.is_null() {
            null_mut()
        } else {
            (*wp).layout_cell
        };

        if lc.is_null() || (*lc).flags & LAYOUT_CELL_FLOATING == 0 {
            *cause = xstrdup_(c"pane is not floating").as_ptr();
            return -1;
        }

        // The size includes the border, if there is one.
        let size = if window_pane_get_pane_lines(wp) != pane_lines::PANE_LINES_NONE
            && size >= PANE_MINIMUM + 2
        {
            size - 2
        } else {
            size
        };
        if !(PANE_MINIMUM..=PANE_MAXIMUM).contains(&size) {
            *cause = xstrdup_(c"size is too big or too small").as_ptr();
            return -1;
        }

        if type_ == layout_type::LAYOUT_TOPBOTTOM {
            if (*lc).g.sy == size {
                return 0;
            }
            (*lc).g.sy = size;
        } else {
            if (*lc).g.sx == size {
                return 0;
            }
            (*lc).g.sx = size;
        }
        redraw_invalidate_scene((*wp).window);
        0
    }
}

/// Resize a floating pane relative to its current size. With `opposite` the top left corner moves
/// by the change too (the size grows to the left or the top). Return -1 with `cause` set (the
/// caller frees it) if the pane cannot be resized.
///
/// # Safety
/// `cause` is valid for a write.
pub unsafe fn layout_resize_floating_pane(
    wp: PaneId,
    type_: layout_type,
    change: i32,
    opposite: bool,
    cause: *mut *mut u8,
) -> i32 {
    assert_no_scope("layout_resize_floating_pane");
    let wp = pane_ptr_any(wp);
    // SAFETY: the table gives the pointer of a pane, and the caller gives a valid `cause`.
    unsafe {
        let lc = if wp.is_null() {
            null_mut()
        } else {
            (*wp).layout_cell
        };

        if lc.is_null() || (*lc).flags & LAYOUT_CELL_FLOATING == 0 {
            *cause = xstrdup_(c"pane is not floating").as_ptr();
            return -1;
        }
        if change == 0 {
            return 0;
        }

        let topbottom = type_ == layout_type::LAYOUT_TOPBOTTOM;
        let (size, off) = if topbottom {
            ((*lc).g.sy, (*lc).g.yoff)
        } else {
            ((*lc).g.sx, (*lc).g.xoff)
        };

        // C adds a signed change to an unsigned size and relies on the wrap to give a size that is
        // too big; the sums are made in 64 bits here.
        let new_size = size as i64 + change as i64;
        let new_off = if opposite {
            i32::try_from(off as i64 - change as i64).ok()
        } else {
            Some(off)
        };
        let (Some(new_off), true) = (
            new_off,
            (PANE_MINIMUM as i64..=PANE_MAXIMUM as i64).contains(&new_size),
        ) else {
            *cause = xstrdup_(c"change is too big or too small").as_ptr();
            return -1;
        };

        if topbottom {
            (*lc).g.sy = new_size as u32;
            (*lc).g.yoff = new_off;
        } else {
            (*lc).g.sx = new_size as u32;
            (*lc).g.xoff = new_off;
        }
        redraw_invalidate_scene((*wp).window);
        0
    }
}

/// # Safety
/// `lc` points to a cell of the layout of the window.
pub unsafe fn layout_resize_layout(
    wid: WindowId,
    lc: *mut layout_cell,
    type_: layout_type,
    change: c_int,
    opposite: c_int,
) {
    assert_no_scope("layout_resize_layout");
    let w = window_ptr_any(wid);
    if w.is_null() {
        return;
    }
    // SAFETY: the table gives the pointer of a window, and the caller gives a valid cell.
    unsafe {
        let mut needed = change;
        let mut size;

        // Grow or shrink the cell
        while needed != 0 {
            if change > 0 {
                size = layout_resize_pane_grow(w, lc, type_, needed, opposite);
                needed -= size;
            } else {
                size = layout_resize_pane_shrink(w, lc, type_, needed);
                needed += size;
            }

            if size == 0 {
                // no more change possible
                break;
            }
        }
    }

    // Fix cell offsets
    layout_fix_offsets(wid);
    layout_fix_panes(wid, None);
    events_fire_window("window-layout-changed", wid);
}

pub fn layout_resize_pane(wp: PaneId, type_: layout_type, change: c_int, opposite: c_int) {
    assert_no_scope("layout_resize_pane");
    let wp = pane_ptr_any(wp);
    if wp.is_null() {
        return;
    }
    // SAFETY: the table gives the pointer of a pane, and the cells of its layout are valid.
    unsafe {
        let mut lc = (*wp).layout_cell;
        if lc.is_null() {
            return;
        }
        let mut lcparent;

        // Find next parent of the same type
        lcparent = (*lc).parent;
        while !lcparent.is_null() && (*lcparent).type_ != type_ {
            lc = lcparent;
            lcparent = (*lc).parent;
        }
        if lcparent.is_null() {
            return;
        }

        // If this is the last tiled cell, move back one.
        if layout_cell_is_last_tiled(lc) {
            lc = layout_cell_get_neighbour_dir(lc, false);
            if lc.is_null() {
                return;
            }
        }

        layout_resize_layout(window_id_of((*wp).window), lc, type_, change, opposite);
    }
}

/// Helper function to grow pane.
pub unsafe fn layout_resize_pane_grow(
    w: *mut window,
    lc: *mut layout_cell,
    type_: layout_type,
    needed: c_int,
    opposite: c_int,
) -> c_int {
    unsafe {
        let mut size: u32 = 0;

        // Growing. Always add to the current cell
        let lcadd = lc;

        // Look towards the tail for a suitable cell for reduction
        let mut lcremove = layout_cell_get_neighbour_dir(lc, true);
        while !lcremove.is_null() {
            size = layout_resize_check(w, lcremove, type_);
            if size > 0 {
                break;
            }
            lcremove = layout_cell_get_neighbour_dir(lcremove, true);
        }

        // If none found, look towards the head
        if opposite != 0 && lcremove.is_null() {
            lcremove = layout_cell_get_neighbour_dir(lc, false);
            while !lcremove.is_null() {
                size = layout_resize_check(w, lcremove, type_);
                if size > 0 {
                    break;
                }
                lcremove = layout_cell_get_neighbour_dir(lcremove, false);
            }
        }
        if lcremove.is_null() {
            return 0;
        }

        // Change the cells
        if size > needed as u32 {
            size = needed as u32;
        }
        layout_resize_adjust(w, lcadd, type_, size as c_int);
        layout_resize_adjust(w, lcremove, type_, -(size as c_int));
        size as c_int
    }
}

/// Helper function to shrink pane.
pub unsafe fn layout_resize_pane_shrink(
    w: *mut window,
    lc: *mut layout_cell,
    type_: layout_type,
    needed: c_int,
) -> c_int {
    unsafe {
        let mut size: u32;

        // Shrinking. Find cell to remove from by walking towards head
        let mut lcremove = lc;
        loop {
            size = layout_resize_check(w, lcremove, type_);
            if size != 0 {
                break;
            }
            lcremove = layout_cell_get_neighbour_dir(lcremove, false);
            if lcremove.is_null() {
                break;
            }
        }
        if lcremove.is_null() {
            return 0;
        }

        // And add onto the next cell (from the original cell)
        let lcadd = layout_cell_get_neighbour_dir(lc, true);
        if lcadd.is_null() {
            return 0;
        }

        // Change the cells
        if size > (-needed) as u32 {
            size = (-needed) as u32;
        }
        layout_resize_adjust(w, lcadd, type_, size as c_int);
        layout_resize_adjust(w, lcremove, type_, -(size as c_int));
        size as c_int
    }
}

/// Assign window pane to new cell.
///
/// # Safety
/// `lc` points to a cell of the layout of the window of the pane.
pub unsafe fn layout_assign_pane(lc: *mut layout_cell, wp: PaneId, do_not_resize: c_int) {
    assert_no_scope("layout_assign_pane");
    let wpptr = pane_ptr_any(wp);
    if wpptr.is_null() {
        return;
    }
    // SAFETY: the table gives the pointer of a pane, and the caller gives a valid cell.
    let w = unsafe {
        layout_make_leaf(lc, wpptr);
        window_id_of((*wpptr).window)
    };
    layout_fix_panes(w, (do_not_resize != 0).then_some(wp));
}

/// Calculate the new pane size for resized parent.
pub unsafe fn layout_new_pane_size(
    w: *mut window,
    previous: u32,
    lc: *mut layout_cell,
    type_: layout_type,
    size: u32,
    count_left: u32,
    size_left: u32,
) -> u32 {
    unsafe {
        // If this is the last cell, it can take all of the remaining size.
        if count_left == 1 {
            return size_left;
        }

        // How much is available in this parent?
        let available: u32 = layout_resize_check(w, lc, type_);

        // Work out the minimum size of this cell and the new size
        // proportionate to the previous size.
        let mut min: u32 = (PANE_MINIMUM + 1) * (count_left - 1);
        let mut new_size: u32 = if type_ == layout_type::LAYOUT_LEFTRIGHT {
            if (*lc).g.sx - available > min {
                min = (*lc).g.sx - available;
            }
            ((*lc).g.sx * size) / previous
        } else {
            if (*lc).g.sy - available > min {
                min = (*lc).g.sy - available;
            }
            ((*lc).g.sy * size) / previous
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
}

/// Check if the cell and all its children can be resized to a specific size.
pub unsafe fn layout_set_size_check(
    w: *mut window,
    lc: *mut layout_cell,
    type_: layout_type,
    size: c_int,
) -> bool {
    unsafe {
        let mut new_size: u32;
        let mut available: u32;
        let previous: u32;
        let mut idx: u32;

        // Cells with no children must just be bigger than minimum
        if (*lc).type_ == layout_type::LAYOUT_WINDOWPANE {
            return size >= PANE_MINIMUM as i32;
        }
        available = size as u32;

        // Count number of children
        let count: u32 = tailq_foreach(&raw mut (*lc).cells).count() as u32;

        // Check new size will work for each child
        if (*lc).type_ == type_ {
            if available < (count * 2) - 1 {
                return false;
            }

            if type_ == layout_type::LAYOUT_LEFTRIGHT {
                previous = (*lc).g.sx;
            } else {
                previous = (*lc).g.sy;
            }

            idx = 0;
            for lcchild in tailq_foreach(&raw mut (*lc).cells).map(NonNull::as_ptr) {
                new_size = layout_new_pane_size(
                    w,
                    previous,
                    lcchild,
                    type_,
                    size as u32,
                    count - idx,
                    available,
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
                if !layout_set_size_check(w, lcchild, type_, new_size as i32) {
                    return false;
                }
                idx += 1;
            }
        } else {
            for lcchild in tailq_foreach(&raw mut (*lc).cells).map(NonNull::as_ptr) {
                if (*lcchild).type_ == layout_type::LAYOUT_WINDOWPANE {
                    continue;
                }
                if !layout_set_size_check(w, lcchild, type_, size) {
                    return false;
                }
            }
        }

        true
    }
}

// unsafe extern "C" { pub fn layout_resize_child_cells(w: *mut window, lc: *mut layout_cell); }
/// Resize all child cells to fit within the current cell.
pub unsafe fn layout_resize_child_cells(w: *mut window, lc: *mut layout_cell) {
    unsafe {
        if (*lc).type_ == layout_type::LAYOUT_WINDOWPANE {
            return;
        }

        // What is the current size used?
        let mut count: u32 = 0;
        let mut previous: u32 = 0;
        for lcchild in tailq_foreach(&raw mut (*lc).cells).map(NonNull::as_ptr) {
            if !layout_cell_takes_part(lcchild) {
                continue;
            }
            count += 1;
            if (*lc).type_ == layout_type::LAYOUT_LEFTRIGHT {
                previous += (*lcchild).g.sx;
            } else if (*lc).type_ == layout_type::LAYOUT_TOPBOTTOM {
                previous += (*lcchild).g.sy;
            }
        }
        previous = previous.wrapping_add(count.wrapping_sub(1));

        // And how much is available?
        let mut available: u32 = 0;
        if (*lc).type_ == layout_type::LAYOUT_LEFTRIGHT {
            available = (*lc).g.sx;
        } else if (*lc).type_ == layout_type::LAYOUT_TOPBOTTOM {
            available = (*lc).g.sy;
        }

        // Resize children into the new size.
        let mut idx: u32 = 0;
        for lcchild in tailq_foreach(&raw mut (*lc).cells).map(NonNull::as_ptr) {
            if !layout_cell_takes_part(lcchild) {
                continue;
            }
            if (*lc).type_ == layout_type::LAYOUT_TOPBOTTOM {
                (*lcchild).g.sx = (*lc).g.sx;
                (*lcchild).g.xoff = (*lc).g.xoff;
            } else {
                (*lcchild).g.sx = layout_new_pane_size(
                    w,
                    previous,
                    lcchild,
                    (*lc).type_,
                    (*lc).g.sx,
                    count - idx,
                    available,
                );
                available = available.wrapping_sub((*lcchild).g.sx + 1); // unused after the last child
            }
            if (*lc).type_ == layout_type::LAYOUT_LEFTRIGHT {
                (*lcchild).g.sy = (*lc).g.sy;
                (*lcchild).g.yoff = (*lc).g.yoff;
            } else {
                (*lcchild).g.sy = layout_new_pane_size(
                    w,
                    previous,
                    lcchild,
                    (*lc).type_,
                    (*lc).g.sy,
                    count - idx,
                    available,
                );
                available = available.wrapping_sub((*lcchild).g.sy + 1);
            }
            layout_resize_child_cells(w, lcchild);
            idx += 1;
        }
    }
}

/// Replace the cell with a new node of the type and insert the cell into it. Used when creating
/// new cells needs a different layout type, or when the root layout is a window pane.
pub unsafe fn layout_replace_with_node(
    w: *mut window,
    lc: *mut layout_cell,
    type_: layout_type,
) -> *mut layout_cell {
    unsafe {
        let lcparent = layout_create_cell((*lc).parent);
        layout_make_node(lcparent, type_);
        layout_set_size(lcparent, (*lc).g.sx, (*lc).g.sy, (*lc).g.xoff, (*lc).g.yoff);
        if (*lc).parent.is_null() {
            (*w).layout_root = lcparent;
        } else {
            tailq_replace(&raw mut (*(*lc).parent).cells, lc, lcparent);
        }

        // Insert the old cell.
        (*lc).parent = lcparent;
        tailq_insert_head(&raw mut (*lcparent).cells, lc);

        lcparent
    }
}

/// Check if there is enough space for two new panes.
pub unsafe fn layout_split_check_space(
    wp: *mut window_pane,
    lc: *mut layout_cell,
    type_: layout_type,
) -> bool {
    unsafe {
        let (sx, sy) = ((*lc).g.sx, (*lc).g.sy);

        if (*lc).flags & LAYOUT_CELL_FLOATING != 0 {
            fatalx("floating cells cannot be split");
        }

        let status = pane_status::try_from(window_get_pane_status((*wp).window)).unwrap();

        match type_ {
            layout_type::LAYOUT_LEFTRIGHT => {
                let minimum = if (*(*wp).window).sb == PANE_SCROLLBARS_ALWAYS {
                    let (sb_w, sb_pad) = layout_scrollbar_size(wp);
                    (PANE_MINIMUM * 2).wrapping_add(sb_w).wrapping_add(sb_pad)
                } else {
                    PANE_MINIMUM * 2 + 1
                };
                sx >= minimum
            }
            layout_type::LAYOUT_TOPBOTTOM => {
                let minimum =
                    if layout_add_horizontal_border((*(*wp).window).layout_root, lc, status) {
                        PANE_MINIMUM * 2 + 2
                    } else {
                        PANE_MINIMUM * 2 + 1
                    };
                sy >= minimum
            }
            _ => fatalx("bad layout type"),
        }
    }
}

/// Calculate the new cell sizes when splitting a cell of the type. size is the target size or -1
/// for a middle split. Return the size of the top/left cell, the size of the bottom/right cell and
/// the size that is split.
pub unsafe fn layout_split_sizes(
    lc: *mut layout_cell,
    size: i32,
    before: bool,
    type_: layout_type,
) -> (u32, u32, u32) {
    unsafe {
        let ss = if type_ == layout_type::LAYOUT_LEFTRIGHT {
            (*lc).g.sx
        } else {
            (*lc).g.sy
        };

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
}

/// Split a pane into two. size is a hint, or -1 for default half/half
/// split. This must be followed by `layout_assign_pane` before much else happens!
pub unsafe fn layout_split_pane(
    wp: *mut window_pane,
    type_: layout_type,
    size: i32,
    flags: spawn_flags,
) -> *mut layout_cell {
    unsafe {
        let mut resize_first: u32 = 0;
        let full_size = flags.intersects(SPAWN_FULLSIZE);

        // If full_size is specified, add a new cell at the top of the window
        // layout. Otherwise, split the cell for the current pane.
        let lc: *mut layout_cell = if full_size {
            (*(*wp).window).layout_root
        } else {
            (*wp).layout_cell
        };

        // Copy the old cell size
        let sx = (*lc).g.sx;
        let sy = (*lc).g.sy;
        let xoff = (*lc).g.xoff;
        let yoff = (*lc).g.yoff;

        // Check there is enough space for the two new panes
        if !layout_split_check_space(wp, lc, type_) {
            return null_mut();
        }

        // Calculate new cell sizes. size is the target size or -1 for middle
        // split, size1 is the size of the top/left and size2 the bottom/right.
        let (size1, size2, saved_size) =
            layout_split_sizes(lc, size, flags.intersects(SPAWN_BEFORE), type_);

        // Which size are we using?
        let new_size = if flags.intersects(SPAWN_BEFORE) {
            size2
        } else {
            size1
        };

        // Confirm there is enough space for full size pane.
        if full_size && !layout_set_size_check((*wp).window, lc, type_, new_size as i32) {
            return null_mut();
        }

        let lcparent: *mut layout_cell;
        let lcnew: *mut layout_cell;

        if !(*lc).parent.is_null() && (*(*lc).parent).type_ == type_ {
            // If the parent exists and is of the same type as the split,
            // create a new cell and insert it after this one.
            lcparent = (*lc).parent;
            lcnew = layout_create_cell(lcparent);
            if flags.intersects(SPAWN_BEFORE) {
                tailq_insert_before(lc, lcnew);
            } else {
                tailq_insert_after(&raw mut (*lcparent).cells, lc, lcnew);
            }
        } else if full_size && (*lc).parent.is_null() && (*lc).type_ == type_ {
            // If the new full size pane is the same type as the root
            // split, insert the new pane under the existing root cell
            // instead of creating a new root cell. The existing layout
            // must be resized before inserting the new cell.
            if (*lc).type_ == layout_type::LAYOUT_LEFTRIGHT {
                (*lc).g.sx = new_size;
                layout_resize_child_cells((*wp).window, lc);
                (*lc).g.sx = saved_size;
            } else if (*lc).type_ == layout_type::LAYOUT_TOPBOTTOM {
                (*lc).g.sy = new_size;
                layout_resize_child_cells((*wp).window, lc);
                (*lc).g.sy = saved_size;
            }
            resize_first = 1;

            // Create the new cell.
            lcnew = layout_create_cell(lc);
            let size = saved_size - 1 - new_size;
            if (*lc).type_ == layout_type::LAYOUT_LEFTRIGHT {
                layout_set_size(lcnew, size, sy, 0, 0);
            } else if (*lc).type_ == layout_type::LAYOUT_TOPBOTTOM {
                layout_set_size(lcnew, sx, size, 0, 0);
            }
            if flags.intersects(SPAWN_BEFORE) {
                tailq_insert_head(&raw mut (*lc).cells, lcnew);
            } else {
                tailq_insert_tail(&raw mut (*lc).cells, lcnew);
            }
        } else {
            // Otherwise create a new parent and insert it.

            // Create and insert the replacement parent.
            lcparent = layout_replace_with_node((*wp).window, lc, type_);

            // Create the new child cell.
            lcnew = layout_create_cell(lcparent);
            if flags.intersects(SPAWN_BEFORE) {
                tailq_insert_head(&raw mut (*lcparent).cells, lcnew);
            } else {
                tailq_insert_tail(&raw mut (*lcparent).cells, lcnew);
            }
        }

        let (lc1, lc2) = if flags.intersects(SPAWN_BEFORE) {
            (lcnew, lc)
        } else {
            (lc, lcnew)
        };

        // Set new cell sizes. size1 is the size of the top/left and size2 the
        // bottom/right.
        if resize_first == 0 && type_ == layout_type::LAYOUT_LEFTRIGHT {
            layout_set_size(lc1, size1, sy, xoff, yoff);
            layout_set_size(lc2, size2, sy, xoff + (*lc1).g.sx as i32 + 1, yoff);
        } else if resize_first == 0 && type_ == layout_type::LAYOUT_TOPBOTTOM {
            layout_set_size(lc1, sx, size1, xoff, yoff);
            layout_set_size(lc2, sx, size2, xoff, yoff + (*lc1).g.sy as i32 + 1);
        }

        if full_size {
            if resize_first == 0 {
                layout_resize_child_cells((*wp).window, lc);
            }
            layout_fix_offsets(window_id_of((*wp).window));
        } else {
            layout_make_leaf(lc, wp);
        }

        lcnew
    }
}

/// Destroy the cell associated with a pane.
pub fn layout_close_pane(wp: PaneId) {
    assert_no_scope("layout_close_pane");
    let wp = pane_ptr_any(wp);
    if wp.is_null() {
        return;
    }
    // SAFETY: the table gives the pointer of a pane, and the pointers of its window and of its
    // layout are valid.
    let (wid, has_root) = unsafe {
        let w = (*wp).window;

        if (*wp).layout_cell.is_null() {
            return;
        }

        // Remove the cell
        layout_destroy_cell(w, (*wp).layout_cell, &raw mut (*w).layout_root);
        (*wp).layout_cell = null_mut();

        (window_id_of(w), !(*w).layout_root.is_null())
    };

    // Fix pane offsets and sizes
    if has_root {
        layout_fix_offsets(wid);
        layout_fix_panes(wid, None);
    }
    events_fire_window("window-layout-changed", wid);
}

/// Spread cells evenly within a parent cell
pub unsafe fn layout_spread_cell(w: *mut window, parent: *mut layout_cell) -> c_int {
    unsafe {
        // Count number of tiled cells
        let number = tailq_foreach(&raw mut (*parent).cells)
            .filter(|lc| layout_cell_is_tiled(lc.as_ptr()))
            .count() as u32;
        if number <= 1 {
            return 0;
        }

        let status: pane_status = window_get_pane_status(w).try_into().unwrap();

        // Calculate available size
        let size = match (*parent).type_ {
            layout_type::LAYOUT_LEFTRIGHT => (*parent).g.sx,
            layout_type::LAYOUT_TOPBOTTOM => {
                if layout_add_horizontal_border((*w).layout_root, parent, status) {
                    (*parent).g.sy - 1
                } else {
                    (*parent).g.sy
                }
            }
            _ => return 0,
        };

        if size < number - 1 {
            return 0;
        }

        let each = (size - (number - 1)) / number;
        if each == 0 {
            return 0;
        }
        // Remaining space after assigning that which can be evenly distributed.
        // (C relies on unsigned wrap here: the first subtraction can go below zero.)
        let mut remainder = size.wrapping_sub(number * (each + 1)).wrapping_add(1);

        let mut changed = 0;
        for lc in tailq_foreach(&raw mut (*parent).cells).map(NonNull::as_ptr) {
            if !layout_cell_is_tiled(lc) {
                continue;
            }
            let change = match (*parent).type_ {
                layout_type::LAYOUT_LEFTRIGHT => {
                    let mut change = each as i32 - (*lc).g.sx as i32;
                    if remainder > 0 {
                        change += 1;
                        remainder -= 1;
                    }
                    layout_resize_adjust(w, lc, layout_type::LAYOUT_LEFTRIGHT, change);
                    change
                }
                layout_type::LAYOUT_TOPBOTTOM => {
                    let mut this = if layout_add_horizontal_border((*w).layout_root, lc, status) {
                        each + 1
                    } else {
                        each
                    };
                    if remainder > 0 {
                        this += 1;
                        remainder -= 1;
                    }
                    let change = this as i32 - (*lc).g.sy as i32;
                    layout_resize_adjust(w, lc, layout_type::LAYOUT_TOPBOTTOM, change);
                    change
                }
                _ => 0,
            };

            if change != 0 {
                changed = 1;
            }
        }

        changed
    }
}

/// Get a new tiled cell by splitting the pane `wp` as the arguments of new-pane and split-window
/// say. Return null with `cause` set (the caller frees it) if there is none.
///
/// # Safety
/// `item`, `args` and `cause` are valid.
pub unsafe fn layout_get_tiled_cell(
    item: *mut cmdq_item,
    args: *mut args,
    w: WindowId,
    wp: PaneId,
    flags: spawn_flags,
    cause: *mut *mut u8,
) -> *mut layout_cell {
    assert_no_scope("layout_get_tiled_cell");
    let (w, wp) = (window_ptr_any(w), pane_ptr_any(wp));
    if w.is_null() || wp.is_null() {
        return null_mut();
    }
    unsafe {
        let mut error: *mut u8 = null_mut();
        let mut size: i32 = -1;
        let mut curval: u32 = 0;

        if window_pane_is_floating(wp) {
            *cause = xstrdup_(c"can't split a floating pane").as_ptr();
            return null_mut();
        }

        let type_ = if flags.intersects(spawn_flags::SPAWN_HORIZONTAL) {
            layout_type::LAYOUT_LEFTRIGHT
        } else {
            layout_type::LAYOUT_TOPBOTTOM
        };

        if args_has(args, 'l') || args_has(args, 'p') {
            curval = match (flags.intersects(SPAWN_FULLSIZE), type_) {
                (true, layout_type::LAYOUT_TOPBOTTOM) => (*w).sy,
                (true, _) => (*w).sx,
                (false, layout_type::LAYOUT_TOPBOTTOM) => (*wp).sy,
                (false, _) => (*wp).sx,
            };
        }

        if args_has(args, 'l') {
            size = args_percentage_and_expand(
                args,
                b'l',
                0,
                i32::MAX as i64,
                curval as i64,
                item,
                &raw mut error,
            ) as i32;
        } else if args_has(args, 'p') {
            size = args_strtonum_and_expand(args, b'p', 0, 100, item, &raw mut error) as i32;
            if error.is_null() {
                size = (curval as i64 * size as i64 / 100) as i32;
            }
        }
        if !error.is_null() {
            *cause = format_nul!("invalid tiled geometry {}", _s(error));
            free_(error);
            return null_mut();
        }

        if window_active_pane_is_over_zoom(w) {
            window_push_zoom(w, false, true);
        } else {
            window_push_zoom(w, true, flags.intersects(SPAWN_ZOOM));
        }
        let lc = layout_split_pane(wp, type_, size, flags);
        if lc.is_null() {
            *cause = xstrdup_(c"no space for a new pane").as_ptr();
        }
        lc
    }
}

/// Create a cell for a new floating pane, the next sibling of the cell of `wp` (of the root cell if
/// `wp` is null). A new root is made if that cell has no parent. This must be followed by
/// `layout_assign_pane` before much else happens!
///
/// # Safety
/// `lg` is valid.
pub unsafe fn layout_floating_pane(
    w: WindowId,
    wp: Option<PaneId>,
    lg: *mut layout_geometry,
) -> *mut layout_cell {
    assert_no_scope("layout_floating_pane");
    let (w, wp) = (window_ptr_any(w), wp.map_or(null_mut(), pane_ptr_any));
    if w.is_null() {
        return null_mut();
    }
    unsafe {
        let mut lc = if wp.is_null() {
            null_mut()
        } else {
            (*wp).layout_cell
        };
        if lc.is_null() {
            lc = (*w).layout_root;
        }
        let mut lcparent = (*lc).parent;

        if lcparent.is_null() {
            // Adding a pane to a root that isn't a node. Must create and insert a new root.
            lcparent = layout_replace_with_node(w, lc, layout_type::LAYOUT_TOPBOTTOM);
        }

        let lcnew = layout_create_cell(lcparent);
        tailq_insert_after(&raw mut (*lcparent).cells, lc, lcnew);
        (*lcnew).flags |= LAYOUT_CELL_FLOATING;
        layout_set_size(lcnew, (*lg).sx, (*lg).sy, (*lg).xoff, (*lg).yoff);

        lcnew
    }
}

/// Get a new floating cell, with the size and the position from the arguments of new-pane. Return
/// null with `cause` set (the caller frees it) if an argument is not valid. The cell is next to
/// the cell of `wp` in the layout.
///
/// # Safety
/// `item`, `args` and `cause` are valid.
pub unsafe fn layout_get_floating_cell(
    item: *mut cmdq_item,
    args: *mut args,
    lines: pane_lines,
    wid: WindowId,
    wpid: PaneId,
    flags: spawn_flags,
    cause: *mut *mut u8,
) -> *mut layout_cell {
    assert_no_scope("layout_get_floating_cell");
    let (w, wp) = (window_ptr_any(wid), pane_ptr_any(wpid));
    if w.is_null() || wp.is_null() {
        return null_mut();
    }
    unsafe {
        let mut fg = layout_geometry_init();

        if flags.intersects(spawn_flags::SPAWN_SPLIT) {
            if layout_split_floating_cell((*wp).layout_cell, w, &raw mut fg, lines, flags, cause)
                != 0
            {
                return null_mut();
            }
        } else if layout_floating_args_parse(item, args, lines, wid, &raw mut fg, cause) != 0 {
            return null_mut();
        }

        if flags.intersects(spawn_flags::SPAWN_FLOATOVERZOOM) || window_active_pane_is_over_zoom(w)
        {
            window_push_zoom((*wp).window, false, true);
        } else {
            window_push_zoom((*wp).window, true, flags.intersects(SPAWN_ZOOM));
        }
        layout_floating_pane(wid, Some(wpid), &raw mut fg)
    }
}

/// Work out the geometry of a new floating cell that splits the floating cell `lc`: next to it,
/// before it with `SPAWN_BEFORE`, to the right (or before) with `SPAWN_HORIZONTAL`, as large as
/// the window with `SPAWN_FULLSIZE`. The cell `lc` is moved inside the window first. If the new cell
/// would not fit, the space is shared by both cells. The offsets are the start of the pane
/// contents, so the borders are taken from the space. The sums are done in 64 bits and cut to the
/// width of the C `int` (what C gets for the wrap of unsigned numbers).
pub unsafe fn layout_split_floating_cell(
    lc: *mut layout_cell,
    w: *mut window,
    out: *mut layout_geometry,
    lines: pane_lines,
    flags: spawn_flags,
    cause: *mut *mut u8,
) -> i32 {
    // The unsigned size as C reads it, an int.
    fn int(v: u32) -> i64 {
        v as i32 as i64
    }

    unsafe {
        let tborder: i64 = 1;
        let bborder = (*w).sy as i32 as i64 - 1;
        let lborder: i64 = 3;
        let rborder = (*w).sx as i32 as i64 - 3;
        let border = i64::from(lines != pane_lines::PANE_LINES_NONE);
        let horizontal = flags.intersects(spawn_flags::SPAWN_HORIZONTAL);
        let before = flags.intersects(SPAWN_BEFORE);

        // First, move the target cell in-bounds.
        let mut old = (*lc).g;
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

        if new.sx < PANE_MINIMUM
            || new.sy < PANE_MINIMUM
            || old.sx < PANE_MINIMUM
            || old.sy < PANE_MINIMUM
        {
            *cause = xstrdup_(c"no space for a new pane").as_ptr();
            return -1;
        }

        layout_set_size(lc, old.sx, old.sy, old.xoff, old.yoff);
        *out = new;
        0
    }
}

/// Work out the size and the position of a floating cell from the arguments (-x -y -X -Y). A size
/// or position that is `u32::MAX` / `i32::MAX` on entry is not set (the size is half the window
/// width and a quarter of the height, the position steps right and down from the last new
/// pane); a value that is set is the default for an argument that is not given. Return -1 with
/// `cause` set (the caller frees it) if an argument is not valid.
///
/// # Safety
/// `item`, `args`, `lg` and `cause` are valid.
pub unsafe fn layout_floating_args_parse(
    item: *mut cmdq_item,
    args: *mut args,
    lines: pane_lines,
    w: WindowId,
    lg: *mut layout_geometry,
    cause: *mut *mut u8,
) -> i32 {
    assert_no_scope("layout_floating_args_parse");
    let w = window_ptr_any(w);
    if w.is_null() {
        return -1;
    }
    unsafe {
        // A pane of no cells would stop the server when it gets output (C allows 0 here), so the
        // size is at least PANE_MINIMUM, as for a tiled pane or a mouse resize.
        let mut sx = if (*lg).sx == u32::MAX {
            ((*w).sx / 2).max(PANE_MINIMUM) as i32
        } else {
            i32::try_from((*lg).sx).unwrap_or(i32::MAX)
        };
        let mut sy = if (*lg).sy == u32::MAX {
            ((*w).sy / 4).max(PANE_MINIMUM) as i32
        } else {
            i32::try_from((*lg).sy).unwrap_or(i32::MAX)
        };
        let mut ox = (*lg).xoff;
        let mut oy = (*lg).yoff;
        let mut error: *mut u8 = null_mut();

        // The results are at most PANE_MAXIMUM, so they fit an int. The size given is the size
        // with the border, which is outside the cell: the invalid sizes are refused below.
        if args_has(args, 'x') {
            sx = args_percentage_and_expand(
                args,
                b'x',
                0,
                PANE_MAXIMUM as i64,
                (*w).sx as i64,
                item,
                &raw mut error,
            ) as i32;
            if !error.is_null() {
                *cause = format_nul!("position {}", _s(error));
                free_(error);
                return -1;
            }
            if lines != pane_lines::PANE_LINES_NONE {
                sx -= 2;
            }
        }
        if args_has(args, 'y') {
            sy = args_percentage_and_expand(
                args,
                b'y',
                0,
                PANE_MAXIMUM as i64,
                (*w).sy as i64,
                item,
                &raw mut error,
            ) as i32;
            if !error.is_null() {
                *cause = format_nul!("position {}", _s(error));
                free_(error);
                return -1;
            }
            if lines != pane_lines::PANE_LINES_NONE {
                sy -= 2;
            }
        }
        if args_has(args, 'X') {
            ox = args_percentage_and_expand(
                args,
                b'X',
                -(sx as i64),
                (*w).sx as i64,
                (*w).sx as i64,
                item,
                &raw mut error,
            ) as i32;
            if !error.is_null() {
                *cause = format_nul!("position {}", _s(error));
                free_(error);
                return -1;
            }
        }
        if args_has(args, 'Y') {
            oy = args_percentage_and_expand(
                args,
                b'Y',
                -(sy as i64),
                (*w).sy as i64,
                (*w).sy as i64,
                item,
                &raw mut error,
            ) as i32;
            if !error.is_null() {
                *cause = format_nul!("position {}", _s(error));
                free_(error);
                return -1;
            }
        }

        // A position that is not given is a step right and down from the last new pane, which
        // starts again when there is no floating pane or when the step would put any part of the
        // new pane outside the window.
        if !window_has_floating_panes(w) {
            (*w).last_new_pane_x = 0;
            (*w).last_new_pane_y = 0;
        }
        if ox == i32::MAX {
            if (*w).last_new_pane_x == 0 {
                ox = 4;
            } else {
                let pad = i32::from(lines != pane_lines::PANE_LINES_NONE);
                ox = (*w).last_new_pane_x as i32 + 4;
                if ox.wrapping_add(sx).wrapping_add(pad) > (*w).sx as i32 {
                    ox = 4;
                }
            }
            (*w).last_new_pane_x = ox as u32;
        } else if args_has(args, 'X') && lines != pane_lines::PANE_LINES_NONE {
            // The position given is the position of the border.
            ox = ox.saturating_add(1);
        }
        if oy == i32::MAX {
            if (*w).last_new_pane_y == 0 {
                oy = 2;
            } else {
                let pad = i32::from(lines != pane_lines::PANE_LINES_NONE);
                oy = (*w).last_new_pane_y as i32 + 2;
                if oy.wrapping_add(sy).wrapping_add(pad) > (*w).sy as i32 {
                    oy = 2;
                }
            }
            (*w).last_new_pane_y = oy as u32;
        } else if args_has(args, 'Y') && lines != pane_lines::PANE_LINES_NONE {
            oy = oy.saturating_add(1);
        }

        if !(PANE_MINIMUM as i32..=PANE_MAXIMUM as i32).contains(&sx) {
            *cause = xstrdup_(c"invalid width").as_ptr();
            return -1;
        }
        if !(PANE_MINIMUM as i32..=PANE_MAXIMUM as i32).contains(&sy) {
            *cause = xstrdup_(c"invalid height").as_ptr();
            return -1;
        }

        (*lg).sx = sx as u32;
        (*lg).sy = sy as u32;
        (*lg).xoff = ox;
        (*lg).yoff = oy;
        0
    }
}

/// Removes a cell from the tiled layout by giving the cell's space to the nearest neighbour.
///
/// # Safety
/// `lc` points to a cell of the layout of the window.
pub unsafe fn layout_remove_tile(w: WindowId, lc: *mut layout_cell) -> i32 {
    assert_no_scope("layout_remove_tile");
    let w = window_ptr_any(w);
    if w.is_null() {
        return -1;
    }
    // SAFETY: the table gives the pointer of a window, and the caller gives a valid cell.
    unsafe { layout_remove_cell_tile(w, lc) }
}

unsafe fn layout_remove_cell_tile(w: *mut window, lc: *mut layout_cell) -> i32 {
    unsafe {
        if (*lc).flags & LAYOUT_CELL_FLOATING != 0 {
            return -1;
        }

        let lcneighbour = layout_cell_get_neighbour(lc);
        if lcneighbour.is_null() {
            if !(*lc).parent.is_null() {
                layout_remove_cell_tile(w, (*lc).parent);
            }
        } else if let Some(lcparent) = NonNull::new((*lcneighbour).parent) {
            let type_ = (*lcparent.as_ptr()).type_;
            // Adding the size of the layout cell plus its border to the neighbour.
            let change = if type_ == layout_type::LAYOUT_TOPBOTTOM {
                (*lc).g.sy as i32 + 1
            } else {
                (*lc).g.sx as i32 + 1
            };
            layout_resize_adjust(w, lcneighbour, type_, change);
        }

        // Zeroing out the cell geometry until the cell is retiled unless this is the top level
        // node.
        if !(*lc).parent.is_null() {
            layout_set_size(lc, 0, 0, 0, 0);
        }
        0
    }
}

/// Inserts a cell back into the tiled layout by taking half the space from its nearest neighbour.
/// Return 0, or -1 if the cell is tiled already or there is no space.
///
/// # Safety
/// `lc` is null or points to a cell of the layout of the window.
pub unsafe fn layout_insert_tile(w: WindowId, lc: *mut layout_cell) -> i32 {
    assert_no_scope("layout_insert_tile");
    let w = window_ptr_any(w);
    if w.is_null() {
        return -1;
    }
    // SAFETY: the table gives the pointer of a window, and the caller gives a valid cell.
    unsafe { layout_insert_cell_tile(w, lc) }
}

unsafe fn layout_insert_cell_tile(w: *mut window, lc: *mut layout_cell) -> i32 {
    unsafe {
        if lc.is_null() {
            fatalx("layout cell cannot be null when tiling");
        }

        if layout_cell_is_tiled(lc) {
            return -1;
        }

        let lcparent = (*lc).parent;
        if lcparent.is_null() {
            // Only pane in the layout.
            layout_set_size(lc, (*w).sx, (*w).sy, 0, 0);
            return 0;
        }

        let mut type_ = (*lcparent).type_;
        let lcneighbour = layout_cell_get_neighbour(lc);
        if lcneighbour.is_null() {
            // This will become the only visible cell in the parent. Tile the parent, then set the
            // child's 'split' size.
            layout_insert_cell_tile(w, lcparent);
            let size1 = if type_ == layout_type::LAYOUT_LEFTRIGHT {
                (*lcparent).g.sx
            } else {
                (*lcparent).g.sy
            };
            layout_resize_set_size(w, lc, type_, size1);
        } else {
            // If the neighbour is a node, a tiled child in the subtree of the neighbour is needed
            // to check for space.
            let lctiled = layout_cell_get_first_tiled(lcneighbour);
            if lctiled.is_null() || !layout_split_check_space((*lctiled).wp, lcneighbour, type_) {
                return -1;
            }
            let (size1, size2, _) = layout_split_sizes(lcneighbour, -1, false, type_);
            layout_resize_set_size(w, lc, type_, size1);
            layout_resize_set_size(w, lcneighbour, type_, size2);
        }

        // Setting opposite of the 'split' size to that of the parent.
        let size1 = if (*lcparent).type_ == layout_type::LAYOUT_LEFTRIGHT {
            type_ = layout_type::LAYOUT_TOPBOTTOM;
            (*lcparent).g.sy
        } else {
            type_ = layout_type::LAYOUT_LEFTRIGHT;
            (*lcparent).g.sx
        };
        layout_resize_set_size(w, lc, type_, size1);

        0
    }
}

/// Spread out a pane and its parent cells
pub fn layout_spread_out(wp: PaneId) {
    assert_no_scope("layout_spread_out");
    let wp = pane_ptr_any(wp);
    if wp.is_null() {
        return;
    }
    // SAFETY: the table gives the pointer of a pane, and the pointers of its window and of its
    // layout are valid.
    let wid = unsafe {
        let mut parent = (*wp).layout_cell;
        if parent.is_null() {
            return;
        }
        parent = (*parent).parent;
        if parent.is_null() {
            return;
        }

        let w = (*wp).window;
        let mut spread = None;
        while !parent.is_null() {
            if layout_spread_cell(w, parent) != 0 {
                spread = Some(window_id_of(w));
                break;
            }
            parent = (*parent).parent;
        }
        spread
    };
    if let Some(wid) = wid {
        layout_fix_offsets(wid);
        layout_fix_panes(wid, None);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The sizes of a split of a cell of sx by sy.
    fn sizes(sx: u32, sy: u32, size: i32, before: bool, type_: layout_type) -> (u32, u32, u32) {
        unsafe {
            let lc = layout_create_cell(null_mut());
            layout_set_size(lc, sx, sy, 0, 0);
            let result = layout_split_sizes(lc, size, before, type_);
            layout_free_cell(lc, false);
            result
        }
    }

    #[test]
    fn split_sizes_default_is_half() {
        assert_eq!(
            sizes(80, 24, -1, false, layout_type::LAYOUT_TOPBOTTOM),
            (12, 11, 24)
        );
        assert_eq!(
            sizes(80, 24, -1, false, layout_type::LAYOUT_LEFTRIGHT),
            (40, 39, 80)
        );
    }

    #[test]
    fn split_sizes_take_the_size_of_the_new_cell() {
        assert_eq!(
            sizes(80, 24, 10, false, layout_type::LAYOUT_LEFTRIGHT),
            (69, 10, 80)
        );
        // Before: the new cell is the first one, size1 is the size that is asked for.
        assert_eq!(
            sizes(80, 24, 10, true, layout_type::LAYOUT_LEFTRIGHT),
            (10, 69, 80)
        );
    }

    #[test]
    fn split_sizes_are_cut_to_the_split_side() {
        // The height is the split side of a top-bottom split: 30 is more than the 24 rows, even
        // if it is less than the 80 columns.
        assert_eq!(
            sizes(80, 24, 30, false, layout_type::LAYOUT_TOPBOTTOM),
            (1, 22, 24)
        );
        assert_eq!(
            sizes(80, 24, 0, false, layout_type::LAYOUT_TOPBOTTOM),
            (22, 1, 24)
        );
        // A size larger than the cell with `before` wraps in C; it is cut the same way.
        assert_eq!(
            sizes(80, 24, 100, true, layout_type::LAYOUT_TOPBOTTOM),
            (1, 22, 24)
        );
    }
}
