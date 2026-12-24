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
#![forbid(unsafe_code)]

use crate::layout_ops::{
    FloatingWindow, LayoutArgs, floating_args_parse, split_floating_geometry, tiled_size,
};
use crate::options_::{OptionsOwner, options_read};
use crate::*;

/// Initialize cell geometry to the sentinel values (none).
pub fn layout_geometry_init() -> layout_geometry {
    layout_geometry {
        sx: u32::MAX,
        sy: u32::MAX,
        xoff: i32::MAX,
        yoff: i32::MAX,
    }
}

/// Run `f` on the layout tree of a window (a closed window too). Nothing in `f` may call other
/// server code.
pub(crate) fn with_tree<R>(w: WindowId, f: impl FnOnce(&mut LayoutTree) -> R) -> Option<R> {
    with_state(|st| st.windows.with_mut_any(w, |win| f(&mut win.layout)))
}

/// Run `f` on the layout tree of a window (a closed window too), to read.
pub(crate) fn read_tree<R>(w: WindowId, f: impl FnOnce(&LayoutTree) -> R) -> Option<R> {
    with_state(|st| st.windows.with_any(w, |win| f(&win.layout)))
}

/// The window of a pane and the cell of the pane, if it has both.
pub fn layout_pane_cell(wp: PaneId) -> Option<(WindowId, LayoutCellId)> {
    with_state(|st| st.panes.with_any(wp, |p| p.window_id.zip(p.layout_cell))).flatten()
}

/// The window of a pane and the cell that the pane had before its window was zoomed, if it has
/// both.
pub fn layout_pane_saved_cell(wp: PaneId) -> Option<(WindowId, LayoutCellId)> {
    with_state(|st| {
        st.panes
            .with_any(wp, |p| p.window_id.zip(p.saved_layout_cell))
    })
    .flatten()
}

/// The cell of a pane in the layout that it had before its window was zoomed, else its cell: the
/// window, the cell, and true if the cell is the saved one. The cell is in the tree.
pub fn layout_pane_unzoomed_cell(wp: PaneId) -> Option<(WindowId, LayoutCellId, bool)> {
    let in_tree = |&(w, lc): &(WindowId, LayoutCellId)| layout_cell_flags(w, lc).is_some();
    if let Some((w, lc)) = layout_pane_saved_cell(wp).filter(in_tree) {
        return Some((w, lc, true));
    }
    layout_pane_cell(wp)
        .filter(in_tree)
        .map(|(w, lc)| (w, lc, false))
}

/// The root of the layout of a window that is drawn.
pub fn layout_root(w: WindowId) -> Option<LayoutCellId> {
    read_tree(w, LayoutTree::root).flatten()
}

/// The root of the layout of a window that is saved while the window is zoomed.
pub fn layout_saved_root(w: WindowId) -> Option<LayoutCellId> {
    read_tree(w, LayoutTree::saved_root).flatten()
}

/// The root of the layout of a window when it is not zoomed: the saved root if there is one, else
/// the root that is drawn.
pub fn layout_unzoomed_root(w: WindowId) -> Option<LayoutCellId> {
    read_tree(w, |t| t.saved_root().or(t.root())).flatten()
}

/// The size and the offsets of a cell of the layout of a window.
pub fn layout_cell_geometry(w: WindowId, lc: LayoutCellId) -> Option<layout_geometry> {
    read_tree(w, |t| t.get(lc).map(|c| c.g)).flatten()
}

/// The size and the offsets that a cell had as a floating cell.
pub fn layout_cell_floating_geometry(w: WindowId, lc: LayoutCellId) -> Option<layout_geometry> {
    read_tree(w, |t| t.get(lc).map(|c| c.fg)).flatten()
}

/// The flags of a cell of the layout of a window.
pub fn layout_cell_flags(w: WindowId, lc: LayoutCellId) -> Option<i32> {
    read_tree(w, |t| t.get(lc).map(|c| c.flags)).flatten()
}

/// Call `f` for each cell below `lc` that has a tiled cell after it in its node (see
/// `LayoutTree::each_tiled_gap`). `f` must not call other server code.
pub fn layout_each_tiled_gap(
    w: WindowId,
    lc: LayoutCellId,
    f: &mut impl FnMut(layout_type, &layout_geometry, &layout_geometry),
) {
    read_tree(w, |t| t.each_tiled_gap(lc, f));
}

