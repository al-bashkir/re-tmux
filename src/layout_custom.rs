// Copyright (c) 2010 Nicholas Marriott <nicholas.marriott@gmail.com>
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
//! Layouts as strings: the dump of the layout of a window, and the parse of a string into a new
//! layout. The cells are found by their ID in the layout tree of the window; what the code needs
//! from the panes is read outside of the tree scope.

use std::cmp::Reverse;

use crate::*;

/// The type of a C `char`: the checksum adds a byte as one, and a byte above 127 is negative where
/// `char` is signed.
#[expect(
    clippy::disallowed_types,
    reason = "the checksum is made with the char of the platform"
)]
type CChar = std::ffi::c_char;

// Layouts can be represented as strings in a JSON format (version 2, see layout_json.rs). The
// version 1 format will be removed in the future and should no longer be used.

/// Maximum nesting depth for version 1 layouts.
const LAYOUT_V1_MAX_DEPTH: u32 = 1000;

/// A pane cell of a layout that is parsed, with what the layout says about its pane.
struct LayoutCctx {
    lc: LayoutCellId,
    leaf: LayoutJsonLeaf,
}

/// Layout parse context: a layout that is parsed and checked, but not yet the layout of the
/// window.
pub struct LayoutParseCtx {
    version: i64,
    root: Option<LayoutCellId>,
    /// The pane cells (version 2 only).
    cctxs: Vec<LayoutCctx>,
}

impl LayoutParseCtx {
    fn new() -> Self {
        LayoutParseCtx {
            version: -1,
            root: None,
            cctxs: Vec::new(),
        }
    }

    /// Remove a cell from the cells. Does not preserve ordering.
    fn remove_cctx(&mut self, lc: LayoutCellId) -> bool {
        match self.cctxs.iter().position(|cctx| cctx.lc == lc) {
            Some(i) => {
                self.cctxs.swap_remove(i);
                true
            }
            None => false,
        }
    }

    /// Free what is left of the layout.
    fn free(&mut self, w: WindowId) {
        if let Some(root) = self.root.take() {
            layout_free_cell_id(w, root, false);
        }
        self.cctxs.clear();
    }
}

/// Find the bottom-right cell.
fn layout_find_bottomright(t: &LayoutTree, mut lc: LayoutCellId) -> LayoutCellId {
    while let Some(cell) = t.get(lc) {
        if cell.type_ == layout_type::LAYOUT_WINDOWPANE {
            break;
        }
        match cell.cells.last() {
            Some(last) => lc = last.id,
            None => break,
        }
    }
    lc
}

/// Calculate layout checksum.
pub fn layout_checksum(layout: &[u8]) -> u16 {
    let mut csum = 0u16;
    for &c in layout {
        csum = (csum >> 1) + ((csum & 1) << 15);
        csum = csum.wrapping_add(c as CChar as u16); // u_short wrap is intended
    }
    csum
}

/// Dump layout as a string. None if there is nothing to dump or the layout cannot be written in
/// the JSON format; the version 1 format gives "0000," then (an empty string makes old iTerm2
/// versions crash).
///
/// The layout is the whole layout of the window, with the cells that a zoom saved (`visible`
/// false), or the layout that is drawn now (`visible` true).
pub fn layout_dump(w: WindowId, visible: bool, flags: i32) -> Option<String> {
    assert_no_scope("layout_dump");
    let lcroot = read_tree(w, |t| {
        if visible || t.saved_root().is_none() {
            t.root()
        } else {
            t.saved_root()
        }
    })?;

    let old_format = flags & LAYOUT_CUSTOM_OLD_FORMAT != 0;
    let dumped = match lcroot {
        None => None,
        Some(root) if old_format => layout_append_v1_root(w, root)
            .map(|layout| format!("{:04x},{layout}", layout_checksum(layout.as_bytes()))),
        Some(root) => layout_json_cell(w, root).and_then(|cell| layout_json_dump(&cell)),
    };
    if dumped.is_none() && old_format {
        return Some("0000,".to_string());
    }
    dumped
}

