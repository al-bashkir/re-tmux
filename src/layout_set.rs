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
use crate::options_::{options_get_number_, options_get_string_};
use crate::*;

struct layout_sets_entry {
    name: SyncCharPtr,
    arrange: Option<unsafe fn(*mut window)>,
}
impl layout_sets_entry {
    const fn new(name: &'static CStr, arrange: unsafe fn(*mut window)) -> Self {
        Self {
            name: SyncCharPtr::new(name),
            arrange: Some(arrange),
        }
    }
}

const LAYOUT_SETS_LEN: usize = 7;
static LAYOUT_SETS: [layout_sets_entry; LAYOUT_SETS_LEN] = [
    layout_sets_entry::new(c"even-horizontal", layout_set_even_h),
    layout_sets_entry::new(c"even-vertical", layout_set_even_v),
    layout_sets_entry::new(c"main-horizontal", layout_set_main_h),
    layout_sets_entry::new(c"main-horizontal-mirrored", layout_set_main_h_mirrored),
    layout_sets_entry::new(c"main-vertical", layout_set_main_v),
    layout_sets_entry::new(c"main-vertical-mirrored", layout_set_main_v_mirrored),
    layout_sets_entry::new(c"tiled", layout_set_tiled),
];

pub unsafe fn layout_set_lookup(name: *const u8) -> i32 {
    unsafe {
        let mut matched: i32 = -1;

        for (i, ls) in LAYOUT_SETS.iter().enumerate() {
            if libc::strcmp(ls.name.as_ptr(), name) == 0 {
                return i as i32;
            }
        }

        for (i, ls) in LAYOUT_SETS.iter().enumerate() {
            if libc::strncmp(ls.name.as_ptr(), name, strlen(name)) == 0 {
                if matched != -1 {
                    // ambiguous
                    return -1;
                }
                matched = i as i32;
            }
        }

        matched
    }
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
    let w = window_ptr_any(w);
    if w.is_null() {
        return;
    }
    // SAFETY: the table gives the pointer of a window.
    unsafe {
        if let Some(arrange) = LAYOUT_SETS[layout as usize].arrange {
            arrange(w);
        }
        (*w).lastlayout = layout as i32;
    }
}

pub fn layout_set_next(w: WindowId) -> u32 {
    assert_no_scope("layout_set_next");
    let wptr = window_ptr_any(w);
    if wptr.is_null() {
        return 0;
    }
    // SAFETY: the table gives the pointer of a window.
    let lastlayout = unsafe { (*wptr).lastlayout };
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
    let wptr = window_ptr_any(w);
    if wptr.is_null() {
        return 0;
    }
    // SAFETY: the table gives the pointer of a window.
    let lastlayout = unsafe { (*wptr).lastlayout };
    // -1 is "no layout set yet"; both it and the first set go to the last set.
    let layout = if matches!(lastlayout, -1 | 0) {
        (LAYOUT_SETS_LEN - 1) as u32
    } else {
        lastlayout as u32 - 1
    };
    layout_set_arrange(w, layout);
    layout
}

/// Does the pane have a cell that is part of the tiled layout?
unsafe fn layout_set_pane_is_tiled(wp: *mut window_pane) -> bool {
    unsafe { !(*wp).layout_cell.is_null() && layout_cell_is_tiled((*wp).layout_cell) }
}

/// The number of tiled panes of the window.
unsafe fn layout_set_count_tiled(w: *mut window) -> u32 {
    unsafe {
        window_panes(w)
            .filter(|wp| layout_set_pane_is_tiled(wp.as_ptr()))
            .count() as u32
    }
}

/// The first pane of the window that is tiled (null if there is none).
unsafe fn layout_set_first_tiled(w: *mut window) -> *mut window_pane {
    unsafe {
        window_panes(w)
            .map(NonNull::as_ptr)
            .find(|wp| layout_set_pane_is_tiled(*wp))
            .unwrap_or(null_mut())
    }
}

