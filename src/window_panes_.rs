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
use crate::options_::{options_get_number___, options_get_string_};
use crate::*;

pub static WINDOW_PANES_MODE: window_mode = window_mode {
    name: "panes-mode",
    flags: WINDOW_MODE_HIDE_PANE_STATUS
        | WINDOW_MODE_NO_STACK
        | WINDOW_MODE_FILL_WINDOW
        | WINDOW_MODE_HIDE_SCROLLBARS,

    init: window_panes_init,
    free: window_panes_free,
    resize: window_panes_resize,
    key: Some(window_panes_key),
    default_format: None,
    update: None,
    style_changed: None,
    key_table: None,
    command: None,
    formats: None,
    get_screen: None,
};

/// Where a pane is in the preview. Only the id of the pane is kept: the pane can be gone when
/// the area is used.
struct window_panes_area {
    id: u32,
    x: u32,
    y: u32,
    sx: u32,
    sy: u32,
}

struct window_panes_modedata {
    wp: *mut window_pane,
    /// The session that was the target when the mode started; the mode holds a reference.
    session: *mut session,
    source_session: u32,
    source_window: u32,
    screen: screen,
    /// The screen of the pane from before the window was zoomed, drawn in its place in the
    /// preview; None if the window was zoomed already.
    preview: Option<Box<screen>>,

    timer: event,

    state: *mut args_command_state<'static>,
    delay: u32,
    ignore_keys: bool,
    /// None with -Z (the window is left as it is); else if the window was zoomed before.
    zoomed: Option<bool>,

    areas: Vec<window_panes_area>,
}

const WINDOW_PANES_BORDER_L: u8 = 0x1;
const WINDOW_PANES_BORDER_R: u8 = 0x2;
const WINDOW_PANES_BORDER_U: u8 = 0x4;
const WINDOW_PANES_BORDER_D: u8 = 0x8;

/// The direction of a line of the preview.
#[derive(Copy, Clone)]
enum window_panes_axis {
    Vertical,
    Horizontal,
}

impl window_panes_axis {
    /// The bits of a cell that has a cell before it on a line of this direction, and of one that
    /// has a cell after it.
    fn bits(self) -> (u8, u8) {
        match self {
            Self::Vertical => (WINDOW_PANES_BORDER_U, WINDOW_PANES_BORDER_D),
            Self::Horizontal => (WINDOW_PANES_BORDER_L, WINDOW_PANES_BORDER_R),
        }
    }

    /// The bits of a line that crosses a line of this direction.
    fn across(self) -> u8 {
        let other = match self {
            Self::Vertical => Self::Horizontal,
            Self::Horizontal => Self::Vertical,
        };
        let (before, after) = other.bits();
        before | after
    }

    /// The column and row of the cell at `pos` along a line that is at `at` across.
    fn xy(self, at: i32, pos: i32) -> (i32, i32) {
        match self {
            Self::Vertical => (at, pos),
            Self::Horizontal => (pos, at),
        }
    }
}

/// A line of the preview, at column or row `at`, from `start` to before `end`.
struct window_panes_line {
    axis: window_panes_axis,
    at: i32,
    start: i32,
    end: i32,
}

impl window_panes_line {
    fn new(axis: window_panes_axis, at: i32, start: i32, end: i32) -> Self {
        Self {
            axis,
            at,
            start,
            end,
        }
    }
}

/// The bits of the border cells of a preview of `sx` by `sy` cells.
struct window_panes_borders {
    map: Vec<u8>,
    sx: u32,
    sy: u32,
}

impl window_panes_borders {
    fn new(sx: u32, sy: u32) -> Self {
        Self {
            map: vec![0; sx as usize * sy as usize],
            sx,
            sy,
        }
    }

    /// The bits of a cell: none for a cell that is not in the preview.
    fn get(&self, x: i32, y: i32) -> u8 {
        let (x, y) = (x as u32, y as u32);
        // A row past the end is not in the map; a column past the end is in the next row.
        if x >= self.sx {
            return 0;
        }
        self.map
            .get(y as usize * self.sx as usize + x as usize)
            .copied()
            .unwrap_or_default()
    }

    fn mark(&mut self, x: i32, y: i32, mask: u8) {
        let (x, y) = (x as u32, y as u32);
        if x >= self.sx {
            return;
        }
        if let Some(cell) = self.map.get_mut(y as usize * self.sx as usize + x as usize) {
            *cell |= mask;
        }
    }

    /// The size of the preview along a line of the axis.
    fn len(&self, axis: window_panes_axis) -> i32 {
        match axis {
            window_panes_axis::Vertical => self.sy as i32,
            window_panes_axis::Horizontal => self.sx as i32,
        }
    }

    /// Mark the cells of a line, cut to the preview: each cell gets the bits for the cells next
    /// to it on the line. A cell outside the preview is not marked.
    fn mark_line(&mut self, line: &window_panes_line) {
        let (axis, at) = (line.axis, line.at);
        let start = line.start.max(0);
        let end = line.end.min(self.len(axis));

        let (before, after) = axis.bits();
        for pos in start..end {
            let (x, y) = axis.xy(at, pos);
            self.mark(x, y, window_panes_line_mask(pos, start, end, before, after));
        }
    }

    /// Join a line that ends at a line across it: the cells on both sides of the end get the bit
    /// that points at each other. A cell outside the preview has no bits.
    fn join_line(&mut self, line: &window_panes_line) {
        let (axis, at, start, end) = (line.axis, line.at, line.start, line.end);

        let (before, after) = axis.bits();
        let (x, y) = axis.xy(at, start.wrapping_sub(1));
        if self.get(x, y) & axis.across() != 0 {
            self.mark(x, y, after);
            let (x, y) = axis.xy(at, start);
            self.mark(x, y, before);
        }
        let (x, y) = axis.xy(at, end);
        if self.get(x, y) & axis.across() != 0 {
            self.mark(x, y, before);
            let (x, y) = axis.xy(at, end.wrapping_sub(1));
            self.mark(x, y, after);
        }
    }

    fn vline(&mut self, x: i32, y: i32, y2: i32) {
        self.mark_line(&window_panes_line::new(
            window_panes_axis::Vertical,
            x,
            y,
            y2,
        ));
    }

    fn hline(&mut self, x: i32, x2: i32, y: i32) {
        self.mark_line(&window_panes_line::new(
            window_panes_axis::Horizontal,
            y,
            x,
            x2,
        ));
    }
}

/// The bits of the cell at `pos` of a line from `start` to before `end`: `before` for a cell that
/// has one before it on the line, `after` for one that has one after it, both for a line of one
/// cell.
fn window_panes_line_mask(pos: i32, start: i32, end: i32, before: u8, after: u8) -> u8 {
    let mut mask = 0;
    if pos > start {
        mask |= before;
    }
    if pos.wrapping_add(1) < end {
        mask |= after;
    }
    if mask == 0 {
        mask = before | after;
    }
    mask
}

/// The border character for each combination of the L, R, U and D bits (L is bit 0, then R, U, D).
/// A cell with a bit on one side only is a straight line.
const WINDOW_PANES_BORDER_CELL_TYPES: [cell_type; 16] = {
    use cell_type::*;
    [
        CELL_NONE, CELL_LR, CELL_LR, CELL_LR, // none, L, R, LR
        CELL_UD, CELL_LU, CELL_RU, CELL_LRU, // U, LU, RU, LRU
        CELL_UD, CELL_LD, CELL_RD, CELL_LRD, // D, LD, RD, LRD
        CELL_UD, CELL_ULD, CELL_URD, CELL_LRUD, // UD, LUD, RUD, LRUD
    ]
};

fn window_panes_border_cell_type(mask: u8) -> cell_type {
    WINDOW_PANES_BORDER_CELL_TYPES[usize::from(mask & 0xf)]
}

/// Map a position of the window to the preview: the same if the preview is at least as big as
/// the window, else scaled down. The sums are unsigned, as in C.
fn window_panes_map(v: u32, o: u32, d: u32) -> i32 {
    if o <= d {
        return v as i32;
    }
    (v.wrapping_mul(d) / o) as i32
}

