// Copyright (c) 2009 Nicholas Marriott <nicholas.marriott@gmail.com>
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
//! The layout sets (even-horizontal, main-vertical, tiled and the others). The cells are found by
//! their ID in the layout tree of the window; the options and the redraw are read and done outside
//! of the tree scope.

use crate::layout_size::LayoutEnv;
use crate::*;

struct LayoutSet {
    name: &'static str,
    arrange: fn(WindowId),
}

const LAYOUT_SETS_LEN: usize = 7;
static LAYOUT_SETS: [LayoutSet; LAYOUT_SETS_LEN] = [
    LayoutSet {
        name: "even-horizontal",
        arrange: layout_set_even_h,
    },
    LayoutSet {
        name: "even-vertical",
        arrange: layout_set_even_v,
    },
    LayoutSet {
        name: "main-horizontal",
        arrange: layout_set_main_h,
    },
    LayoutSet {
        name: "main-horizontal-mirrored",
        arrange: layout_set_main_h_mirrored,
    },
    LayoutSet {
        name: "main-vertical",
        arrange: layout_set_main_v,
    },
    LayoutSet {
        name: "main-vertical-mirrored",
        arrange: layout_set_main_v_mirrored,
    },
    LayoutSet {
        name: "tiled",
        arrange: layout_set_tiled,
    },
];

/// The number of the layout set with this name, or of the only set that starts with it. Return -1
/// if there is none or if it is not clear which one is wanted.
pub fn layout_set_lookup(name: &[u8]) -> i32 {
    if let Some(i) = LAYOUT_SETS.iter().position(|ls| ls.name.as_bytes() == name) {
        return i as i32;
    }

    let mut matched: i32 = -1;
    for (i, ls) in LAYOUT_SETS.iter().enumerate() {
        if ls.name.as_bytes().starts_with(name) {
            if matched != -1 {
                // ambiguous
                return -1;
            }
            matched = i as i32;
        }
    }
    matched
}

/// Arrange the panes of a window in a layout set, and keep the number of the set. A window that is
/// gone gives the number only.
pub fn layout_set_select(w: WindowId, mut layout: u32) -> u32 {
    assert_no_scope("layout_set_select");
    if layout > LAYOUT_SETS_LEN as u32 - 1 {
        layout = LAYOUT_SETS_LEN as u32 - 1;
    }
    layout_set_arrange(w, layout);
    layout
}

/// Arrange the panes of a window in the layout set with the number `layout` (it is less than
/// `LAYOUT_SETS_LEN`), and keep the number in the window.
fn layout_set_arrange(w: WindowId, layout: u32) {
    if window_size(w).is_none() {
        return;
    }
    (LAYOUT_SETS[layout as usize].arrange)(w);
    with_state(|st| {
        st.windows
            .with_mut_any(w, |win| win.lastlayout = layout as i32)
    });
}

/// The number of the last layout set of a window, or none if the window is gone.
fn last_layout(w: WindowId) -> Option<i32> {
    with_state(|st| st.windows.with_any(w, |win| win.lastlayout))
}

pub fn layout_set_next(w: WindowId) -> u32 {
    assert_no_scope("layout_set_next");
    let Some(lastlayout) = last_layout(w) else {
        return 0;
    };
    let layout = if lastlayout == -1 {
        0
    } else {
        let layout = (lastlayout + 1) as u32;
        if layout > LAYOUT_SETS_LEN as u32 - 1 {
            0
        } else {
            layout
        }
    };
    layout_set_arrange(w, layout);
    layout
}

pub fn layout_set_previous(w: WindowId) -> u32 {
    assert_no_scope("layout_set_previous");
    let Some(lastlayout) = last_layout(w) else {
        return 0;
    };
    // -1 is "no layout set yet"; both it and the first set go to the last set.
    let layout = if matches!(lastlayout, -1 | 0) {
        (LAYOUT_SETS_LEN - 1) as u32
    } else {
        lastlayout as u32 - 1
    };
    layout_set_arrange(w, layout);
    layout
}

/// The size of a window, or none if it is gone.
fn window_size(w: WindowId) -> Option<(u32, u32)> {
    with_state(|st| st.windows.with_any(w, |win| (win.sx, win.sy)))
}