/// The z-index of a floating pane cell in the layout that is dumped: the number of floating cells
/// in front of it in the same layout (the saved one when the window is zoomed).
fn layout_cell_zindex(w: WindowId, wp: PaneId, lc: LayoutCellId) -> u32 {
    // In the saved layout, the zoomed pane that floats there is not in its place of the Z order:
    // it is behind the floating panes that will be in front of it after an unzoom.
    let zoomed = (layout_pane_saved_cell(wp).map(|c| c.1) == Some(lc))
        .then(|| window_zoomed_pane_id(w))
        .flatten()
        .filter(|&wz| {
            layout_pane_saved_cell(wz)
                .and_then(|(w, lc)| layout_cell_flags(w, lc))
                .is_some_and(|f| f & LAYOUT_CELL_FLOATING != 0)
        })
        .map(|wz| (wz, window_pane_zindex_class_id(w, wz)));
    // Will a floating pane be in front of the zoomed pane?
    let active = window_active_id(w);
    let above_zoom = |other: PaneId, (wz, zoom_class): (PaneId, ZindexClass)| {
        let class = window_pane_zindex_class_id(w, other);
        if class != zoom_class {
            class < zoom_class
        } else {
            active != Some(wz)
        }
    };
    let above: Vec<PaneId> = zoomed.map_or_else(Vec::new, |z| {
        window_pane_ids_of(w, PaneList::ZIndex)
            .into_iter()
            .filter(|&p| above_zoom(p, z))
            .collect()
    });

    with_state(|st| {
        st.windows.with_any(w, |win| {
            let floating = |cell: Option<LayoutCellId>| {
                cell.and_then(|c| win.layout.get(c))
                    .is_some_and(|c| c.flags & LAYOUT_CELL_FLOATING != 0)
            };
            let cell_of = |id: PaneId, saved: bool| {
                st.panes
                    .with_any(id, |p| {
                        if saved {
                            p.saved_layout_cell
                        } else {
                            p.layout_cell
                        }
                    })
                    .flatten()
            };
            let saved = cell_of(wp, true) == Some(lc);
            let mut i = 0;

            let wz = zoomed.map(|z| z.0);
            for item in &win.z_index {
                if Some(item.id) == wz {
                    continue;
                }
                if item.id == wp {
                    break;
                }
                if floating(cell_of(item.id, saved)) && (Some(wp) != wz || above.contains(&item.id))
                {
                    i += 1;
                }
            }
            if wz.is_some() && Some(wp) != wz && !above.contains(&wp) {
                i += 1;
            }
            i
        })
    })
    .unwrap_or(0)
}

/// A cell and the cells below it, as they are in the tree.
struct Shape {
    cell: LayoutCellId,
    type_: layout_type,
    flags: i32,
    g: layout_geometry,
    wp: Option<PaneId>,
    /// The saved tiled geometry, if the cell has a parent and saved one.
    saved: Option<LayoutJsonSaved>,
    /// The generation of a node with a child that saved its geometry.
    generation: Option<u32>,
    children: Vec<Shape>,
}

/// Copy the cell and the cells below it.
fn layout_shape(t: &LayoutTree, id: LayoutCellId) -> Option<Shape> {
    let lc = t.get(id)?;
    let mut children = Vec::new();
    for item in &lc.cells {
        children.push(layout_shape(t, item.id)?);
    }
    let child_saved = lc
        .cells
        .iter()
        .any(|item| t.get(item.id).is_some_and(|c| c.saved.g.sx != u32::MAX));
    let saved = (lc.saved.g.sx != u32::MAX && lc.parent.is_some()).then_some(LayoutJsonSaved {
        sx: lc.saved.g.sx,
        sy: lc.saved.g.sy,
        xoff: lc.saved.g.xoff,
        yoff: lc.saved.g.yoff,
        generation: lc.saved.generation,
        previous: lc.saved.previous,
    });
    Some(Shape {
        cell: id,
        type_: lc.type_,
        flags: lc.flags,
        g: lc.g,
        wp: lc.wp,
        saved,
        generation: child_saved.then_some(lc.generation),
        children,
    })
}

/// Make the values for a cell in the JSON (version 2) format, with the cells below it.
fn layout_json_cell(w: WindowId, root: LayoutCellId) -> Option<LayoutJsonCell> {
    let shape = read_tree(w, |t| layout_shape(t, root)).flatten()?;
    layout_json_shape(w, &shape)
}

fn layout_json_shape(w: WindowId, shape: &Shape) -> Option<LayoutJsonCell> {
    let mut cell = LayoutJsonCell {
        type_: shape.type_,
        // A cell with no size is written with the smallest one, so that the string can be read.
        sx: if shape.g.sx == 0 {
            PANE_MINIMUM
        } else {
            shape.g.sx
        },
        sy: if shape.g.sy == 0 {
            PANE_MINIMUM
        } else {
            shape.g.sy
        },
        xoff: shape.g.xoff,
        yoff: shape.g.yoff,
        saved: shape.saved,
        generation: shape.generation,
        leaf: None,
        children: Vec::new(),
    };
    if shape.type_ == layout_type::LAYOUT_WINDOWPANE {
        let wp = shape.wp?;

        let active =
            with_state(|st| st.windows.with_any(w, |win| win.active_id)).flatten() == Some(wp);
        let (i, found) = window_pane_last_index_id(wp);
        let last = (!active && found).then_some(i);
        let (index, found) = window_pane_index_id(wp);
        if !found {
            return None;
        }
        let zindex = (shape.flags & LAYOUT_CELL_FLOATING != 0)
            .then(|| layout_cell_zindex(w, wp, shape.cell));
        cell.leaf = Some(LayoutJsonLeaf {
            id: Some(wp.0),
            active,
            last,
            index,
            zindex,
        });
    } else {
        for child in &shape.children {
            cell.children.push(layout_json_shape(w, child)?);
        }
    }
    Some(cell)
}

/// A cell of the layout that is written in the version 1 format.
struct V1Cell {
    type_: layout_type,
    flags: i32,
    g: layout_geometry,
    wp: Option<PaneId>,
    children: Vec<V1Cell>,
}