/// The place of a cell in the preview as x, y and size, if any of it is in the preview.
fn window_panes_place(
    g: &layout_geometry,
    osx: u32,
    osy: u32,
    dsx: u32,
    dsy: u32,
) -> Option<(u32, u32, u32, u32)> {
    // An empty preview is cut off below, by the test against its size.
    if osx == 0 || osy == 0 {
        return None;
    }

    let (x, y, mut x2, mut y2);
    if osx <= dsx && osy <= dsy {
        x = g.xoff as u32;
        y = g.yoff as u32;
        x2 = x.wrapping_add(g.sx);
        y2 = y.wrapping_add(g.sy);
    } else {
        x = (g.xoff as u32).wrapping_mul(dsx) / osx;
        y = (g.yoff as u32).wrapping_mul(dsy) / osy;
        x2 = (g.xoff as u32).wrapping_add(g.sx).wrapping_mul(dsx) / osx;
        y2 = (g.yoff as u32).wrapping_add(g.sy).wrapping_mul(dsy) / osy;
    }

    if x >= dsx || y >= dsy {
        return None;
    }
    if x2 <= x {
        x2 = x + 1;
    }
    if y2 <= y {
        y2 = y + 1;
    }
    x2 = x2.min(dsx);
    y2 = y2.min(dsy);

    Some((x, y, x2 - x, y2 - y))
}

/// The frame of a floating cell in the preview as left, top, right and bottom: the frame is
/// around the cell, so it is at -1 for a cell on the edge of the window.
fn window_panes_frame(
    g: &layout_geometry,
    osx: u32,
    osy: u32,
    dsx: u32,
    dsy: u32,
) -> (i32, i32, i32, i32) {
    let x = if g.xoff == 0 {
        -1
    } else {
        window_panes_map(g.xoff.wrapping_sub(1) as u32, osx, dsx)
    };
    let y = if g.yoff == 0 {
        -1
    } else {
        window_panes_map(g.yoff.wrapping_sub(1) as u32, osy, dsy)
    };
    let x2 = window_panes_map((g.xoff as u32).wrapping_add(g.sx), osx, dsx);
    let y2 = window_panes_map((g.yoff as u32).wrapping_add(g.sy), osy, dsy);
    (x, y, x2, y2)
}

/// Cut the body of a floating pane to the inside of its frame. None if nothing is left.
fn window_panes_clip(
    frame: (i32, i32, i32, i32),
    body: (u32, u32, u32, u32),
    dsx: u32,
    dsy: u32,
) -> Option<(u32, u32, u32, u32)> {
    let (x, y, x2, y2) = frame;
    let (mut bx, mut by) = (body.0 as i32, body.1 as i32);
    let mut bx2 = (bx as u32).wrapping_add(body.2).wrapping_sub(1) as i32;
    let mut by2 = (by as u32).wrapping_add(body.3).wrapping_sub(1) as i32;

    if x >= 0 && bx <= x {
        bx = x.wrapping_add(1);
    }
    if y >= 0 && by <= y {
        by = y.wrapping_add(1);
    }
    if (x2 as u32) < dsx && bx2 >= x2 {
        bx2 = x2.wrapping_sub(1);
    }
    if (y2 as u32) < dsy && by2 >= y2 {
        by2 = y2.wrapping_sub(1);
    }
    if bx2 < bx || by2 < by {
        return None;
    }

    Some((
        bx as u32,
        by as u32,
        bx2.wrapping_sub(bx).wrapping_add(1) as u32,
        by2.wrapping_sub(by).wrapping_add(1) as u32,
    ))
}

/// The index of the pane that a key selects: a digit, or a letter for panes 10 to 35. The whole
/// key code is compared, so a key with a modifier is no pane.
fn window_panes_key_index(mut key: key_code) -> Option<u32> {
    if ('0' as key_code..='9' as key_code).contains(&key) {
        return Some((key - '0' as key_code) as u32);
    }
    if key & KEYC_MASK_MODIFIERS != 0 {
        return None;
    }
    key &= KEYC_MASK_KEY;
    if !('a' as key_code..='z' as key_code).contains(&key) {
        return None;
    }
    Some(10 + (key - 'a' as key_code) as u32)
}

/// The id of the last (the topmost) area that has the position.
fn window_panes_find_area(areas: &[window_panes_area], x: u32, y: u32) -> Option<u32> {
    areas
        .iter()
        .rev()
        .find(|a| x >= a.x && x < a.x.wrapping_add(a.sx) && y >= a.y && y < a.y.wrapping_add(a.sy))
        .map(|a| a.id)
}

/// The window, and the session and winlink to show it for. The session where the mode started
/// stands in if the source session does not have the window.
unsafe fn window_panes_get_source(
    data: *mut window_panes_modedata,
) -> Option<(*mut session, *mut winlink, *mut window)> {
    unsafe {
        let w = window_find_by_id((*data).source_window);
        if w.is_null() {
            return None;
        }

        let mut s = session_find_by_id((*data).source_session).map_or(null_mut(), NonNull::as_ptr);
        let mut wl = null_mut();
        if !s.is_null() {
            wl = winlink_find_by_window(&raw mut (*s).windows, w)
                .map_or(null_mut(), NonNull::as_ptr);
        }
        if wl.is_null() {
            s = (*data).session;
        }
        if !s.is_null() {
            wl = winlink_find_by_window(&raw mut (*s).windows, w)
                .map_or(null_mut(), NonNull::as_ptr);
        }
        Some((s, wl, w))
    }
}

/// The session and winlink to expand formats for: the source of the preview, else the session
/// where the mode started.
unsafe fn window_panes_get_session(
    data: *mut window_panes_modedata,
) -> (*mut session, *mut winlink) {
    unsafe {
        match window_panes_get_source(data) {
            Some((s, wl, _)) => (s, wl),
            None => ((*data).session, (*(*data).session).curw),
        }
    }
}

/// The cell of a pane in the layout that it had before the window was zoomed.
unsafe fn window_panes_cell(wp: *mut window_pane) -> *mut layout_cell {
    unsafe {
        if (*wp).saved_layout_cell.is_null() {
            (*wp).layout_cell
        } else {
            (*wp).saved_layout_cell
        }
    }
}

unsafe fn window_panes_pane_floating(wp: *mut window_pane) -> bool {
    unsafe {
        let lc = window_panes_cell(wp);
        !lc.is_null() && (*lc).flags & LAYOUT_CELL_FLOATING != 0
    }
}

unsafe fn window_panes_pane_visible(wp: *mut window_pane) -> bool {
    unsafe { !(*wp).saved_layout_cell.is_null() || window_pane_is_visible(wp) }
}

/// The place of a pane in the preview as x, y and size. The line for the pane status is taken
/// off the pane.
unsafe fn window_panes_get_geometry(
    wp: *mut window_pane,
    root: *mut layout_cell,
    osx: u32,
    osy: u32,
    dsx: u32,
    dsy: u32,
) -> Option<(u32, u32, u32, u32)> {
    unsafe {
        let lc = window_panes_cell(wp);
        if lc.is_null() {
            return None;
        }
        let (x, mut y, sx, mut sy) = window_panes_place(&(*lc).g, osx, osy, dsx, dsy)?;

        let status = pane_status::try_from(window_get_pane_status((*wp).window))
            .unwrap_or(pane_status::PANE_STATUS_OFF);
        if layout_add_horizontal_border(root, lc, status) && sy > 1 {
            if status == pane_status::PANE_STATUS_TOP {
                y += 1;
            }
            sy -= 1;
        }
        Some((x, y, sx, sy))
    }
}

unsafe fn window_panes_get_border_cell(data: *mut window_panes_modedata) -> grid_cell {
    unsafe {
        let wp = (*data).wp;
        let s = (*data).session;
        let mut gc = GRID_DEFAULT_CELL;

        let ft = format_create_defaults(null_mut(), null_mut(), s, (*s).curw, wp);
        style_apply(
            &raw mut gc,
            (*(*wp).window).options_ptr(),
            c!("display-panes-border-style"),
            ft,
        );
        format_free(ft);
        gc
    }
}