/// The next pane after `wp` that is tiled (null if there is none).
unsafe fn layout_set_next_tiled(w: *mut window, mut wp: *mut window_pane) -> *mut window_pane {
    unsafe {
        wp = window_pane_next(w, wp);
        while !wp.is_null() && !layout_set_pane_is_tiled(wp) {
            wp = window_pane_next(w, wp);
        }
        wp
    }
}

/// Put the cells of the floating panes in the new root: they are not part of a layout set, but
/// they stay in the layout.
unsafe fn layout_set_link_floating(w: *mut window, lcroot: *mut layout_cell) {
    unsafe {
        for wp in window_panes(w).map(NonNull::as_ptr) {
            let lc = (*wp).layout_cell;
            if !lc.is_null() && !layout_cell_is_tiled(lc) {
                tailq_insert_tail(&raw mut (*lcroot).cells, lc);
                (*lc).parent = lcroot;
            }
        }
    }
}

/// Finish a layout set: fix the offsets and the panes, and tell the window.
unsafe fn layout_set_finish(w: *mut window, func: *const u8) {
    unsafe {
        layout_fix_offsets(window_id_of(w));
        layout_fix_panes(window_id_of(w), None);

        layout_print_cell((*w).layout_root, func, 1);

        window_resize(
            w,
            (*(*w).layout_root).g.sx,
            (*(*w).layout_root).g.sy,
            -1,
            -1,
        );
        events_fire_window("window-layout-changed", window_id_of(w));
        server_redraw_window(w);
    }
}

pub unsafe fn layout_set_even(w: *mut window, type_: layout_type) {
    let __func__ = c!("layout_set_even");
    unsafe {
        let mut sx: u32;
        let mut sy: u32;

        layout_print_cell((*w).layout_root, __func__, 1);

        let n = layout_set_count_tiled(w);
        if n <= 1 {
            return;
        }

        if type_ == layout_type::LAYOUT_LEFTRIGHT {
            sx = (n * (PANE_MINIMUM + 1)) - 1;
            if sx < (*w).sx {
                sx = (*w).sx;
            }
            sy = (*w).sy;
        } else {
            sy = (n * (PANE_MINIMUM + 1)) - 1;
            if sy < (*w).sy {
                sy = (*w).sy;
            }
            sx = (*w).sx;
        }

        // The cells of the panes are kept: they are put in the new root.
        layout_free(window_id_of(w), true);
        let lcroot = layout_create_cell(null_mut());
        (*w).layout_root = lcroot;
        layout_set_size(lcroot, sx, sy, 0, 0);
        layout_make_node(lcroot, type_);

        for wp in window_panes(w).map(NonNull::as_ptr) {
            let lcchild = (*wp).layout_cell;
            if lcchild.is_null() {
                continue;
            }
            tailq_insert_tail(&raw mut (*lcroot).cells, lcchild);
            (*lcchild).parent = lcroot;
            if layout_cell_is_tiled(lcchild) {
                (*lcchild).g.sx = (*w).sx;
                (*lcchild).g.sy = (*w).sy;
            }
        }

        layout_spread_cell(w, lcroot);

        layout_set_finish(w, __func__);
    }
}

unsafe fn layout_set_even_h(w: *mut window) {
    unsafe {
        layout_set_even(w, layout_type::LAYOUT_LEFTRIGHT);
    }
}

unsafe fn layout_set_even_v(w: *mut window) {
    unsafe {
        layout_set_even(w, layout_type::LAYOUT_TOPBOTTOM);
    }
}