/// Copy the tiled part of a layout. Only what is needed to write a version 1 layout string is
/// filled in. A node with one cell left is the cell, and a node with none is gone.
fn layout_custom_copy_layout(t: &LayoutTree, id: LayoutCellId) -> Option<V1Cell> {
    let lc = t.get(id)?;
    if lc.type_ == layout_type::LAYOUT_WINDOWPANE && lc.flags & LAYOUT_CELL_FLOATING != 0 {
        return None;
    }

    let mut cell = V1Cell {
        type_: lc.type_,
        flags: lc.flags,
        g: lc.g,
        wp: if lc.type_ == layout_type::LAYOUT_WINDOWPANE {
            lc.wp
        } else {
            None
        },
        children: Vec::new(),
    };
    if lc.type_ != layout_type::LAYOUT_WINDOWPANE {
        for item in &lc.cells {
            cell.children.extend(layout_custom_copy_layout(t, item.id));
        }
        if cell.children.len() <= 1 {
            return cell.children.pop();
        }
    }
    Some(cell)
}

/// Create a compatibility layout for writing a version 1 layout string.
fn layout_custom_create_compat(t: &LayoutTree, lcroot: LayoutCellId) -> Option<V1Cell> {
    let mut compat = layout_custom_copy_layout(t, lcroot)?;
    if compat.type_ == layout_type::LAYOUT_WINDOWPANE && compat.flags & LAYOUT_CELL_FLOATING == 0 {
        compat.g.xoff = 0;
        compat.g.yoff = 0;
    }
    Some(compat)
}

/// Write a cell and the cells below it in the version 1 format.
fn layout_append_v1(lc: &V1Cell, out: &mut String) {
    if let Some(wp) = lc.wp {
        out.push_str(&format!(
            "{}x{},{},{},{}",
            lc.g.sx, lc.g.sy, lc.g.xoff, lc.g.yoff, wp.0
        ));
    } else {
        out.push_str(&format!(
            "{}x{},{},{}",
            lc.g.sx, lc.g.sy, lc.g.xoff, lc.g.yoff
        ));
    }

    let brackets = match lc.type_ {
        layout_type::LAYOUT_LEFTRIGHT => ['{', '}'],
        layout_type::LAYOUT_TOPBOTTOM => ['[', ']'],
        layout_type::LAYOUT_WINDOWPANE => return,
    };
    out.push(brackets[0]);
    for lcchild in &lc.children {
        layout_append_v1(lcchild, out);
        out.push(',');
    }
    out.pop(); // removing the trailing comma
    out.push(brackets[1]);
}

/// Write a layout in the version 1 format.
fn layout_append_v1_root(w: WindowId, lcroot: LayoutCellId) -> Option<String> {
    read_tree(w, |t| {
        if !t.takes_part(lcroot) {
            return None;
        }
        let compat = layout_custom_create_compat(t, lcroot)?;
        let mut out = String::new();
        layout_append_v1(&compat, &mut out);
        Some(out)
    })
    .flatten()
}

/// Check layout sizes fit.
fn layout_check(t: &LayoutTree, lc: LayoutCellId) -> bool {
    let Some(cell) = t.get(lc) else {
        return true;
    };
    let mut n = 0u32;

    match cell.type_ {
        layout_type::LAYOUT_WINDOWPANE => (),
        layout_type::LAYOUT_LEFTRIGHT => {
            for item in &cell.cells {
                let Some(child) = t.get(item.id).filter(|_| t.takes_part(item.id)) else {
                    continue;
                };
                if child.g.sy != cell.g.sy {
                    return false;
                }
                if !layout_check(t, item.id) {
                    return false;
                }
                n = n.wrapping_add(child.g.sx.wrapping_add(1));
            }
            if n != 0 && n.wrapping_sub(1) != cell.g.sx {
                return false;
            }
        }
        layout_type::LAYOUT_TOPBOTTOM => {
            for item in &cell.cells {
                let Some(child) = t.get(item.id).filter(|_| t.takes_part(item.id)) else {
                    continue;
                };
                if child.g.sx != cell.g.sx {
                    return false;
                }
                if !layout_check(t, item.id) {
                    return false;
                }
                n = n.wrapping_add(child.g.sy.wrapping_add(1));
            }
            if n != 0 && n.wrapping_sub(1) != cell.g.sy {
                return false;
            }
        }
    }
    true
}

/// Parse and check a layout string. Nothing of the window changes; `layout_apply` must take the
/// result. The error is the cause text.
pub fn layout_parse(w: WindowId, input: &[u8]) -> Result<LayoutParseCtx, String> {
    assert_no_scope("layout_parse");
    if read_tree(w, |_| ()).is_none() {
        return Err("no such window".to_string());
    }

    let mut pctx = LayoutParseCtx::new();
    match layout_parse_check(w, input, &mut pctx) {
        Ok(()) => Ok(pctx),
        Err(cause) => {
            pctx.free(w);
            Err(cause)
        }
    }
}

