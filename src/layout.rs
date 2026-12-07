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

/// Make a cell in the layout tree of a window. The cell is not in the list of its parent.
pub unsafe fn layout_create_cell(w: *mut window, lcparent: *mut layout_cell) -> *mut layout_cell {
    unsafe {
        let parent = (!lcparent.is_null()).then(|| (*lcparent).id);
        let tree = &mut (*w).layout;
        let id = tree.create(parent);
        tree.ptr(id)
    }
}

/// Free a layout cell and the cells below it. With `only_nodes` only the nodes are freed: the
/// leaf cells (the ones of the panes) are kept, but are no longer in the lists of the nodes.
pub unsafe fn layout_free_cell(w: *mut window, lc: *mut layout_cell, only_nodes: bool) {
    unsafe {
        if lc.is_null() || (only_nodes && (*lc).type_ == layout_type::LAYOUT_WINDOWPANE) {
            return;
        }

        let mut panes = Vec::new();
        let id = (*lc).id;
        (*w).layout.free_cell(id, only_nodes, &mut panes);
        layout_unlink_panes(window_id_of(w), panes);
    }
}

/// Run `f` on the layout tree of a window (a closed window too). Nothing in `f` may call other
/// server code.
fn with_tree<R>(w: WindowId, f: impl FnOnce(&mut LayoutTree) -> R) -> Option<R> {
    with_state(|st| st.windows.with_mut_any(w, |win| f(&mut win.layout)))
}

/// Run `f` on the layout tree of a window (a closed window too), to read.
fn read_tree<R>(w: WindowId, f: impl FnOnce(&LayoutTree) -> R) -> Option<R> {
    with_state(|st| st.windows.with_any(w, |win| f(&win.layout)))
}

/// Make the cached redraw scenes of a window out of date (the safe form of
/// `redraw_invalidate_scene`).
fn invalidate_scene(win: &mut window) {
    win.redraw_scene_generation = win.redraw_scene_generation.wrapping_add(1);
}

/// The window of a pane and the cell of the pane, if it has both.
pub fn layout_pane_cell(wp: PaneId) -> Option<(WindowId, LayoutCellId)> {
    with_state(|st| st.panes.with_any(wp, |p| p.window_id.zip(p.layout_cell))).flatten()
}

/// Width and padding of the scrollbar of a pane. A window without a pane gets the default sizes.
fn pane_scrollbar_size(wp: Option<PaneId>) -> (u32, u32) {
    let style = wp.and_then(|wp| {
        with_state(|st| {
            st.panes
                .with_any(wp, |p| (p.scrollbar_style.width, p.scrollbar_style.pad))
        })
    });
    let (width, pad) = style.unwrap_or((
        PANE_SCROLLBARS_DEFAULT_WIDTH,
        PANE_SCROLLBARS_DEFAULT_PADDING,
    ));
    (width as u32, pad as u32)
}

/// What the size code needs to know about a window (the scrollbar is the one of its active
/// pane), or none if there is no such window.
fn layout_window_env(w: WindowId) -> Option<LayoutEnv> {
    let (sb, active) = with_state(|st| st.windows.with_any(w, |win| (win.sb, win.active_id)))?;
    let (sb_width, sb_pad) = pane_scrollbar_size(active);
    // SAFETY: the table gives the pointer of a window, and the call reads its options only.
    let status = unsafe { window_get_pane_status(window_ptr_any(w)) };
    Some(LayoutEnv {
        status: pane_status::try_from(status).unwrap(),
        sb_always: sb == PANE_SCROLLBARS_ALWAYS,
        sb_width,
        sb_pad,
    })
}

/// The same, with the scrollbar of a pane that is split.
fn layout_pane_env(w: WindowId, wp: PaneId) -> Option<LayoutEnv> {
    let env = layout_window_env(w)?;
    let (sb_width, sb_pad) = pane_scrollbar_size(Some(wp));
    Some(LayoutEnv {
        sb_width,
        sb_pad,
        ..env
    })
}