unsafe fn window_panes_next_tiled_cell(lc: *mut layout_cell) -> *mut layout_cell {
    unsafe {
        let mut next = tailq_next(lc);
        while !next.is_null() {
            if (*next).flags & LAYOUT_CELL_FLOATING == 0 {
                return next;
            }
            next = tailq_next(next);
        }
        null_mut()
    }
}

/// Call `f` with the line between each tiled cell and the next one below `lc`.
unsafe fn window_panes_each_line(
    lc: *mut layout_cell,
    osx: u32,
    osy: u32,
    dsx: u32,
    dsy: u32,
    f: &mut impl FnMut(&window_panes_line),
) {
    unsafe {
        if (*lc).type_ == layout_type::LAYOUT_WINDOWPANE {
            return;
        }

        for lcchild in tailq_foreach(&raw mut (*lc).cells).map(NonNull::as_ptr) {
            window_panes_each_line(lcchild, osx, osy, dsx, dsy, f);
            if (*lcchild).flags & LAYOUT_CELL_FLOATING != 0 {
                continue;
            }
            if window_panes_next_tiled_cell(lcchild).is_null() {
                continue;
            }

            let left_right = (*lc).type_ == layout_type::LAYOUT_LEFTRIGHT;
            f(&window_panes_cell_line(
                left_right,
                &(*lc).g,
                &(*lcchild).g,
                (osx, osy),
                (dsx, dsy),
            ));
        }
    }
}

/// The line after the cell `cg` in its parent `g`: a vertical line at the right end of the cell
/// if the parent has its cells side by side, else a horizontal line at the bottom end, over the
/// whole parent.
fn window_panes_cell_line(
    left_right: bool,
    g: &layout_geometry,
    cg: &layout_geometry,
    (osx, osy): (u32, u32),
    (dsx, dsy): (u32, u32),
) -> window_panes_line {
    if left_right {
        window_panes_line {
            axis: window_panes_axis::Vertical,
            at: window_panes_map((cg.xoff as u32).wrapping_add(cg.sx), osx, dsx),
            start: window_panes_map(g.yoff as u32, osy, dsy),
            end: window_panes_map((g.yoff as u32).wrapping_add(g.sy), osy, dsy),
        }
    } else {
        window_panes_line {
            axis: window_panes_axis::Horizontal,
            at: window_panes_map((cg.yoff as u32).wrapping_add(cg.sy), osy, dsy),
            start: window_panes_map(g.xoff as u32, osx, dsx),
            end: window_panes_map((g.xoff as u32).wrapping_add(g.sx), osx, dsx),
        }
    }
}

/// Mark the line of the pane status of each pane that has one.
unsafe fn window_panes_mark_pane_status_borders(
    borders: &mut window_panes_borders,
    w: *mut window,
    root: *mut layout_cell,
    osx: u32,
    osy: u32,
    dsx: u32,
    dsy: u32,
) {
    unsafe {
        let status = pane_status::try_from(window_get_pane_status(w))
            .unwrap_or(pane_status::PANE_STATUS_OFF);
        if status != pane_status::PANE_STATUS_TOP && status != pane_status::PANE_STATUS_BOTTOM {
            return;
        }

        for wp in tailq_foreach::<_, discr_entry>(&raw mut (*w).panes).map(NonNull::as_ptr) {
            if !window_panes_pane_visible(wp) {
                continue;
            }

            let lc = window_panes_cell(wp);
            if lc.is_null() || !layout_add_horizontal_border(root, lc, status) {
                continue;
            }

            let g = &(*lc).g;
            let x = window_panes_map(g.xoff as u32, osx, dsx);
            let x2 = window_panes_map((g.xoff as u32).wrapping_add(g.sx), osx, dsx);
            let y = if status == pane_status::PANE_STATUS_TOP {
                window_panes_map(g.yoff as u32, osy, dsy)
            } else {
                window_panes_map((g.yoff as u32).wrapping_add(g.sy), osy, dsy).wrapping_sub(1)
            };
            borders.hline(x, x2, y);
        }
    }
}

/// The borders of a floating pane in the preview, if the pane is floating.
unsafe fn window_panes_get_floating_borders(
    wp: *mut window_pane,
    osx: u32,
    osy: u32,
    dsx: u32,
    dsy: u32,
) -> Option<(i32, i32, i32, i32)> {
    unsafe {
        let lc = window_panes_cell(wp);
        if lc.is_null() || (*lc).flags & LAYOUT_CELL_FLOATING == 0 {
            return None;
        }
        Some(window_panes_frame(&(*lc).g, osx, osy, dsx, dsy))
    }
}

/// Cut the body of a floating pane to the inside of its frame.
unsafe fn window_panes_clip_floating_pane(
    wp: *mut window_pane,
    osx: u32,
    osy: u32,
    dsx: u32,
    dsy: u32,
    body: (u32, u32, u32, u32),
) -> Option<(u32, u32, u32, u32)> {
    unsafe {
        match window_panes_get_floating_borders(wp, osx, osy, dsx, dsy) {
            Some(frame) => window_panes_clip(frame, body, dsx, dsy),
            None => Some(body),
        }
    }
}

/// Draw each cell that has a border bit with the character for its bits.
unsafe fn window_panes_draw_map(
    ctx: *mut screen_write_ctx,
    borders: &window_panes_borders,
    gc: &grid_cell,
) {
    unsafe {
        for yy in 0..borders.sy {
            for xx in 0..borders.sx {
                let mask = borders.get(xx as i32, yy as i32);
                if mask == 0 {
                    continue;
                }
                let cell_type = window_panes_border_cell_type(mask);
                let mut border_gc = *gc;
                border_gc.attr |= grid_attr::GRID_ATTR_CHARSET;
                utf8_set(&mut border_gc.data, CELL_BORDERS[cell_type as usize]);
                screen_write_cursormove(ctx, xx as i32, yy as i32, 0);
                screen_write_cell(ctx, &raw const border_gc);
            }
        }
    }
}

unsafe fn window_panes_draw_borders(
    ctx: *mut screen_write_ctx,
    w: *mut window,
    lc: *mut layout_cell,
    gc: &grid_cell,
    osx: u32,
    osy: u32,
    dsx: u32,
    dsy: u32,
) {
    unsafe {
        if dsx == 0 || dsy == 0 {
            return;
        }

        let mut borders = window_panes_borders::new(dsx, dsy);
        window_panes_each_line(lc, osx, osy, dsx, dsy, &mut |line| borders.mark_line(line));
        window_panes_mark_pane_status_borders(&mut borders, w, lc, osx, osy, dsx, dsy);
        window_panes_each_line(lc, osx, osy, dsx, dsy, &mut |line| borders.join_line(line));

        window_panes_draw_map(ctx, &borders, gc);
    }
}

unsafe fn window_panes_draw_floating_border(
    ctx: *mut screen_write_ctx,
    wp: *mut window_pane,
    gc: &grid_cell,
    osx: u32,
    osy: u32,
    dsx: u32,
    dsy: u32,
) {
    unsafe {
        if dsx == 0 || dsy == 0 {
            return;
        }
        let Some((x, y, x2, y2)) = window_panes_get_floating_borders(wp, osx, osy, dsx, dsy) else {
            return;
        };

        let mut borders = window_panes_borders::new(dsx, dsy);
        borders.hline(x, x2.wrapping_add(1), y);
        borders.hline(x, x2.wrapping_add(1), y2);
        borders.vline(x, y, y2.wrapping_add(1));
        borders.vline(x2, y, y2.wrapping_add(1));

        window_panes_draw_map(ctx, &borders, gc);
    }
}

