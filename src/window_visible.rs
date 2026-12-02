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
use crate::options_::*;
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

/// Construct the ranges array for the line at starting at px,py of width cells of `base_wp` that
/// are unobstructed by the panes in front of it, with all positions in the window. If `r` is given,
/// it is the ranges to start from instead of the whole width.
pub unsafe fn window_visible_ranges(
    base_wp: *mut window_pane,
    px: u32,
    py: u32,
    width: u32,
    r: Option<&visible_ranges>,
) -> visible_ranges {
    unsafe {
        // Cut the width to the window (C wraps when px is beyond it).
        // A line below the window has no visible cells.
        if !base_wp.is_null() && py >= (*(*base_wp).window).sy {
            return visible_ranges { ranges: Vec::new() };
        }
        let width = match (base_wp.is_null(), r) {
            (false, None) => width.min((*(*base_wp).window).sx.saturating_sub(px)),
            _ => width,
        };
        let mut r = match r {
            Some(r) => r.clone(),
            None => visible_ranges {
                ranges: vec![visible_range { px, nx: width }],
            },
        };
        if base_wp.is_null() {
            return r;
        }

        let w = (*base_wp).window;
        let sb: i32 = options_get_number___(&*(*w).options, "pane-scrollbars");
        let sb_pos: i32 = options_get_number___(&*(*w).options, "pane-scrollbars-position");

        let mut found_self = false;
        for wp in tailq_foreach_reverse::<_, discr_zentry>(&raw mut (*w).z_index)
            .map(NonNull::as_ptr)
        {
            if wp == base_wp {
                found_self = true;
                continue;
            }

            // A floating pane with no border covers only its own cells.
            let no_border = window_pane_is_floating(wp)
                && window_pane_get_pane_lines(wp) == pane_lines::PANE_LINES_NONE;
            // Signed, as the ints of C after bae5c14941: the top border of a pane at row 0 is -1.
            let (tb, bb) = if no_border {
                (
                    i64::from((*wp).yoff),
                    i64::from((*wp).yoff) + i64::from((*wp).sy) - 1,
                )
            } else {
                (
                    i64::from((*wp).yoff) - 1,
                    i64::from((*wp).yoff) + i64::from((*wp).sy),
                )
            };
            let pyl = i64::from(py);
            if !found_self || !window_pane_is_visible(wp) || pyl < tb || pyl > bb {
                continue;
            }
            // The borders of a tiled pane are shared with the panes next to it.
            let floating = window_pane_is_floating(wp);
            if !floating && (pyl == tb || pyl == bb) {
                continue;
            }

            let (sb_w, sb_pos) = if window_pane_scrollbar_reserve(wp, sb) {
                (
                    (*wp).scrollbar_style.width + (*wp).scrollbar_style.pad,
                    sb_pos,
                )
            } else {
                (0, 0)
            };
            // Signed, as the ints of C: a pane left of the window has a negative right edge.
            let lb: i64 = if no_border {
                i64::from((*wp).xoff).max(0)
            } else if sb_pos == PANE_SCROLLBARS_LEFT {
                if (*wp).xoff > sb_w {
                    i64::from((*wp).xoff) - 1 - i64::from(sb_w)
                } else {
                    0
                }
            } else if (*wp).xoff > 0 {
                // PANE_SCROLLBARS_RIGHT or none.
                i64::from((*wp).xoff) - 1
            } else {
                0
            };
            let mut rb: i64 = if no_border {
                i64::from((*wp).xoff) + i64::from((*wp).sx) - 1
            } else {
                i64::from((*wp).xoff) + i64::from((*wp).sx)
            };
            if !no_border && sb_pos != PANE_SCROLLBARS_LEFT {
                // PANE_SCROLLBARS_RIGHT or none.
                rb += i64::from(sb_w);
            }
            // The last cell of a pane with no border is inside the window, the border cell of
            // another pane may be the one at the window width.
            if (no_border && rb >= i64::from((*w).sx)) || (!no_border && rb > i64::from((*w).sx)) {
                rb = i64::from((*w).sx) - 1;
            }
            // A pane completely outside the window (its left edge is beyond the right edge of
            // the window, or its right edge is left of it) covers nothing; without this the
            // split below would not end.
            if lb > rb {
                continue;
            }

            let mut i = 0;
            while i < r.ranges.len() {
                let ri = r.ranges[i];
                let (rpx, end) = (i64::from(ri.px), i64::from(ri.px) + i64::from(ri.nx));
                if lb > rpx && lb < end && rb >= end {
                    // If the left edge of the pane falls inside this range and the right edge
                    // covers up to the right of the range, then shrink the right edge of the
                    // range.
                    r.ranges[i].nx = (lb - rpx) as u32;
                } else if rb >= rpx && rb < end && lb <= rpx {
                    // Else if the right edge of the pane falls inside this range and the left edge
                    // covers the left of the range, then move px forward to the right edge of the
                    // pane.
                    let cut = (rb + 1) - rpx;
                    r.ranges[i].nx = (i64::from(ri.nx) - cut) as u32;
                    r.ranges[i].px = (rpx + cut) as u32;
                } else if lb > rpx && rb < end {
                    // Else if the pane is fully inside the range then split it into two ranges.
                    r.ranges[i].nx = (lb - rpx) as u32;
                    r.ranges.insert(
                        i + 1,
                        visible_range {
                            px: (rb + 1) as u32,
                            nx: (end - (rb + 1)) as u32,
                        },
                    );
                } else if lb <= rpx && rb >= end {
                    // If the pane completely covers this range then delete it (make it 0 length).
                    r.ranges[i].nx = 0;
                }
                // Otherwise the range is already obscured, do nothing.
                i += 1;
            }
        }
        r
    }
}