/// Put the cells of the panes in the new root `lcroot` of a layout with a main pane (`wpmain`,
/// a cell of size `main_size`) and the other panes (`n`, all tiled panes but the main one): in one
/// cell of size `other_size` if there is one, otherwise in a node of the type `other_type`, with
/// the cells of size `child_size`. The other cell is first if `mirrored`, otherwise last.
unsafe fn layout_set_main_cells(
    w: *mut window,
    lcroot: *mut layout_cell,
    wpmain: *mut window_pane,
    n: u32,
    main_size: (u32, u32),
    other_size: (u32, u32),
    other_type: layout_type,
    child_size: (u32, u32),
    mirrored: bool,
) {
    unsafe {
        let lcmain = (*wpmain).layout_cell;
        (*lcmain).parent = lcroot;
        layout_set_size(lcmain, main_size.0, main_size.1, 0, 0);
        tailq_insert_tail(&raw mut (*lcroot).cells, lcmain);

        if n == 1 {
            let lcother = (*layout_set_next_tiled(w, wpmain)).layout_cell;
            if mirrored {
                tailq_insert_head(&raw mut (*lcroot).cells, lcother);
            } else {
                tailq_insert_tail(&raw mut (*lcroot).cells, lcother);
            }
            (*lcother).parent = lcroot;
            layout_set_size(lcother, other_size.0, other_size.1, 0, 0);
            layout_set_link_floating(w, lcroot);
            return;
        }

        let lcother = layout_create_cell(lcroot);
        layout_set_size(lcother, other_size.0, other_size.1, 0, 0);
        layout_make_node(lcother, other_type);
        if mirrored {
            tailq_insert_head(&raw mut (*lcroot).cells, lcother);
        } else {
            tailq_insert_tail(&raw mut (*lcroot).cells, lcother);
        }

        for wp in window_panes(w).map(NonNull::as_ptr) {
            let lcchild = (*wp).layout_cell;
            if wp == wpmain || lcchild.is_null() {
                continue;
            }
            tailq_insert_tail(&raw mut (*lcother).cells, lcchild);
            (*lcchild).parent = lcother;
            if layout_cell_is_tiled(lcchild) {
                layout_set_size(lcchild, child_size.0, child_size.1, 0, 0);
            }
        }
        layout_spread_cell(w, lcother);
    }
}

/// The heights of the main pane and of the others (as the main-pane-height and other-pane-height
/// options say) for a window of height `sy` (without the border) and the width needed for `n`
/// other panes.
unsafe fn layout_set_main_heights(w: *mut window, sy: u32) -> (u32, u32) {
    unsafe {
        let mut cause: *mut u8 = null_mut();

        // Get the main pane height.
        let s = options_get_string_((*w).options_ptr(), "main-pane-height");
        let mut mainh = args_string_percentage(s, 0, sy as i64, sy as i64, &raw mut cause) as u32;
        if !cause.is_null() {
            mainh = 24;
            free_(cause);
        }

        // Work out the other pane height.
        let mut otherh: u32;
        if mainh + PANE_MINIMUM >= sy {
            if sy <= PANE_MINIMUM + PANE_MINIMUM {
                mainh = PANE_MINIMUM;
            } else {
                mainh = sy - PANE_MINIMUM;
            }
            otherh = PANE_MINIMUM;
        } else {
            let s = options_get_string_((*w).options_ptr(), "other-pane-height");
            cause = null_mut();
            otherh = args_string_percentage(s, 0, sy as i64, sy as i64, &raw mut cause) as u32;
            if !cause.is_null() || otherh == 0 {
                otherh = sy - mainh;
                free_(cause);
            } else if otherh > sy || sy - otherh < mainh {
                otherh = sy - mainh;
            } else {
                mainh = sy - otherh;
            }
        }
        (mainh, otherh)
    }
}

/// The same for the widths (main-pane-width and other-pane-width).
unsafe fn layout_set_main_widths(w: *mut window, sx: u32) -> (u32, u32) {
    unsafe {
        let mut cause: *mut u8 = null_mut();

        // Get the main pane width.
        let s = options_get_string_((*w).options_ptr(), "main-pane-width");
        let mut mainw = args_string_percentage(s, 0, sx as i64, sx as i64, &raw mut cause) as u32;
        if !cause.is_null() {
            mainw = 80;
            free_(cause);
        }

        // Work out the other pane width.
        let mut otherw: u32;
        if mainw + PANE_MINIMUM >= sx {
            if sx <= PANE_MINIMUM + PANE_MINIMUM {
                mainw = PANE_MINIMUM;
            } else {
                mainw = sx - PANE_MINIMUM;
            }
            otherw = PANE_MINIMUM;
        } else {
            let s = options_get_string_((*w).options_ptr(), "other-pane-width");
            cause = null_mut();
            otherw = args_string_percentage(s, 0, sx as i64, sx as i64, &raw mut cause) as u32;
            if !cause.is_null() || otherw == 0 {
                otherw = sx - mainw;
                free_(cause);
            } else if otherw > sx || sx - otherw < mainw {
                otherw = sx - mainw;
            } else {
                mainw = sx - otherw;
            }
        }
        (mainw, otherw)
    }
}

