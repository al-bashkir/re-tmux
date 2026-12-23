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

use crate::options_::*;
use crate::*;

pub static WINDOW_PANES_MODE: window_mode = window_mode {
    name: "panes-mode",
    flags: WINDOW_MODE_HIDE_PANE_STATUS
        | WINDOW_MODE_NO_STACK
        | WINDOW_MODE_FILL_WINDOW
        | WINDOW_MODE_HIDE_SCROLLBARS,

    default_format: None,
    ops: ModeOps {
        init: window_panes_init,
        free: window_panes_free,
        resize: window_panes_resize,
        key: Some(window_panes_key),
        update: None,
        style_changed: None,
        key_table: None,
        command: None,
        formats: None,
        get_screen: None,
        with_screen: window_panes_with_screen,
    },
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

/// The pane of the mode and the objects that the preview is for.
#[derive(Clone, Copy)]
struct PanesTarget {
    pane: PaneId,
    /// The session that was the target when the mode started; the mode holds a reference.
    session: SessionId,
    source_session: SessionId,
    source_window: WindowId,
}

/// What the display-panes mode keeps for a pane (`ModeData::Panes`).
pub struct PanesMode {
    target: PanesTarget,
    /// The screen of the mode. It is in a box, so the pointer that the pane keeps stays valid. It
    /// leaves the data while the mode draws on it.
    screen: Option<Box<screen>>,
    /// The screen of the pane from before the window was zoomed, drawn in its place in the
    /// preview; None if the window was zoomed already.
    preview: Option<Box<screen>>,

    /// Fires when the time of the mode is over (the argument has the ID of the mode in its bits).
    timer: Timer,

    /// The state to make the command for the chosen pane. It leaves the data while it makes one.
    state: Option<args_command_state<'static>>,
    /// With -P: the client that started the mode, which gets the chosen pane. Holds a reference.
    client: Option<ClientId>,
    /// With -P: the item that waits for the mode to end.
    item: Option<CmdqItemId>,
    ignore_keys: bool,
    /// None with -Z (the window is left as it is); else if the window was zoomed before.
    zoomed: Option<bool>,

    areas: Vec<window_panes_area>,
    /// The reference to the session of the target: it goes when the data goes, after the rest.
    _session: Held<SessionId>,
}

/// Run a function on the data of a display-panes mode. It gets no call if the mode is gone. The
/// scope of the table lasts for the function only: it calls no server code.
fn with_data<R>(mode: ModeId, f: impl FnOnce(&mut PanesMode) -> R) -> Option<R> {
    with_state(|st| {
        st.modes.with_mut_any(mode, |wme| match &mut wme.mode_data {
            ModeData::Panes(data) => Some(f(data)),
            _ => None,
        })
    })
    .flatten()
}

/// Run `f` on the screen of a display-panes mode (the screen that its pane shows). It gets no call
/// if the mode is gone, or if it has no screen (it is out of the mode).
fn window_panes_with_screen(mode: ModeId, f: &mut dyn FnMut(&mut screen)) {
    with_data(mode, |data| {
        if let Some(s) = data.screen.as_deref_mut() {
            f(s);
        }
    });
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

/// The window of the preview, and the session and winlink to show it for. The session where the
/// mode started stands in if the source session does not have the window.
struct PanesSource {
    session: SessionId,
    winlink: Option<WinlinkId>,
    window: WindowId,
}

/// The source of the preview, or None if its window is gone.
fn window_panes_get_source(t: &PanesTarget) -> Option<PanesSource> {
    if !window_exists(t.source_window) {
        return None;
    }

    let source_live = session_exists(t.source_session);
    let winlink = source_live
        .then(|| session_winlink_for_window(t.source_session, t.source_window))
        .flatten();
    let (session, winlink) = match winlink {
        Some(_) => (t.source_session, winlink),
        None => (
            t.session,
            session_winlink_for_window(t.session, t.source_window),
        ),
    };
    Some(PanesSource {
        session,
        winlink,
        window: t.source_window,
    })
}

/// The session and winlink to expand formats for: the source of the preview, else the session
/// where the mode started.
fn window_panes_get_session(t: &PanesTarget) -> (SessionId, Option<WinlinkId>) {
    match window_panes_get_source(t) {
        Some(source) => (source.session, source.winlink),
        None => (t.session, session_curw(t.session)),
    }
}

/// The cell of a pane in the layout that it had before the window was zoomed, with its window.
fn window_panes_cell(wp: PaneId) -> Option<(WindowId, LayoutCellId)> {
    let saved = with_state(|st| st.panes.with_any(wp, |p| p.saved_layout_cell.is_some()))?;
    let cell = if saved {
        layout_pane_saved_cell(wp)
    } else {
        layout_pane_cell(wp)
    };
    cell.filter(|&(w, lc)| layout_cell_flags(w, lc).is_some())
}

fn window_panes_pane_floating(wp: PaneId) -> bool {
    window_panes_cell(wp)
        .and_then(|(w, lc)| layout_cell_flags(w, lc))
        .is_some_and(|flags| flags & LAYOUT_CELL_FLOATING != 0)
}

fn window_panes_pane_visible(wp: PaneId) -> bool {
    with_state(|st| st.panes.with_any(wp, |p| p.saved_layout_cell.is_some())) == Some(true)
        || window_pane_is_visible_id(wp)
}

/// The place of a pane in the preview as x, y and size. The separate borders, or else the line
/// for the pane status, are taken off the pane.
fn window_panes_get_geometry(
    wp: PaneId,
    root: LayoutCellId,
    osx: u32,
    osy: u32,
    dsx: u32,
    dsy: u32,
) -> Option<(u32, u32, u32, u32)> {
    let (w, lc) = window_panes_cell(wp)?;
    let g = layout_cell_geometry(w, lc)?;
    let pane_w = pane_window_id(wp)?;
    let separate = window_border_type_is_separate_id(pane_w);
    // A single pane cannot be zoomed: the screen of the mode is already inside the border of the
    // pane, so the pane fills it.
    let zoomed_away =
        with_state(|st| st.panes.with_any(wp, |p| p.saved_layout_cell.is_some())) == Some(true);
    if !zoomed_away
        && separate
        && window_count_panes_id(pane_w, false) == 1
        && osx != 0
        && osy != 0
        && dsx != 0
        && dsy != 0
    {
        return Some((0, 0, dsx, dsy));
    }
    let (mut x, mut y, mut sx, mut sy) = window_panes_place(&g, osx, osy, dsx, dsy)?;

    if separate {
        let env = layout_window_env(pane_w)?;
        let mut place = layout_geometry {
            sx,
            sy,
            xoff: x as i32,
            yoff: y as i32,
        };
        read_tree(w, |t| t.apply_borders(Some(root), lc, &env, &mut place));
        (x, y, sx, sy) = (place.xoff as u32, place.yoff as u32, place.sx, place.sy);
    }

    let status = pane_status::try_from(window_get_pane_status_id(pane_w))
        .unwrap_or(pane_status::PANE_STATUS_OFF);
    if !separate && layout_add_horizontal_border(w, Some(root), lc, status) && sy > 1 {
        if status == pane_status::PANE_STATUS_TOP {
            y += 1;
        }
        sy -= 1;
    }
    Some((x, y, sx, sy))
}

/// The cell of the borders between the panes of the preview.
fn window_panes_get_border_cell(t: &PanesTarget, window: WindowId) -> grid_cell {
    let mut ft = FormatTree::new(None, None, FORMAT_NONE, format_flags::empty());
    ft.defaults(None, Some(t.session), session_curw(t.session), Some(t.pane));
    tree_style_cell_of(
        StyleOwner::Window(window),
        "display-panes-border-style",
        Some(&mut ft),
    )
}

/// Call `f` with the line between each tiled cell and the next one below `lc`.
fn window_panes_each_line(
    w: WindowId,
    lc: LayoutCellId,
    (osx, osy): (u32, u32),
    (dsx, dsy): (u32, u32),
    f: &mut impl FnMut(&window_panes_line),
) {
    layout_each_tiled_gap(w, lc, &mut |type_, g, cg| {
        let left_right = type_ == layout_type::LAYOUT_LEFTRIGHT;
        f(&window_panes_cell_line(
            left_right,
            g,
            cg,
            (osx, osy),
            (dsx, dsy),
        ));
    });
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
fn window_panes_mark_pane_status_borders(
    borders: &mut window_panes_borders,
    w: WindowId,
    root: LayoutCellId,
    osx: u32,
    osy: u32,
    dsx: u32,
    dsy: u32,
) {
    let status =
        pane_status::try_from(window_get_pane_status_id(w)).unwrap_or(pane_status::PANE_STATUS_OFF);
    if status != pane_status::PANE_STATUS_TOP && status != pane_status::PANE_STATUS_BOTTOM {
        return;
    }

    for wp in window_pane_ids_of(w, PaneList::Panes) {
        if !window_panes_pane_visible(wp) {
            continue;
        }

        let Some((cw, lc)) = window_panes_cell(wp) else {
            continue;
        };
        if !layout_add_horizontal_border(cw, Some(root), lc, status) {
            continue;
        }
        let Some(g) = layout_cell_geometry(cw, lc) else {
            continue;
        };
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

/// The borders of a floating pane in the preview, if the pane is floating.
fn window_panes_get_floating_borders(
    wp: PaneId,
    osx: u32,
    osy: u32,
    dsx: u32,
    dsy: u32,
) -> Option<(i32, i32, i32, i32)> {
    let (w, lc) = window_panes_cell(wp)?;
    if layout_cell_flags(w, lc)? & LAYOUT_CELL_FLOATING == 0 {
        return None;
    }
    Some(window_panes_frame(
        &layout_cell_geometry(w, lc)?,
        osx,
        osy,
        dsx,
        dsy,
    ))
}

/// Cut the body of a floating pane to the inside of its frame.
fn window_panes_clip_floating_pane(
    wp: PaneId,
    osx: u32,
    osy: u32,
    dsx: u32,
    dsy: u32,
    body: (u32, u32, u32, u32),
) -> Option<(u32, u32, u32, u32)> {
    match window_panes_get_floating_borders(wp, osx, osy, dsx, dsy) {
        Some(frame) => window_panes_clip(frame, body, dsx, dsy),
        None => Some(body),
    }
}

/// Draw each cell that has a border bit with the character for its bits.
fn window_panes_draw_map(w: &mut ScreenWriter, borders: &window_panes_borders, gc: &grid_cell) {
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
            w.cursormove(xx as i32, yy as i32);
            w.cell(&border_gc);
        }
    }
}

fn window_panes_draw_borders(
    w: &mut ScreenWriter,
    window: WindowId,
    lc: LayoutCellId,
    gc: &grid_cell,
    osx: u32,
    osy: u32,
    dsx: u32,
    dsy: u32,
) {
    if dsx == 0 || dsy == 0 {
        return;
    }

    let mut borders = window_panes_borders::new(dsx, dsy);
    let (os, ds) = ((osx, osy), (dsx, dsy));
    if !window_border_type_is_separate_id(window) {
        window_panes_each_line(window, lc, os, ds, &mut |line| borders.mark_line(line));
        window_panes_mark_pane_status_borders(&mut borders, window, lc, osx, osy, dsx, dsy);
        window_panes_each_line(window, lc, os, ds, &mut |line| borders.join_line(line));
    } else if window_count_panes_id(window, false) > 1 {
        window_panes_mark_separate_borders(&mut borders, window, lc, osx, osy, dsx, dsy);
    }

    window_panes_draw_map(w, &borders, gc);
}

/// Mark a full rectangle around each tiled pane for separate borders.
fn window_panes_mark_separate_borders(
    borders: &mut window_panes_borders,
    w: WindowId,
    root: LayoutCellId,
    osx: u32,
    osy: u32,
    dsx: u32,
    dsy: u32,
) {
    for wp in window_pane_ids_of(w, PaneList::Panes) {
        if window_panes_pane_floating(wp) {
            continue;
        }
        let Some((x, y, sx, sy)) = window_panes_get_geometry(wp, root, osx, osy, dsx, dsy) else {
            continue;
        };
        let (left, top) = (x as i32 - 1, y as i32 - 1);
        let (right, bottom) = ((x as i32).wrapping_add(sx as i32), y as i32 + sy as i32);
        // The lines outside the preview are not marked.
        borders.hline(left, right + 1, top);
        borders.hline(left, right + 1, bottom);
        borders.vline(left, top, bottom + 1);
        borders.vline(right, top, bottom + 1);
    }
}

fn window_panes_draw_floating_border(
    w: &mut ScreenWriter,
    wp: PaneId,
    gc: &grid_cell,
    osx: u32,
    osy: u32,
    dsx: u32,
    dsy: u32,
) {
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

    window_panes_draw_map(w, &borders, gc);
}

/// Blank the area of a floating pane, with its frame.
fn window_panes_clear_floating_area(
    w: &mut ScreenWriter,
    wp: PaneId,
    osx: u32,
    osy: u32,
    dsx: u32,
    dsy: u32,
) {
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
        w.cursormove(x, yy);
        for _ in x..=x2 {
            w.putc(&gc, b' ');
        }
    }
}

/// What a draw of the preview needs: the screen of the mode (as a writer), the places of the panes
/// so far and the sizes of the layout and of the screen.
struct PanesPaint<'a> {
    t: PanesTarget,
    /// The window of the pane of the mode: its options give the styles and the format.
    window: WindowId,
    w: ScreenWriter<'a>,
    preview: Option<Box<screen>>,
    areas: Vec<window_panes_area>,
    root: LayoutCellId,
    /// The size of the layout.
    os: (u32, u32),
    /// The size of the screen.
    ds: (u32, u32),
}

/// The text of the option display-panes-format.
fn window_panes_format(window: WindowId) -> Vec<u8> {
    options_read(&[OptionsOwner::Window(window)], |oo| {
        oo.first()
            .map_or_else(Vec::new, |oo| oo.string("display-panes-format"))
    })
    .unwrap_or_default()
}

/// Draw the text of display-panes-format in the first line of the area of a pane.
fn window_panes_draw_format(
    p: &mut PanesPaint,
    wp: PaneId,
    x: u32,
    y: u32,
    sx: u32,
    gc: &grid_cell,
) {
    if sx == 0 {
        return;
    }
    let format = window_panes_format(p.window);
    if format.is_empty() {
        return;
    }

    let (s, wl) = window_panes_get_session(&p.t);
    let mut ft = FormatTree::new(None, None, FORMAT_NONE, format_flags::empty());
    ft.defaults(None, Some(s), wl, Some(wp));
    let expanded = ft.expand(&format);
    drop(ft);
    let expanded = until_nul(&expanded);
    if !expanded.is_empty() {
        p.w.cursormove(x as i32, y as i32);
        p.w.draw_format(gc, sx, expanded, 0);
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
fn window_panes_draw_number(
    p: &mut PanesPaint,
    wp: PaneId,
    pane: u32,
    x: u32,
    y: u32,
    sx: u32,
    sy: u32,
) {
    let buf = pane.to_string();
    let len = buf.len() as u32;
    let letter = window_panes_pane_letter(pane);
    let llen = u32::from(letter.is_some());
    let format = !window_panes_format(p.window).is_empty();
    let Some(layout) = window_panes_number_layout(len, llen, sx, sy, format) else {
        return;
    };

    let (fgc, bgc) = window_panes_get_number_colours(p, wp);
    match layout {
        window_panes_number_layout::Text {
            x: ox,
            y: oy,
            letter: show_letter,
            format,
        } => {
            p.w.cursormove(x.wrapping_add(ox) as i32, y.wrapping_add(oy) as i32);
            p.w.puts(&fgc, &buf);
            if let Some(letter) = letter.filter(|_| show_letter) {
                p.w.puts(&fgc, &format!(" {letter}"));
            }
            if format {
                window_panes_draw_format(p, wp, x, y, sx, &fgc);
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
                window_panes_draw_digit(
                    &mut p.w,
                    &bgc,
                    idx,
                    x.wrapping_add(px),
                    y.wrapping_add(oy),
                );
                px += 6;
            }

            if !below {
                return;
            }
            window_panes_draw_format(p, wp, x, y, sx, &fgc);
            if let Some(letter) = letter {
                let cx = x.wrapping_add(px).wrapping_sub(llen).wrapping_sub(1);
                let cy = y.wrapping_add(oy).wrapping_add(5);
                p.w.cursormove(cx as i32, cy as i32);
                p.w.puts(&fgc, &letter.to_string());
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
fn window_panes_get_number_colours(p: &PanesPaint, wp: PaneId) -> (grid_cell, grid_cell) {
    let (s, wl) = window_panes_get_session(&p.t);
    let wl = wl.or_else(|| session_curw(s));
    let active = pane_window_id(wp).and_then(window_active_id) == Some(wp);
    let name = if active {
        "display-panes-active-colour"
    } else {
        "display-panes-colour"
    };
    let mut ft = FormatTree::new(None, None, FORMAT_NONE, format_flags::empty());
    ft.defaults(None, Some(s), wl, Some(wp));
    let fgc = tree_style_cell_of(StyleOwner::Window(p.window), name, Some(&mut ft));
    drop(ft);

    let mut bgc = GRID_DEFAULT_CELL;
    bgc.bg = fgc.fg;
    (fgc, bgc)
}

/// Draw a big digit with its top left cell at the column x and row y.
fn window_panes_draw_digit(w: &mut ScreenWriter, bgc: &grid_cell, idx: usize, x: u32, y: u32) {
    for (j, row) in WINDOW_CLOCK_TABLE[idx].iter().enumerate() {
        for (i, &on) in row.iter().enumerate() {
            if on == 0 {
                continue;
            }
            w.cursormove(
                x.wrapping_add(i as u32) as i32,
                y.wrapping_add(j as u32) as i32,
            );
            w.putc(bgc, b' ');
        }
    }
}

/// Copy the screen of the pane of the mode, from before the window is zoomed: the zoom resizes
/// the pane, and then its screen shows other lines.
fn window_panes_set_preview(mode: ModeId) {
    let Some(pane) = with_data(mode, |data| data.target.pane) else {
        return;
    };
    // The screen that the pane shows now: the mode is not on the screen yet.
    let preview = with_state(|st| {
        st.panes.with_mut_any(pane, |wp| {
            window_pane_with_shown_screen(wp, |src| {
                let (sx, sy) = (src.grid().sx, src.grid().sy);

                let mut dst = Box::new(screen_new(sx, sy, 0));
                window_panes_copy_screen(&mut ScreenWriter::start(&mut dst), src, (0, 0), sx, sy);
                dst.mode = src.mode;
                dst.cx = src.cx;
                dst.cy = src.cy;
                dst
            })
        })
    })
    .flatten();
    if let Some(preview) = preview {
        with_data(mode, |data| data.preview = Some(preview));
    }
}

/// Copy `sx` by `sy` cells of a screen, with its selection, to the cursor, which is at `at`.
fn window_panes_copy_screen(w: &mut ScreenWriter, src: &screen, at: (u32, u32), sx: u32, sy: u32) {
    w.fast_copy(src, 0, src.grid().hsize, sx, sy);
    if src.sel.is_none() {
        return;
    }
    for y in 0..sy.min(src.grid().sy) {
        for x in 0..sx.min(src.grid().sx) {
            if !screen_check_selection(src, x, y) {
                continue;
            }
            let gc = grid_view_get_cell(src.grid(), x, y);
            let mut sel = gc;
            if !screen_select_cell(src, &mut sel, &gc) {
                continue;
            }
            sel.flags &= !grid_flag::SELECTED;
            w.cursormove((at.0 + x) as i32, (at.1 + y) as i32);
            w.cell(&sel);
        }
    }
    w.cursormove(at.0 as i32, at.1 as i32);
}

/// Copy `sx` by `sy` cells of the screen of a pane to the cursor, which is at `at`: the cells as
/// they are if the preview is not smaller than the window, else a part of them.
fn window_panes_copy(
    w: &mut ScreenWriter,
    src: &screen,
    at: (u32, u32),
    whole: bool,
    sx: u32,
    sy: u32,
) {
    if whole {
        window_panes_copy_screen(w, src, at, sx, sy);
    } else {
        w.preview(src, sx, sy);
    }
}

fn window_panes_draw_pane(p: &mut PanesPaint, wp: PaneId) {
    let (root, (osx, osy), (dsx, dsy)) = (p.root, p.os, p.ds);
    if !window_panes_pane_visible(wp) {
        return;
    }
    let Some(body) = window_panes_get_geometry(wp, root, osx, osy, dsx, dsy) else {
        return;
    };
    let Some((x, y, sx, sy)) = window_panes_clip_floating_pane(wp, osx, osy, dsx, dsy, body) else {
        return;
    };
    let (pane, found) = window_pane_index_id(wp);
    if !found {
        return;
    }
    p.areas.push(window_panes_area {
        id: wp.0,
        x,
        y,
        sx,
        sy,
    });

    p.w.cursormove(x as i32, y as i32);
    let whole = osx <= dsx && osy <= dsy;
    // The pane of the mode shows the preview itself, so its own screen is drawn, or the screen
    // that it showed before.
    let own = wp == p.t.pane;
    let preview = if own {
        p.preview
            .as_deref_mut()
            .filter(|preview| sx <= preview.grid().sx && sy <= preview.grid().sy)
    } else {
        None
    };
    match preview {
        Some(preview) => window_panes_copy(&mut p.w, preview, (x, y), whole, sx, sy),
        None => {
            // The writer calls no server code (see `ScreenWriter`), so it can read the pane inside
            // the scope.
            with_state(|st| {
                st.panes.with_mut_any(wp, |wp| {
                    if own {
                        window_panes_copy(&mut p.w, &wp.base, (x, y), whole, sx, sy);
                    } else {
                        window_pane_with_shown_screen(wp, |s| {
                            window_panes_copy(&mut p.w, s, (x, y), whole, sx, sy);
                        });
                    }
                })
            });
        }
    }
    window_panes_draw_number(p, wp, pane, x, y, sx, sy);
}

/// Draw the preview on the screen `s` of the mode. Gives the preview back, and the places of the
/// panes if the preview was drawn (nothing is drawn if the objects of the mode are gone).
fn window_panes_paint(
    t: &PanesTarget,
    s: &mut screen,
    preview: Option<Box<screen>>,
) -> (Option<Box<screen>>, Option<Vec<window_panes_area>>) {
    // The session was destroyed and only the reference of the mode keeps it.
    if session_curw(t.session).is_none() {
        return (preview, None);
    }
    let Some(source) = window_panes_get_source(t) else {
        return (preview, None);
    };
    let w = source.window;
    let Some(window) = pane_window_id(t.pane) else {
        return (preview, None);
    };
    let Some(root) = layout_unzoomed_root(w) else {
        return (preview, None);
    };
    let Some(root_g) = layout_cell_geometry(w, root) else {
        return (preview, None);
    };

    let (osx, osy) = (root_g.sx, root_g.sy);
    let (sx, sy) = (s.grid().sx, s.grid().sy);

    let mut p = PanesPaint {
        t: *t,
        window,
        w: ScreenWriter::start(s),
        preview,
        areas: Vec::new(),
        root,
        os: (osx, osy),
        ds: (sx, sy),
    };
    p.w.clearscreen(8);
    for wp in window_pane_ids_of(w, PaneList::Panes) {
        if window_panes_pane_floating(wp) {
            continue;
        }
        window_panes_draw_pane(&mut p, wp);
    }
    let border_gc = window_panes_get_border_cell(t, window);
    window_panes_draw_borders(&mut p.w, w, root, &border_gc, osx, osy, sx, sy);
    for wp in window_pane_ids_of(w, PaneList::ZIndex).into_iter().rev() {
        if !window_panes_pane_floating(wp) {
            continue;
        }
        window_panes_clear_floating_area(&mut p.w, wp, osx, osy, sx, sy);
        window_panes_draw_pane(&mut p, wp);
        window_panes_draw_floating_border(&mut p.w, wp, &border_gc, osx, osy, sx, sy);
    }
    let PanesPaint {
        w, preview, areas, ..
    } = p;
    drop(w);
    (preview, Some(areas))
}

/// Draw the screen of the mode. The screen leaves the data while the mode draws on it, because the
/// drawing calls server code (formats and styles), which must not meet a scope of the table.
fn window_panes_draw_screen(mode: ModeId) {
    let Some((t, mut s, preview)) = with_data(mode, |data| {
        data.screen
            .take()
            .map(|s| (data.target, s, data.preview.take()))
    })
    .flatten() else {
        return;
    };

    let (preview, areas) = window_panes_paint(&t, &mut s, preview);

    // The mode can be gone: nothing is kept after the data is.
    let drawn = areas.is_some();
    let mut back = Some((s, preview));
    with_data(mode, |data| {
        if let Some((s, preview)) = back.take() {
            data.screen = Some(s);
            data.preview = preview;
        }
        if let Some(areas) = areas {
            data.areas = areas;
        }
    });
    if let Some((mut s, preview)) = back {
        screen_free(&mut s);
        if let Some(mut preview) = preview {
            screen_free(&mut preview);
        }
    }

    if drawn {
        mode_tree_redraw_pane(t.pane);
    }
}

/// The time of the mode is over (`arg` has the ID of the mode in the bits, see `id_bits`). A mode
/// that is gone does nothing.
extern "C-unwind" fn window_panes_timer_callback(_fd: c_int, _events: c_short, arg: *mut c_void) {
    let mode: ModeId = id_from_bits(arg);
    if let Some(pane) = with_data(mode, |data| data.target.pane) {
        window_pane_reset_mode_id(pane);
    }
}

fn window_panes_init(
    mode: ModeId,
    item: Option<CmdqItemId>,
    _fs: Option<cmd_find_state>,
    args: Option<&args>,
) -> bool {
    window_panes_start(mode, item, args).is_some()
}

/// Start the mode. None if the mode cannot start (a pane or an argument is missing, or the mode is
/// gone).
fn window_panes_start(mode: ModeId, item: Option<CmdqItemId>, args: Option<&args>) -> Option<()> {
    let pane = with_state(|st| st.modes.with_any(mode, |wme| wme.pane))?;
    let w = pane_window_id(pane)?;
    let (sx, sy) = with_state(|st| {
        st.panes.with_any(pane, |wp| {
            let grid = wp.base.grid();
            (grid.sx, grid.sy)
        })
    })?;

    let item = item?;
    let args = args?;
    let source = cmdq_get_source_id(item);
    let target = cmdq_get_target_id(item);
    let session = target.s?;

    let delay = if !args.has(b'd') {
        options_read(&[OptionsOwner::Window(w)], |oo| {
            oo.first()
                .map(|oo| options_get_number___::<u32>(oo, "display-panes-time"))
        })
        .flatten()?
    } else {
        match args.strtonum(b'd', 0, i64::from(u32::MAX)) {
            Ok(delay) => delay as u32,
            Err(cause) => {
                cmdq_error_id!(item, "delay {}", _b(cause.to_bytes()));
                return None;
            }
        }
    };

    let (source_session, source_window) = if args.has(b's') {
        (source.s?, source.w?)
    } else {
        (session, target.w?)
    };
    let client = cmdq_get_client_id(item).filter(|_| args.has(b'P'));
    let waits = args.has(b'P') && window_panes_print_waits(cmdq_get_client_id(item));
    // With -P the pane is printed: there is no default command.
    let template: &[u8] = if args.has(b'P') {
        b""
    } else {
        b"select-pane -t \"%%%\""
    };
    let state = cmdq_with_cmd(item, |self_| {
        args_command_state::new(self_, item, 0, Some(template), waits, false)
    })?;

    // The screen is needed before the zoom, which resizes the pane and so the mode.
    let mut s = Box::new(screen_new(sx, sy, 0));
    s.mode &= !mode_flag::MODE_CURSOR;
    let mut timer = Timer::new();
    timer.set(window_panes_timer_callback, id_bits(mode));
    let data = PanesMode {
        target: PanesTarget {
            pane,
            session,
            source_session,
            source_window,
        },
        screen: Some(s),
        preview: None,
        timer,
        state: Some(state),
        client,
        item: waits.then_some(item),
        ignore_keys: args.has(b'N'),
        zoomed: None,
        areas: Vec::new(),
        _session: Held::with_drop_from(session, "window_panes_init", "window_panes_free"),
    };
    // If the mode is gone, the data drops here, outside the scope (the reference goes with it).
    let mut slot = Some(data);
    let kept = with_state(|st| {
        st.modes.with_mut_any(mode, |wme| {
            wme.mode_data = ModeData::Panes(Box::new(slot.take()?));
            Some(())
        })
    })
    .flatten();
    drop(slot);
    kept?;
    // The free of the mode gives the reference back.
    if let Some(client) = client {
        with_state(|st| st.clients.with_mut_any(client, |c| c.references += 1));
    }

    window_panes_set_preview(mode);
    if !args.has(b'Z') {
        let zoomed = window_switch_zoom(pane);
        with_data(mode, |data| data.zoomed = Some(zoomed));
    }

    if delay != 0 {
        let tv = timeval {
            tv_sec: i64::from(delay / 1000),
            tv_usec: (delay % 1000 * 1000) as libc::suseconds_t,
        };
        with_data(mode, |data| data.timer.add(Some(&tv)));
    }

    window_panes_draw_screen(mode);
    Some(())
}

fn window_panes_free(mode: ModeId) {
    let data = with_state(|st| {
        st.modes.with_mut_any(mode, |wme| {
            std::mem::replace(&mut wme.mode_data, ModeData::None)
        })
    });
    let Some(ModeData::Panes(mut data)) = data else {
        return;
    };

    data.timer.del();
    if let Some(w) = pane_window_id(data.target.pane) {
        if data.zoomed == Some(false) {
            server_unzoom_window_id(w);
        }
        server_redraw_window_id(w);
        server_redraw_window_borders_id(w);
        server_status_window_id(w);
    }

    drop(data.state.take());
    if let Some(item) = data.item {
        cmdq_continue_id(item);
    }
    if let Some(client) = data.client {
        server_client_unref(client);
    }
    if let Some(mut preview) = data.preview.take() {
        screen_free(&mut preview);
    }
    if let Some(mut s) = data.screen.take() {
        screen_free(&mut s);
    }
    // The reference to the session goes with the data.
}

fn window_panes_resize(mode: ModeId, sx: u32, sy: u32) {
    with_data(mode, |data| {
        if let Some(s) = data.screen.as_deref_mut() {
            screen_resize(s, sx, sy, false);
        }
    });
    window_panes_draw_screen(mode);
}

/// Does `display-panes -P` from this client wait until the mode ends? A client that shows no
/// window gets the pane on its standard output.
pub fn window_panes_print_waits(c: Option<ClientId>) -> bool {
    c.is_none_or(|c| {
        with_state(|st| {
            st.clients.with_any(c, |cl| {
                client_session_id(cl).is_none() || cl.flags.intersects(client_flag::CONTROL)
            })
        })
        .unwrap_or(true)
    })
}

/// Run the template for the pane, for the client that pressed the key (with -P, for the client
/// that started the mode, which also gets the pane).
fn window_panes_run_command(mode: ModeId, c: Option<ClientId>, wp: PaneId) {
    let Some((client, mut waiting)) = with_data(mode, |data| (data.client, data.item)) else {
        return;
    };
    let c = client.or(c);
    // The state leaves the data while it makes the commands (it parses them).
    let Some(mut state) = with_data(mode, |data| data.state.take()).flatten() else {
        return;
    };
    let expanded = format!("%{}", wp.0).into_bytes();

    // The commands run after the print, before what follows display-panes if it waits.
    let mut shared = None;
    if waiting.is_some() || client.is_some() {
        let pane = expanded.clone();
        let print = cmdq_new_callback("window_panes_print", move |item| {
            cmdq_print_bytes_id(item, &pane);
            cmd_retval::CMD_RETURN_NORMAL
        });
        match waiting {
            Some(item) => {
                shared = cmdq_get_state_id(item);
                waiting = cmdq_insert_after_id(item, print);
            }
            None => {
                cmdq_append_id(c, print);
            }
        }
    }

    let made = state.make_commands(&[&expanded]);
    let mut back = Some(state);
    with_data(mode, |data| data.state = back.take());
    drop(back);

    let new = match made {
        Err(error) => cmdq_new_callback("cmdq_error_callback", move |item| {
            cmdq_error_bytes_id(item, &error);
            cmd_retval::CMD_RETURN_NORMAL
        }),
        Ok(cmdlist) => cmdq_new_commands(&cmdlist, shared.as_ref()),
    };
    match waiting {
        Some(item) => {
            cmdq_insert_after_id(item, new);
        }
        None => {
            cmdq_append_id(c, new);
        }
    }
}

/// The pane that has the place (x, y) in the preview.
fn window_panes_find_pane(mode: ModeId, x: u32, y: u32) -> Option<PaneId> {
    let id = with_data(mode, |data| window_panes_find_area(&data.areas, x, y)).flatten()?;
    pane_exists(PaneId(id)).then_some(PaneId(id))
}

/// The pane that has the number of the key.
fn window_panes_key_pane(t: &PanesTarget, key: key_code) -> Option<PaneId> {
    let index = window_panes_key_index(key)?;
    let source = window_panes_get_source(t)?;
    window_pane_at_index_id(source.window, index)
}

fn window_panes_get_target(mode: ModeId, key: key_code, m: Option<&mouse_event>) -> Option<PaneId> {
    let (ignore_keys, t) = with_data(mode, |data| (data.ignore_keys, data.target))?;

    if ignore_keys || session_curw(t.session).is_none() {
        return None;
    }

    if KEYC_IS_MOUSE(key) {
        if key != KEYC_MOUSEDOWN1_PANE {
            return None;
        }
        let (x, y) = mouse_at(t.pane, m?, false)?;
        return window_panes_find_pane(mode, x, y);
    }

    window_panes_key_pane(&t, key)
}

fn window_panes_key(
    mode: ModeId,
    c: Option<ClientId>,
    _s: Option<SessionId>,
    _wl: Option<WinlinkId>,
    key: key_code,
    m: Option<&mouse_event>,
) {
    let Some((pane, ignore_keys)) = with_data(mode, |data| (data.target.pane, data.ignore_keys))
    else {
        return;
    };

    if key == '\x1b' as key_code || key == 'q' as key_code {
        window_pane_reset_mode_id(pane);
        return;
    }

    let Some(target) = window_panes_get_target(mode, key, m) else {
        if !ignore_keys && !KEYC_IS_MOUSE(key) {
            window_pane_reset_mode_id(pane);
        }
        return;
    };

    if let Some(w) = pane_window_id(pane)
        && with_state(|st| {
            st.windows
                .with_any(w, |w| w.flags.intersects(window_flag::ZOOMED))
        }) == Some(true)
    {
        window_unzoom_id(w, true);
    }
    window_panes_run_command(mode, c, target);
    window_pane_reset_mode_id(pane);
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
