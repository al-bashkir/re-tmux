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
#![forbid(unsafe_code)]

use crate::status::status_screen_replace;
use crate::*;

/// The window fill cell for an inside or an outside cell: expand the fill-character format and
/// take the first cell of the result, if it is one cell wide. None if the window is gone.
fn window_fill_cell(w: WindowId, inside: bool) -> Option<grid_cell> {
    let mut gc = GRID_DEFAULT_CELL;
    gc.attr |= grid_attr::GRID_ATTR_CHARSET;
    utf8_set(&mut gc.data, CELL_BORDERS[cell_type::CELL_NONE as usize]);

    let (id, active) = with_state(|st| st.windows.with_any(w, |win| (win.id, win.active_id)))?;
    let mut ft = FormatTree::new(
        None,
        None,
        (FORMAT_WINDOW | id) as i32,
        format_flags::FORMAT_NOJOBS,
    );
    ft.defaults(None, None, None, active);
    ft.add("is_inside", i32::from(inside));
    ft.add("is_outside", i32::from(!inside));

    let value = OptionsSource::Window(w).string("fill-character")?;
    let expanded = ft.expand(&value);
    drop(ft);

    let mut s = screen_new(1, 1, 0);
    ScreenWriter::start(&mut s).draw_format(&GRID_DEFAULT_CELL, 1, &expanded, 0);
    let new_gc = grid_view_get_cell(s.grid(), 0, 0);
    if new_gc.data.width == 1 {
        gc = new_gc;
    }
    screen_free(&mut s);
    Some(gc)
}

/// Set the window fill cells of a window by ID (nothing if the window is gone).
pub fn window_set_fill_cells_id(w: WindowId) {
    let Some(inside) = window_fill_cell(w, true) else {
        return;
    };
    let Some(outside) = window_fill_cell(w, false) else {
        return;
    };
    with_state(|st| {
        st.windows.with_mut(w, |win| {
            win.inside_cell = inside;
            win.outside_cell = outside;
        })
    });
}

/// Merge a window fill cell over an existing style.
fn window_copy_fill_cell(gc: &mut grid_cell, fill: &grid_cell) {
    utf8_copy(&mut gc.data, &fill.data);
    gc.attr |= fill.attr;
    gc.flags |= fill.flags;
    if fill.fg != 8 {
        gc.fg = fill.fg;
    }
    if fill.bg != 8 {
        gc.bg = fill.bg;
    }
    if fill.us != 8 {
        gc.us = fill.us;
    }
}

/// Get the window fill cell (nothing happens if the window is gone).
pub fn window_get_fill_cell(w: WindowId, inside: bool, gc: &mut grid_cell) {
    let fill = with_state(|st| {
        st.windows.with_any(w, |win| {
            if inside {
                win.inside_cell
            } else {
                win.outside_cell
            }
        })
    });
    if let Some(fill) = fill {
        window_copy_fill_cell(gc, &fill);
    }
}

/// Set the cell for a border cell type. `number` is the number of the pane, for the borders that
/// show it (`None` if the pane is not in its window).
fn window_set_border_cell(
    mut pane_lines: pane_lines,
    cell_type: cell_type,
    number: Option<u32>,
    gc: &mut grid_cell,
) {
    // The Unicode lines have ambiguous width: draw them with ACS when that is wide.
    if utf8_ambiguous_is_wide()
        && matches!(
            pane_lines,
            pane_lines::PANE_LINES_DOUBLE
                | pane_lines::PANE_LINES_HEAVY
                | pane_lines::PANE_LINES_ROUNDED
        )
    {
        pane_lines = pane_lines::PANE_LINES_SINGLE;
    }
    match pane_lines {
        pane_lines::PANE_LINES_NUMBER => {
            if cell_type == cell_type::CELL_NONE {
                gc.attr |= grid_attr::GRID_ATTR_CHARSET;
                utf8_set(&mut gc.data, CELL_BORDERS[cell_type::CELL_NONE as usize]);
                return;
            }
            gc.attr &= !grid_attr::GRID_ATTR_CHARSET;
            match number {
                Some(idx) => utf8_set(&mut gc.data, b'0' + ((idx % 10) as u8)),
                None => utf8_set(&mut gc.data, b'*'),
            }
        }
        pane_lines::PANE_LINES_DOUBLE => {
            gc.attr &= !grid_attr::GRID_ATTR_CHARSET;
            utf8_copy(&mut gc.data, tty_acs_double_borders(cell_type));
        }
        pane_lines::PANE_LINES_HEAVY => {
            gc.attr &= !grid_attr::GRID_ATTR_CHARSET;
            utf8_copy(&mut gc.data, tty_acs_heavy_borders(cell_type));
        }
        pane_lines::PANE_LINES_ROUNDED => {
            gc.attr &= !grid_attr::GRID_ATTR_CHARSET;
            utf8_copy(&mut gc.data, tty_acs_rounded_borders(cell_type));
        }
        pane_lines::PANE_LINES_SIMPLE => {
            gc.attr &= !grid_attr::GRID_ATTR_CHARSET;
            utf8_set(&mut gc.data, SIMPLE_BORDERS[cell_type as usize]);
        }
        pane_lines::PANE_LINES_NONE | pane_lines::PANE_LINES_SPACES => {
            gc.attr &= !grid_attr::GRID_ATTR_CHARSET;
            utf8_set(&mut gc.data, b' ');
        }
        _ => {
            gc.attr |= grid_attr::GRID_ATTR_CHARSET;
            utf8_set(&mut gc.data, CELL_BORDERS[cell_type as usize]);
        }
    }
}