/// main-horizontal (the other panes are below the main one) or, mirrored, main-horizontal-mirrored.
unsafe fn layout_set_main_h1(w: *mut window, mirrored: bool, func: *const u8) {
    unsafe {
        layout_print_cell((*w).layout_root, func, 1);

        let mut n = layout_set_count_tiled(w);
        if n <= 1 {
            return;
        }
        n -= 1; // take off main pane

        // Find available height - take off one line for the border.
        let sy = (*w).sy - 1;
        let (mainh, otherh) = layout_set_main_heights(w, sy);

        // Work out what width is needed.
        let mut sx = (n * (PANE_MINIMUM + 1)) - 1;
        if sx < (*w).sx {
            sx = (*w).sx;
        }

        layout_free(window_id_of(w), true);
        let lcroot = layout_create_cell(null_mut());
        (*w).layout_root = lcroot;
        layout_set_size(lcroot, sx, mainh + otherh + 1, 0, 0);
        layout_make_node(lcroot, layout_type::LAYOUT_TOPBOTTOM);

        layout_set_main_cells(
            w,
            lcroot,
            layout_set_first_tiled(w),
            n,
            (sx, mainh),
            (sx, otherh),
            layout_type::LAYOUT_LEFTRIGHT,
            (PANE_MINIMUM, otherh),
            mirrored,
        );

        layout_set_finish(w, func);
    }
}

pub unsafe fn layout_set_main_h(w: *mut window) {
    unsafe {
        layout_set_main_h1(w, false, c!("layout_set_main_h"));
    }
}

pub unsafe fn layout_set_main_h_mirrored(w: *mut window) {
    unsafe {
        layout_set_main_h1(w, true, c!("layout_set_main_h_mirrored"));
    }
}

/// main-vertical (the other panes are right of the main one) or, mirrored, main-vertical-mirrored.
unsafe fn layout_set_main_v1(w: *mut window, mirrored: bool, func: *const u8) {
    unsafe {
        layout_print_cell((*w).layout_root, func, 1);

        let mut n = layout_set_count_tiled(w);
        if n <= 1 {
            return;
        }
        n -= 1; // take off main pane

        // Find available width - take off one column for the border.
        let sx = (*w).sx - 1;
        let (mainw, otherw) = layout_set_main_widths(w, sx);

        // Work out what height is needed.
        let mut sy = (n * (PANE_MINIMUM + 1)) - 1;
        if sy < (*w).sy {
            sy = (*w).sy;
        }

        layout_free(window_id_of(w), true);
        let lcroot = layout_create_cell(null_mut());
        (*w).layout_root = lcroot;
        layout_set_size(lcroot, mainw + otherw + 1, sy, 0, 0);
        layout_make_node(lcroot, layout_type::LAYOUT_LEFTRIGHT);

        layout_set_main_cells(
            w,
            lcroot,
            layout_set_first_tiled(w),
            n,
            (mainw, sy),
            (otherw, sy),
            layout_type::LAYOUT_TOPBOTTOM,
            (otherw, PANE_MINIMUM),
            mirrored,
        );

        layout_set_finish(w, func);
    }
}

pub unsafe fn layout_set_main_v(w: *mut window) {
    unsafe {
        layout_set_main_v1(w, false, c!("layout_set_main_v"));
    }
}

pub unsafe fn layout_set_main_v_mirrored(w: *mut window) {
    unsafe {
        layout_set_main_v1(w, true, c!("layout_set_main_v_mirrored"));
    }
}