/// The size and the offsets of the cell of a pane.
pub fn layout_pane_geometry(wp: PaneId) -> Option<layout_geometry> {
    let (w, lc) = layout_pane_cell(wp)?;
    layout_cell_geometry(w, lc)
}

/// Does the pane have a cell that is a leaf of the tiled layout?
pub fn layout_pane_is_tiled(wp: PaneId) -> bool {
    let Some((w, lc)) = layout_pane_cell(wp) else {
        return false;
    };
    read_tree(w, |t| t.is_tiled(lc)) == Some(true)
}

/// Set the size and the offsets of the cell of a pane. The pane is not changed: see
/// `layout_fix_panes`.
pub fn layout_set_pane_geometry(wp: PaneId, g: layout_geometry) {
    if let Some((w, lc)) = layout_pane_cell(wp) {
        layout_set_cell_size(w, lc, g.sx, g.sy, g.xoff, g.yoff);
    }
}

/// Set the offsets of the cell of a pane (see `layout_set_pane_geometry`).
pub fn layout_set_pane_offsets(wp: PaneId, xoff: i32, yoff: i32) {
    let Some((w, lc)) = layout_pane_cell(wp) else {
        return;
    };
    with_tree(w, |t| {
        if let Some(c) = t.get_mut(lc) {
            c.g.xoff = xoff;
            c.g.yoff = yoff;
        }
    });
}

/// Set the size and the offsets of a cell of the layout of a window.
pub fn layout_set_cell_size(w: WindowId, lc: LayoutCellId, sx: u32, sy: u32, xoff: i32, yoff: i32) {
    with_tree(w, |t| t.set_size(lc, sx, sy, xoff, yoff));
}

/// Set the size and the offsets that a cell had as a floating cell.
pub fn layout_set_cell_floating_geometry(w: WindowId, lc: LayoutCellId, fg: layout_geometry) {
    with_tree(w, |t| {
        if let Some(c) = t.get_mut(lc) {
            c.fg = fg;
        }
    });
}

/// Set or clear the flag of a floating cell.
pub fn layout_set_cell_floating(w: WindowId, lc: LayoutCellId, floating: bool) {
    with_tree(w, |t| t.set_floating(lc, floating));
}

/// Make the cell of a pane name the pane (the cell can be the cell of another pane before).
pub fn layout_pane_claim_cell(wp: PaneId) {
    if let Some((w, lc)) = layout_pane_cell(wp) {
        with_tree(w, |t| {
            if let Some(c) = t.get_mut(lc) {
                c.wp = Some(wp);
            }
        });
    }
}