/// The number of a pane, if it is in its window.
fn pane_number(wp: PaneId) -> Option<u32> {
    let (idx, found) = window_pane_index_id(wp);
    found.then_some(idx)
}

/// Get cell border character. `wp` is the pane that a number border shows the number of.
pub fn window_get_border_cell(
    wp: Option<PaneId>,
    pane_lines: pane_lines,
    cell_type: cell_type,
    gc: &mut grid_cell,
) {
    let number = match wp {
        Some(wp) if pane_lines == pane_lines::PANE_LINES_NUMBER => pane_number(wp),
        _ => None,
    };
    window_set_border_cell(pane_lines, cell_type, number, gc);
}

/// Get pane border cell.
pub fn window_pane_get_border_cell(wp: PaneId, cell_type: cell_type, gc: &mut grid_cell) {
    let pane_lines = window_pane_get_pane_lines_id(wp);

    window_get_border_cell(Some(wp), pane_lines, cell_type, gc);
}

/// Get pane border style and give its dim. The style of the border and of the active border are
/// cached apart.
pub fn window_pane_get_border_style(wp: PaneId, c: ClientId, gc: &mut grid_cell) -> u32 {
    let Some(s) = with_client(c, client_session_id).flatten() else {
        return 0;
    };
    let curw = session_curw(s);
    let is_active = curw.and_then(winlink_window).and_then(window_active_id) == Some(wp);

    let cached = with_state(|st| {
        st.panes.with_any(wp, |p| {
            let (set, cell, dim) = if is_active {
                (
                    p.active_border_gc_set,
                    p.active_border_gc,
                    p.active_border_dim,
                )
            } else {
                (p.border_gc_set, p.border_gc, p.border_dim)
            };
            (set != 0).then_some((cell, dim))
        })
    })
    .flatten();
    if let Some((cell, dim)) = cached {
        *gc = cell;
        return dim;
    }

    let mut ft = FormatTree::new(None, None, FORMAT_NONE, format_flags::empty());
    ft.defaults(Some(c), Some(s), curw, Some(wp));
    let mut saved = grid_cell::ZERO;
    let name = if is_active {
        c"pane-active-border-style"
    } else {
        c"pane-border-style"
    };
    // The pane options inherit the window value.
    let Some(dim) = OptionsSource::Pane(wp).style_apply_dim(&mut saved, name, &mut ft) else {
        return 0;
    };
    drop(ft);
    with_state(|st| {
        st.panes.with_mut_any(wp, |p| {
            if is_active {
                p.active_border_gc = saved;
                p.active_border_dim = dim;
                p.active_border_gc_set = 1;
            } else {
                p.border_gc = saved;
                p.border_dim = dim;
                p.border_gc_set = 1;
            }
        })
    });
    *gc = saved;
    dim
}

/// Build the pane status line. `spans` are the status spans of the line of the scene, starting
/// with the first one of this pane. Return true if the status line changed.
pub fn window_make_pane_status(wp: PaneId, c: ClientId, width: u32, spans: &[redraw_span]) -> bool {
    let pane_status = window_pane_get_pane_status_id(wp);
    if pane_status == pane_status::PANE_STATUS_OFF as i32 || width == 0 {
        return false;
    }
    let Some(s) = with_client(c, client_session_id).flatten() else {
        return false;
    };
    let curw = session_curw(s);

    let mut ft = FormatTree::new(
        Some(c),
        None,
        (FORMAT_PANE | wp.0) as i32,
        format_flags::FORMAT_STATUS,
    );
    ft.defaults(Some(c), Some(s), curw, Some(wp));
    let Some(fmt) = OptionsSource::Pane(wp).string("pane-border-format") else {
        return false;
    };
    let expanded = ft.expand_time(&fmt);
    drop(ft);

    let mut gc = grid_cell::ZERO;
    let dim = window_pane_get_border_style(wp, c, &mut gc);
    let mut pane_lines = window_pane_get_pane_lines_id(wp);
    // With separate-active only the active pane has a border.
    if pane_window_id(wp).is_some_and(|w| {
        window_border_type_id(w) == PANE_BORDER_TYPE_SEPARATE_ACTIVE
            && window_active_id(w) != Some(wp)
    }) {
        pane_lines = pane_lines::PANE_LINES_SPACES;
    }
    let number = pane_number(wp);
    // The screen of the line is drawn with the pane in a scope of the table: the drawing reaches
    // no other server code.
    with_state(|st| {
        st.panes.with_mut(wp, |p| {
            let mut old = status_screen_replace(&mut p.status_screen, width, 1);
            p.status_screen.mode = mode_flag::empty();
            let mut ranges = Vec::new();
            {
                let mut writer = ScreenWriter::start(&mut p.status_screen);
                let mut out = writer.draw();
                let mut idx = 0;
                for i in 0..width {
                    let cell_type = redraw_get_status_border_cell_type(spans, &mut idx, i);
                    window_set_border_cell(pane_lines, cell_type, number, &mut gc);
                    out.cell(&gc);
                }
                gc.attr &= !grid_attr::GRID_ATTR_CHARSET;

                out.cursormove(0, 0);
                format_draw_to(&mut out, &gc, width, &expanded, Some(&mut ranges), false);
            }
            style_ranges_set(&mut p.border_status_line.ranges, ranges);
            p.border_status_line.set_expanded(&expanded);

            let old_dim = std::mem::replace(&mut p.status_dim, dim);
            let changed = dim != old_dim || !grid_compare(p.status_screen.grid(), old.grid());
            screen_free(&mut old);
            changed
        })
    })
    .unwrap_or(false)
}
