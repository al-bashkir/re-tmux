// Copyright (c) 2026 Nicholas Marriott <nicholas.marriott@gmail.com>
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
use crate::options_::options_get_string_;
use crate::*;

/// Set a window fill cell: expand the fill-character format for an inside or an outside cell and
/// take the first cell of the result, if it is one cell wide.
unsafe fn window_set_fill_cell(w: *mut window, inside: bool, gc: *mut grid_cell) {
    unsafe {
        let mut s = MaybeUninit::<screen>::uninit();
        let mut ctx = MaybeUninit::<screen_write_ctx>::uninit();

        memcpy__(gc, &raw const GRID_DEFAULT_CELL);
        (*gc).attr |= grid_attr::GRID_ATTR_CHARSET;
        utf8_set(&mut (*gc).data, CELL_BORDERS[cell_type::CELL_NONE as usize]);

        let ft = format_create(
            null_mut(),
            null_mut(),
            (FORMAT_WINDOW | (*w).id) as i32,
            format_flags::FORMAT_NOJOBS,
        );
        format_defaults(ft, null_mut(), None, None, NonNull::new((*w).active));
        format_add!(ft, "is_inside", "{}", inside as i32);
        format_add!(ft, "is_outside", "{}", !inside as i32);

        let value = options_get_string_((*w).options_ptr(), "fill-character");
        let expanded = format_expand(ft, value);
        format_free(ft);

        screen_init(s.as_mut_ptr(), 1, 1, 0);
        screen_write_start(ctx.as_mut_ptr(), s.as_mut_ptr());
        format_draw(
            ctx.as_mut_ptr(),
            &raw const GRID_DEFAULT_CELL,
            1,
            cstr_to_str(expanded).as_bytes(),
            null_mut(),
            0,
        );
        screen_write_stop(ctx.as_mut_ptr());
        free_(expanded);

        let new_gc = grid_view_get_cell(&*screen_grid(s.as_ptr()), 0, 0);
        if new_gc.data.width == 1 {
            memcpy__(gc, &raw const new_gc);
        }
        screen_free(&mut *s.as_mut_ptr());
    }
}

/// Set the window fill cells of a window by ID (nothing if the window is gone).
pub fn window_set_fill_cells_id(w: WindowId) {
    let wp = window_ptr(w);
    if wp.is_null() {
        return;
    }
    // SAFETY: the table gave the pointer of a live window just now, and nothing removes it while
    // this call runs.
    unsafe { window_set_fill_cells(wp) };
}

/// Set the window fill cells.
pub unsafe fn window_set_fill_cells(w: *mut window) {
    unsafe {
        window_set_fill_cell(w, true, &raw mut (*w).inside_cell);
        window_set_fill_cell(w, false, &raw mut (*w).outside_cell);
    }
}

/// Merge a window fill cell over an existing style.
unsafe fn window_copy_fill_cell(gc: *mut grid_cell, fill: *const grid_cell) {
    unsafe {
        utf8_copy(&mut (*gc).data, &(*fill).data);
        (*gc).attr |= (*fill).attr;
        (*gc).flags |= (*fill).flags;
        if (*fill).fg != 8 {
            (*gc).fg = (*fill).fg;
        }
        if (*fill).bg != 8 {
            (*gc).bg = (*fill).bg;
        }
        if (*fill).us != 8 {
            (*gc).us = (*fill).us;
        }
    }
}

/// Get the window fill cell.
pub unsafe fn window_get_fill_cell(w: *mut window, inside: bool, gc: *mut grid_cell) {
    unsafe {
        if inside {
            window_copy_fill_cell(gc, &raw const (*w).inside_cell);
        } else {
            window_copy_fill_cell(gc, &raw const (*w).outside_cell);
        }
    }
}

/// Get cell border character.
pub unsafe fn window_get_border_cell(
    wp: *mut window_pane,
    pane_lines: pane_lines,
    cell_type: cell_type,
    gc: *mut grid_cell,
) {
    unsafe {
        let mut idx: u32 = 0;

        match pane_lines {
            pane_lines::PANE_LINES_NUMBER => {
                if cell_type == cell_type::CELL_NONE {
                    (*gc).attr |= grid_attr::GRID_ATTR_CHARSET;
                    utf8_set(&mut (*gc).data, CELL_BORDERS[cell_type::CELL_NONE as usize]);
                    return;
                }
                (*gc).attr &= !grid_attr::GRID_ATTR_CHARSET;
                if !wp.is_null() && window_pane_index(wp, &raw mut idx) == 0 {
                    utf8_set(&mut (*gc).data, b'0' + ((idx % 10) as u8));
                } else {
                    utf8_set(&mut (*gc).data, b'*');
                }
            }
            pane_lines::PANE_LINES_DOUBLE => {
                (*gc).attr &= !grid_attr::GRID_ATTR_CHARSET;
                utf8_copy(&mut (*gc).data, tty_acs_double_borders(cell_type));
            }
            pane_lines::PANE_LINES_HEAVY => {
                (*gc).attr &= !grid_attr::GRID_ATTR_CHARSET;
                utf8_copy(&mut (*gc).data, tty_acs_heavy_borders(cell_type));
            }
            pane_lines::PANE_LINES_SIMPLE => {
                (*gc).attr &= !grid_attr::GRID_ATTR_CHARSET;
                utf8_set(&mut (*gc).data, SIMPLE_BORDERS[cell_type as usize]);
            }
            pane_lines::PANE_LINES_NONE | pane_lines::PANE_LINES_SPACES => {
                (*gc).attr &= !grid_attr::GRID_ATTR_CHARSET;
                utf8_set(&mut (*gc).data, b' ');
            }
            _ => {
                (*gc).attr |= grid_attr::GRID_ATTR_CHARSET;
                utf8_set(&mut (*gc).data, CELL_BORDERS[cell_type as usize]);
            }
        }
    }
}