/// Blank the area of a floating pane, with its frame.
unsafe fn window_panes_clear_floating_area(
    ctx: *mut screen_write_ctx,
    wp: *mut window_pane,
    osx: u32,
    osy: u32,
    dsx: u32,
    dsy: u32,
) {
    unsafe {
        let Some((mut x, mut y, mut x2, mut y2)) =
            window_panes_get_floating_borders(wp, osx, osy, dsx, dsy)
        else {
            return;
        };

        let gc = GRID_DEFAULT_CELL;
        if x < 0 {
            x = 0;
        }
        if y < 0 {
            y = 0;
        }
        if x2 as u32 >= dsx {
            x2 = dsx.wrapping_sub(1) as i32;
        }
        if y2 as u32 >= dsy {
            y2 = dsy.wrapping_sub(1) as i32;
        }
        if x2 < x || y2 < y {
            return;
        }

        for yy in y..=y2 {
            screen_write_cursormove(ctx, x, yy, 0);
            for _ in x..=x2 {
                screen_write_putc(ctx, &raw const gc, b' ');
            }
        }
    }
}

/// Draw the text of display-panes-format in the first line of the area of a pane.
unsafe fn window_panes_draw_format(
    data: *mut window_panes_modedata,
    ctx: *mut screen_write_ctx,
    wp: *mut window_pane,
    x: u32,
    y: u32,
    sx: u32,
    gc: &grid_cell,
) {
    unsafe {
        if sx == 0 {
            return;
        }
        let format = options_get_string_(
            (*(*(*data).wp).window).options_ptr(),
            "display-panes-format",
        );
        if *format == 0 {
            return;
        }

        let (s, wl) = window_panes_get_session(data);
        let expanded = format_single_cstr(null_mut(), format, null_mut(), s, wl, wp);
        if *expanded != 0 {
            screen_write_cursormove(ctx, x as i32, y as i32, 0);
            format_draw(ctx, gc, sx, &cstr_to_str(expanded), null_mut(), 0);
        }
        free_(expanded);
    }
}

/// How the number of a pane is drawn in its area.
#[derive(Debug, PartialEq)]
enum window_panes_number_layout {
    /// As text at the offset (x, y) in the area; the letter goes after the number if there is room,
    /// and the format in the first line.
    Text {
        x: u32,
        y: u32,
        letter: bool,
        format: bool,
    },
    /// As big digits from the offset (x, y); the format and the letter go in the lines below if
    /// there is room.
    Digits { x: u32, y: u32, below: bool },
}

/// Draw the number of a pane, as big digits if there is room, else as text. A letter shows
/// next to the number for panes 10 to 34.
unsafe fn window_panes_draw_number(
    data: *mut window_panes_modedata,
    ctx: *mut screen_write_ctx,
    wp: *mut window_pane,
    pane: u32,
    x: u32,
    y: u32,
    sx: u32,
    sy: u32,
) {
    unsafe {
        let oo = (*(*(*data).wp).window).options_ptr();

        let buf = pane.to_string();
        let len = buf.len() as u32;
        let letter = window_panes_pane_letter(pane);
        let llen = u32::from(letter.is_some());
        let format = *options_get_string_(oo, "display-panes-format") != 0;
        let Some(layout) = window_panes_number_layout(len, llen, sx, sy, format) else {
            return;
        };

        let (fgc, bgc) = window_panes_get_number_colours(data, wp);
        match layout {
            window_panes_number_layout::Text {
                x: ox,
                y: oy,
                letter: show_letter,
                format,
            } => {
                screen_write_cursormove(
                    ctx,
                    x.wrapping_add(ox) as i32,
                    y.wrapping_add(oy) as i32,
                    0,
                );
                screen_write_puts!(ctx, &raw const fgc, "{}", buf);
                if let Some(letter) = letter.filter(|_| show_letter) {
                    screen_write_puts!(ctx, &raw const fgc, " {}", letter);
                }
                if format {
                    window_panes_draw_format(data, ctx, wp, x, y, sx, &fgc);
                }
            }
            window_panes_number_layout::Digits {
                x: ox,
                y: oy,
                below,
            } => {
                let mut px = ox;
                for idx in buf
                    .bytes()
                    .filter(u8::is_ascii_digit)
                    .map(|b| usize::from(b - b'0'))
                {
                    window_panes_draw_digit(ctx, &bgc, idx, x.wrapping_add(px), y.wrapping_add(oy));
                    px += 6;
                }

                if !below {
                    return;
                }
                window_panes_draw_format(data, ctx, wp, x, y, sx, &fgc);
                if let Some(letter) = letter {
                    let cx = x.wrapping_add(px).wrapping_sub(llen).wrapping_sub(1);
                    let cy = y.wrapping_add(oy).wrapping_add(5);
                    screen_write_cursormove(ctx, cx as i32, cy as i32, 0);
                    screen_write_puts!(ctx, &raw const fgc, "{}", letter);
                }
            }
        }
    }
}

/// The letter that selects a pane with the number: panes 10 to 34 have one.
fn window_panes_pane_letter(pane: u32) -> Option<char> {
    if (10..35).contains(&pane) {
        Some(char::from(b'a' + (pane - 10) as u8))
    } else {
        None
    }
}

/// How the number of a pane fits in an area of `sx` by `sy` cells: `len` is the width of the
/// number and `llen` the width of the letter. None if the area is too narrow for the number.
fn window_panes_number_layout(
    len: u32,
    llen: u32,
    sx: u32,
    sy: u32,
    format: bool,
) -> Option<window_panes_number_layout> {
    if sx < len {
        return None;
    }

    let width = len * 6 - 1;
    if sx >= width && sy >= if format { 7 } else { 5 } {
        return Some(window_panes_number_layout::Digits {
            x: (sx - width) / 2,
            y: (sy - 5) / 2,
            below: sy > 6,
        });
    }

    let mut width = len;
    if llen != 0 && sx > len + llen {
        width += llen + 1;
    }
    Some(window_panes_number_layout::Text {
        x: (sx - width) / 2,
        y: sy / 2,
        letter: width > len,
        format: format && sy > 1,
    })
}

/// The colour of the text of the number of a pane, and of its big digits.
unsafe fn window_panes_get_number_colours(
    data: *mut window_panes_modedata,
    wp: *mut window_pane,
) -> (grid_cell, grid_cell) {
    unsafe {
        let (s, mut wl) = window_panes_get_session(data);
        if wl.is_null() {
            wl = (*s).curw;
        }
        let name = if (*(*wp).window).active == wp {
            c!("display-panes-active-colour")
        } else {
            c!("display-panes-colour")
        };
        let mut fgc = GRID_DEFAULT_CELL;
        let ft = format_create_defaults(null_mut(), null_mut(), s, wl, wp);
        style_apply(
            &raw mut fgc,
            (*(*(*data).wp).window).options_ptr(),
            name,
            ft,
        );
        format_free(ft);

        let mut bgc = GRID_DEFAULT_CELL;
        bgc.bg = fgc.fg;
        (fgc, bgc)
    }
}

/// Draw a big digit with its top left cell at the column x and row y.
unsafe fn window_panes_draw_digit(
    ctx: *mut screen_write_ctx,
    bgc: &grid_cell,
    idx: usize,
    x: u32,
    y: u32,
) {
    unsafe {
        for (j, row) in WINDOW_CLOCK_TABLE[idx].iter().enumerate() {
            for (i, &on) in row.iter().enumerate() {
                if on == 0 {
                    continue;
                }
                screen_write_cursormove(
                    ctx,
                    x.wrapping_add(i as u32) as i32,
                    y.wrapping_add(j as u32) as i32,
                    0,
                );
                screen_write_putc(ctx, bgc, b' ');
            }
        }
    }
}