/// The setting `pane-border-lines` of a pane (adapter for the option code, which takes pointers).
fn pane_lines_of(wp: PaneId) -> Option<pane_lines> {
    let wp = pane_ptr_any(wp);
    if wp.is_null() {
        return None;
    }
    // SAFETY: the table gives the pointer of a pane, and its window is valid.
    Some(unsafe { window_pane_get_pane_lines(wp) })
}

/// Take the cell from each pane of the leaf cells that were freed, and the parent from its cell.
fn layout_unlink_panes(w: WindowId, panes: Vec<PaneId>) {
    for wp in panes {
        let cell = with_state(|st| st.panes.with_mut_any(wp, |p| p.layout_cell.take())).flatten();
        if let Some(cell) = cell {
            with_tree(w, |t| t.set_parent(cell, None));
        }
    }
}

/// Make a cell the leaf of a pane (C `layout_make_leaf`).
fn layout_set_leaf(w: WindowId, lc: LayoutCellId, wp: PaneId) {
    if with_tree(w, |t| t.make_leaf(lc, wp)) == Some(true) {
        with_state(|st| st.panes.with_mut_any(wp, |p| p.layout_cell = Some(lc)));
    }
}

pub unsafe fn layout_print_cell(w: *mut window, lc: *mut layout_cell, hdr: *const u8, n: u32) {
    unsafe {
        if lc.is_null() {
            return;
        }
        (*w).layout.print((*lc).id, &_s(hdr), n);
    }
}

/// Does a cell of the layout of a window have a parent?
pub fn layout_cell_has_parent(w: WindowId, lc: LayoutCellId) -> bool {
    read_tree(w, |t| t.get(lc).is_some_and(|c| c.parent.is_some())) == Some(true)
}

/// The type of the parent of a cell of the layout of a window.
pub fn layout_parent_type(w: WindowId, lc: LayoutCellId) -> Option<layout_type> {
    read_tree(w, |t| {
        let parent = t.get(lc)?.parent?;
        Some(t.get(parent)?.type_)
    })
    .flatten()
}

/// The cell of the layout of a live window that has the border at a position.
pub fn layout_search_by_border(w: WindowId, x: u32, y: u32) -> Option<LayoutCellId> {
    assert_no_scope("layout_search_by_border");
    with_state(|st| {
        st.windows.with(w, |win| {
            let root = win.layout.root()?;
            win.layout.search_by_border(root, x, y)
        })
    })
    .flatten()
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
        (*lc).cells.clear();
        pane_set_cell(wp, lc);
        layout_cell_set_pane(lc, wp);
    }
}

pub unsafe fn layout_make_node(lc: *mut layout_cell, type_: layout_type) {
    unsafe {
        if type_ == layout_type::LAYOUT_WINDOWPANE {
            fatalx("bad layout type");
        }
        (*lc).type_ = type_;
        (*lc).cells.clear();

        let wp = layout_cell_pane(lc);
        if !wp.is_null() {
            (*wp).layout_cell = None;
        }
        (*lc).wp = None;
    }
}

/// Is this cell a leaf that is drawn as part of the tiled layout?
pub unsafe fn layout_cell_is_tiled(lc: *mut layout_cell) -> bool {
    unsafe {
        (*lc).type_ == layout_type::LAYOUT_WINDOWPANE && (*lc).flags & LAYOUT_CELL_FLOATING == 0
    }
}

/// Is this cell tiled, or a node with a tiled cell below it?
pub unsafe fn layout_cell_takes_part(w: *mut window, lc: *mut layout_cell) -> bool {
    unsafe { (*w).layout.takes_part((*lc).id) }
}