/// The steps of `layout_parse`. The error is the cause text.
fn layout_parse_check(w: WindowId, input: &[u8], pctx: &mut LayoutParseCtx) -> Result<(), String> {
    const FUNC: &str = "layout_parse";

    // Build the layout.
    layout_construct(w, input, pctx)?;
    let with_floating = pctx.version > 1;

    // Check this window will fit into the layout. A string without floating panes is for the
    // layout that a zoom saved.
    let saved_root = read_tree(w, LayoutTree::saved_root).flatten();
    let npanes = match saved_root {
        Some(root) if !with_floating => read_tree(w, |t| t.count_cells(root, false)).unwrap_or(0),
        _ => window_count_panes_id(w, with_floating),
    };
    if npanes == 0 {
        return Err(format!("window @{} has no panes", w.0));
    }
    let env = layout_window_env(w).ok_or_else(|| "no such window".to_string())?;
    with_tree(w, |t| {
        loop {
            let Some(root) = pctx.root else {
                return Err("layout has no cells".to_string());
            };
            let ncells = t.count_cells(root, with_floating);
            if npanes > ncells {
                return Err(format!("have {npanes} panes but need {ncells}"));
            }
            if npanes == ncells {
                break;
            }

            // Fewer panes than cells, close the bottom right until none remain.
            let lcchild = layout_find_bottomright(t, root);
            if pctx.version > 1 && !pctx.remove_cctx(lcchild) {
                return Err("empty/missing layout parse context".to_string());
            }
            // The cells are new, so no pane is freed with them.
            t.destroy_cell(lcchild, &mut pctx.root, &env, &mut Vec::new());
        }
        Ok(())
    })
    .unwrap_or_else(|| Err("no such window".to_string()))?;

    let lc = pctx.root.ok_or("invalid layout")?;

    // It appears older versions of tmux were able to generate layouts with an incorrect top cell
    // size - if it is larger than the top child then correct that (if this is still wrong the
    // check code will catch it).
    with_tree(w, |t| {
        let mut sx = 0u32;
        let mut sy = 0u32;
        let cell = t.get(lc).ok_or("invalid layout")?;
        let (type_, g) = (cell.type_, cell.g);
        let children: Vec<LayoutCellId> = cell.cells.iter().map(|i| i.id).collect();
        for child in children.iter().filter(|&&c| t.takes_part(c)) {
            let Some(child) = t.get(*child) else {
                continue;
            };
            match type_ {
                layout_type::LAYOUT_WINDOWPANE => (),
                layout_type::LAYOUT_LEFTRIGHT => {
                    sy = child.g.sy.wrapping_add(1);
                    sx = sx.wrapping_add(child.g.sx.wrapping_add(1));
                }
                layout_type::LAYOUT_TOPBOTTOM => {
                    sx = child.g.sx.wrapping_add(1);
                    sy = sy.wrapping_add(child.g.sy.wrapping_add(1));
                }
            }
        }
        if type_ != layout_type::LAYOUT_WINDOWPANE
            && sx != 0
            && sy != 0
            && (g.sx != sx || g.sy != sy)
        {
            t.print(lc, &FUNC, 0);
            if let Some(cell) = t.get_mut(lc) {
                cell.g.sx = sx.wrapping_sub(1);
                cell.g.sy = sy.wrapping_sub(1);
            }
        }

        // Check the new layout.
        if !layout_check(t, lc) {
            return Err("size mismatch after applying layout".to_string());
        }
        Ok(())
    })
    .unwrap_or_else(|| Err("no such window".to_string()))
}

/// Make a layout that `layout_parse` gave the layout of the window.
pub fn layout_apply(w: WindowId, mut pctx: LayoutParseCtx) {
    assert_no_scope("layout_apply");
    const FUNC: &str = "layout_parse";

    let Some(lc) = pctx.root.take() else {
        return;
    };

    // Preserve floating panes for version 1.
    if pctx.version == 1 {
        let panes = layout_window_panes(w);
        with_tree(w, |t| {
            for &(_, cell) in &panes {
                let Some(lcchild) = cell else {
                    continue;
                };
                if !layout_cell_is_floating(t, lcchild) {
                    continue;
                }
                if let Some(parent) = t.get(lcchild).and_then(|c| c.parent) {
                    t.remove_from(parent, lcchild);
                }
                t.set_parent(lcchild, None);
                t.forget_saved(lcchild);
            }
        });
    }

    // Destroy the old layout and swap to the new.
    if let Some(old) = read_tree(w, LayoutTree::root).flatten() {
        layout_free_cell_id(w, old, false);
    }
    with_tree(w, |t| t.set_root(Some(lc)));

    // Assign the panes into the cells.
    layout_assign(w, &mut pctx);

    // Update pane attributes.
    layout_fit(w);
    // Resize the window to the layout size (with separate borders the layout can have grown).
    if read_tree(w, |t| t.takes_part(lc)) == Some(true)
        && let Some(g) = layout_cell_geometry(w, lc)
    {
        layout_resize_window(w, g.sx, g.sy);
    }
    layout_fix_offsets(w);
    layout_fix_panes(w, None);
    if pctx.version > 1 {
        layout_parse_apply_ctx(w, &mut pctx);
        redraw_invalidate_scene_id(w);
    }
    recalculate_sizes();
    read_tree(w, |t| t.print(lc, &FUNC, 0));

    // Backwards compatibility.
    if pctx.version == 1 {
        events_fire_window("window-layout-changed", w);
    }

    pctx.free(w);
}

/// Is the cell floating?
fn layout_cell_is_floating(t: &LayoutTree, lc: LayoutCellId) -> bool {
    t.get(lc)
        .is_some_and(|c| c.flags & LAYOUT_CELL_FLOATING != 0)
}

