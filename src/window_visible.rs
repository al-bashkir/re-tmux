// Copyright (c) 2007 Nicholas Marriott <nicholas.marriott@gmail.com>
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

use crate::*;

/// Check if a single character is within a visible range (not obscured by a floating pane). No
/// ranges means everything is visible.
pub fn window_position_is_visible(r: Option<&visible_ranges>, px: u32) -> bool {
    let Some(r) = r else {
        return true;
    };
    // The end of a range is not part of it.
    r.ranges
        .iter()
        .any(|ri| ri.nx != 0 && px >= ri.px && px < ri.px.saturating_add(ri.nx))
}

/// What the window gives to the cut of the ranges, read once for each call.
struct WindowFacts {
    sx: u32,
    sy: u32,
    sb_pos: i32,
    /// The place of the base pane in the list of panes of the window in z order (the first is the
    /// top pane). A pane in front of it is at a lower place.
    base_at: Option<usize>,
    /// The menu of the window: it is above every pane.
    menu: Option<MenuId>,
}

/// What the cut of the ranges needs of one pane in front of the base pane.
struct Cover {
    id: PaneId,
    floating: bool,
    visible: bool,
    xoff: i32,
    yoff: i32,
    sx: u32,
    sy: u32,
    /// The width of the scrollbar and its padding, if the scrollbar takes space from the pane.
    sb_w: i32,
}

/// The facts of the window of the base pane, or none if the pane or its window is gone.
fn window_facts(base: PaneId) -> Option<WindowFacts> {
    // One scope for both tables: the cut runs for each line of output.
    with_state(|st| {
        let w = st.panes.with_any(base, |p| p.window_id).flatten()?;
        st.windows.with_any(w, |win| WindowFacts {
            sx: win.sx,
            sy: win.sy,
            sb_pos: win.sb_pos,
            base_at: win.z_index.iter().position(|item| item.id == base),
            menu: win.menu,
        })
    })
}

/// The pane at a place in the list of panes in z order of the window of the base pane. The panes
/// of the list are read again at each step, by place, as the cut does not change the list.
fn cover_at(base: PaneId, at: usize) -> Option<Cover> {
    let w = pane_window_id(base)?;
    with_state(|st| {
        st.windows
            .with_any(w, |win| {
                let id = win.z_index.get(at)?.id;
                st.panes.with_any(id, |p| Cover {
                    id,
                    floating: p
                        .layout_cell
                        .and_then(|cell| win.layout.get(cell))
                        .is_some_and(|lc| lc.flags & LAYOUT_CELL_FLOATING != 0),
                    // A pane is seen when its window is not zoomed, else only if it has a cell.
                    visible: !win.flags.intersects(window_flag::ZOOMED) || p.layout_cell.is_some(),
                    xoff: p.xoff,
                    yoff: p.yoff,
                    sx: p.sx,
                    sy: p.sy,
                    sb_w: p
                        .scrollbar_style
                        .width
                        .saturating_add(p.scrollbar_style.pad),
                })
            })
            .flatten()
    })
}

/// The range of a line of a window of the size `(sx, sy)` before the panes in front of the base
/// pane cut it: the whole width, cut to the window (C wraps when px is beyond it). A line below
/// the window or a column after it has no visible cells: none. The result is also the result for a
/// pane that has no pane in front of it, and it makes no Vec.
pub fn window_visible_whole(
    (sx, sy): (u32, u32),
    px: u32,
    py: u32,
    width: u32,
) -> Option<visible_range> {
    if py >= sy || px >= sx {
        return None;
    }
    Some(visible_range {
        px,
        nx: width.min(sx.saturating_sub(px)),
    })
}

/// The ranges of a line of a window of the size `(sx, sy)` before the panes in front of the base
/// pane cut them: the whole width, cut to the window, or the ranges `r` that the caller gives. The
/// result is also the result for a pane that has no pane in front of it.
pub fn window_visible_start(
    size: (u32, u32),
    px: u32,
    py: u32,
    width: u32,
    r: Option<&visible_ranges>,
) -> visible_ranges {
    let whole = window_visible_whole(size, px, py, width);
    match (r, whole) {
        // A line below the window or a column after it has no visible cells.
        (_, None) => visible_ranges { ranges: Vec::new() },
        (Some(r), Some(_)) => r.clone(),
        (None, Some(range)) => visible_ranges {
            ranges: vec![range],
        },
    }
}

/// Remove the cells `lb` to `rb` (both included) from the visible ranges. A range that the cells
/// split in two becomes two.
fn window_visible_ranges_remove(r: &mut visible_ranges, lb: i64, rb: i64) {
    let right = rb + 1;
    let mut i = 0;
    while i < r.ranges.len() {
        let ri = r.ranges[i];
        let (start, end) = (i64::from(ri.px), i64::from(ri.px) + i64::from(ri.nx));
        if ri.nx != 0 && right > start && lb < end {
            if lb <= start {
                // Remove the left part or the whole range.
                let px = right.min(end);
                r.ranges[i] = visible_range {
                    px: px as u32,
                    nx: (end - px) as u32,
                };
            } else {
                // Keep the left part, and split off any right part.
                r.ranges[i].nx = (lb - start) as u32;
                if right < end {
                    r.ranges.insert(
                        i + 1,
                        visible_range {
                            px: right as u32,
                            nx: (end - right) as u32,
                        },
                    );
                    i += 1;
                }
            }
        }
        i += 1;
    }
}