/// Update cell offsets based on their sizes.
pub fn layout_fix_offsets(w: WindowId) {
    assert_no_scope("layout_fix_offsets");
    let w = window_ptr_any(w);
    if w.is_null() {
        return;
    }
    // SAFETY: the table gives the pointer of a window.
    unsafe { (*w).layout.fix_offsets() };
}

/// Is an extra line needed for the pane status line? This is the case for the most upper or
/// lower panes only. `root` is the root of the layout that is drawn, or null.
pub unsafe fn layout_add_horizontal_border(
    w: *mut window,
    root: *mut layout_cell,
    lc: *mut layout_cell,
    status: pane_status,
) -> bool {
    unsafe {
        let root = (!root.is_null()).then(|| (*root).id);
        (*w).layout.add_horizontal_border(root, (*lc).id, status)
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
        let root = window_layout_root(w);
        let mut changed = false;

        for wp in window_panes(w) {
            let wp = wp.as_ptr();
            let lc = pane_cell(wp);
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
            if !window_pane_is_floating(wp) && layout_add_horizontal_border(w, root, lc, status) {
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

/// What the size code needs to know about a window.
unsafe fn layout_env(w: *mut window) -> LayoutEnv {
    unsafe {
        let (sb_width, sb_pad) = layout_scrollbar_size((*w).active);
        LayoutEnv {
            status: pane_status::try_from(window_get_pane_status(w)).unwrap(),
            sb_always: (*w).sb == PANE_SCROLLBARS_ALWAYS,
            sb_width,
            sb_pad,
        }
    }
}

/// Count the number of available cells in a layout, with the floating cells if `with_floating` is set.
pub unsafe fn layout_count_cells(w: *mut window, lc: *mut layout_cell, with_floating: bool) -> u32 {
    unsafe { (*w).layout.count_cells((*lc).id, with_floating) }
}

/// Calculate how much size is available to be removed from a cell.
pub unsafe fn layout_resize_check(w: *mut window, lc: *mut layout_cell, type_: layout_type) -> u32 {
    unsafe {
        let env = layout_env(w);
        (*w).layout.resize_check((*lc).id, type_, &env)
    }
}

/// Adjust cell size evenly, including altering its children. This function
/// expects the change to have already been bounded to the space available.
pub unsafe fn layout_resize_adjust(
    w: *mut window,
    lc: *mut layout_cell,
    type_: layout_type,
    change: i32,
) {
    unsafe {
        let env = layout_env(w);
        (*w).layout.resize_adjust((*lc).id, type_, change, &env);
    }
}

/// Destroy a cell and redistribute the space (adapter for `layout_custom`, which follows
/// pointers). `lcroot` is the root of the layout that the cell is in: it changes if the cell was
/// the root, or if its parent had no other cell.
///
/// # Safety
/// `w` is a window, `lc` is a cell of its layout and `lcroot` is valid for a write.
pub unsafe fn layout_destroy_cell(
    w: *mut window,
    lc: *mut layout_cell,
    lcroot: *mut *mut layout_cell,
) {
    // SAFETY: the caller gives a valid window, cell and root.
    unsafe {
        let wid = window_id_of(w);
        let Some(env) = layout_window_env(wid) else {
            return;
        };
        let mut root = (!(*lcroot).is_null()).then(|| (**lcroot).id);
        let mut freed = Vec::new();
        let tree = &mut (*w).layout;
        tree.destroy_cell((*lc).id, &mut root, &env, &mut freed);
        *lcroot = root.map_or(null_mut(), |id| tree.ptr(id));
        layout_unlink_panes(wid, freed);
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
        let lc = layout_create_cell(wptr, std::ptr::null_mut());
        window_set_layout_root(wptr, lc);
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
        layout_free_cell(w, window_layout_root(w), only_nodes);
    }
}

/// Move and resize floating panes so they stay inside the window.
unsafe fn layout_clamp_floating_panes(w: *mut window, sx: u32, sy: u32) {
    unsafe {
        for wp in window_z_panes(w).map(NonNull::as_ptr) {
            let lc = pane_cell(wp);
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
        let lc = window_layout_root(w);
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
    let Some((w, lc)) = layout_pane_cell(wp) else {
        return;
    };
    let change = read_tree(w, |t| {
        // Find next parent of the same type
        let lc = t.child_of_type(lc, type_)?;

        // Work out the size adjustment
        let g = t.get(lc)?.g;
        let size = if type_ == layout_type::LAYOUT_LEFTRIGHT {
            g.sx
        } else {
            g.sy
        };

        Some(if t.is_last_tiled(lc) {
            size as i32 - new_size as i32
        } else {
            new_size as i32 - size as i32
        })
    })
    .flatten();
    let Some(change) = change else {
        return;
    };

    // Resize the pane
    layout_resize_pane(wp, type_, change, true);
}

/// Resize a floating pane to an absolute size. The error is the text of the message.
pub fn layout_resize_floating_pane_to(
    wp: PaneId,
    type_: layout_type,
    size: u32,
) -> Result<(), &'static str> {
    assert_no_scope("layout_resize_floating_pane_to");
    const NOT_FLOATING: &str = "pane is not floating";
    let (w, lc) = layout_pane_cell(wp).ok_or(NOT_FLOATING)?;
    let floating = read_tree(w, |t| {
        t.get(lc)
            .is_some_and(|c| c.flags & LAYOUT_CELL_FLOATING != 0)
    });
    if floating != Some(true) {
        return Err(NOT_FLOATING);
    }

    // The size includes the border, if there is one.
    let size = if pane_lines_of(wp).is_some_and(|lines| lines != pane_lines::PANE_LINES_NONE)
        && size >= PANE_MINIMUM + 2
    {
        size - 2
    } else {
        size
    };
    if !(PANE_MINIMUM..=PANE_MAXIMUM).contains(&size) {
        return Err("size is too big or too small");
    }

    with_state(|st| {
        st.windows.with_mut_any(w, |win| {
            let Some(cell) = win.layout.get_mut(lc) else {
                return;
            };
            let current = if type_ == layout_type::LAYOUT_TOPBOTTOM {
                &mut cell.g.sy
            } else {
                &mut cell.g.sx
            };
            if *current != size {
                *current = size;
                invalidate_scene(win);
            }
        })
    });
    Ok(())
}

/// Resize a floating pane relative to its current size. With `opposite` the top left corner moves
/// by the change too (the size grows to the left or the top). The error is the text of the
/// message.
pub fn layout_resize_floating_pane(
    wp: PaneId,
    type_: layout_type,
    change: i32,
    opposite: bool,
) -> Result<(), &'static str> {
    assert_no_scope("layout_resize_floating_pane");
    const NOT_FLOATING: &str = "pane is not floating";
    let (w, lc) = layout_pane_cell(wp).ok_or(NOT_FLOATING)?;
    with_state(|st| {
        st.windows.with_mut_any(w, |win| {
            let Some(cell) = win
                .layout
                .get_mut(lc)
                .filter(|c| c.flags & LAYOUT_CELL_FLOATING != 0)
            else {
                return Err(NOT_FLOATING);
            };
            if change == 0 {
                return Ok(());
            }

            let topbottom = type_ == layout_type::LAYOUT_TOPBOTTOM;
            let (size, off) = if topbottom {
                (cell.g.sy, cell.g.yoff)
            } else {
                (cell.g.sx, cell.g.xoff)
            };

            // C adds a signed change to an unsigned size and relies on the wrap to give a size
            // that is too big; the sums are made in 64 bits here.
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
                return Err("change is too big or too small");
            };

            if topbottom {
                cell.g.sy = new_size as u32;
                cell.g.yoff = new_off;
            } else {
                cell.g.sx = new_size as u32;
                cell.g.xoff = new_off;
            }
            invalidate_scene(win);
            Ok(())
        })
    })
    .unwrap_or(Err(NOT_FLOATING))
}

/// Grow or shrink a cell of the layout of a window by `change`, as far as the other cells allow,
/// and tell the window.
pub fn layout_resize_layout(
    w: WindowId,
    lc: LayoutCellId,
    type_: layout_type,
    change: c_int,
    opposite: bool,
) {
    assert_no_scope("layout_resize_layout");
    let Some(env) = layout_window_env(w) else {
        return;
    };
    with_tree(w, |t| t.resize_layout(lc, type_, change, opposite, &env));

    // Fix cell offsets
    layout_fix_offsets(w);
    layout_fix_panes(w, None);
    events_fire_window("window-layout-changed", w);
}

pub fn layout_resize_pane(wp: PaneId, type_: layout_type, change: c_int, opposite: bool) {
    assert_no_scope("layout_resize_pane");
    let Some((w, lc)) = layout_pane_cell(wp) else {
        return;
    };
    let lc = read_tree(w, |t| {
        // Find next parent of the same type
        let lc = t.child_of_type(lc, type_)?;

        // If this is the last tiled cell, move back one.
        if t.is_last_tiled(lc) {
            t.neighbour_dir(lc, false)
        } else {
            Some(lc)
        }
    })
    .flatten();
    let Some(lc) = lc else {
        return;
    };

    layout_resize_layout(w, lc, type_, change, opposite);
}

/// Assign window pane to new cell.
pub fn layout_assign_pane(lc: LayoutCellId, wp: PaneId, do_not_resize: bool) {
    assert_no_scope("layout_assign_pane");
    let Some(w) = with_state(|st| st.panes.with_any(wp, |p| p.window_id)).flatten() else {
        return;
    };
    layout_set_leaf(w, lc, wp);
    layout_fix_panes(w, do_not_resize.then_some(wp));
}

/// Split the cell of a pane into two, or the root cell with `SPAWN_FULLSIZE`. size is a hint, or
/// -1 for default half/half split. This must be followed by `layout_assign_pane` before much else
/// happens!
fn layout_split_pane(
    wp: PaneId,
    type_: layout_type,
    size: i32,
    flags: spawn_flags,
) -> Option<LayoutCellId> {
    let (w, wp_cell) = with_state(|st| st.panes.with_any(wp, |p| (p.window_id, p.layout_cell)))?;
    let w = w?;
    let env = layout_window_env(w)?;
    let split_env = layout_pane_env(w, wp)?;
    let full_size = flags.intersects(SPAWN_FULLSIZE);

    let (lc, lcnew) = with_tree(w, |t| {
        // If full_size is specified, add a new cell at the top of the window
        // layout. Otherwise, split the cell for the current pane.
        let lc = if full_size { t.root() } else { wp_cell }?;
        let lcnew = t.split_pane(lc, type_, size, flags, &env, &split_env)?;
        Some((lc, lcnew))
    })??;
    if !full_size {
        layout_set_leaf(w, lc, wp);
    }
    Some(lcnew)
}

/// Destroy the cell associated with a pane.
pub fn layout_close_pane(wp: PaneId) {
    assert_no_scope("layout_close_pane");
    let Some((w, lc)) = layout_pane_cell(wp) else {
        return;
    };
    let Some(env) = layout_window_env(w) else {
        return;
    };

    // Remove the cell. The root of the layout is in the tree and is set when the cell is gone.
    let mut freed = Vec::new();
    let has_root = with_tree(w, |t| {
        let mut root = t.root();
        t.destroy_cell(lc, &mut root, &env, &mut freed);
        t.set_root(root);
        root.is_some()
    })
    .unwrap_or(false);
    layout_unlink_panes(w, freed);
    with_state(|st| st.panes.with_mut_any(wp, |p| p.layout_cell = None));

    // Fix pane offsets and sizes
    if has_root {
        layout_fix_offsets(w);
        layout_fix_panes(w, None);
    }
    events_fire_window("window-layout-changed", w);
}

/// Spread cells evenly within a parent cell. Return true if a cell changed its size.
pub fn layout_spread_cell(w: WindowId, parent: LayoutCellId) -> bool {
    let Some(env) = layout_window_env(w) else {
        return false;
    };
    with_tree(w, |t| t.spread_cell(parent, &env)).unwrap_or(false)
}

/// Replace the cell with a new node of the type and insert the cell into it (adapter for
/// `layout_custom`, which follows pointers).
///
/// # Safety
/// `w` is a window and `lc` is a cell of its layout.
pub unsafe fn layout_replace_with_node(
    w: *mut window,
    lc: *mut layout_cell,
    type_: layout_type,
) -> *mut layout_cell {
    // SAFETY: the caller gives a valid window and cell.
    unsafe {
        let tree = &mut (*w).layout;
        let id = tree.replace_with_node((*lc).id, type_);
        tree.ptr(id)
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
        let lc = layout_split_pane(pane_id_of(wp), type_, size, flags)
            .map_or(null_mut(), |id| (*w).layout.ptr(id));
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
            pane_cell(wp)
        };
        if lc.is_null() {
            lc = window_layout_root(w);
        }
        let mut lcparent = (*lc).parent_ptr;

        if lcparent.is_null() {
            // Adding a pane to a root that isn't a node. Must create and insert a new root.
            lcparent = layout_replace_with_node(w, lc, layout_type::LAYOUT_TOPBOTTOM);
        }

        let lcnew = layout_create_cell(w, lcparent);
        layout_insert_after(lcparent, lc, lcnew);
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
            if layout_split_floating_cell(pane_cell(wp), w, &raw mut fg, lines, flags, cause) != 0 {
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
/// Return false for a floating cell.
pub fn layout_remove_tile(w: WindowId, lc: LayoutCellId) -> bool {
    assert_no_scope("layout_remove_tile");
    let Some(env) = layout_window_env(w) else {
        return false;
    };
    with_tree(w, |t| t.remove_cell_tile(lc, &env)).unwrap_or(false)
}

/// Inserts a cell back into the tiled layout by taking half the space from its nearest neighbour.
/// Return false if the cell is tiled already or there is no space.
pub fn layout_insert_tile(w: WindowId, lc: Option<LayoutCellId>) -> bool {
    assert_no_scope("layout_insert_tile");
    let Some(lc) = lc else {
        fatalx("layout cell cannot be null when tiling");
    };
    let Some(env) = layout_window_env(w) else {
        return false;
    };
    with_state(|st| {
        st.windows.with_mut_any(w, |win| {
            let size = (win.sx, win.sy);
            win.layout
                .insert_cell_tile(lc, &env, size, &|wp| pane_scrollbar_size(Some(wp)))
        })
    })
    .unwrap_or(false)
}

/// Spread out a pane and its parent cells
pub fn layout_spread_out(wp: PaneId) {
    assert_no_scope("layout_spread_out");
    let Some((w, lc)) = layout_pane_cell(wp) else {
        return;
    };
    let parent_of = |lc| read_tree(w, |t| t.get(lc).and_then(|c| c.parent)).flatten();
    let mut parent = parent_of(lc);
    let mut spread = false;
    while let Some(cell) = parent {
        if layout_spread_cell(w, cell) {
            spread = true;
            break;
        }
        parent = parent_of(cell);
    }
    if spread {
        layout_fix_offsets(w);
        layout_fix_panes(w, None);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The sizes of a split of a cell of sx by sy.
    fn sizes(sx: u32, sy: u32, size: i32, before: bool, type_: layout_type) -> (u32, u32, u32) {
        let mut tree = LayoutTree::new();
        let id = tree.create(None);
        tree.set_size(id, sx, sy, 0, 0);
        tree.split_sizes(id, size, before, type_)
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