/// Swap the cells of two panes, which can be in two windows (C swap-pane): each cell names the
/// other pane, and each pane has the other cell.
pub fn layout_swap_pane_cells(a: PaneId, b: PaneId) {
    let (Some((aw, alc)), Some((bw, blc))) = (layout_pane_cell(a), layout_pane_cell(b)) else {
        return;
    };
    with_tree(aw, |t| {
        if let Some(c) = t.get_mut(alc) {
            c.wp = Some(b);
        }
    });
    with_state(|st| st.panes.with_mut_any(b, |p| p.layout_cell = Some(alc)));
    with_tree(bw, |t| {
        if let Some(c) = t.get_mut(blc) {
            c.wp = Some(a);
        }
    });
    with_state(|st| st.panes.with_mut_any(a, |p| p.layout_cell = Some(blc)));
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
pub(crate) fn layout_window_env(w: WindowId) -> Option<LayoutEnv> {
    let (sb, active) = with_state(|st| st.windows.with_any(w, |win| (win.sb, win.active_id)))?;
    let (sb_width, sb_pad) = pane_scrollbar_size(active);
    let status = window_get_pane_status_id(w);
    let sb_always = sb == PANE_SCROLLBARS_ALWAYS;
    let pane_sb = if sb_always {
        window_pane_ids_of(w, PaneList::Panes)
            .into_iter()
            .map(|wp| {
                let (width, pad) = pane_scrollbar_size(Some(wp));
                (wp, width.wrapping_add(pad))
            })
            .collect()
    } else {
        Vec::new()
    };
    Some(LayoutEnv {
        status: pane_status::try_from(status).unwrap(),
        sb_always,
        sb_width,
        sb_pad,
        pane_sb,
        separate: window_border_type_is_separate_id(w),
    })
}

/// With separate borders, make the layout of a window big enough (see `LayoutTree::fit`). Return
/// the root of the whole layout and true if a size changed.
pub(crate) fn layout_fit(w: WindowId) -> (Option<LayoutCellId>, bool) {
    // With joined borders there is nothing to fit, and no environment to make.
    if !window_border_type_is_separate_id(w) {
        return (layout_unzoomed_root(w), false);
    }
    match layout_window_env(w) {
        Some(env) => with_tree(w, |t| t.fit(&env)).unwrap_or((None, false)),
        None => (None, false),
    }
}

/// The panes of a window in order, each with its cell (if it has one).
pub fn layout_window_panes(w: WindowId) -> Vec<(PaneId, Option<LayoutCellId>)> {
    with_state(|st| {
        let ids: Vec<PaneId> = st
            .windows
            .with_any(w, |win| win.panes.iter().map(|i| i.id).collect())?;
        Some(
            ids.into_iter()
                .map(|id| (id, st.panes.with_any(id, |p| p.layout_cell).flatten()))
                .collect(),
        )
    })
    .unwrap_or_default()
}

/// The value of a window option that is a size or a percentage of `total` (`main-pane-height`
/// and the like), from 0 to `total`. Return none if the value is not valid.
pub fn layout_option_percentage(w: WindowId, name: &str, total: u32) -> Option<u32> {
    let value = options_read(&[OptionsOwner::Window(w)], |sets| sets[0].string(name))?;
    // A value with a NUL byte inside was an empty C string here, which is not a number either.
    args_string_percentage_bytes(&value, 0, total as i64, total as i64)
        .ok()
        .map(|size| size as u32)
}

/// Set the size of a window. The size in pixels is not changed.
pub fn layout_resize_window(w: WindowId, sx: u32, sy: u32) {
    window_resize_id(w, sx, sy, -1, -1);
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

/// The setting `pane-border-lines` of a pane, or none if the pane is gone.
fn pane_lines_of(wp: PaneId) -> Option<pane_lines> {
    pane_exists_any(wp).then_some(())?;
    Some(window_pane_get_pane_lines_id(wp))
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

/// Free a cell of the layout of a window and the cells below it. With `only_nodes` only the nodes
/// are freed: the leaf cells (the ones of the panes) are kept, but are no longer in the lists of
/// the nodes.
pub fn layout_free_cell_id(w: WindowId, lc: LayoutCellId, only_nodes: bool) {
    let mut panes = Vec::new();
    with_tree(w, |t| t.free_cell(lc, only_nodes, &mut panes));
    layout_unlink_panes(w, panes);
}

/// The flags for `layout_dump` for a client by ID (none, or a client that is gone, gets 0).
pub fn layout_client_flags_id(c: Option<ClientId>) -> i32 {
    let old = c.is_some_and(|c| {
        with_state(|st| {
            st.clients
                .with_any(c, |c| client_wants_old_layouts(c.flags))
        }) == Some(true)
    });
    if old { LAYOUT_CUSTOM_OLD_FORMAT } else { 0 }
}

/// A control client that did not ask for the new layouts.
fn client_wants_old_layouts(flags: client_flag) -> bool {
    flags.intersects(client_flag::CONTROL) && !flags.intersects(client_flag::CONTROL_NEWLAYOUTS)
}

/// Make a cell the leaf of a pane (C `layout_make_leaf`).
pub(crate) fn layout_set_leaf(w: WindowId, lc: LayoutCellId, wp: PaneId) {
    if with_tree(w, |t| t.make_leaf(lc, wp)) == Some(true) {
        with_state(|st| st.panes.with_mut_any(wp, |p| p.layout_cell = Some(lc)));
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

/// Update cell offsets based on their sizes.
pub fn layout_fix_offsets(w: WindowId) {
    assert_no_scope("layout_fix_offsets");
    with_tree(w, LayoutTree::fix_offsets);
}

/// Is an extra line needed for the pane status line? This is the case for the most upper or
/// lower panes only. `root` is the root of the layout that is drawn, or null.
pub fn layout_add_horizontal_border(
    w: WindowId,
    root: Option<LayoutCellId>,
    lc: LayoutCellId,
    status: pane_status,
) -> bool {
    read_tree(w, |t| t.add_horizontal_border(root, lc, status)) == Some(true)
}

/// The size code environment of a window with separate borders, none with joined borders.
fn layout_separate_env(w: WindowId) -> Option<LayoutEnv> {
    window_border_type_is_separate_id(w)
        .then(|| layout_window_env(w))
        .flatten()
}

/// The place of the contents of a pane: its cell without borders, status line and scrollbar. With
/// `unzoomed` it is the place in the layout that a zoom saved. None if the pane has no cell.
pub fn layout_get_pane_geometry(wp: PaneId, unzoomed: bool) -> Option<layout_geometry> {
    let w = pane_window_id(wp)?;
    layout_place_pane(w, wp, unzoomed, layout_separate_env(w).as_ref())
}

/// `layout_get_pane_geometry` with the environment of `layout_separate_env`.
fn layout_place_pane(
    w: WindowId,
    wp: PaneId,
    unzoomed: bool,
    env: Option<&LayoutEnv>,
) -> Option<layout_geometry> {
    let (lc, saved) = if unzoomed {
        let (_, lc, saved) = layout_pane_unzoomed_cell(wp)?;
        (lc, saved)
    } else {
        (layout_pane_cell(wp)?.1, false)
    };
    let root = if unzoomed {
        layout_unzoomed_root(w)
    } else {
        layout_root(w)
    };
    let mut g = layout_cell_geometry(w, lc)?;

    // A mode that fills the zoomed window has no borders.
    if let Some(env) = env
        && (unzoomed || !window_is_zoomed_id(w) || !pane_mode_fills_window(wp))
    {
        read_tree(w, |t| t.apply_borders(root, lc, env, &mut g));
    }

    let (status, reserve) = if saved {
        let always =
            with_state(|st| st.windows.with_any(w, |win| win.sb)) == Some(PANE_SCROLLBARS_ALWAYS);
        let alternate = with_state(|st| st.panes.with_any(wp, |p| p.base.saved_grid.is_some()));
        (
            window_get_pane_status_id(w),
            always && alternate == Some(false),
        )
    } else {
        (
            window_pane_get_pane_status_id(wp),
            window_pane_scrollbar_reserve_id(wp),
        )
    };
    let status = pane_status::try_from(status).unwrap_or(pane_status::PANE_STATUS_OFF);
    let floating = layout_cell_flags(w, lc).is_some_and(|f| f & LAYOUT_CELL_FLOATING != 0);
    // With separate borders the status line is on the border.
    if env.is_none() && !floating && layout_add_horizontal_border(w, root, lc, status) {
        if status == pane_status::PANE_STATUS_TOP {
            g.yoff += 1;
        }
        if g.sy > 1 {
            g.sy -= 1;
        }
    }
    if reserve {
        let style = with_state(|st| {
            st.panes
                .with_any(wp, |p| (p.scrollbar_style.width, p.scrollbar_style.pad))
        });
        let (width, pad) = style?;
        let mut width = width.max(1).wrapping_add(pad.max(0));
        if (g.sx as i32).wrapping_sub(width) < PANE_MINIMUM as i32 {
            width = (g.sx as i32).wrapping_sub(PANE_MINIMUM as i32);
        }
        g.sx = g.sx.wrapping_sub(width as u32);
        if with_state(|st| st.windows.with_any(w, |win| win.sb_pos)) == Some(PANE_SCROLLBARS_LEFT) {
            g.xoff = g.xoff.wrapping_add(width);
        }
    }
    Some(g)
}

/// Update pane offsets and sizes based on their cells. True if a pane moved or changed size.
pub fn layout_fix_panes(wid: WindowId, skip: Option<PaneId>) -> bool {
    assert_no_scope("layout_fix_panes");
    if !window_exists_any(wid) {
        return false;
    }
    let mut changed = false;
    // Only separate borders need the environment here.
    let env = layout_separate_env(wid);

    for wp in window_pane_ids_of(wid, PaneList::Panes) {
        if Some(wp) == skip {
            continue;
        }
        let Some(g) = layout_place_pane(wid, wp, false, env.as_ref()) else {
            continue;
        };
        let Some(moved) = with_state(|st| {
            st.panes.with_mut_any(wp, |p| {
                let moved = p.xoff != g.xoff || p.yoff != g.yoff || p.sx != g.sx || p.sy != g.sy;
                p.xoff = g.xoff;
                p.yoff = g.yoff;
                moved
            })
        }) else {
            continue;
        };

        window_pane_resize_id(wp, g.sx, g.sy);

        if moved {
            if window_pane_scrollbar_reserve_id(wp) {
                window_pane_set_flags_id(wp, window_pane_flags::PANE_REDRAWSCROLLBAR);
            }
            changed = true;
        }
    }
    if changed {
        redraw_invalidate_scene_id(wid);
    }
    changed
}

/// Calculate how much size is available to be removed from a cell.
fn layout_resize_check(w: WindowId, lc: LayoutCellId, type_: layout_type) -> u32 {
    let Some(env) = layout_window_env(w) else {
        return 0;
    };
    read_tree(w, |t| t.resize_check(lc, type_, &env)).unwrap_or(0)
}

/// Adjust cell size evenly, including altering its children. This function
/// expects the change to have already been bounded to the space available.
fn layout_resize_adjust(w: WindowId, lc: LayoutCellId, type_: layout_type, change: i32) {
    let Some(env) = layout_window_env(w) else {
        return;
    };
    with_tree(w, |t| t.resize_adjust(lc, type_, change, &env));
}

pub fn layout_init(w: WindowId, wp: PaneId) {
    assert_no_scope("layout_init");
    let size = with_state(|st| st.windows.with_any(w, |win| (win.sx, win.sy)));
    let pane = with_state(|st| st.panes.with_any(wp, |_| ()));
    let (Some((sx, sy)), Some(())) = (size, pane) else {
        return;
    };
    let lc = with_tree(w, |t| {
        let lc = t.create(None);
        t.set_root(Some(lc));
        t.set_size(lc, sx, sy, 0, 0);
        lc
    });
    if let Some(lc) = lc {
        layout_set_leaf(w, lc, wp);
    }
    layout_fix_panes(w, None);
}

pub fn layout_free(w: WindowId, only_nodes: bool) {
    assert_no_scope("layout_free");
    if let Some(root) = layout_root(w) {
        layout_free_cell_id(w, root, only_nodes);
    }
}

/// Move and resize floating panes so they stay inside the window.
fn layout_clamp_floating_panes(wid: WindowId, sx: u32, sy: u32) {
    if !window_exists_any(wid) {
        return;
    }
    for wp in window_pane_ids_of(wid, PaneList::ZIndex) {
        let Some((_, lc)) = layout_pane_cell(wp) else {
            continue;
        };
        let (Some(flags), Some(mut g)) =
            (layout_cell_flags(wid, lc), layout_cell_geometry(wid, lc))
        else {
            continue;
        };
        if flags & LAYOUT_CELL_FLOATING == 0 {
            continue;
        }
        let pad = u32::from(window_pane_get_pane_lines_id(wp) != pane_lines::PANE_LINES_NONE);

        let mut csx = g.sx;
        let mut avail = sx.saturating_sub(2 * pad);
        if csx > avail {
            csx = avail.max(PANE_MINIMUM);
        }
        let mut csy = g.sy;
        avail = sy.saturating_sub(2 * pad);
        if csy > avail {
            csy = avail.max(PANE_MINIMUM);
        }
        g.sx = csx;
        g.sy = csy;

        // The sums are C unsigned (an offset below zero wraps and so is outside the window).
        if (g.xoff as u32).wrapping_add(g.sx).wrapping_add(pad) > sx {
            if g.sx.wrapping_add(2 * pad) >= sx {
                g.xoff = pad as i32;
            } else {
                g.xoff = sx.wrapping_sub(g.sx).wrapping_sub(pad) as i32;
            }
        }
        if (g.yoff as u32).wrapping_add(g.sy).wrapping_add(pad) > sy {
            if g.sy.wrapping_add(2 * pad) >= sy {
                g.yoff = pad as i32;
            } else {
                g.yoff = sy.wrapping_sub(g.sy).wrapping_sub(pad) as i32;
            }
        }
        layout_set_cell_size(wid, lc, g.sx, g.sy, g.xoff, g.yoff);
    }
}

/// Resize the entire layout after window resize.
pub fn layout_resize(wid: WindowId, sx: c_uint, sy: c_uint) {
    assert_no_scope("layout_resize");
    let Some(lc) = layout_root(wid) else {
        return;
    };
    // The size of the root now (it changes when the layout is adjusted).
    let root_size = || layout_cell_geometry(wid, lc).map_or((0, 0), |g| (g.sx, g.sy));
    let only_floating = read_tree(wid, |t| !t.takes_part(lc)) == Some(true);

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
    if only_floating {
        // Only floating panes: the root takes the size of the window.
        with_tree(wid, |t| {
            if t.get(lc)
                .is_some_and(|c| c.type_ != layout_type::LAYOUT_WINDOWPANE)
            {
                t.set_size(lc, sx, sy, 0, 0);
            }
        });
        layout_clamp_floating_panes(wid, sx, sy);
        layout_fix_panes(wid, None);
        return;
    }
    let mut xchange = sx as c_int - root_size().0 as c_int;
    let xlimit = layout_resize_check(wid, lc, layout_type::LAYOUT_LEFTRIGHT) as i32;
    if xchange < 0 && xchange < -xlimit {
        xchange = -xlimit;
    }
    if xlimit == 0 {
        if sx <= root_size().0 {
            // lc->sx is minimum possible
            xchange = 0;
        } else {
            xchange = sx as c_int - root_size().0 as c_int;
        }
    }
    if xchange != 0 {
        layout_resize_adjust(wid, lc, layout_type::LAYOUT_LEFTRIGHT, xchange);
    }

    // Adjust vertically in a similar fashion.
    let mut ychange = sy as c_int - root_size().1 as c_int;
    let ylimit = layout_resize_check(wid, lc, layout_type::LAYOUT_TOPBOTTOM) as i32;
    if ychange < 0 && ychange < -ylimit {
        ychange = -ylimit;
    }
    if ylimit == 0 {
        if sy <= root_size().1 {
            // lc->sy is minimum possible
            ychange = 0;
        } else {
            ychange = sy as c_int - root_size().1 as c_int;
        }
    }
    if ychange != 0 {
        layout_resize_adjust(wid, lc, layout_type::LAYOUT_TOPBOTTOM, ychange);
    }

    // Fix cell offsets.
    layout_fix_offsets(wid);
    layout_clamp_floating_panes(wid, sx, sy);
    layout_fix_panes(wid, None);
}

/// Resize a pane to an absolute size.
pub fn layout_resize_pane_to(wp: PaneId, type_: layout_type, new_size: u32) {
    assert_no_scope("layout_resize_pane_to");
    let Some((w, lc)) = layout_pane_cell(wp) else {
        return;
    };
    let Some(env) = layout_window_env(w) else {
        return;
    };
    let change = read_tree(w, |t| {
        // Find next parent of the same type
        let lc = t.child_of_type(lc, type_)?;
        // The size of -x and -y is the size inside the borders.
        let new_size = new_size.wrapping_add(t.separate_borders(t.root(), lc, type_, &env));

        // Work out the size adjustment
        let g = t.get(lc)?.g;
        let size = if type_ == layout_type::LAYOUT_LEFTRIGHT {
            g.sx
        } else {
            g.sy
        };

        Some(if t.is_last_tiled(lc) {
            (size as i32).wrapping_sub(new_size as i32)
        } else {
            (new_size as i32).wrapping_sub(size as i32)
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
                redraw_invalidate_scene(win);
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
            redraw_invalidate_scene(win);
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
pub fn layout_split_pane(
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

/// The arguments of a command that run in a queue item: the values are expanded as formats for
/// the target of the item.
pub struct ItemArgs<'a> {
    item: CmdqItemId,
    args: &'a args,
}

impl<'a> ItemArgs<'a> {
    pub fn new(item: CmdqItemId, args: &'a args) -> Self {
        Self { item, args }
    }
}

impl LayoutArgs for ItemArgs<'_> {
    fn has(&self, flag: u8) -> bool {
        self.args.has(flag)
    }

    fn percentage(&mut self, flag: u8, min: i64, max: i64, curval: i64) -> Result<i64, String> {
        self.args
            .percentage_expand(self.item, flag, min, max, curval)
            .map_err(|cause| cause.to_string_lossy().into_owned())
    }

    fn number(&mut self, flag: u8, min: i64, max: i64) -> Result<i64, String> {
        self.args
            .strtonum_expand(self.item, flag, min, max)
            .map_err(|cause| cause.to_string_lossy().into_owned())
    }
}

/// Push the zoom of the window before a new pane. `over` says that a floating pane over the zoom is
/// wanted.
fn layout_push_zoom(w: WindowId, over: bool, zoom: bool) {
    if over || window_active_pane_is_over_zoom_id(w) {
        window_push_zoom_id(w, false, true);
    } else {
        window_push_zoom_id(w, true, zoom);
    }
}

/// Is the pane floating?
pub fn layout_pane_is_floating(wp: PaneId) -> bool {
    let Some((w, lc)) = layout_pane_cell(wp) else {
        return false;
    };
    read_tree(w, |t| {
        t.get(lc)
            .is_some_and(|c| c.flags & LAYOUT_CELL_FLOATING != 0)
    }) == Some(true)
}

/// Get a new tiled cell by splitting the pane `wp` as the arguments of new-pane, split-window and
/// join-pane say. The error is the text of the message.
pub fn layout_get_tiled_cell_args(
    args: &mut dyn LayoutArgs,
    w: WindowId,
    wp: PaneId,
    flags: spawn_flags,
) -> Result<LayoutCellId, String> {
    assert_no_scope("layout_get_tiled_cell");
    let sizes = with_state(|st| {
        let window = st.windows.with_any(w, |win| (win.sx, win.sy))?;
        let pane = st.panes.with_any(wp, |p| (p.sx, p.sy))?;
        Some((window, pane))
    });
    let Some(((wsx, wsy), (psx, psy))) = sizes else {
        return Err(String::new());
    };

    if layout_pane_is_floating(wp) {
        return Err("can't split a floating pane".to_string());
    }

    let type_ = if flags.intersects(spawn_flags::SPAWN_HORIZONTAL) {
        layout_type::LAYOUT_LEFTRIGHT
    } else {
        layout_type::LAYOUT_TOPBOTTOM
    };

    let curval = match (flags.intersects(SPAWN_FULLSIZE), type_) {
        (true, layout_type::LAYOUT_TOPBOTTOM) => wsy,
        (true, _) => wsx,
        (false, layout_type::LAYOUT_TOPBOTTOM) => psy,
        (false, _) => psx,
    };
    let size = tiled_size(args, curval)?;

    layout_push_zoom(w, false, flags.intersects(SPAWN_ZOOM));
    layout_split_pane(wp, type_, size, flags).ok_or_else(|| "no space for a new pane".to_string())
}

/// Create a cell for a new floating pane, the next sibling of the cell of `wp` (of the root cell if
/// `wp` is none). A new root is made if that cell has no parent. This must be followed by
/// `layout_assign_pane` before much else happens!
pub fn layout_floating_pane(
    w: WindowId,
    wp: Option<PaneId>,
    lg: layout_geometry,
) -> Option<LayoutCellId> {
    assert_no_scope("layout_floating_pane");
    let wp_cell = wp.and_then(layout_pane_cell).map(|(_, lc)| lc);
    with_tree(w, |t| {
        let lc = wp_cell.or(t.root())?;
        t.floating_cell(lc, lg)
    })
    .flatten()
}

/// Get a new floating cell, with the size and the position from the arguments of new-pane. The
/// error is the text of the message if an argument is not valid. The cell is next to the cell of
/// `wp` in the layout.
pub fn layout_get_floating_cell(
    args: &mut dyn LayoutArgs,
    lines: pane_lines,
    wid: WindowId,
    wpid: PaneId,
    flags: spawn_flags,
) -> Result<LayoutCellId, String> {
    assert_no_scope("layout_get_floating_cell");
    // A pane that is hidden by the zoom has no cell: the new cell goes after the root.
    let wp_cell = layout_pane_cell(wpid).map(|(_, lc)| lc);

    let mut fg = layout_geometry_init();
    if flags.intersects(spawn_flags::SPAWN_SPLIT) {
        let wp_cell = wp_cell.ok_or("no space for a new pane")?;
        fg = layout_split_floating_cell(wid, wp_cell, lines, flags)?;
    } else {
        layout_floating_args_parse(args, lines, wid, &mut fg)?;
    }

    layout_push_zoom(
        wid,
        flags.intersects(spawn_flags::SPAWN_FLOATOVERZOOM),
        flags.intersects(SPAWN_ZOOM),
    );
    layout_floating_pane(wid, Some(wpid), fg).ok_or_else(|| "no space for a new pane".to_string())
}

/// Work out the geometry of a new floating cell that splits the floating cell `lc` (see
/// `split_floating_geometry`), and move and cut `lc` to its new geometry. Return the geometry of
/// the new cell, or the text of the error.
fn layout_split_floating_cell(
    w: WindowId,
    lc: LayoutCellId,
    lines: pane_lines,
    flags: spawn_flags,
) -> Result<layout_geometry, String> {
    let bordered = lines != pane_lines::PANE_LINES_NONE;
    with_state(|st| {
        st.windows.with_mut_any(w, |win| {
            let old = win.layout.get(lc).ok_or("no space for a new pane")?.g;
            let (old, new) = split_floating_geometry(old, win.sx, win.sy, bordered, flags)?;
            win.layout.set_size(lc, old.sx, old.sy, old.xoff, old.yoff);
            Ok(new)
        })
    })
    .unwrap_or(Err("no space for a new pane"))
    .map_err(str::to_string)
}

/// Work out the size and the position of a floating cell from the arguments (-x -y -X -Y) of a
/// command (see `floating_args_parse`). The error is the text of the message if an argument is not
/// valid.
pub fn layout_floating_args_parse(
    args: &mut dyn LayoutArgs,
    lines: pane_lines,
    w: WindowId,
    lg: &mut layout_geometry,
) -> Result<(), String> {
    assert_no_scope("layout_floating_args_parse");
    let state = with_state(|st| {
        st.windows.with_any(w, |win| FloatingWindow {
            sx: win.sx,
            sy: win.sy,
            last_new_pane_x: win.last_new_pane_x,
            last_new_pane_y: win.last_new_pane_y,
            has_floating_panes: false,
        })
    });
    let Some(mut fw) = state else {
        return Err(String::new());
    };
    fw.has_floating_panes = window_has_floating_panes_id(w);

    let result = floating_args_parse(args, lines != pane_lines::PANE_LINES_NONE, &mut fw, lg);
    // The position of the last new pane is kept when the size is not valid, as in C.
    with_state(|st| {
        st.windows.with_mut_any(w, |win| {
            win.last_new_pane_x = fw.last_new_pane_x;
            win.last_new_pane_y = fw.last_new_pane_y;
        })
    });
    result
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

/// Put a floating cell back into the tiled layout (see `LayoutTree::insert_cell_tile`). The
/// window grows if the panes or their separate borders need the room.
pub fn layout_insert_tile(w: WindowId, lc: LayoutCellId) {
    assert_no_scope("layout_insert_tile");
    let Some(env) = layout_window_env(w) else {
        return;
    };
    let grew = with_state(|st| {
        st.windows.with_mut_any(w, |win| {
            let size = (win.sx, win.sy);
            win.layout
                .insert_cell_tile(lc, &env, size, &|wp| pane_scrollbar_size(Some(wp)))
        })
    }) == Some(true);

    let root = if env.separate {
        layout_fit(w).0
    } else if grew {
        layout_root(w)
    } else {
        return;
    };
    if let Some(g) = root.and_then(|root| layout_cell_geometry(w, root))
        && let Some((sx, sy)) = with_state(|st| st.windows.with_any(w, |win| (win.sx, win.sy)))
        && (g.sx > sx || g.sy > sy)
    {
        window_resize_id(w, g.sx, g.sy, -1, -1);
    }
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
        let env = LayoutEnv {
            status: pane_status::PANE_STATUS_OFF,
            sb_always: false,
            sb_width: 0,
            sb_pad: 0,
            pane_sb: Vec::new(),
            separate: false,
        };
        tree.split_sizes(id, size, before, type_, &env)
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