/// Construct the ranges array for the line at starting at px,py of width cells of the pane `base`
/// that are unobstructed by the menu and the panes in front of it, with all positions in the
/// window. If `r` is given, it is the ranges to start from instead of the whole width. A pane that
/// is gone, or that is in no window, has no visible cell.
pub fn window_visible_ranges_id(
    base: PaneId,
    px: u32,
    py: u32,
    width: u32,
    r: Option<&visible_ranges>,
) -> visible_ranges {
    let Some(facts) = window_facts(base) else {
        return visible_ranges { ranges: Vec::new() };
    };
    let mut r = window_visible_start((facts.sx, facts.sy), px, py, width, r);

    if let Some((mx, my, msx, msy)) = facts.menu.and_then(menu_rect)
        && py >= my
        && py - my < msy
        && msx != 0
    {
        let mx = i64::from(mx);
        window_visible_ranges_remove(&mut r, mx, mx + i64::from(msx) - 1);
    }

    // The panes in front of the base pane, from the one just in front of it to the top one. If
    // the base pane is not in the list, no pane is in front of it.
    let Some(base_at) = facts.base_at else {
        return r;
    };
    for at in (0..base_at).rev() {
        let Some(wp) = cover_at(base, at) else {
            continue;
        };

        // A pane that is not on the line, also not with a border, needs no border style.
        let pyl = i64::from(py);
        let (top, bottom) = (
            i64::from(wp.yoff) - 1,
            i64::from(wp.yoff) + i64::from(wp.sy),
        );
        if !wp.visible || pyl < top || pyl > bottom {
            continue;
        }

        // A floating pane with no border covers only its own cells.
        let no_border =
            wp.floating && window_pane_get_pane_lines_id(wp.id) == pane_lines::PANE_LINES_NONE;
        // Signed, as the ints of C after bae5c14941: the top border of a pane at row 0 is -1.
        let (tb, bb) = if no_border {
            (
                i64::from(wp.yoff),
                i64::from(wp.yoff) + i64::from(wp.sy) - 1,
            )
        } else {
            (top, bottom)
        };
        if pyl < tb || pyl > bb {
            continue;
        }
        // The borders of a tiled pane are shared with the panes next to it.
        if !wp.floating && (pyl == tb || pyl == bb) {
            continue;
        }

        let (sb_w, sb_pos) = if window_pane_scrollbar_reserve_id(wp.id) {
            (wp.sb_w, facts.sb_pos)
        } else {
            (0, 0)
        };
        // Signed, as the ints of C: a pane left of the window has a negative right edge.
        let lb: i64 = if no_border {
            i64::from(wp.xoff).max(0)
        } else if sb_pos == PANE_SCROLLBARS_LEFT {
            if wp.xoff > sb_w {
                i64::from(wp.xoff) - 1 - i64::from(sb_w)
            } else {
                0
            }
        } else if wp.xoff > 0 {
            // PANE_SCROLLBARS_RIGHT or none.
            i64::from(wp.xoff) - 1
        } else {
            0
        };
        let mut rb: i64 = if no_border {
            i64::from(wp.xoff) + i64::from(wp.sx) - 1
        } else {
            i64::from(wp.xoff) + i64::from(wp.sx)
        };
        if !no_border && sb_pos != PANE_SCROLLBARS_LEFT {
            // PANE_SCROLLBARS_RIGHT or none.
            rb += i64::from(sb_w);
        }
        // The last cell of a pane with no border is inside the window, the border cell of
        // another pane may be the one at the window width.
        if (no_border && rb >= i64::from(facts.sx)) || (!no_border && rb > i64::from(facts.sx)) {
            rb = i64::from(facts.sx) - 1;
        }
        // A pane completely outside the window (its left edge is beyond the right edge of
        // the window, or its right edge is left of it) covers nothing; without this the
        // split below would not end.
        if lb <= rb {
            window_visible_ranges_remove(&mut r, lb, rb);
        }
    }
    r
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pairs(r: &visible_ranges) -> Vec<(u32, u32)> {
        r.ranges.iter().map(|ri| (ri.px, ri.nx)).collect()
    }

    #[test]
    fn the_start_is_the_width_cut_to_the_window() {
        let size = (80, 24);

        assert_eq!(
            pairs(&window_visible_start(size, 5, 3, 10, None)),
            [(5, 10)]
        );
        assert_eq!(
            pairs(&window_visible_start(size, 75, 3, 10, None)),
            [(75, 5)]
        );
    }

    #[test]
    fn the_start_is_empty_outside_the_window() {
        let size = (80, 24);

        assert!(window_visible_start(size, 80, 3, 1, None).ranges.is_empty());
        assert!(window_visible_start(size, 5, 24, 1, None).ranges.is_empty());
    }

    #[test]
    fn a_removed_run_shortens_splits_or_empties_a_range() {
        let cut = |lb, rb| {
            let mut r = visible_ranges {
                ranges: vec![visible_range { px: 10, nx: 10 }],
            };
            window_visible_ranges_remove(&mut r, lb, rb);
            pairs(&r)
        };

        assert_eq!(cut(0, 9), [(10, 10)]);
        assert_eq!(cut(5, 12), [(13, 7)]);
        assert_eq!(cut(15, 30), [(10, 5)]);
        assert_eq!(cut(13, 14), [(10, 3), (15, 5)]);
        assert_eq!(cut(0, 30), [(20, 0)]);
    }

    #[test]
    fn the_start_keeps_the_ranges_that_the_caller_gives() {
        let given = visible_ranges {
            ranges: vec![
                visible_range { px: 2, nx: 3 },
                visible_range { px: 9, nx: 1 },
            ],
        };

        let r = window_visible_start((80, 24), 5, 3, 10, Some(&given));
        assert_eq!(pairs(&r), [(2, 3), (9, 1)]);
    }
}