/// Assign panes into cells from the cell contexts.
fn layout_assign_from_ctx(w: WindowId, pctx: &mut LayoutParseCtx) {
    pctx.cctxs.sort_by_key(|cctx| cctx.leaf.index);

    for (cctx, (wp, _)) in pctx.cctxs.iter().zip(layout_window_panes(w)) {
        layout_set_leaf(w, cctx.lc, wp);
    }
}

/// The leaf cells below a cell, in order.
fn layout_leaves(t: &LayoutTree, lc: LayoutCellId, out: &mut Vec<LayoutCellId>) {
    let Some(cell) = t.get(lc) else {
        return;
    };
    match cell.type_ {
        layout_type::LAYOUT_WINDOWPANE => out.push(lc),
        layout_type::LAYOUT_LEFTRIGHT | layout_type::LAYOUT_TOPBOTTOM => {
            for item in &cell.cells {
                layout_leaves(t, item.id, out);
            }
        }
    }
}

/// Assign panes into cells when there are no cell contexts. This will be removed when the non-JSON
/// format is deprecated.
fn layout_assign_fallback(w: WindowId) {
    let Some(mut lcroot) = read_tree(w, LayoutTree::root).flatten() else {
        return;
    };

    // Assign tiled cells to available panes. Panes that already have a cell are floating and are
    // skipped over.
    let leaves = read_tree(w, |t| {
        let mut leaves = Vec::new();
        layout_leaves(t, lcroot, &mut leaves);
        leaves
    })
    .unwrap_or_default();
    let free_panes = layout_window_panes(w)
        .into_iter()
        .filter(|p| p.1.is_none())
        .map(|p| p.0);
    for (lc, wp) in leaves.into_iter().zip(free_panes) {
        layout_set_leaf(w, lc, wp);
    }

    let panes = layout_window_panes(w);
    with_tree(w, |t| {
        if panes.len() > 1
            && t.get(lcroot)
                .is_some_and(|c| c.type_ == layout_type::LAYOUT_WINDOWPANE)
        {
            lcroot = t.replace_with_node(lcroot, layout_type::LAYOUT_TOPBOTTOM);
        }

        for &(_, cell) in &panes {
            if let Some(lc) = cell
                && layout_cell_is_floating(t, lc)
            {
                t.set_parent(lc, Some(lcroot));
                t.insert_tail(lcroot, lc);
            }
        }
    });
}

/// Assign panes into cells. Number of cells must match the number of panes.
fn layout_assign(w: WindowId, pctx: &mut LayoutParseCtx) {
    if !pctx.cctxs.is_empty() {
        layout_assign_from_ctx(w, pctx);
    } else {
        layout_assign_fallback(w);
    }
}

/// The digits at the start of `s`.
fn digits(s: &[u8]) -> usize {
    s.iter().take_while(|b| b.is_ascii_digit()).count()
}

/// The value of the digits at the start of `s`, at most 5 of them, as `%5u` reads them.
fn number5(s: &[u8]) -> u32 {
    s.iter()
        .take(5)
        .take_while(|b| b.is_ascii_digit())
        .fold(0, |n, d| n * 10 + u32::from(d - b'0'))
}

/// The size, the offsets and the length of the cell at the start of a layout string in the version
/// 1 format: "SXxSY,XOFF,YOFF" with an optional ",PANE" after it that is not the start of the
/// next cell. What C reads with `sscanf("%5ux%5u,%5d,%5d")` and a walk over the digits: the
/// numbers must be digits only, the first three of at most 5 digits, and the last one is the value
/// of its first 5 digits.
fn layout_parse_cell(s: &[u8]) -> Option<(layout_geometry, usize)> {
    let n1 = digits(s);
    if n1 == 0 || n1 > 5 || s.get(n1) != Some(&b'x') {
        return None;
    }
    let p2 = n1 + 1;
    let n2 = digits(&s[p2..]);
    if n2 == 0 || n2 > 5 || s.get(p2 + n2) != Some(&b',') {
        return None;
    }
    let p3 = p2 + n2 + 1;
    let n3 = digits(&s[p3..]);
    if n3 == 0 || n3 > 5 || s.get(p3 + n3) != Some(&b',') {
        return None;
    }
    let p4 = p3 + n3 + 1;
    let n4 = digits(&s[p4..]);
    if n4 == 0 {
        return None;
    }

    let (sx, sy) = (number5(s), number5(&s[p2..]));
    let (xoff, yoff) = (number5(&s[p3..]), number5(&s[p4..]));
    if !(PANE_MINIMUM..=PANE_MAXIMUM).contains(&sx)
        || !(PANE_MINIMUM..=PANE_MAXIMUM).contains(&sy)
        || xoff > WINDOW_MAXIMUM
        || yoff > WINDOW_MAXIMUM
    {
        return None;
    }

    let mut end = p4 + n4;
    if s.get(end) == Some(&b',') {
        let after = end + 1 + digits(&s[end + 1..]);
        // A size after the comma: the comma is not for a pane.
        if s.get(after) != Some(&b'x') {
            end = after;
        }
    }
    let g = layout_geometry {
        sx,
        sy,
        xoff: xoff as i32,
        yoff: yoff as i32,
    };
    Some((g, end))
}

/// The byte at the start of a layout string (0 at the end).
fn peek(layout: &[u8]) -> u8 {
    layout.first().copied().unwrap_or(0)
}