/// Get pane border cell.
pub unsafe fn window_pane_get_border_cell(
    wp: *mut window_pane,
    cell_type: cell_type,
    gc: *mut grid_cell,
) {
    unsafe {
        let pane_lines = window_pane_get_pane_lines(wp);

        window_get_border_cell(wp, pane_lines, cell_type, gc);
    }
}

/// Get pane border style. The style of the border and of the active border are cached apart.
pub unsafe fn window_pane_get_border_style(
    wp: *mut window_pane,
    c: *mut client,
    gc: *mut grid_cell,
) {
    unsafe {
        let s = (*c).session;

        let (flag, saved, option) = if wp == (*(*(*s).curw).window).active {
            (
                &raw mut (*wp).active_border_gc_set,
                &raw mut (*wp).active_border_gc,
                c!("pane-active-border-style"),
            )
        } else {
            (
                &raw mut (*wp).border_gc_set,
                &raw mut (*wp).border_gc,
                c!("pane-border-style"),
            )
        };

        if *flag == 0 {
            let ft = format_create_defaults(null_mut(), c, s, (*s).curw, wp);
            // The pane options inherit the window value.
            style_apply(saved, (*wp).options_ptr(), option, ft);
            format_free(ft);
            *flag = 1;
        }
        memcpy__(gc, saved);
    }
}

/// Build the pane status line. `spans` are the status spans of the line of the scene, starting
/// with the first one of this pane. Return 1 if the status line changed.
pub unsafe fn window_make_pane_status(
    wp: *mut window_pane,
    c: *mut client,
    width: u32,
    spans: &[redraw_span],
) -> i32 {
    unsafe {
        let mut gc: grid_cell = zeroed();
        let mut ctx = MaybeUninit::<screen_write_ctx>::uninit();
        let sle = &raw mut (*wp).border_status_line;
        let pane_status = window_pane_get_pane_status(wp);

        if pane_status == pane_status::PANE_STATUS_OFF as i32 || width == 0 {
            return 0;
        }

        let ft = format_create(
            c,
            null_mut(),
            (FORMAT_PANE | (*wp).id) as i32,
            format_flags::FORMAT_STATUS,
        );
        format_defaults(
            ft,
            c,
            NonNull::new((*c).session),
            NonNull::new((*(*c).session).curw),
            NonNull::new(wp),
        );

        let fmt = options_get_string_((*wp).options_ptr(), "pane-border-format");
        let expanded = format_expand_time(ft, fmt);

        let mut old = screen_take(&raw mut (*wp).status_screen);
        screen_init(&raw mut (*wp).status_screen, width, 1, 0);
        (*wp).status_screen.mode = mode_flag::empty();
        screen_write_start(ctx.as_mut_ptr(), &raw mut (*wp).status_screen);

        window_pane_get_border_style(wp, c, &raw mut gc);
        let pane_lines = window_pane_get_pane_lines(wp);
        let mut idx = 0;
        for i in 0..width {
            let cell_type = redraw_get_status_border_cell_type(spans, &mut idx, i);
            window_get_border_cell(wp, pane_lines, cell_type, &raw mut gc);
            screen_write_cell(ctx.as_mut_ptr(), &raw const gc);
        }
        gc.attr &= !grid_attr::GRID_ATTR_CHARSET;

        screen_write_cursormove(ctx.as_mut_ptr(), 0, 0, 0);
        let mut ranges = Vec::new();
        format_draw(
            ctx.as_mut_ptr(),
            &raw mut gc,
            width,
            cstr_to_str(expanded).as_bytes(),
            &raw mut ranges,
            0,
        );
        style_ranges_set(&mut (*sle).ranges, ranges);

        screen_write_stop(ctx.as_mut_ptr());
        format_free(ft);

        free_((*sle).expanded);
        (*sle).expanded = expanded;

        let changed = !grid_compare(
            &*screen_grid(&raw const (*wp).status_screen),
            &*screen_grid(&raw const old),
        );
        screen_free(&mut old);
        i32::from(changed)
    }
}