/// Copy the screen of the pane of the mode, from before the window is zoomed: the zoom resizes
/// the pane, and then its screen shows other lines.
unsafe fn window_panes_set_preview(data: *mut window_panes_modedata) {
    unsafe {
        let src = &raw mut (*(*data).wp).base;
        let sx = screen_size_x(src);
        let sy = screen_size_y(src);

        // SAFETY: a zeroed screen is only used after screen_init and is freed with screen_free.
        let mut dst: Box<screen> = Box::new(zeroed());
        screen_init(&raw mut *dst, sx, sy, 0);
        let mut ctx: screen_write_ctx = zeroed();
        screen_write_start(&raw mut ctx, &raw mut *dst);
        screen_write_fast_copy(&raw mut ctx, src, 0, (*screen_grid(src)).hsize, sx, sy);
        screen_write_stop(&raw mut ctx);
        dst.mode = (*src).mode;
        dst.cx = (*src).cx;
        dst.cy = (*src).cy;
        (*data).preview = Some(dst);
    }
}

unsafe fn window_panes_draw_pane(
    data: *mut window_panes_modedata,
    ctx: *mut screen_write_ctx,
    wp: *mut window_pane,
    root: *mut layout_cell,
    osx: u32,
    osy: u32,
    dsx: u32,
    dsy: u32,
) {
    unsafe {
        if !window_panes_pane_visible(wp) {
            return;
        }
        let Some(body) = window_panes_get_geometry(wp, root, osx, osy, dsx, dsy) else {
            return;
        };
        let Some((x, y, sx, sy)) = window_panes_clip_floating_pane(wp, osx, osy, dsx, dsy, body)
        else {
            return;
        };
        let mut pane = 0;
        if window_pane_index(wp, &raw mut pane) != 0 {
            return;
        }
        (*data).areas.push(window_panes_area {
            id: (*wp).id,
            x,
            y,
            sx,
            sy,
        });

        screen_write_cursormove(ctx, x as i32, y as i32, 0);
        let mut s = &raw mut (*wp).base;
        if let Some(preview) = (*data).preview.as_deref_mut()
            && wp == (*data).wp
            && sx <= screen_size_x(preview)
            && sy <= screen_size_y(preview)
        {
            s = preview;
        }
        if osx <= dsx && osy <= dsy {
            screen_write_fast_copy(ctx, s, 0, (*screen_grid(s)).hsize, sx, sy);
        } else {
            screen_write_preview(ctx, s, sx, sy);
        }
        window_panes_draw_number(data, ctx, wp, pane, x, y, sx, sy);
    }
}

unsafe fn window_panes_draw_screen(wme: NonNull<window_mode_entry>) {
    unsafe {
        let data = (*wme.as_ptr()).data as *mut window_panes_modedata;

        // The session was destroyed and only the reference of the mode keeps it.
        if (*(*data).session).curw.is_null() {
            return;
        }
        let Some((_, _, w)) = window_panes_get_source(data) else {
            return;
        };
        let mut root = (*w).saved_layout_root;
        if root.is_null() {
            root = (*w).layout_root;
        }
        if root.is_null() {
            return;
        }

        let (osx, osy) = ((*root).g.sx, (*root).g.sy);
        let sx = screen_size_x(&raw const (*data).screen);
        let sy = screen_size_y(&raw const (*data).screen);

        (*data).areas.clear();
        let mut ctx: screen_write_ctx = zeroed();
        screen_write_start(&raw mut ctx, &raw mut (*data).screen);
        screen_write_clearscreen(&raw mut ctx, 8);
        for wp in tailq_foreach::<_, discr_entry>(&raw mut (*w).panes).map(NonNull::as_ptr) {
            if window_panes_pane_floating(wp) {
                continue;
            }
            window_panes_draw_pane(data, &raw mut ctx, wp, root, osx, osy, sx, sy);
        }
        let border_gc = window_panes_get_border_cell(data);
        window_panes_draw_borders(&raw mut ctx, w, root, &border_gc, osx, osy, sx, sy);
        for wp in
            tailq_foreach_reverse::<_, discr_zentry>(&raw mut (*w).z_index).map(NonNull::as_ptr)
        {
            if !window_panes_pane_floating(wp) {
                continue;
            }
            window_panes_clear_floating_area(&raw mut ctx, wp, osx, osy, sx, sy);
            window_panes_draw_pane(data, &raw mut ctx, wp, root, osx, osy, sx, sy);
            window_panes_draw_floating_border(&raw mut ctx, wp, &border_gc, osx, osy, sx, sy);
        }
        screen_write_stop(&raw mut ctx);

        (*(*data).wp).flags |= window_pane_flags::PANE_REDRAW;
    }
}

unsafe extern "C-unwind" fn window_panes_timer_callback(
    _fd: i32,
    _events: i16,
    wme: NonNull<window_mode_entry>,
) {
    unsafe { window_pane_reset_mode((*wme.as_ptr()).wp) }
}

unsafe fn window_panes_init(
    wme: NonNull<window_mode_entry>,
    item: *mut cmdq_item,
    _fs: *mut cmd_find_state,
    args: *mut args,
) -> *mut screen {
    unsafe {
        let wp = (*wme.as_ptr()).wp;
        let w = (*wp).window;
        let sx = screen_size_x(&raw const (*wp).base);
        let sy = screen_size_y(&raw const (*wp).base);

        if item.is_null() {
            return null_mut();
        }
        let self_ = cmdq_get_cmd(item);
        if self_.is_null() {
            return null_mut();
        }

        let source = cmdq_get_source(item);
        let target = cmdq_get_target(item);
        let s = (*target).s;

        let delay = if !args_has(args, 'd') {
            options_get_number___::<u32>(&*(*w).options_ptr(), "display-panes-time")
        } else {
            let mut cause = null_mut();
            let delay = args_strtonum(args, b'd', 0, i64::from(u32::MAX), &raw mut cause) as u32;
            if !cause.is_null() {
                cmdq_error!(item, "delay {}", _s(cause));
                free_(cause);
                return null_mut();
            }
            delay
        };

        // SAFETY: freed once by Box::from_raw in window_panes_free.
        let data = Box::leak(Box::new(window_panes_modedata {
            wp,
            session: s,
            source_session: 0,
            source_window: 0,
            screen: zeroed(),
            preview: None,
            timer: zeroed(),
            state: null_mut(),
            delay,
            ignore_keys: args_has(args, 'N'),
            zoomed: None,
            areas: Vec::new(),
        })) as *mut window_panes_modedata;
        (*wme.as_ptr()).data = data.cast();
        session_add_ref(s, c!("window_panes_init"));

        // The screen is needed before the zoom, which resizes the pane and so the mode.
        screen_init(&raw mut (*data).screen, sx, sy, 0);
        (*data).screen.mode &= !mode_flag::MODE_CURSOR;

        (*data).state =
            args_make_commands_prepare(self_, item, 0, c!("select-pane -t \"%%%\""), false, false);
        if args_has(args, 's') {
            (*data).source_session = (*(*source).s).id;
            (*data).source_window = (*(*source).w).id;
        } else {
            (*data).source_session = (*(*target).s).id;
            (*data).source_window = (*(*target).w).id;
        }

        if !args_has(args, 'Z') {
            if !(*w).flags.intersects(window_flag::ZOOMED) {
                window_panes_set_preview(data);
            }
            (*data).zoomed = Some(window_switch_zoom(wp));
        }

        evtimer_set(&raw mut (*data).timer, window_panes_timer_callback, wme);
        if (*data).delay != 0 {
            let tv = timeval {
                tv_sec: i64::from((*data).delay / 1000),
                tv_usec: ((*data).delay % 1000 * 1000) as libc::suseconds_t,
            };
            evtimer_add(&raw mut (*data).timer, &raw const tv);
        }

        window_panes_draw_screen(wme);
        &raw mut (*data).screen
    }
}

unsafe fn window_panes_free(wme: NonNull<window_mode_entry>) {
    unsafe {
        let data = (*wme.as_ptr()).data as *mut window_panes_modedata;
        let w = (*(*wme.as_ptr()).wp).window;

        evtimer_del(&raw mut (*data).timer);

        if (*data).zoomed == Some(false) {
            server_unzoom_window(w);
        }
        server_redraw_window(w);
        server_redraw_window_borders(w);
        server_status_window(w);

        if !(*data).state.is_null() {
            args_make_commands_free((*data).state);
        }
        if let Some(mut preview) = (*data).preview.take() {
            screen_free(&mut preview);
        }
        screen_free(&mut (*data).screen);
        session_remove_ref((*data).session, c!("window_panes_free"));

        // SAFETY: the data was made by Box::leak in window_panes_init and is freed once.
        drop(Box::from_raw(data));
    }
}