/// Construct one cell from the start of a layout string in the version 1 format, or return
/// none if there is none.
fn layout_construct_cell(
    t: &mut LayoutTree,
    lcparent: Option<LayoutCellId>,
    layout: &mut &[u8],
) -> Option<LayoutCellId> {
    let (g, used) = layout_parse_cell(layout)?;
    *layout = &layout[used..];

    let lc = t.create(lcparent);
    if let Some(c) = t.get_mut(lc) {
        c.g = g;
    }
    Some(lc)
}

/// Given a character string layout in the version 1 format, recursively construct cells.
/// Return the cell, which is a pane cell with no children or a node cell with children, or none on
/// error (the cells made are freed).
fn layout_construct_v1(
    t: &mut LayoutTree,
    lcparent: Option<LayoutCellId>,
    layout: &mut &[u8],
    depth: u32,
) -> Option<LayoutCellId> {
    if depth > LAYOUT_V1_MAX_DEPTH {
        return None;
    }

    let lc = layout_construct_cell(t, lcparent, layout)?;

    let type_ = match peek(layout) {
        b',' | b'}' | b']' | 0 => return Some(lc),
        b'{' => layout_type::LAYOUT_LEFTRIGHT,
        b'[' => layout_type::LAYOUT_TOPBOTTOM,
        _ => {
            t.free_cell(lc, false, &mut Vec::new());
            return None;
        }
    };
    if let Some(cell) = t.get_mut(lc) {
        cell.type_ = type_;
    }

    if layout_construct_children(t, lc, type_, layout, depth) {
        *layout = &layout[1..];
        Some(lc)
    } else {
        t.free_cell(lc, false, &mut Vec::new());
        None
    }
}

/// Construct the cells of a node, up to the closing bracket (not read). False on error.
fn layout_construct_children(
    t: &mut LayoutTree,
    lc: LayoutCellId,
    type_: layout_type,
    layout: &mut &[u8],
    depth: u32,
) -> bool {
    loop {
        *layout = &layout[1..];
        let Some(lcchild) = layout_construct_v1(t, Some(lc), layout, depth + 1) else {
            return false;
        };
        t.insert_tail(lc, lcchild);
        if peek(layout) != b',' {
            break;
        }
    }

    match type_ {
        layout_type::LAYOUT_LEFTRIGHT => peek(layout) == b'}',
        layout_type::LAYOUT_TOPBOTTOM => peek(layout) == b']',
        layout_type::LAYOUT_WINDOWPANE => false,
    }
}

/// Make the layout cells of a JSON layout, and the cell contexts of the pane cells.
fn layout_construct_json(
    t: &mut LayoutTree,
    cell: &LayoutJsonCell,
    lcparent: Option<LayoutCellId>,
    cctxs: &mut Vec<LayoutCctx>,
) -> LayoutCellId {
    let lc = t.create(lcparent);

    if let Some(c) = t.get_mut(lc) {
        c.type_ = cell.type_;
        c.g = layout_geometry {
            sx: cell.sx,
            sy: cell.sy,
            xoff: cell.xoff,
            yoff: cell.yoff,
        };
        c.generation = cell.generation.unwrap_or(0);
        if let Some(s) = cell.saved {
            c.saved = layout_saved {
                g: layout_geometry {
                    sx: s.sx,
                    sy: s.sy,
                    xoff: s.xoff,
                    yoff: s.yoff,
                },
                generation: s.generation,
                previous: s.previous,
            };
        }
    }
    if let Some(leaf) = cell.leaf {
        if leaf.zindex.is_some()
            && let Some(c) = t.get_mut(lc)
        {
            c.flags |= LAYOUT_CELL_FLOATING;
        }
        cctxs.push(LayoutCctx { lc, leaf });
    }
    for child in &cell.children {
        let lcchild = layout_construct_json(t, child, Some(lc), cctxs);
        t.insert_tail(lc, lcchild);
    }
    lc
}

/// The checksum and the length of the header of a layout string in the version 1 format
/// ("XXXX,"), as `sscanf("%hx,%n")` reads it: the length must be 5. The number can have a sign
/// and the prefix 0x, and then it has fewer digits.
fn layout_parse_header(s: &[u8]) -> Option<(u16, usize)> {
    let mut i = 0;
    let negative = s.first() == Some(&b'-');
    if matches!(s.first(), Some(b'+' | b'-')) {
        i = 1;
    }
    if s.get(i) == Some(&b'0')
        && matches!(s.get(i + 1), Some(b'x' | b'X'))
        && s.get(i + 2).is_some_and(u8::is_ascii_hexdigit)
    {
        i += 2;
    }
    let start = i;
    while s.get(i).is_some_and(u8::is_ascii_hexdigit) {
        i += 1;
    }
    if i == start || i != 4 || s.get(i) != Some(&b',') {
        return None;
    }

    let value = s[start..i].iter().fold(0u32, |n, d| {
        n * 16 + char::from(*d).to_digit(16).unwrap_or(0)
    });
    let value = if negative {
        0u32.wrapping_sub(value)
    } else {
        value
    };
    Some((value as u16, 5))
}