/// The panes of a window in order, each with its cell (if it has one).
type PaneCells = [(PaneId, Option<LayoutCellId>)];

/// Does the pane have a cell that is part of the tiled layout?
fn is_tiled(t: &LayoutTree, cell: Option<LayoutCellId>) -> bool {
    cell.is_some_and(|c| t.is_tiled(c))
}

/// The number of tiled panes of the window.
fn count_tiled(t: &LayoutTree, panes: &PaneCells) -> u32 {
    panes.iter().filter(|p| is_tiled(t, p.1)).count() as u32
}

/// The place of the first tiled pane that is at `from` or after it.
fn tiled_from(t: &LayoutTree, panes: &PaneCells, from: usize) -> Option<usize> {
    (from..panes.len()).find(|&i| is_tiled(t, panes[i].1))
}

/// Put the cells of the floating panes in the new root: they are not part of a layout set, but
/// they stay in the layout.
fn link_floating(t: &mut LayoutTree, panes: &PaneCells, root: LayoutCellId) {
    for &(_, cell) in panes {
        if let Some(lc) = cell
            && !t.is_tiled(lc)
        {
            t.insert_tail(root, lc);
            t.set_parent(lc, Some(root));
        }
    }
}

/// Free the nodes of the layout (the cells of the panes are kept), and make a new root node of the
/// size `sx` by `sy`.
fn new_root(t: &mut LayoutTree, type_: layout_type, sx: u32, sy: u32) -> LayoutCellId {
    if let Some(root) = t.root() {
        // Only the nodes are freed, so there is no pane of a freed leaf.
        t.free_cell(root, true, &mut Vec::new());
    }
    let root = t.create(None);
    t.set_root(Some(root));
    t.set_size(root, sx, sy, 0, 0);
    t.make_node(root, type_);
    root
}

/// Write the root of the layout to the log.
fn print_root(t: &LayoutTree, func: &str) {
    if let Some(root) = t.root() {
        t.print(root, &func, 1);
    }
}

/// Finish a layout set: fix the offsets and the panes, and tell the window.
fn layout_set_finish(w: WindowId, func: &str) {
    layout_fit(w);
    layout_fix_offsets(w);
    layout_fix_panes(w, None);

    let size = read_tree(w, |t| {
        print_root(t, func);
        t.root().and_then(|root| t.get(root)).map(|lc| lc.g)
    })
    .flatten();
    if let Some(g) = size {
        layout_resize_window(w, g.sx, g.sy);
    }
    events_fire_window("window-layout-changed", w);
    server_redraw_window_id(w);
}

/// The panes of the window with their cells, the size of the window and the environment of the
/// layout code, or none if the window is gone.
fn layout_set_input(w: WindowId) -> Option<SetInput> {
    let (sx, sy) = window_size(w)?;
    let env = layout_window_env(w)?;
    Some((layout_window_panes(w), sx, sy, env))
}

/// The panes of a window, its width and height, and the environment of the layout code.
type SetInput = (Vec<(PaneId, Option<LayoutCellId>)>, u32, u32, LayoutEnv);

/// Print the layout and count the tiled panes (`func` is the name in the log).
fn print_and_count(w: WindowId, panes: &PaneCells, func: &str) -> u32 {
    read_tree(w, |t| {
        print_root(t, func);
        count_tiled(t, panes)
    })
    .unwrap_or(0)
}

fn layout_set_even_h(w: WindowId) {
    layout_set_even(w, layout_type::LAYOUT_LEFTRIGHT);
}

fn layout_set_even_v(w: WindowId) {
    layout_set_even(w, layout_type::LAYOUT_TOPBOTTOM);
}

fn layout_set_even(w: WindowId, type_: layout_type) {
    const FUNC: &str = "layout_set_even";
    let Some((panes, wsx, wsy, env)) = layout_set_input(w) else {
        return;
    };

    let n = print_and_count(w, &panes, FUNC);
    if n <= 1 {
        return;
    }

    let (sx, sy);
    if type_ == layout_type::LAYOUT_LEFTRIGHT {
        sx = ((n * (PANE_MINIMUM + 1)) - 1).max(wsx);
        sy = wsy;
    } else {
        sy = ((n * (PANE_MINIMUM + 1)) - 1).max(wsy);
        sx = wsx;
    }

    with_tree(w, |t| {
        // The cells of the panes are kept: they are put in the new root.
        let root = new_root(t, type_, sx, sy);

        for &(_, cell) in &panes {
            let Some(lcchild) = cell else {
                continue;
            };
            t.insert_tail(root, lcchild);
            t.set_parent(lcchild, Some(root));
            if t.is_tiled(lcchild)
                && let Some(lc) = t.get_mut(lcchild)
            {
                lc.g.sx = wsx;
                lc.g.sy = wsy;
            }
        }

        t.spread_cell(root, &env);
    });

    layout_set_finish(w, FUNC);
}