pub unsafe fn layout_set_tiled(w: *mut window) {
    let __func__ = c!("layout_set_tiled");

    unsafe {
        layout_print_cell((*w).layout_root, __func__, 1);

        let n = layout_set_count_tiled(w);
        if n <= 1 {
            return;
        }

        // Get maximum columns from window option.
        let max_columns =
            options_get_number_((*w).options_ptr(), "tiled-layout-max-columns") as u32;

        // How many rows and columns are wanted?
        let mut rows = 1;
        let mut columns = 1;
        while rows * columns < n {
            rows += 1;
            if rows * columns < n && (max_columns == 0 || columns < max_columns) {
                columns += 1;
            }
        }

        // What width and height should they be?
        let mut width = ((*w).sx - (columns - 1)) / columns;
        if width < PANE_MINIMUM {
            width = PANE_MINIMUM;
        }
        let mut height = ((*w).sy - (rows - 1)) / rows;
        if height < PANE_MINIMUM {
            height = PANE_MINIMUM;
        }

        let mut sx = ((width + 1) * columns) - 1;
        if sx < (*w).sx {
            sx = (*w).sx;
        }
        let mut sy = ((height + 1) * rows) - 1;
        if sy < (*w).sy {
            sy = (*w).sy;
        }

        layout_free(window_id_of(w), true);
        let lcroot = layout_create_cell(null_mut());
        (*w).layout_root = lcroot;
        layout_set_size(lcroot, sx, sy, 0, 0);
        layout_make_node(lcroot, layout_type::LAYOUT_TOPBOTTOM);

        // Create a grid of the tiled cells.
        let mut wp = window_pane_first(w);
        if !wp.is_null() && !layout_set_pane_is_tiled(wp) {
            wp = layout_set_next_tiled(w, wp);
        }
        for j in 0..rows {
            // If this is the last cell, all done.
            if wp.is_null() {
                break;
            }

            let mut lcchild = (*wp).layout_cell;

            // If only one column, just use the row directly.
            if n - (j * columns) == 1 || columns == 1 {
                (*lcchild).parent = lcroot;
                tailq_insert_tail(&raw mut (*lcroot).cells, lcchild);
                layout_set_size(lcchild, (*w).sx, height, 0, 0);
                wp = layout_set_next_tiled(w, wp);
                continue;
            }

            // Create the new row.
            let lcrow = layout_create_cell(lcroot);
            layout_make_node(lcrow, layout_type::LAYOUT_LEFTRIGHT);
            layout_set_size(lcrow, (*w).sx, height, 0, 0);
            tailq_insert_tail(&raw mut (*lcroot).cells, lcrow);

            // Add in the columns.
            let mut i = 0;
            for i_ in 0..columns {
                i = i_;
                // Create and add a pane cell.
                (*lcchild).parent = lcrow;
                tailq_insert_tail(&raw mut (*lcrow).cells, lcchild);
                layout_set_size(lcchild, width, height, 0, 0);

                // Move to the next tiled cell.
                wp = layout_set_next_tiled(w, wp);
                if wp.is_null() {
                    break;
                }
                lcchild = (*wp).layout_cell;
                i += 1;
            }

            // Adjust the row and columns to fit the full width if necessary.
            if i == columns {
                i -= 1;
            }
            let used = ((i + 1) * (width + 1)) - 1;
            if (*w).sx <= used {
                continue;
            }
            let lcchild = tailq_last(&raw mut (*lcrow).cells);
            layout_resize_adjust(
                w,
                lcchild,
                layout_type::LAYOUT_LEFTRIGHT,
                ((*w).sx - used) as i32,
            );
        }

        let used = (rows * height) + rows - 1;
        if (*w).sy > used {
            let lcrow = tailq_last(&raw mut (*lcroot).cells);
            layout_resize_adjust(
                w,
                lcrow,
                layout_type::LAYOUT_TOPBOTTOM,
                ((*w).sy - used) as i32,
            );
        }

        layout_set_link_floating(w, lcroot);
        layout_set_finish(w, __func__);
    }
}