/// Construct a layout root from a formatted string.
fn layout_construct(w: WindowId, input: &[u8], pctx: &mut LayoutParseCtx) -> Result<(), String> {
    // The C `isspace`.
    let skip = input
        .iter()
        .take_while(|b| matches!(**b, b' ' | b'\t' | b'\n' | 0x0b | 0x0c | b'\r'))
        .count();
    let mut input = &input[skip..];

    if peek(input) != b'{' {
        // Sniffing version.
        let Some((csum, n)) = layout_parse_header(input) else {
            return Err("malformed layout header".to_string());
        };
        input = &input[n..];
        if csum != layout_checksum(input) {
            return Err("invalid layout checksum".to_string());
        }
        pctx.root = with_tree(w, |t| layout_construct_v1(t, None, &mut input, 0)).flatten();
        if pctx.root.is_none() {
            return Err("invalid layout".to_string());
        }
        if !input.is_empty() {
            return Err("trailing data".to_string());
        }
        pctx.version = 1;
    } else {
        let root = layout_json_parse(input)?;
        pctx.version = 2;
        pctx.root = with_tree(w, |t| {
            layout_construct_json(t, &root, None, &mut pctx.cctxs)
        });
    }

    Ok(())
}

/// The pane of a cell.
fn layout_cell_pane_id(w: WindowId, lc: LayoutCellId) -> Option<PaneId> {
    read_tree(w, |t| t.get(lc).and_then(|c| c.wp)).flatten()
}