/// The sizes of the cells of a layout with a main pane: the main pane, the cell of the other
/// panes, and each of the other panes. The other cell is first if `mirrored`, otherwise last.
struct MainSizes {
    main: (u32, u32),
    other: (u32, u32),
    other_type: layout_type,
    child: (u32, u32),
    mirrored: bool,
}

/// Put the cells of the panes in the new root `root` of a layout with a main pane (the pane at
/// `main` in `panes`) and the other panes (`n`, all tiled panes but the main one): in one cell if
/// there is one, otherwise in a node of the type `other_type`.
fn layout_set_main_cells(
    t: &mut LayoutTree,
    panes: &PaneCells,
    root: LayoutCellId,
    main: usize,
    n: u32,
    sizes: &MainSizes,
    env: &LayoutEnv,
) {
    let Some(lcmain) = panes[main].1 else {
        return;
    };
    t.set_parent(lcmain, Some(root));
    t.set_size(lcmain, sizes.main.0, sizes.main.1, 0, 0);
    t.insert_tail(root, lcmain);

    if n == 1 {
        let other = tiled_from(t, panes, main + 1).and_then(|i| panes[i].1);
        if let Some(lcother) = other {
            if sizes.mirrored {
                t.insert_head(root, lcother);
            } else {
                t.insert_tail(root, lcother);
            }
            t.set_parent(lcother, Some(root));
            t.set_size(lcother, sizes.other.0, sizes.other.1, 0, 0);
        }
        link_floating(t, panes, root);
        return;
    }

    let lcother = t.create(Some(root));
    t.set_size(lcother, sizes.other.0, sizes.other.1, 0, 0);
    t.make_node(lcother, sizes.other_type);
    if sizes.mirrored {
        t.insert_head(root, lcother);
    } else {
        t.insert_tail(root, lcother);
    }

    for (i, &(_, cell)) in panes.iter().enumerate() {
        let Some(lcchild) = cell else {
            continue;
        };
        if i == main {
            continue;
        }
        t.insert_tail(lcother, lcchild);
        t.set_parent(lcchild, Some(lcother));
        if t.is_tiled(lcchild) {
            t.set_size(lcchild, sizes.child.0, sizes.child.1, 0, 0);
        }
    }
    t.spread_cell(lcother, env);
}

/// The size of the main pane and of the other panes (as the options `main-pane-height` and
/// `other-pane-height`, or the same for the width, say) for a window of the size `total` (without
/// the border).
/// The main pane size is `default` if the option is not valid.
fn layout_set_main_sizes(
    w: WindowId,
    total: u32,
    (main_option, other_option): (&str, &str),
    default: u32,
) -> (u32, u32) {
    // Get the main pane size.
    let mut main = layout_option_percentage(w, main_option, total).unwrap_or(default);

    // Work out the other pane size.
    let mut other: u32;
    if main + PANE_MINIMUM >= total {
        if total <= PANE_MINIMUM + PANE_MINIMUM {
            main = PANE_MINIMUM;
        } else {
            main = total - PANE_MINIMUM;
        }
        other = PANE_MINIMUM;
    } else {
        other = layout_option_percentage(w, other_option, total).unwrap_or(0);
        if other == 0 || other > total || total - other < main {
            other = total - main;
        } else {
            main = total - other;
        }
    }
    (main, other)
}

fn layout_set_main_h(w: WindowId) {
    layout_set_main(w, false, false, "layout_set_main_h");
}

fn layout_set_main_h_mirrored(w: WindowId) {
    layout_set_main(w, false, true, "layout_set_main_h_mirrored");
}

fn layout_set_main_v(w: WindowId) {
    layout_set_main(w, true, false, "layout_set_main_v");
}