unsafe fn window_panes_resize(wme: NonNull<window_mode_entry>, sx: u32, sy: u32) {
    unsafe {
        let data = (*wme.as_ptr()).data as *mut window_panes_modedata;

        screen_resize(&mut (*data).screen, sx, sy, false);
        window_panes_draw_screen(wme);
    }
}

/// Run the template for the pane, for the client that pressed the key.
unsafe fn window_panes_run_command(
    data: *mut window_panes_modedata,
    c: *mut client,
    wp: *mut window_pane,
) {
    unsafe {
        let expanded = CString::new(format!("%{}", (*wp).id)).unwrap_or_default();
        let mut argv = [expanded.as_ptr().cast_mut().cast::<u8>()];
        let mut error = null_mut();

        let cmdlist = args_make_commands((*data).state, 1, argv.as_mut_ptr(), &raw mut error);
        if cmdlist.is_null() {
            cmdq_append(c, cmdq_get_error(error).as_ptr());
            free_(error);
        } else {
            let new_item = cmdq_get_command(cmdlist, null_mut());
            cmdq_append(c, new_item);
            cmd_list_free(cmdlist);
        }
    }
}

unsafe fn window_panes_find_pane(
    data: *mut window_panes_modedata,
    x: u32,
    y: u32,
) -> *mut window_pane {
    unsafe {
        match window_panes_find_area(&(*data).areas, x, y) {
            Some(id) => window_pane_find_by_id(id),
            None => null_mut(),
        }
    }
}

unsafe fn window_panes_key_pane(
    data: *mut window_panes_modedata,
    key: key_code,
) -> *mut window_pane {
    unsafe {
        let Some(index) = window_panes_key_index(key) else {
            return null_mut();
        };
        let Some((_, _, w)) = window_panes_get_source(data) else {
            return null_mut();
        };
        window_pane_at_index(w, index)
    }
}

unsafe fn window_panes_get_target(
    wme: NonNull<window_mode_entry>,
    key: key_code,
    m: *mut mouse_event,
) -> *mut window_pane {
    unsafe {
        let data = (*wme.as_ptr()).data as *mut window_panes_modedata;
        let (mut x, mut y) = (0, 0);

        if (*data).ignore_keys || (*(*data).session).curw.is_null() {
            return null_mut();
        }

        if KEYC_IS_MOUSE(key) {
            if key != KEYC_MOUSEDOWN1_PANE
                || m.is_null()
                || cmd_mouse_at((*wme.as_ptr()).wp, m, &raw mut x, &raw mut y, 0) != 0
            {
                return null_mut();
            }
            return window_panes_find_pane(data, x, y);
        }

        window_panes_key_pane(data, key)
    }
}