/// Apply the remaining context to the layout.
fn layout_parse_apply_ctx(w: WindowId, pctx: &mut LayoutParseCtx) {
    // Apply z-indexes.
    for wp in window_pane_ids_of(w, PaneList::ZIndex) {
        if layout_pane_is_floating(wp) {
            pane_list_remove(w, PaneList::ZIndex, wp);
        }
    }

    pctx.cctxs.sort_by_key(|cctx| cctx.leaf.zindex_key());

    for cctx in &pctx.cctxs {
        if let Some(wp) = layout_cell_pane_id(w, cctx.lc)
            && layout_pane_is_floating(wp)
        {
            pane_list_insert(w, PaneList::ZIndex, PaneListPos::Head, wp);
        }
    }
    window_fix_pane_zindex_id(w);

    // Set the active pane.
    if let Some(cctx) = pctx.cctxs.iter().find(|cctx| cctx.leaf.active)
        && let Some(wp) = layout_cell_pane_id(w, cctx.lc)
    {
        window_set_active_pane_id(w, wp, true);
    }

    // Apply last panes.
    while let Some(wp) = window_pane_ids_of(w, PaneList::LastPanes).first().copied() {
        window_pane_stack_remove_id(w, wp);
    }

    pctx.cctxs.sort_by_key(|cctx| Reverse(cctx.leaf.last));

    // The active pane has no last index.
    for cctx in pctx.cctxs.iter().filter(|cctx| cctx.leaf.last.is_some()) {
        if let Some(wp) = layout_cell_pane_id(w, cctx.lc) {
            window_pane_stack_push_id(w, wp);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn checksum_of_a_layout_body() {
        assert_eq!(layout_checksum(b"80x24,0,0,0"), 0xb25d);
        assert_eq!(layout_checksum(b""), 0);
        assert_eq!(layout_checksum(b"a"), 0x61);
        // The rotation: bit 0 goes to bit 15.
        assert_eq!(layout_checksum(b"aa"), 0x8000 + 0x30 + 0x61);
    }

    #[test]
    fn checksum_adds_a_byte_as_a_c_char() {
        // 0xc3 0xa9: the sum is of a signed char where char is signed.
        let expected = if CChar::MIN < 0 { 0xff8a } else { 0x810a };
        assert_eq!(layout_checksum(b"\xc3\xa9"), expected);
    }

    #[test]
    fn the_header_is_five_bytes_as_sscanf_reads_it() {
        assert_eq!(layout_parse_header(b"b25d,80x24"), Some((0xb25d, 5)));
        assert_eq!(layout_parse_header(b"B25D,"), Some((0xb25d, 5)));
        // A prefix or a sign takes bytes from the digits.
        assert_eq!(layout_parse_header(b"0x1a,x"), Some((0x1a, 5)));
        assert_eq!(layout_parse_header(b"+abc,x"), Some((0xabc, 5)));
        assert_eq!(layout_parse_header(b"-abc,x"), Some((0xf544, 5)));
        // Too short, too long, no comma, no digit.
        assert_eq!(layout_parse_header(b"abc,"), None);
        assert_eq!(layout_parse_header(b"abcde,"), None);
        assert_eq!(layout_parse_header(b"abcd;"), None);
        assert_eq!(layout_parse_header(b"0xzz,"), None);
        assert_eq!(layout_parse_header(b""), None);
    }

    #[test]
    fn a_cell_is_digits_with_the_sizes_in_range() {
        let (g, used) = layout_parse_cell(b"80x24,0,0,3,rest").unwrap();
        assert_eq!((g.sx, g.sy, g.xoff, g.yoff, used), (80, 24, 0, 0, 11));
        // A pane number is read; the next cell is not.
        assert_eq!(layout_parse_cell(b"80x24,0,0,3}").unwrap().1, 11);
        assert_eq!(layout_parse_cell(b"80x24,0,0,40x24,0,0").unwrap().1, 9);
        assert_eq!(layout_parse_cell(b"80x24,0,0{").unwrap().1, 9);
        // The digits of the last number are the 5 first ones and the rest is skipped by the walk.
        assert_eq!(layout_parse_cell(b"80x24,0,12}").unwrap().0.yoff, 12);
        // The last number is read up to 5 digits only, as C does.
        let (g, used) = layout_parse_cell(b"80x24,0,100000").unwrap();
        assert_eq!((g.yoff, used), (10000, 14));
        // Out of range, too many digits, and a sign or a space.
        assert!(layout_parse_cell(b"0x24,0,0").is_none());
        assert!(layout_parse_cell(b"80x24,10001,0").is_none());
        assert!(layout_parse_cell(b"123456x24,0,0").is_none());
        assert!(layout_parse_cell(b"80x24,+1,0").is_none());
        assert!(layout_parse_cell(b"80x 24,0,0").is_none());
        assert!(layout_parse_cell(b"80x24,0").is_none());
    }

    /// The layout string that a v1 construct gives back (the same as `layout_append_v1`).
    fn round_trip(layout: &str) -> Option<String> {
        let mut t = LayoutTree::new();
        let mut input = layout.as_bytes();
        let root = layout_construct_v1(&mut t, None, &mut input, 0)?;
        if !input.is_empty() {
            return None;
        }
        let compat = layout_custom_create_compat(&t, root)?;
        let mut out = String::new();
        layout_append_v1(&compat, &mut out);
        Some(out)
    }

    #[test]
    fn a_v1_layout_is_built_and_written_again() {
        for layout in [
            "80x24,0,0",
            "80x24,0,0{40x24,0,0,40x24,41,0}",
            "80x24,0,0[80x12,0,0,80x11,0,13{40x11,0,13,39x11,41,13}]",
        ] {
            assert_eq!(round_trip(layout).as_deref(), Some(layout), "{layout}");
        }
        // The pane numbers are read and not kept: the panes are assigned later.
        assert_eq!(
            round_trip("80x24,0,0{40x24,0,0,1,39x24,41,0,2}").as_deref(),
            Some("80x24,0,0{40x24,0,0,39x24,41,0}")
        );
    }

    #[test]
    fn a_bad_v1_layout_is_refused_and_its_cells_are_freed() {
        for layout in [
            "80x24,0,0{40x24,0,0",
            "80x24,0,0{40x24,0,0]",
            "80x24,0,0[40x24,0,0}",
            "80x24,0,0x",
            "80x24,0,0{}",
            "",
        ] {
            let mut t = LayoutTree::new();
            let mut input = layout.as_bytes();
            let built = layout_construct_v1(&mut t, None, &mut input, 0);
            assert!(
                built.is_none() || !input.is_empty(),
                "{layout} gave {built:?}"
            );
        }
        let mut t = LayoutTree::new();
        let start = take_next_layout_cell_id().0;
        let mut input: &[u8] = b"80x24,0,0{40x24,0,0,40x24,41,0";
        assert!(layout_construct_v1(&mut t, None, &mut input, 0).is_none());
        // Nothing is left in the tree.
        assert!((start + 1..start + 10).all(|i| t.get(LayoutCellId(i)).is_none()));
    }

    #[test]
    fn the_nesting_of_a_v1_layout_is_limited() {
        let nest = |depth: usize| {
            let mut s = String::new();
            for _ in 0..depth {
                s.push_str("80x24,0,0{");
            }
            s.push_str("80x24,0,0");
            s.push_str(&"}".repeat(depth));
            s
        };
        let mut t = LayoutTree::new();
        let ok = nest(LAYOUT_V1_MAX_DEPTH as usize);
        assert!(layout_construct_v1(&mut t, None, &mut ok.as_bytes(), 0).is_some());
        let deep = nest(LAYOUT_V1_MAX_DEPTH as usize + 1);
        assert!(layout_construct_v1(&mut t, None, &mut deep.as_bytes(), 0).is_none());
    }

    #[test]
    fn the_check_needs_the_sizes_and_the_borders_to_fit() {
        let mut t = LayoutTree::new();
        let mut input: &[u8] = b"80x24,0,0{40x24,0,0,39x24,41,0}";
        let root = layout_construct_v1(&mut t, None, &mut input, 0).unwrap();
        assert!(layout_check(&t, root));
        let mut input: &[u8] = b"80x24,0,0{40x24,0,0,40x24,41,0}";
        let root = layout_construct_v1(&mut t, None, &mut input, 0).unwrap();
        assert!(!layout_check(&t, root));
        let mut input: &[u8] = b"80x24,0,0{40x23,0,0,39x24,41,0}";
        let root = layout_construct_v1(&mut t, None, &mut input, 0).unwrap();
        assert!(!layout_check(&t, root));
    }

    #[test]
    fn the_bottom_right_cell_is_the_last_leaf() {
        let mut t = LayoutTree::new();
        let mut input: &[u8] = b"80x24,0,0[80x12,0,0,80x11,0,13{40x11,0,13,39x11,41,13}]";
        let root = layout_construct_v1(&mut t, None, &mut input, 0).unwrap();
        let last = layout_find_bottomright(&t, root);
        assert_eq!(t.get(last).unwrap().g.xoff, 41);
        assert_eq!(layout_find_bottomright(&t, last), last);
    }
}