fn layout_set_main_v_mirrored(w: WindowId) {
    layout_set_main(w, true, true, "layout_set_main_v_mirrored");
}

/// main-horizontal (the other panes are below the main one) or, with `vertical`, main-vertical
/// (the other panes are right of the main one); and the mirrored sets, in which the other panes
/// are first.
fn layout_set_main(w: WindowId, vertical: bool, mirrored: bool, func: &str) {
    let Some((panes, wsx, wsy, env)) = layout_set_input(w) else {
        return;
    };

    let mut n = print_and_count(w, &panes, func);
    if n <= 1 {
        return;
    }
    n -= 1; // take off main pane

    // With separate borders the main cell and the other cell are larger than their panes by
    // their borders: the one at the edge of the window has two.
    let (mainb, otherb) = match (env.separate, mirrored) {
        (false, _) => (0, 0),
        (true, false) => (1, 2),
        (true, true) => (2, 1),
    };
    // The size for the two panes: without the line between them and the borders.
    let room = |total: u32| total.wrapping_sub(1).saturating_sub(mainb + otherb);

    let (root_size, root_type, sizes);
    if vertical {
        let sx = room(wsx);
        let options = ("main-pane-width", "other-pane-width");
        let (mainw, otherw) = layout_set_main_sizes(w, sx, options, 80);
        let (mainw, otherw) = (mainw + mainb, otherw + otherb);

        // Work out what height is needed.
        let sy = ((n * (PANE_MINIMUM + 1)) - 1).max(wsy);

        root_size = (mainw + otherw + 1, sy);
        root_type = layout_type::LAYOUT_LEFTRIGHT;
        sizes = MainSizes {
            main: (mainw, sy),
            other: (otherw, sy),
            other_type: layout_type::LAYOUT_TOPBOTTOM,
            child: (otherw, PANE_MINIMUM),
            mirrored,
        };
    } else {
        let sy = room(wsy);
        let options = ("main-pane-height", "other-pane-height");
        let (mainh, otherh) = layout_set_main_sizes(w, sy, options, 24);
        let (mainh, otherh) = (mainh + mainb, otherh + otherb);

        // Work out what width is needed.
        let sx = ((n * (PANE_MINIMUM + 1)) - 1).max(wsx);

        root_size = (sx, mainh + otherh + 1);
        root_type = layout_type::LAYOUT_TOPBOTTOM;
        sizes = MainSizes {
            main: (sx, mainh),
            other: (sx, otherh),
            other_type: layout_type::LAYOUT_LEFTRIGHT,
            child: (PANE_MINIMUM, otherh),
            mirrored,
        };
    }

    with_tree(w, |t| {
        let root = new_root(t, root_type, root_size.0, root_size.1);
        if let Some(main) = tiled_from(t, &panes, 0) {
            layout_set_main_cells(t, &panes, root, main, n, &sizes, &env);
        }
    });

    layout_set_finish(w, func);
}

fn layout_set_tiled(w: WindowId) {
    const FUNC: &str = "layout_set_tiled";
    let Some((panes, wsx, wsy, env)) = layout_set_input(w) else {
        return;
    };

    let n = print_and_count(w, &panes, FUNC);
    if n <= 1 {
        return;
    }

    // Get column limits from window option.
    let limit = |name| {
        with_state(|st| {
            st.windows
                .with_any(w, |win| win.options.as_ref().map(|o| o.number(name)))
        })
        .flatten()
        .unwrap_or(0) as u32
    };
    let max_columns = limit("tiled-layout-max-columns");
    let mut min_columns = limit("tiled-layout-min-columns");

    // Ensure that min-columns =< max-columns.
    if max_columns > 0 && min_columns > max_columns {
        min_columns = max_columns;
    }

    // How many rows and columns are wanted?
    let mut rows = 1;
    let mut columns = 1;
    while rows * columns < n {
        if columns >= min_columns {
            rows += 1;
        }
        if rows * columns < n && (max_columns == 0 || columns < max_columns) {
            columns += 1;
        }
    }

    // What width and height should they be? A minimum of more columns than the window has cells
    // for wraps, as the C `u_int` arithmetic does.
    let width = (wsx.wrapping_sub(columns - 1) / columns).max(PANE_MINIMUM);
    let height = (wsy.wrapping_sub(rows - 1) / rows).max(PANE_MINIMUM);

    let grid = Grid {
        n,
        rows,
        columns,
        width,
        height,
        window: (wsx, wsy),
        root: (
            width
                .wrapping_add(1)
                .wrapping_mul(columns)
                .wrapping_sub(1)
                .max(wsx),
            height
                .wrapping_add(1)
                .wrapping_mul(rows)
                .wrapping_sub(1)
                .max(wsy),
        ),
    };
    with_tree(w, |t| layout_set_grid(t, &panes, &grid, &env));

    layout_set_finish(w, FUNC);
}