unsafe fn window_panes_key(
    wme: NonNull<window_mode_entry>,
    c: *mut client,
    _s: *mut session,
    _wl: *mut winlink,
    key: key_code,
    m: *mut mouse_event,
) {
    unsafe {
        let wp = (*wme.as_ptr()).wp;
        let data = (*wme.as_ptr()).data as *mut window_panes_modedata;

        if key == '\x1b' as key_code || key == 'q' as key_code {
            window_pane_reset_mode(wp);
            return;
        }

        let target = window_panes_get_target(wme, key, m);
        if target.is_null() {
            if !(*data).ignore_keys && !KEYC_IS_MOUSE(key) {
                window_pane_reset_mode(wp);
            }
            return;
        }

        if (*(*wp).window).flags.intersects(window_flag::ZOOMED) {
            window_unzoom((*wp).window, 1);
        }
        window_panes_run_command(data, c, target);
        window_pane_reset_mode(wp);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn geometry(xoff: i32, yoff: i32, sx: u32, sy: u32) -> layout_geometry {
        layout_geometry { sx, sy, xoff, yoff }
    }

    fn area(id: u32, x: u32, y: u32, sx: u32, sy: u32) -> window_panes_area {
        window_panes_area { id, x, y, sx, sy }
    }

    #[test]
    fn map_is_the_same_in_a_big_enough_preview_and_scaled_in_a_small_one() {
        assert_eq!(window_panes_map(7, 80, 80), 7);
        assert_eq!(window_panes_map(7, 80, 100), 7);
        assert_eq!(window_panes_map(40, 80, 40), 20);
        // The product wraps as an unsigned int does in C.
        assert_eq!(
            window_panes_map(u32::MAX, 80, 40),
            (u32::MAX.wrapping_mul(40) / 80) as i32
        );
    }

    #[test]
    fn place_of_a_cell_in_a_preview_of_the_same_size() {
        let g = geometry(10, 5, 20, 8);
        assert_eq!(window_panes_place(&g, 80, 24, 80, 24), Some((10, 5, 20, 8)));
        // The cell is cut to the preview.
        assert_eq!(window_panes_place(&g, 25, 10, 25, 10), Some((10, 5, 15, 5)));
    }

    #[test]
    fn place_of_a_cell_in_a_smaller_preview_is_scaled() {
        let g = geometry(40, 12, 40, 12);
        assert_eq!(window_panes_place(&g, 80, 24, 40, 12), Some((20, 6, 20, 6)));
        // A cell that scales to nothing is one cell big.
        assert_eq!(
            window_panes_place(&geometry(1, 1, 1, 1), 80, 24, 8, 4),
            Some((0, 0, 1, 1))
        );
    }

    #[test]
    fn place_is_none_for_an_empty_size_or_a_cell_outside_the_preview() {
        let g = geometry(10, 5, 20, 8);
        assert_eq!(window_panes_place(&g, 0, 24, 80, 24), None);
        assert_eq!(window_panes_place(&g, 80, 0, 80, 24), None);
        assert_eq!(window_panes_place(&g, 80, 24, 0, 24), None);
        assert_eq!(window_panes_place(&g, 80, 24, 80, 0), None);
        assert_eq!(
            window_panes_place(&geometry(80, 0, 4, 4), 80, 24, 80, 24),
            None
        );
        // A negative offset wraps to a big one, as in C.
        assert_eq!(
            window_panes_place(&geometry(-1, 0, 4, 4), 80, 24, 80, 24),
            None
        );
    }

    #[test]
    fn frame_of_a_floating_cell_is_around_it() {
        assert_eq!(
            window_panes_frame(&geometry(10, 5, 20, 8), 80, 24, 80, 24),
            (9, 4, 30, 13)
        );
        assert_eq!(
            window_panes_frame(&geometry(0, 0, 20, 8), 80, 24, 80, 24),
            (-1, -1, 20, 8)
        );
        assert_eq!(
            window_panes_frame(&geometry(1, 1, 20, 8), 80, 24, 80, 24),
            (0, 0, 21, 9)
        );
    }

    #[test]
    fn map_does_not_wrap_when_the_preview_is_as_big_as_the_window() {
        assert_eq!(window_panes_map(0x8000_0000, 2, 2), i32::MIN);
    }

    #[test]
    fn place_scales_only_when_the_preview_is_smaller_in_either_direction() {
        let g = geometry(40, 12, 10, 6);
        // narrower and taller: scaled by both ratios
        assert_eq!(window_panes_place(&g, 80, 24, 40, 24), Some((20, 12, 5, 6)));
        // wider and shorter
        assert_eq!(window_panes_place(&g, 80, 24, 80, 12), Some((40, 6, 10, 3)));
        // as big as the window: not scaled, and the sums wrap as C does
        assert_eq!(
            window_panes_place(&geometry(0x4000_0000, 0, 1, 1), 4, 4, 4, 4),
            None
        );
        assert_eq!(
            window_panes_place(&geometry(0, 0x4000_0000, 1, 1), 4, 4, 4, 4),
            None
        );
        // the edge of the preview is outside it
        assert_eq!(
            window_panes_place(&geometry(4, 0, 1, 1), 8, 8, 4, 4),
            Some((2, 0, 1, 1))
        );
        assert_eq!(window_panes_place(&geometry(4, 0, 1, 1), 4, 8, 4, 8), None);
        assert_eq!(window_panes_place(&geometry(0, 4, 1, 1), 8, 4, 8, 4), None);
        assert_eq!(window_panes_place(&geometry(0, 0, 1, 1), 8, 8, 0, 4), None);
    }

    #[test]
    fn clip_boundaries() {
        let f = (2, 2, 10, 10);
        // the body starts on the frame: moved in
        assert_eq!(
            window_panes_clip(f, (2, 5, 3, 3), 20, 20),
            Some((3, 5, 2, 3))
        );
        assert_eq!(
            window_panes_clip(f, (5, 2, 3, 3), 20, 20),
            Some((5, 3, 3, 2))
        );
        // a frame at 0 is a side too
        assert_eq!(
            window_panes_clip((0, 0, 10, 10), (0, 0, 3, 3), 20, 20),
            Some((1, 1, 2, 2))
        );
        // a body inside the frame is as it was
        assert_eq!(
            window_panes_clip(f, (5, 5, 3, 3), 20, 20),
            Some((5, 5, 3, 3))
        );
        // the body ends on the frame: moved in
        assert_eq!(
            window_panes_clip(f, (5, 5, 6, 6), 20, 20),
            Some((5, 5, 5, 5))
        );
        // the frame is at the edge of the preview: no side
        assert_eq!(
            window_panes_clip((2, 2, 20, 20), (15, 15, 11, 11), 20, 20),
            Some((15, 15, 11, 11))
        );
        // one cell is left
        assert_eq!(
            window_panes_clip((-1, -1, 10, 10), (5, 5, 1, 1), 20, 20),
            Some((5, 5, 1, 1))
        );
        // nothing is left in one direction
        assert_eq!(window_panes_clip(f, (0, 5, 2, 3), 20, 20), None);
        assert_eq!(window_panes_clip(f, (5, 0, 3, 2), 20, 20), None);
    }

    #[test]
    fn cells_next_to_the_preview_are_not_the_ones_of_the_next_line() {
        let mut b = window_panes_borders::new(3, 4);
        b.mark(0, 1, WINDOW_PANES_BORDER_U);
        assert_eq!(b.get(3, 0), 0);
        b.mark(3, 0, WINDOW_PANES_BORDER_D);
        assert_eq!(b.get(0, 1), WINDOW_PANES_BORDER_U);
        b.mark(-1, 0, WINDOW_PANES_BORDER_D);
        assert_eq!(b.get(2, 0), 0);
    }

    #[test]
    fn clip_cuts_the_body_to_the_inside_of_the_frame() {
        let frame = (9, 4, 30, 13);
        // The body is the whole cell: the frame is outside it.
        assert_eq!(
            window_panes_clip(frame, (10, 5, 20, 8), 80, 24),
            Some((10, 5, 20, 8))
        );
        // The body is the cell with the frame: it is cut at each side.
        assert_eq!(
            window_panes_clip(frame, (9, 4, 22, 10), 80, 24),
            Some((10, 5, 20, 8))
        );
        // A frame on the edge of the window has no left or top side to cut.
        assert_eq!(
            window_panes_clip((-1, -1, 20, 8), (0, 0, 21, 9), 80, 24),
            Some((0, 0, 20, 8))
        );
        // A frame at the edge of the preview has no right or bottom side to cut.
        assert_eq!(
            window_panes_clip((-1, -1, 20, 8), (0, 0, 20, 8), 20, 8),
            Some((0, 0, 20, 8))
        );
        // Nothing is left.
        assert_eq!(
            window_panes_clip((10, 4, 11, 13), (10, 5, 1, 8), 80, 24),
            None
        );
    }

    #[test]
    fn key_index_takes_digits_and_letters_without_modifiers() {
        assert_eq!(window_panes_key_index('0' as key_code), Some(0));
        assert_eq!(window_panes_key_index('9' as key_code), Some(9));
        assert_eq!(window_panes_key_index('a' as key_code), Some(10));
        assert_eq!(window_panes_key_index('z' as key_code), Some(35));
        assert_eq!(window_panes_key_index('A' as key_code), None);
        assert_eq!(window_panes_key_index('-' as key_code), None);
        assert_eq!(window_panes_key_index('a' as key_code | KEYC_CTRL), None);
        assert_eq!(window_panes_key_index(keyc::KEYC_UP as key_code), None);
    }

    #[test]
    fn find_area_gives_the_topmost_area_at_the_position() {
        let areas = [area(1, 0, 0, 10, 10), area(2, 5, 5, 10, 10)];
        assert_eq!(window_panes_find_area(&areas, 1, 1), Some(1));
        assert_eq!(window_panes_find_area(&areas, 6, 6), Some(2));
        assert_eq!(window_panes_find_area(&areas, 14, 14), Some(2));
        assert_eq!(window_panes_find_area(&areas, 15, 15), None);
        assert_eq!(window_panes_find_area(&[], 0, 0), None);
    }

    #[test]
    fn find_area_takes_each_edge_as_it_is() {
        let areas = [area(7, 2, 3, 4, 5)];
        // the corners inside
        assert_eq!(window_panes_find_area(&areas, 2, 3), Some(7));
        assert_eq!(window_panes_find_area(&areas, 5, 7), Some(7));
        // one cell outside on each side, the other direction inside
        assert_eq!(window_panes_find_area(&areas, 1, 4), None);
        assert_eq!(window_panes_find_area(&areas, 6, 4), None);
        assert_eq!(window_panes_find_area(&areas, 3, 2), None);
        assert_eq!(window_panes_find_area(&areas, 3, 8), None);
    }

    #[test]
    fn lines_get_the_bits_for_the_cells_that_they_cross() {
        let mut b = window_panes_borders::new(5, 5);
        b.vline(2, 0, 5);
        assert_eq!(b.get(2, 0), WINDOW_PANES_BORDER_D);
        assert_eq!(b.get(2, 2), WINDOW_PANES_BORDER_U | WINDOW_PANES_BORDER_D);
        assert_eq!(b.get(2, 4), WINDOW_PANES_BORDER_U);
        b.hline(0, 5, 2);
        assert_eq!(b.get(0, 2), WINDOW_PANES_BORDER_R);
        assert_eq!(
            b.get(2, 2),
            WINDOW_PANES_BORDER_U
                | WINDOW_PANES_BORDER_D
                | WINDOW_PANES_BORDER_L
                | WINDOW_PANES_BORDER_R
        );
        assert_eq!(
            window_panes_border_cell_type(b.get(2, 2)),
            cell_type::CELL_LRUD
        );
    }

    #[test]
    fn a_line_of_one_cell_has_both_bits() {
        let mut b = window_panes_borders::new(5, 5);
        b.vline(1, 3, 4);
        b.hline(3, 4, 1);
        assert_eq!(b.get(1, 3), WINDOW_PANES_BORDER_U | WINDOW_PANES_BORDER_D);
        assert_eq!(b.get(3, 1), WINDOW_PANES_BORDER_L | WINDOW_PANES_BORDER_R);
    }

    #[test]
    fn lines_outside_the_preview_are_cut_or_dropped() {
        let mut b = window_panes_borders::new(4, 4);
        b.vline(-1, 0, 4);
        b.vline(4, 0, 4);
        b.hline(0, 4, -1);
        b.hline(0, 4, 4);
        b.vline(1, 3, 3);
        assert!(b.map.iter().all(|&m| m == 0));
        b.vline(1, -2, 10);
        assert_eq!(b.get(1, 0), WINDOW_PANES_BORDER_D);
        assert_eq!(b.get(1, 1), WINDOW_PANES_BORDER_U | WINDOW_PANES_BORDER_D);
        assert_eq!(b.get(1, 3), WINDOW_PANES_BORDER_U);
        // A cell outside reads as empty.
        assert_eq!(b.get(9, 9), 0);
    }

    #[test]
    fn a_line_that_ends_at_a_line_of_the_other_direction_is_joined() {
        let mut b = window_panes_borders::new(5, 5);
        b.hline(0, 5, 0);
        b.vline(2, 1, 5);
        b.join_line(&window_panes_line {
            axis: window_panes_axis::Vertical,
            at: 2,
            start: 1,
            end: 5,
        });
        assert_eq!(
            b.get(2, 0),
            WINDOW_PANES_BORDER_L | WINDOW_PANES_BORDER_R | WINDOW_PANES_BORDER_D
        );
        assert_eq!(b.get(2, 1), WINDOW_PANES_BORDER_U | WINDOW_PANES_BORDER_D);
        assert_eq!(
            window_panes_border_cell_type(b.get(2, 0)),
            cell_type::CELL_LRD
        );

        let mut b = window_panes_borders::new(5, 5);
        b.vline(0, 0, 5);
        b.hline(1, 5, 2);
        b.join_line(&window_panes_line {
            axis: window_panes_axis::Horizontal,
            at: 2,
            start: 1,
            end: 5,
        });
        assert_eq!(
            b.get(0, 2),
            WINDOW_PANES_BORDER_U | WINDOW_PANES_BORDER_D | WINDOW_PANES_BORDER_R
        );
        assert_eq!(b.get(1, 2), WINDOW_PANES_BORDER_L | WINDOW_PANES_BORDER_R);
    }

    #[test]
    fn join_takes_a_cell_with_one_bit_across_as_a_line_across() {
        let line = window_panes_line::new(window_panes_axis::Vertical, 2, 1, 3);
        let mut b = window_panes_borders::new(5, 5);
        b.mark(2, 0, WINDOW_PANES_BORDER_L);
        b.mark(2, 3, WINDOW_PANES_BORDER_L);
        b.join_line(&line);
        assert_eq!(b.get(2, 0), WINDOW_PANES_BORDER_L | WINDOW_PANES_BORDER_D);
        assert_eq!(b.get(2, 1), WINDOW_PANES_BORDER_U);
        assert_eq!(b.get(2, 2), WINDOW_PANES_BORDER_D);
        assert_eq!(b.get(2, 3), WINDOW_PANES_BORDER_L | WINDOW_PANES_BORDER_U);

        // A cell on the same line as the line is not a line across it.
        let mut b = window_panes_borders::new(5, 5);
        b.mark(2, 0, WINDOW_PANES_BORDER_U | WINDOW_PANES_BORDER_D);
        b.mark(2, 3, WINDOW_PANES_BORDER_U | WINDOW_PANES_BORDER_D);
        b.join_line(&line);
        assert_eq!(b.get(2, 0), WINDOW_PANES_BORDER_U | WINDOW_PANES_BORDER_D);
        assert_eq!(b.get(2, 1), 0);
        assert_eq!(b.get(2, 2), 0);
        assert_eq!(b.get(2, 3), WINDOW_PANES_BORDER_U | WINDOW_PANES_BORDER_D);
    }

    #[test]
    fn join_reads_a_cell_outside_the_preview_as_empty() {
        let mut b = window_panes_borders::new(3, 3);
        for axis in [window_panes_axis::Horizontal, window_panes_axis::Vertical] {
            b.join_line(&window_panes_line {
                axis,
                at: 1,
                start: 9,
                end: 9,
            });
        }
        b.join_line(&window_panes_line {
            axis: window_panes_axis::Vertical,
            at: 9,
            start: 1,
            end: 2,
        });
        assert!(b.map.iter().all(|&m| m == 0));
    }

    #[test]
    fn border_cell_types_follow_the_bits() {
        use cell_type::*;
        let (l, r, u, d) = (
            WINDOW_PANES_BORDER_L,
            WINDOW_PANES_BORDER_R,
            WINDOW_PANES_BORDER_U,
            WINDOW_PANES_BORDER_D,
        );
        assert!(window_panes_border_cell_type(l | r | u | d) == CELL_LRUD);
        assert!(window_panes_border_cell_type(l | r | u) == CELL_LRU);
        assert!(window_panes_border_cell_type(l | r | d) == CELL_LRD);
        assert!(window_panes_border_cell_type(l | r) == CELL_LR);
        assert!(window_panes_border_cell_type(l) == CELL_LR);
        assert!(window_panes_border_cell_type(r) == CELL_LR);
        assert!(window_panes_border_cell_type(l | u | d) == CELL_ULD);
        assert!(window_panes_border_cell_type(l | u) == CELL_LU);
        assert!(window_panes_border_cell_type(l | d) == CELL_LD);
        assert!(window_panes_border_cell_type(r | u | d) == CELL_URD);
        assert!(window_panes_border_cell_type(r | u) == CELL_RU);
        assert!(window_panes_border_cell_type(r | d) == CELL_RD);
        assert!(window_panes_border_cell_type(u | d) == CELL_UD);
        assert!(window_panes_border_cell_type(u) == CELL_UD);
        assert!(window_panes_border_cell_type(d) == CELL_UD);
        assert!(window_panes_border_cell_type(0) == CELL_NONE);
    }

    #[test]
    fn number_layout_picks_digits_or_text() {
        use window_panes_number_layout::*;
        // too narrow for the number
        assert_eq!(window_panes_number_layout(2, 0, 1, 10, false), None);
        // room for big digits, none below them
        assert_eq!(
            window_panes_number_layout(1, 0, 5, 5, false),
            Some(Digits {
                x: 0,
                y: 0,
                below: false
            })
        );
        // room for the format line and the letter below the digits
        assert_eq!(
            window_panes_number_layout(2, 1, 20, 9, true),
            Some(Digits {
                x: 4,
                y: 2,
                below: true
            })
        );
        // the format needs 7 lines: fall back to text, in the middle, with the letter
        assert_eq!(
            window_panes_number_layout(2, 1, 20, 5, true),
            Some(Text {
                x: 8,
                y: 2,
                letter: true,
                format: true
            })
        );
        // as wide as the number: text
        assert_eq!(
            window_panes_number_layout(2, 0, 2, 1, false),
            Some(Text {
                x: 0,
                y: 0,
                letter: false,
                format: false
            })
        );
        // six lines are enough for digits and no more
        assert_eq!(
            window_panes_number_layout(1, 0, 5, 6, false),
            Some(Digits {
                x: 0,
                y: 0,
                below: false
            })
        );
        // the width of the number and the letter is rounded down in the middle
        assert_eq!(
            window_panes_number_layout(2, 1, 21, 5, true),
            Some(Text {
                x: 8,
                y: 2,
                letter: true,
                format: true
            })
        );
        // no room for the letter, one line: no format
        assert_eq!(
            window_panes_number_layout(2, 1, 3, 1, true),
            Some(Text {
                x: 0,
                y: 0,
                letter: false,
                format: false
            })
        );
    }

    #[test]
    fn pane_letters_are_for_panes_10_to_34() {
        assert_eq!(window_panes_pane_letter(9), None);
        assert_eq!(window_panes_pane_letter(10), Some('a'));
        assert_eq!(window_panes_pane_letter(34), Some('y'));
        assert_eq!(window_panes_pane_letter(35), None);
    }

    #[test]
    fn cell_line_follows_the_parent_direction() {
        let parent = geometry(0, 0, 10, 8);
        let child = geometry(0, 0, 4, 8);
        let v = window_panes_cell_line(true, &parent, &child, (10, 8), (10, 8));
        assert!(matches!(v.axis, window_panes_axis::Vertical));
        assert_eq!((v.at, v.start, v.end), (4, 0, 8));
        let child = geometry(0, 0, 10, 3);
        let h = window_panes_cell_line(false, &parent, &child, (10, 8), (10, 8));
        assert!(matches!(h.axis, window_panes_axis::Horizontal));
        assert_eq!((h.at, h.start, h.end), (3, 0, 10));
    }
}