/// The grid of the tiled layout set: `n` panes in `rows` rows of `columns` cells of the size
/// `width` by `height`, for a window of the size `window`, in a root of the size `root`.
struct Grid {
    n: u32,
    rows: u32,
    columns: u32,
    width: u32,
    height: u32,
    window: (u32, u32),
    root: (u32, u32),
}

/// Make the grid of the tiled cells in a new root.
fn layout_set_grid(t: &mut LayoutTree, panes: &PaneCells, grid: &Grid, env: &LayoutEnv) {
    let Grid {
        n,
        rows,
        columns,
        width,
        height,
        window: (wsx, wsy),
        root: (sx, sy),
    } = *grid;
    let root = new_root(t, layout_type::LAYOUT_TOPBOTTOM, sx, sy);

    // Create a grid of the tiled cells.
    let mut cur = tiled_from(t, panes, 0);
    for j in 0..rows {
        // If this is the last cell, all done.
        let Some(first) = cur else {
            break;
        };
        let mut idx = first;
        let Some(mut lcchild) = panes[idx].1 else {
            break;
        };

        // If only one column, just use the row directly.
        if n - (j * columns) == 1 || columns == 1 {
            t.set_parent(lcchild, Some(root));
            t.insert_tail(root, lcchild);
            t.set_size(lcchild, wsx, height, 0, 0);
            cur = tiled_from(t, panes, idx + 1);
            continue;
        }

        // Create the new row.
        let lcrow = t.create(Some(root));
        t.make_node(lcrow, layout_type::LAYOUT_LEFTRIGHT);
        t.set_size(lcrow, wsx, height, 0, 0);
        t.insert_tail(root, lcrow);

        // Add in the columns.
        let mut i = 0;
        for i_ in 0..columns {
            i = i_;
            // Create and add a pane cell.
            t.set_parent(lcchild, Some(lcrow));
            t.insert_tail(lcrow, lcchild);
            t.set_size(lcchild, width, height, 0, 0);

            // Move to the next tiled cell.
            cur = tiled_from(t, panes, idx + 1);
            let Some(next) = cur else {
                break;
            };
            idx = next;
            let Some(cell) = panes[idx].1 else {
                break;
            };
            lcchild = cell;
            i += 1;
        }

        // Adjust the row and columns to fit the full width if necessary.
        if i == columns {
            i -= 1;
        }
        let used = (i + 1).wrapping_mul(width.wrapping_add(1)).wrapping_sub(1);
        if wsx <= used {
            continue;
        }
        if let Some(last) = last_child(t, lcrow) {
            t.resize_adjust(
                last,
                layout_type::LAYOUT_LEFTRIGHT,
                (wsx - used) as i32,
                env,
            );
        }
    }

    let used = rows.wrapping_mul(height).wrapping_add(rows).wrapping_sub(1);
    if wsy > used
        && let Some(last) = last_child(t, root)
    {
        t.resize_adjust(
            last,
            layout_type::LAYOUT_TOPBOTTOM,
            (wsy - used) as i32,
            env,
        );
    }

    link_floating(t, panes, root);
}

/// The last cell in the list of a node.
fn last_child(t: &LayoutTree, id: LayoutCellId) -> Option<LayoutCellId> {
    t.get(id)?.cells.last().map(|item| item.id)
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

    /// A tree whose root is a leaf, and panes (the first is the cell of the root's leaf).
    fn panes(t: &mut LayoutTree, count: u32) -> Vec<(PaneId, Option<LayoutCellId>)> {
        (0..count)
            .map(|i| {
                let lc = t.create(None);
                t.make_leaf(lc, PaneId(i));
                (PaneId(i), Some(lc))
            })
            .collect()
    }

    fn sizes_of(t: &LayoutTree, parent: LayoutCellId) -> Vec<(u32, u32)> {
        t.get(parent)
            .unwrap()
            .cells
            .iter()
            .map(|i| {
                let g = t.get(i.id).unwrap().g;
                (g.sx, g.sy)
            })
            .collect()
    }

    #[test]
    fn a_name_is_found_whole_or_by_its_start() {
        assert_eq!(layout_set_lookup(b"tiled"), 6);
        assert_eq!(layout_set_lookup(b"even-h"), 0);
        assert_eq!(layout_set_lookup(b"main-vertical"), 4);
        // Two sets start with it; the whole name wins over the longer one.
        assert_eq!(layout_set_lookup(b"main-"), -1);
        assert_eq!(layout_set_lookup(b""), -1);
        assert_eq!(layout_set_lookup(b"nothing"), -1);
    }

    #[test]
    fn the_root_is_new_and_the_cells_of_the_panes_stay() {
        let mut t = LayoutTree::new();
        let ps = panes(&mut t, 2);
        let old = new_root(&mut t, layout_type::LAYOUT_LEFTRIGHT, 10, 5);
        let cell = ps[0].1.unwrap();
        t.insert_tail(old, cell);
        t.set_parent(cell, Some(old));
        let root = new_root(&mut t, layout_type::LAYOUT_TOPBOTTOM, 20, 7);
        assert_ne!(root, old);
        assert!(t.get(old).is_none());
        assert_eq!(t.root(), Some(root));
        assert_eq!(t.get(cell).unwrap().parent, None);
        assert_eq!(t.get(root).unwrap().g.sx, 20);
    }

    #[test]
    fn the_tiled_grid_has_a_row_for_each_line_of_panes() {
        let mut t = LayoutTree::new();
        let ps = panes(&mut t, 5);
        // 5 panes in a window of 80 by 24 are 3 rows of 2 columns, as the layout set works out.
        let grid = Grid {
            n: 5,
            rows: 3,
            columns: 2,
            width: 39,
            height: 7,
            window: (80, 24),
            root: (80, 24),
        };
        layout_set_grid(&mut t, &ps, &grid, &ENV);
        let root = t.root().unwrap();
        // The last cell of each row takes the rest of the width, and the last row the rest of
        // the height.
        assert_eq!(sizes_of(&t, root), [(80, 7), (80, 7), (80, 8)]);
        let rows: Vec<_> = t.get(root).unwrap().cells.iter().map(|i| i.id).collect();
        assert_eq!(sizes_of(&t, rows[0]), [(39, 7), (40, 7)]);
        assert_eq!(sizes_of(&t, rows[1]), [(39, 7), (40, 7)]);
    }

    #[test]
    fn the_main_pane_and_the_others_share_the_window() {
        let mut t = LayoutTree::new();
        let mut ps = panes(&mut t, 3);
        // A floating pane is not tiled: it is no part of the count.
        let lc = t.create(None);
        t.make_leaf(lc, PaneId(3));
        t.get_mut(lc).unwrap().flags |= LAYOUT_CELL_FLOATING;
        ps.push((PaneId(3), Some(lc)));
        assert_eq!(count_tiled(&t, &ps), 3);

        let root = new_root(&mut t, layout_type::LAYOUT_LEFTRIGHT, 80, 24);
        let sizes = MainSizes {
            main: (40, 24),
            other: (39, 24),
            other_type: layout_type::LAYOUT_TOPBOTTOM,
            child: (39, PANE_MINIMUM),
            mirrored: true,
        };
        layout_set_main_cells(&mut t, &ps, root, 0, 2, &sizes, &ENV);
        let kids = sizes_of(&t, root);
        // The cell of the other panes is first (mirrored), and the main pane is last.
        assert_eq!(kids, [(39, 24), (40, 24)]);
        let other = t.get(root).unwrap().cells[0].id;
        assert_eq!(sizes_of(&t, other).len(), 3);
        // The two tiled panes share the 24 lines and one border; the floating one is kept last.
        assert_eq!(sizes_of(&t, other)[..2], [(39, 12), (39, 11)]);
    }
}
