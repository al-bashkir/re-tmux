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

//! Draw the visible area of a window to a client.
//!
//! A scene is built for the client and cached (in `struct client`). When the offset or size of the
//! visible part of the window changes, the scene is invalidated. It is also invalidated when the
//! generation number of the window is increased; this is done at various points, such as when a
//! pane is moved or resized. The scene only includes the part of the client used for the window:
//! panes, pane status lines, borders, scrollbars, the menu of the window and any area outside the
//! window. The client status line is not included.
//!
//! A scene is made from spans. A span is a horizontal run of cells on one visible line that can be
//! drawn in the same way. Each span has a type, for example: pane content or pane border cells or
//! pane status line. A span also includes enough additional data to draw it, but does not include
//! items such as the style and content - those are determined when it is drawn.
//!
//! Scenes are built in two stages:
//!
//! 1) `redraw_build_cells` fills a temporary grid of `redraw_span_data`, one per visible cell. It
//!    marks pane contents, scrollbars, borders, pane status lines and any cells outside the
//!    window. Border cells may belong to multiple panes, so they may be marked multiple times,
//!    with each pane adding its own state.
//!
//! 2) `redraw_make_scene` takes the grid and converts it into spans by joining adjacent cells that
//!    have the same type and data. These spans together make up the scene (`redraw_scene`).
//!
//! Once generated, a scene is redrawn by looping over some or all of the spans (in `redraw_draw`),
//! working out the style and content, and writing to the client terminal. Until it is invalidated,
//! the scene may be redrawn multiple times without being rebuilt.
//!
//! The draw is by client ID. A line of a screen is drawn inside a scope of the table that has the
//! screen (a pane, a menu), and the tty code runs in a scope of the table of clients inside it:
//! the tty code reads no pane and no menu by ID.
#![forbid(unsafe_code)]

use std::cmp::{max, min};
use std::ops::RangeInclusive;
use std::rc::Rc;
use std::sync::atomic::{AtomicU32, Ordering};

use crate::*;

// Type of span in the scene, the index in redraw_line.spans. The spans are drawn in this order.
const REDRAW_SPAN_PANE: usize = 0; // inside a pane
const REDRAW_SPAN_OUTSIDE: usize = 1; // outside the window
const REDRAW_SPAN_EMPTY: usize = 2; // inside the window but nothing visible
const REDRAW_SPAN_STATUS: usize = 3; // pane status line
const REDRAW_SPAN_BORDER: usize = 4; // pane border
const REDRAW_SPAN_SCROLLBAR: usize = 5; // pane scrollbar
const REDRAW_SPAN_MENU: usize = 6; // window menu
const REDRAW_SPAN_TYPES: usize = 7;

// Border connections to adjacent cells.
const REDRAW_BORDER_L: i32 = 0x1;
const REDRAW_BORDER_R: i32 = 0x2;
const REDRAW_BORDER_U: i32 = 0x4;
const REDRAW_BORDER_D: i32 = 0x8;

// Span flags.
const REDRAW_BORDER_IS_ARROW: i32 = 0x1;
const REDRAW_SCROLLBAR_LEFT: i32 = 0x2;
const REDRAW_SCROLLBAR_RIGHT: i32 = 0x4;
const REDRAW_SCROLLBAR_OVERLAY: i32 = 0x8;

// Draw operations.
const REDRAW_PANE: i32 = 0x1;
const REDRAW_OUTSIDE: i32 = 0x2;
const REDRAW_EMPTY: i32 = 0x4;
const REDRAW_PANE_BORDER: i32 = 0x8;
const REDRAW_PANE_STATUS: i32 = 0x10;
const REDRAW_PANE_SCROLLBAR: i32 = 0x20;
const REDRAW_STATUS: i32 = 0x40;
const REDRAW_MENU: i32 = 0x80;
const REDRAW_SIDE_STATUS: i32 = 0x100;
const REDRAW_SIDEBAR: i32 = 0x200;

// Draw everything.
const REDRAW_ALL: i32 = 0x7fffffff;

/// The draw operation that draws a span type.
const REDRAW_SPAN_OPERATION: [i32; REDRAW_SPAN_TYPES] = [
    REDRAW_PANE,
    REDRAW_OUTSIDE,
    REDRAW_EMPTY,
    REDRAW_PANE_STATUS,
    REDRAW_PANE_BORDER,
    REDRAW_PANE_SCROLLBAR,
    REDRAW_MENU,
];

// UTF-8 isolate characters.
const REDRAW_START_ISOLATE: &CStr = c"\xe2\x81\xa6";
const REDRAW_END_ISOLATE: &CStr = c"\xe2\x81\xa9";

/// Data for a border span.
#[derive(Clone, Copy)]
struct redraw_border {
    // Adjacent panes on each side.
    top_wp: Option<PaneId>,
    bottom_wp: Option<PaneId>,
    left_wp: Option<PaneId>,
    right_wp: Option<PaneId>,

    // The pane this span belongs if that is known when the scene is built. This is used for the
    // half coloured active pane indicator.
    style_wp: Option<PaneId>,

    // Cell type for this span.
    cell_type: cell_type,
    cell_mask: i32,

    // Line styles for this span.
    top_lines: pane_lines,
    bottom_lines: pane_lines,
    left_lines: pane_lines,
    right_lines: pane_lines,

    // Flags for this span.
    flags: i32,
}

impl redraw_border {
    /// A border with nothing set.
    const EMPTY: Self = Self {
        top_wp: None,
        bottom_wp: None,
        left_wp: None,
        right_wp: None,
        style_wp: None,
        cell_type: cell_type::CELL_INSIDE,
        cell_mask: 0,
        top_lines: pane_lines::PANE_LINES_SINGLE,
        bottom_lines: pane_lines::PANE_LINES_SINGLE,
        left_lines: pane_lines::PANE_LINES_SINGLE,
        right_lines: pane_lines::PANE_LINES_SINGLE,
        flags: 0,
    };

    /// Return if the border belongs to the pane, that is: is the cell adjacent to this pane?
    fn has_pane(&self, wp: PaneId) -> bool {
        let wp = Some(wp);
        self.top_wp == wp || self.bottom_wp == wp || self.left_wp == wp || self.right_wp == wp
    }
}

/// Data for a span.
#[derive(Clone, Copy)]
enum redraw_span_data {
    /// Inside a pane, at the position px,py of the pane.
    Pane { wp: PaneId, px: u32, py: u32 },
    /// Outside the window.
    Outside,
    /// Inside the window but nothing visible.
    Empty,
    /// A pane status line: the pane and the offset into the status line.
    Status {
        wp: PaneId,
        offset: u32,
        cell_type: cell_type,
    },
    /// A pane border.
    Border(redraw_border),
    /// A pane scrollbar: the pane, the line within the scrollbar and the full height of the
    /// scrollbar.
    Scrollbar {
        wp: PaneId,
        y: u32,
        height: u32,
        flags: i32,
    },
    /// The menu of the window, at the position px,py of the menu.
    Menu { md: MenuId, px: u32, py: u32 },
}

impl redraw_span_data {
    /// The index of the type of this data in a line of the scene.
    fn redraw_span_type(&self) -> usize {
        match self {
            Self::Pane { .. } => REDRAW_SPAN_PANE,
            Self::Outside => REDRAW_SPAN_OUTSIDE,
            Self::Empty => REDRAW_SPAN_EMPTY,
            Self::Status { .. } => REDRAW_SPAN_STATUS,
            Self::Border(_) => REDRAW_SPAN_BORDER,
            Self::Scrollbar { .. } => REDRAW_SPAN_SCROLLBAR,
            Self::Menu { .. } => REDRAW_SPAN_MENU,
        }
    }
}

/// A span of cells of the same type inside a line.
pub struct redraw_span {
    x: u32,
    width: u32,
    data: redraw_span_data,
}

/// A visible line on the client: the spans of each type, in order from left to right.
#[derive(Default)]
struct redraw_line {
    spans: [Vec<redraw_span>; REDRAW_SPAN_TYPES],
}

/// A scene representing all the spans on the client.
pub struct redraw_scene {
    /// The window. An ID is not used again, so a new window is never taken for an old one.
    w: WindowId,
    lines: Vec<redraw_line>,

    generation: u64,
    sx: u32,
    sy: u32,
    ox: u32,
    oy: u32,

    /// The panes that have a cell in the scene, each one once. The scene counts in the
    /// `visible_scenes` of each of them while it lives.
    visible_panes: Vec<PaneId>,
}

impl Drop for redraw_scene {
    fn drop(&mut self) {
        // A pane that is gone has no count to change.
        for &id in &self.visible_panes {
            redraw_count_pane(id, -1);
        }
    }
}

/// Add `n` to the number of scenes that show a pane.
fn redraw_count_pane(id: PaneId, n: i32) {
    with_state(|st| {
        st.panes.with_mut_any(id, |p| {
            p.visible_scenes = p.visible_scenes.wrapping_add_signed(n);
        })
    });
}

/// The panes of the lines of a scene that are not destroyed, each one once. They are counted as
/// shown.
fn redraw_scene_show_panes(lines: &[redraw_line]) -> Vec<PaneId> {
    let mut panes = Vec::new();
    for span in lines.iter().flat_map(|line| line.spans.iter().flatten()) {
        if let redraw_span_data::Pane { wp, .. } = span.data
            && !panes.contains(&wp)
            && with_state(|st| {
                st.panes.with_any(wp, |p| {
                    !p.flags.intersects(window_pane_flags::PANE_DESTROYED)
                })
            }) == Some(true)
        {
            redraw_count_pane(wp, 1);
            panes.push(wp);
        }
    }
    panes
}

/// Can the client show a window?
fn redraw_client_can_show(cid: ClientId) -> bool {
    with_client(cid, |c| {
        !c.flags
            .intersects(CLIENT_UNATTACHEDFLAGS | client_flag::CONTROL)
            && c.tty.flags.intersects(tty_flags::TTY_OPENED)
    }) == Some(true)
        && redraw_client_window(cid).is_some()
}

/// Drop the scene of a client, or make it again if it is stale, so that the visibility of the
/// panes is up to date. A client that draws its window anew later makes its scene then.
pub fn redraw_check_scene(cid: ClientId) {
    if !redraw_client_can_show(cid) {
        redraw_free_scene(cid);
    } else if with_client(cid, |c| c.flags.intersects(client_flag::REDRAWWINDOW)) != Some(true) {
        redraw_get_scene(cid);
    }
}

/// Make the stale scenes of all clients again, so that the pane counts are current.
pub fn redraw_update_scenes() {
    for cid in all_client_ids() {
        let window =
            |c: ClientId| with_client(c, |c| c.redraw_scene.as_ref().map(|s| s.w)).flatten();
        let old = window(cid);
        let new = redraw_get_scene(cid).map(|s| s.w);
        if new.is_some() && old.is_some() && old != new {
            server_redraw_client_id(cid);
        }
    }
}

/// Free the scene of a client.
fn redraw_free_scene(cid: ClientId) {
    // The scene drops after the scope of the client.
    drop(with_state(|st| {
        st.clients.with_mut_any(cid, |c| c.redraw_scene.take())
    }));
}

impl redraw_scene {
    /// Why the scene cannot be drawn for the window `w` (at this generation) with this offset and
    /// size (ox, oy, sx, sy), if it cannot.
    fn invalid_reason(
        &self,
        w: WindowId,
        generation: u64,
        (ox, oy, sx, sy): (u32, u32, u32, u32),
    ) -> Option<&'static str> {
        if self.w != w {
            Some("window changed")
        } else if self.generation != generation {
            Some("generation changed")
        } else if self.ox != ox || self.oy != oy {
            Some("offset changed")
        } else if self.sx != sx || self.sy != sy {
            Some("size changed")
        } else {
            None
        }
    }
}

/// What the scene needs of a pane, copied once when the scene is built, so that the marking of the
/// cells reads no object of the server.
#[derive(Clone, Copy)]
struct PaneFacts {
    id: PaneId,
    xoff: i64,
    yoff: i64,
    sx: i64,
    sy: i64,
    floating: bool,
    pane_lines: pane_lines,
    pane_status: i32,
    /// Is the scrollbar shown, and is it drawn over the pane? Its width and its padding.
    scrollbar: bool,
    overlay: bool,
    sb_width: i32,
    sb_pad: i32,
}

/// Context for building the scene. The cells are one per visible cell of the client, in lines.
struct redraw_build_ctx {
    w: WindowId,
    /// The size of the window, the side of its scrollbars and its menu.
    w_sx: u32,
    w_sy: u32,
    sb_pos: i32,
    menu: Option<MenuId>,

    ox: u32,
    oy: u32,
    sx: u32,
    sy: u32,

    ind: i32,
    /// Each tiled pane has its own borders.
    separate: bool,

    cells: Vec<redraw_span_data>,
}

/// Context for redrawing.
struct redraw_draw_ctx<'a> {
    cid: ClientId,
    scene: &'a redraw_scene,

    active: Option<PaneId>,
    marked: Option<PaneId>,

    status_lines: u32,
    /// The columns left of the window area (a side status line at the left edge and the agents
    /// sidebar): the window area starts at this column of the tty.
    left: u32,
    /// The column, the width and the rows of the side status line: none if it is off.
    side: Option<(u32, u32, u32)>,
    pane_lines: pane_lines,
    default_gc: grid_cell,
    default_dim: u32,

    default_set: bool,
    isolates: bool,
    /// Only the border of the active pane is drawn (`pane-border-type separate-active`).
    active_border_only: bool,
    status_top: bool,

    /// The size of the tty and whether a message or a prompt is shown instead of the status line,
    /// when the draw began.
    tty_size: (u32, u32),
    status_busy: bool,
}

/// The calls to the tty. The tty belongs to the client that is drawn, and each call runs on it in a
/// short scope of the table of clients. The client stays in the table while the scene is drawn.
/// The tty code that runs in a scope looks up no client.
impl redraw_draw_ctx<'_> {
    /// Run `f` on the tty of the client that is drawn.
    fn with_tty<R>(&self, f: impl FnOnce(&mut tty) -> R) -> Option<R> {
        with_state(|st| st.clients.with_mut_any(self.cid, |c| f(&mut c.tty)))
    }

    /// Draw a line of a screen on the tty (`tty_draw_line`). The screen is in a scope of its own
    /// table (a pane, a menu) or is a local one, so the tty code must not read that table.
    fn draw_line(
        &self,
        s: &screen,
        (px, py, n): (u32, u32, u32),
        (x, y): (u32, u32),
        style_ctx: Option<&tty_style_ctx>,
    ) {
        self.with_tty(|tty| tty_draw_line(tty, s, px, py, n, x, y, style_ctx));
    }

    /// Move the cursor (`tty_cursor`).
    fn cursor(&self, x: u32, y: u32) {
        self.with_tty(|tty| tty_cursor(tty, x, y));
    }

    /// Write a cell (`tty_cell`).
    fn cell(&self, gc: &grid_cell) {
        self.with_tty(|tty| tty_cell(tty, gc, None));
    }

    /// Draw a line of the status screen of the client (the pushed screen of a message or a prompt,
    /// or its own). The screen is a field of the client, as the tty is.
    fn draw_status_line(&self, (px, py, n): (u32, u32, u32), (x, y): (u32, u32)) {
        with_state(|st| {
            st.clients.with_mut_any(self.cid, |c| {
                let s = c.status.pushed.as_deref().unwrap_or(&c.status.screen);
                tty_draw_line(&mut c.tty, s, px, py, n, x, y, None);
            })
        });
    }

    /// Draw a line of the screen of the side status line.
    fn draw_side_status_line(&self, (px, py, n): (u32, u32, u32), (x, y): (u32, u32)) {
        with_state(|st| {
            st.clients.with_mut_any(self.cid, |c| {
                tty_draw_line(&mut c.tty, c.side_status.screen(), px, py, n, x, y, None);
            })
        });
    }

    /// Begin the draw: start the synchronized update and hide the cursor.
    fn start(&self) {
        self.with_tty(tty_sync_start);
        self.hide_cursor();
    }

    fn hide_cursor(&self) {
        self.with_tty(|tty| tty_update_mode(tty, tty.mode & !CURSOR_MODES, None));
    }

    /// Erase old image pixels from an area that is drawn again (`image_redraw_start`).
    #[cfg(feature = "images")]
    fn image_redraw_start(&self, x: u32, y: u32, sx: u32, sy: u32) {
        self.with_tty(|tty| crate::image_draw::image_redraw_start(tty, x, y, sx, sy));
    }

    /// Send the image that is pending after the images of a draw (`image_draw_flush`).
    #[cfg(feature = "images")]
    fn image_draw_flush(&self) {
        self.with_tty(crate::image_draw::image_draw_flush);
    }

    /// Send what the draw changed in the images of the terminal (`image_redraw_finish`).
    #[cfg(feature = "images")]
    fn image_redraw_finish(&self) {
        self.with_tty(crate::image_draw::image_redraw_finish);
    }

    /// End the draw (`tty_reset`).
    fn reset(&self) {
        self.with_tty(tty_reset);
    }

    /// Write a string of C (`tty_puts`).
    fn puts(&self, s: &CStr) {
        self.with_tty(|tty| tty_puts_(tty, s.to_bytes()));
    }
}

/// Make redraw flags into a string.
fn redraw_flags_to_string(flags: i32) -> String {
    let mut s = String::new();

    for (flag, name) in [
        (REDRAW_STATUS, "status"),
        (REDRAW_PANE, "pane"),
        (REDRAW_PANE_BORDER, "border"),
        (REDRAW_PANE_STATUS, "pane-status"),
        (REDRAW_PANE_SCROLLBAR, "scrollbar"),
        (REDRAW_MENU, "menu"),
        (REDRAW_SIDE_STATUS, "side-status"),
        (REDRAW_SIDEBAR, "sidebar"),
    ] {
        if flags & flag != 0 {
            s.push_str(name);
            s.push(' ');
        }
    }
    if flags == REDRAW_ALL {
        s.push_str("all ");
    }
    s.truncate(s.trim_end().len());
    s
}

/// Get window offset and expand size to cover any part outside the window. None if the client is
/// gone.
fn redraw_get_window_offset(cid: ClientId) -> Option<(u32, u32, u32, u32)> {
    with_state(|st| {
        st.clients.with_any(cid, |c| {
            // The offset and size that tty_window_offset gives.
            let tty = &c.tty;
            let (ox, oy, sx, sy) = (tty.oox, tty.ooy, tty.osx, tty.osy);

            let lines = status_line_size_in(st, c);
            let tty_sx = tty.sx.saturating_sub(status_window_taken(c));
            let tty_sy = tty.sy.saturating_sub(lines);
            (ox, oy, max(sx, tty_sx), max(sy, tty_sy))
        })
    })
}

/// The window that a client shows, or none if it has no session or window.
fn redraw_client_window(cid: ClientId) -> Option<WindowId> {
    with_client(cid, client_session_id)
        .flatten()
        .and_then(session_curw)
        .and_then(winlink_window)
}

/// Initialize the context for building scene, and copy the facts of the panes of the window that
/// the client shows, the bottom pane first. None if the client has no window.
fn redraw_set_context(cid: ClientId) -> Option<(redraw_build_ctx, Vec<PaneFacts>)> {
    let w = redraw_client_window(cid)?;
    let (ox, oy, sx, sy) = redraw_get_window_offset(cid)?;
    let (w_sx, w_sy, sb_pos, menu) = with_state(|st| {
        st.windows
            .with_any(w, |win| (win.sx, win.sy, win.sb_pos, win.menu))
    })?;
    let ind = OptionsSource::Window(w).number("pane-border-indicators")? as i32;

    let bctx = redraw_build_ctx {
        w,
        w_sx,
        w_sy,
        sb_pos,
        menu,
        ox,
        oy,
        sx,
        sy,
        ind,
        separate: window_border_type_is_separate_id(w),
        cells: Vec::new(),
    };
    Some((bctx, redraw_pane_facts(w)))
}

/// Whether a pane is floating (the flag is in its layout cell) and whether it has a layout cell.
/// None if the pane or its window is gone.
fn redraw_pane_cell(w: WindowId, id: PaneId) -> Option<(bool, bool)> {
    with_state(|st| {
        st.windows.with_any(w, |win| {
            st.panes.with_any(id, |p| {
                let floating = p
                    .layout_cell
                    .and_then(|cell| win.layout.get(cell))
                    .is_some_and(|lc| lc.flags & LAYOUT_CELL_FLOATING != 0);
                (floating, p.layout_cell.is_some())
            })
        })
    })
    .flatten()
}

/// Copy the facts of the panes of a window that are seen, in z order, the bottom pane first.
fn redraw_pane_facts(w: WindowId) -> Vec<PaneFacts> {
    let mut panes = Vec::new();
    for id in window_pane_ids_of(w, PaneList::ZIndex).into_iter().rev() {
        if !window_pane_is_visible_id(id) {
            continue;
        }
        let Some((floating, _)) = redraw_pane_cell(w, id) else {
            continue;
        };
        let Some((xoff, yoff, sx, sy, sb_width, sb_pad)) = with_state(|st| {
            st.panes.with_any(id, |p| {
                (
                    i64::from(p.xoff),
                    i64::from(p.yoff),
                    i64::from(p.sx),
                    i64::from(p.sy),
                    p.scrollbar_style.width,
                    p.scrollbar_style.pad,
                )
            })
        }) else {
            continue;
        };
        let scrollbar = window_pane_scrollbar_visible_id(id);
        panes.push(PaneFacts {
            id,
            xoff,
            yoff,
            sx,
            sy,
            floating,
            pane_lines: window_pane_get_pane_lines_id(id),
            pane_status: window_pane_get_pane_status_id(id),
            scrollbar,
            overlay: scrollbar && window_pane_scrollbar_overlay_id(id),
            sb_width,
            sb_pad,
        });
    }
    panes
}

impl redraw_build_ctx {
    /// Return a cell. The position is a position in the scene.
    fn get_cell(&mut self, x: u32, y: u32) -> Option<&mut redraw_span_data> {
        if x >= self.sx || y >= self.sy {
            return None;
        }
        let idx = y as usize * self.sx as usize + x as usize;
        self.cells.get_mut(idx)
    }

    /// Return the cell at a window position, if that is in the scene.
    fn get_window_cell(&mut self, wx: i64, wy: i64) -> Option<&mut redraw_span_data> {
        let (x, y) = self.window_to_scene(wx, wy)?;
        self.get_cell(x, y)
    }

    /// Reset cell to either empty or outside the window.
    fn reset_cell(&mut self, x: u32, y: u32) {
        let inside = u64::from(self.ox) + u64::from(x) < u64::from(self.w_sx)
            && u64::from(self.oy) + u64::from(y) < u64::from(self.w_sy);
        if let Some(cell) = self.get_cell(x, y) {
            *cell = if inside {
                redraw_span_data::Empty
            } else {
                redraw_span_data::Outside
            };
        }
    }

    /// Convert window position to scene position. Return None if outside the scene.
    fn window_to_scene(&self, wx: i64, wy: i64) -> Option<(u32, u32)> {
        if wx < 0 || wy < 0 {
            return None;
        }
        if wx > i64::from(self.w_sx) || wy > i64::from(self.w_sy) {
            return None;
        }
        if wx < i64::from(self.ox) || wy < i64::from(self.oy) {
            return None;
        }

        let x = wx - i64::from(self.ox);
        let y = wy - i64::from(self.oy);
        if x >= i64::from(self.sx) || y >= i64::from(self.sy) {
            return None;
        }
        Some((x as u32, y as u32))
    }

    /// The window columns of the range lo..=hi that are in the scene.
    fn scene_columns(&self, lo: i64, hi: i64) -> RangeInclusive<i64> {
        max(lo, i64::from(self.ox))..=min(hi, i64::from(self.ox) + i64::from(self.sx) - 1)
    }

    /// The window lines of the range lo..=hi that are in the scene.
    fn scene_lines(&self, lo: i64, hi: i64) -> RangeInclusive<i64> {
        max(lo, i64::from(self.oy))..=min(hi, i64::from(self.oy) + i64::from(self.sy) - 1)
    }

    /// Convert pane position to scene position. Return None if outside the scene. A floating pane
    /// is clipped to the window edge.
    fn pane_to_scene(&self, wp: &PaneFacts, px: i64, py: i64) -> Option<(u32, u32)> {
        let (xoff, yoff) = (wp.xoff, wp.yoff);
        let (wx, wy) = (xoff + px, yoff + py);

        if wp.floating {
            let (w_sx, w_sy) = (i64::from(self.w_sx), i64::from(self.w_sy));
            let left = xoff - 1;
            let right = xoff + wp.sx;
            let top = yoff - 1;
            let bottom = yoff + wp.sy;

            if left < 0 && wx < 0 {
                return None;
            }
            if right > w_sx && wx >= w_sx {
                return None;
            }
            if top < 0 && wy < 0 {
                return None;
            }
            if bottom > w_sy && wy >= w_sy {
                return None;
            }
        }
        self.window_to_scene(wx, wy)
    }
}

/// Convert redraw border mask to a border cell type.
fn redraw_get_cell_type(mask: i32) -> cell_type {
    const L: i32 = REDRAW_BORDER_L;
    const R: i32 = REDRAW_BORDER_R;
    const U: i32 = REDRAW_BORDER_U;
    const D: i32 = REDRAW_BORDER_D;

    match mask {
        m if m == L | R | U | D => cell_type::CELL_LRUD,
        m if m == L | R | U => cell_type::CELL_LRU,
        m if m == L | R | D => cell_type::CELL_LRD,
        m if m == L | R || m == L || m == R => cell_type::CELL_LR,
        m if m == L | U | D => cell_type::CELL_ULD,
        m if m == L | U => cell_type::CELL_LU,
        m if m == L | D => cell_type::CELL_LD,
        m if m == R | U | D => cell_type::CELL_URD,
        m if m == R | U => cell_type::CELL_RU,
        m if m == R | D => cell_type::CELL_RD,
        m if m == U | D || m == U || m == D => cell_type::CELL_UD,
        _ => cell_type::CELL_NONE,
    }
}

/// Return how the panes are split if there are two panes for the border colour indicator.
fn redraw_check_two_pane_colours(w: WindowId) -> Option<layout_type> {
    let mut count = 0;
    let mut type_ = layout_type::LAYOUT_WINDOWPANE;

    for wp in window_pane_ids_of(w, PaneList::Panes) {
        let Some((floating, has_cell)) = redraw_pane_cell(w, wp) else {
            continue;
        };
        if floating || !has_cell {
            continue;
        }
        count += 1;
        let parent = layout_pane_cell(wp).and_then(|(w, lc)| layout_parent_type(w, lc));
        if count > 2 {
            return None;
        }
        type_ = parent?;
    }
    if count == 2 { Some(type_) } else { None }
}

/// Mark pane inside data.
fn redraw_mark_pane_inside(bctx: &mut redraw_build_ctx, wp: &PaneFacts) {
    let (xoff, yoff) = (wp.xoff, wp.yoff);
    let (psx, psy) = (wp.sx, wp.sy);

    // Only the part of the pane that is in the scene can be marked, so do not loop over the
    // rest of it.
    let px0 = max(0, i64::from(bctx.ox) - xoff);
    let px1 = min(psx, i64::from(bctx.ox) + i64::from(bctx.sx) - xoff);
    let py0 = max(0, i64::from(bctx.oy) - yoff);
    let py1 = min(psy, i64::from(bctx.oy) + i64::from(bctx.sy) - yoff);

    for py in py0..py1 {
        for px in px0..px1 {
            let Some((x, y)) = bctx.pane_to_scene(wp, px, py) else {
                continue;
            };
            if let Some(cell) = bctx.get_cell(x, y) {
                *cell = redraw_span_data::Pane {
                    wp: wp.id,
                    px: px as u32,
                    py: py as u32,
                };
            }
        }
    }
}

/// Mark scrollbar data.
fn redraw_mark_pane_scrollbar(
    bctx: &mut redraw_build_ctx,
    wp: &PaneFacts,
    sb_w: i64,
    sb_left: bool,
    overlay: bool,
) {
    if sb_w <= 0 {
        return;
    }
    let (xoff, yoff) = (wp.xoff, wp.yoff);
    let (psx, psy) = (wp.sx, wp.sy);

    // An overlay scrollbar is inside the pane, at its left or right edge.
    let (sx, ex) = if overlay && sb_left {
        (xoff, xoff + sb_w - 1)
    } else if overlay {
        let ex = xoff + psx - 1;
        (ex - sb_w + 1, ex)
    } else if sb_left {
        (xoff - sb_w, xoff - 1)
    } else {
        let sx = xoff + psx;
        (sx, sx + sb_w - 1)
    };
    let mut flags = if sb_left {
        REDRAW_SCROLLBAR_LEFT
    } else {
        REDRAW_SCROLLBAR_RIGHT
    };
    if overlay {
        flags |= REDRAW_SCROLLBAR_OVERLAY;
    }

    // Only the part of the scrollbar that is in the scene can be marked.
    let columns = bctx.scene_columns(sx, ex);
    for wy in bctx.scene_lines(yoff, yoff + psy - 1) {
        for wx in columns.clone() {
            if let Some(cell) = bctx.get_window_cell(wx, wy) {
                *cell = redraw_span_data::Scrollbar {
                    wp: wp.id,
                    y: (wy - yoff) as u32,
                    height: psy as u32,
                    flags,
                };
            }
        }
    }
}

/// Mark one border cell. If a non-border cell is marked as a border, replace it. If it is already
/// a border and this is not a floating pane, merge the border mask and pane ownership.
fn redraw_mark_border_cell(
    bctx: &mut redraw_build_ctx,
    wx: i64,
    wy: i64,
    wp: &PaneFacts,
    mut top_owner: bool,
    mut bottom_owner: bool,
    mut mask: i32,
) {
    let (xoff, psx) = (wp.xoff, wp.sx);
    let (yoff, psy) = (wp.yoff, wp.sy);
    let (pane_lines, floating) = (wp.pane_lines, wp.floating);
    let Some(bc) = bctx.get_window_cell(wx, wy) else {
        return;
    };

    // If this is a tiled pane, only empty and border cells may be marked. Border cells are
    // merged and empty cells are updated.
    //
    // Floating panes may mark any existing cell type. All cells are reset except borders that
    // already belong to this pane, they need to be merged.
    let mut b = match *bc {
        redraw_span_data::Empty | redraw_span_data::Outside if !floating => redraw_border::EMPTY,
        redraw_span_data::Border(b) if !floating => b,
        _ if !floating => return,
        redraw_span_data::Border(b) if b.has_pane(wp.id) => b,
        _ => redraw_border::EMPTY,
    };

    // A corner cell can be shared by four tiled panes, two on each side, and only one pane is
    // kept for each side. So that none is lost whatever order panes are marked in, a pane keeps
    // its corner only on the side clockwise from it: a pane above and to the left of the cell is
    // the top pane, above and to the right is the right pane, and so on.
    let mut side_owner = mask & (REDRAW_BORDER_U | REDRAW_BORDER_D) != 0;
    if !floating
        && matches!(
            mask,
            REDRAW_BORDER_L | REDRAW_BORDER_R | REDRAW_BORDER_U | REDRAW_BORDER_D
        )
    {
        let above = wy >= yoff + psy;
        let left = wx >= xoff + psx;
        top_owner = above && left;
        bottom_owner = !above && !left;
        side_owner = above != left;
    }

    if top_owner {
        b.top_wp = Some(wp.id);
        b.top_lines = pane_lines;
    }
    if bottom_owner {
        b.bottom_wp = Some(wp.id);
        b.bottom_lines = pane_lines;
    }

    if side_owner {
        if wx < xoff {
            b.right_wp = Some(wp.id);
            b.right_lines = pane_lines;
        } else if wx >= xoff + psx {
            b.left_wp = Some(wp.id);
            b.left_lines = pane_lines;
        }
    }

    mask |= b.cell_mask;
    b.cell_mask = mask;
    b.cell_type = redraw_get_cell_type(mask);
    *bc = redraw_span_data::Border(b);
}

/// Mark border cells for a pane status line, keeping the border cell type for drawing.
fn redraw_mark_border_status(
    bctx: &mut redraw_build_ctx,
    wp: &PaneFacts,
    right: i64,
    top: i64,
    bottom: i64,
) {
    let pane_status = wp.pane_status;
    if pane_status == pane_status::PANE_STATUS_OFF as i32 {
        return;
    }
    let wy = if pane_status == pane_status::PANE_STATUS_TOP as i32 {
        top
    } else {
        bottom
    };

    let sx = wp.xoff + 2;
    let ex = right - 1;
    if sx > ex {
        return;
    }

    // The cells outside the scene are not marked, so start at the first one inside it. The
    // offset is the offset into the whole status line.
    for wx in bctx.scene_columns(sx, ex) {
        let Some(bc) = bctx.get_window_cell(wx, wy) else {
            continue;
        };
        let redraw_span_data::Border(b) = *bc else {
            continue;
        };
        *bc = redraw_span_data::Status {
            wp: wp.id,
            offset: (wx - sx) as u32,
            cell_type: b.cell_type,
        };
    }
}

/// Mark the cell as the place for an indicator arrow if it is a border.
fn redraw_mark_arrow(bctx: &mut redraw_build_ctx, wx: i64, wy: i64) {
    if let Some(redraw_span_data::Border(b)) = bctx.get_window_cell(wx, wy) {
        b.flags |= REDRAW_BORDER_IS_ARROW;
    }
}

/// Mark existing border cells where indicator arrows will be drawn.
fn redraw_mark_border_arrows(
    bctx: &mut redraw_build_ctx,
    wp: &PaneFacts,
    left: i64,
    right: i64,
    top: i64,
    bottom: i64,
) {
    if bctx.ind != pane_border_indicator::PANE_BORDER_ARROWS as i32
        && bctx.ind != pane_border_indicator::PANE_BORDER_BOTH as i32
    {
        return;
    }

    let wx = wp.xoff + 1;
    if wx >= left && wx <= right {
        redraw_mark_arrow(bctx, wx, top);
        redraw_mark_arrow(bctx, wx, bottom);
    }

    let wy = wp.yoff + 1;
    if wy >= top && wy <= bottom {
        redraw_mark_arrow(bctx, left, wy);
        redraw_mark_arrow(bctx, right, wy);
    }
}

/// Mark pane borders.
fn redraw_mark_pane_borders(bctx: &mut redraw_build_ctx, wp: &PaneFacts, sb_w: i64, sb_left: bool) {
    let (pane_lines, floating) = (wp.pane_lines, wp.floating);

    if floating && pane_lines == pane_lines::PANE_LINES_NONE {
        return;
    }
    // With separate borders the top and the bottom border are both drawn.
    let pane_status = if bctx.separate {
        pane_status::PANE_STATUS_OFF as i32
    } else {
        wp.pane_status
    };
    let (w_sx, w_sy) = (i64::from(bctx.w_sx), i64::from(bctx.w_sy));

    let mut left = wp.xoff - 1;
    let mut right = wp.xoff + wp.sx;
    if sb_w != 0 {
        if sb_left {
            left -= sb_w;
        } else {
            right += sb_w;
        }
    }
    let mut top = wp.yoff - 1;
    let mut bottom = wp.yoff + wp.sy;

    let mark_left = left >= 0;
    let mut mark_top = top >= 0;
    let mark_right;
    let mut mark_bottom;

    if floating {
        // Clip a floating pane exactly at the window edge.
        mark_right = right < w_sx;
        mark_bottom = bottom < w_sy;
        left = max(left, 0);
        if right >= w_sx {
            right = w_sx - 1;
        }
        top = max(top, 0);
        if bottom >= w_sy {
            bottom = w_sy - 1;
        }
    } else {
        mark_right = right <= w_sx;
        mark_bottom = bottom <= w_sy;
        if pane_status == pane_status::PANE_STATUS_TOP as i32 && bottom < w_sy {
            mark_bottom = false;
        } else if pane_status == pane_status::PANE_STATUS_BOTTOM as i32 {
            mark_top = false;
        }
    }

    // Only the cells that are in the scene can be marked, so loop over those.
    let columns = bctx.scene_columns(left, right);
    let lines = bctx.scene_lines(top, bottom);
    let row_mask = |wx: i64| {
        let mut mask = 0;
        if wx > left {
            mask |= REDRAW_BORDER_L;
        }
        if wx < right {
            mask |= REDRAW_BORDER_R;
        }
        mask
    };
    let column_mask = |wy: i64| {
        let mut mask = 0;
        if wy > top {
            mask |= REDRAW_BORDER_U;
        }
        if wy < bottom {
            mask |= REDRAW_BORDER_D;
        }
        mask
    };

    if mark_top {
        for wx in columns.clone() {
            let mask = row_mask(wx);
            redraw_mark_border_cell(bctx, wx, top, wp, false, true, mask);
        }
    }
    if mark_bottom {
        for wx in columns {
            let mask = row_mask(wx);
            redraw_mark_border_cell(bctx, wx, bottom, wp, true, false, mask);
        }
    }
    if mark_left {
        for wy in lines.clone() {
            let mask = column_mask(wy);
            redraw_mark_border_cell(bctx, left, wy, wp, false, false, mask);
        }
    }
    if mark_right {
        for wy in lines {
            let mask = column_mask(wy);
            redraw_mark_border_cell(bctx, right, wy, wp, false, false, mask);
        }
    }

    redraw_mark_border_status(bctx, wp, right, top, bottom);
    redraw_mark_border_arrows(bctx, wp, left, right, top, bottom);
}

/// Mark an entire pane in the build grid. Floating panes overwrite anything already below them.
fn redraw_mark_pane(bctx: &mut redraw_build_ctx, wp: &PaneFacts) {
    let mut sb_w = 0;
    let mut sb_left = false;
    let mut overlay = false;

    if wp.scrollbar {
        overlay = wp.overlay;
        sb_w = i64::from(wp.sb_width) + i64::from(wp.sb_pad);
        // An overlay scrollbar is cut to the pane.
        if overlay && sb_w > wp.sx {
            sb_w = i64::from(wp.sb_width).min(wp.sx);
        }
    }
    if sb_w != 0 && bctx.sb_pos == PANE_SCROLLBARS_LEFT {
        sb_left = true;
    }

    redraw_mark_pane_inside(bctx, wp);
    redraw_mark_pane_borders(bctx, wp, if overlay { 0 } else { sb_w }, sb_left);
    redraw_mark_pane_scrollbar(bctx, wp, sb_w, sb_left, overlay);
}

/// Choose the pane that will provide the border style for two-pane layouts.
fn redraw_mark_two_pane_colours(bctx: &mut redraw_build_ctx) {
    if bctx.ind != pane_border_indicator::PANE_BORDER_COLOUR as i32
        && bctx.ind != pane_border_indicator::PANE_BORDER_BOTH as i32
    {
        return;
    }
    let Some(type_) = redraw_check_two_pane_colours(bctx.w) else {
        return;
    };
    let (w_sx, w_sy) = (u64::from(bctx.w_sx), u64::from(bctx.w_sy));
    let (ox, oy) = (u64::from(bctx.ox), u64::from(bctx.oy));
    let sx = bctx.sx as usize;
    if sx == 0 {
        return;
    }

    for (i, cell) in bctx.cells.iter_mut().enumerate() {
        let redraw_span_data::Border(b) = cell else {
            continue;
        };
        let wx = ox + (i % sx) as u64;
        let wy = oy + (i / sx) as u64;

        if type_ == layout_type::LAYOUT_LEFTRIGHT && b.left_wp.is_some() && b.right_wp.is_some() {
            b.style_wp = if wy <= w_sy / 2 {
                b.left_wp
            } else {
                b.right_wp
            };
        } else if type_ == layout_type::LAYOUT_TOPBOTTOM
            && b.top_wp.is_some()
            && b.bottom_wp.is_some()
        {
            b.style_wp = if wx <= w_sx / 2 {
                b.top_wp
            } else {
                b.bottom_wp
            };
        }
    }
}

/// Mark the window menu above all panes.
fn redraw_mark_menu(bctx: &mut redraw_build_ctx) {
    let Some(md) = bctx.menu else {
        return;
    };
    let Some((mx, my, sx, sy)) = menu_rect(md) else {
        return;
    };
    for py in 0..sy {
        for px in 0..sx {
            if let Some(cell) =
                bctx.get_window_cell(i64::from(mx) + i64::from(px), i64::from(my) + i64::from(py))
            {
                *cell = redraw_span_data::Menu { md, px, py };
            }
        }
    }
}

/// Return true if two adjacent build cells can be joined into one span.
fn redraw_compare_data(a: &redraw_span_data, b: &redraw_span_data) -> bool {
    use redraw_span_data::*;

    match (a, b) {
        (
            Pane {
                wp: awp,
                px: apx,
                py: apy,
            },
            Pane {
                wp: bwp,
                px: bpx,
                py: bpy,
            },
        ) => awp == bwp && apy == bpy && apx.checked_add(1) == Some(*bpx),
        (Border(a), Border(b)) => {
            // An arrow is drawn alone.
            a.flags & REDRAW_BORDER_IS_ARROW == 0
                && a.top_wp == b.top_wp
                && a.bottom_wp == b.bottom_wp
                && a.left_wp == b.left_wp
                && a.right_wp == b.right_wp
                && a.style_wp == b.style_wp
                && a.top_lines == b.top_lines
                && a.bottom_lines == b.bottom_lines
                && a.left_lines == b.left_lines
                && a.right_lines == b.right_lines
                && a.cell_type == b.cell_type
                && a.cell_mask == b.cell_mask
                && a.flags == b.flags
        }
        (
            Status {
                wp: awp,
                offset: aoff,
                cell_type: act,
            },
            Status {
                wp: bwp,
                offset: boff,
                cell_type: bct,
            },
        ) => awp == bwp && aoff.checked_add(1) == Some(*boff) && act == bct,
        (
            Scrollbar {
                wp: awp,
                y: ay,
                height: ah,
                flags: af,
            },
            Scrollbar {
                wp: bwp,
                y: by,
                height: bh,
                flags: bf,
            },
        ) => awp == bwp && ay == by && ah == bh && af == bf,
        (
            Menu {
                md: amd,
                px: apx,
                py: apy,
            },
            Menu {
                md: bmd,
                px: bpx,
                py: bpy,
            },
        ) => amd == bmd && apy == bpy && apx.checked_add(1) == Some(*bpx),
        (Outside, Outside) | (Empty, Empty) => true,
        _ => false,
    }
}

/// Build the temporary cells for a redraw scene. Return false if there is not enough memory for
/// them.
fn redraw_build_cells(bctx: &mut redraw_build_ctx, panes: &[PaneFacts]) -> bool {
    let Some(ncells) = (bctx.sx as usize).checked_mul(bctx.sy as usize) else {
        log_debug!("redraw_build_cells: too many cells");
        return false;
    };
    if bctx.cells.try_reserve_exact(ncells).is_err() {
        log_debug!(
            "redraw_build_cells: no memory for {}x{} cells",
            bctx.sx,
            bctx.sy
        );
        return false;
    }
    bctx.cells.resize(ncells, redraw_span_data::Empty);
    for y in 0..bctx.sy {
        for x in 0..bctx.sx {
            bctx.reset_cell(x, y);
        }
    }

    for wp in panes {
        redraw_mark_pane(bctx, wp);
    }
    redraw_mark_two_pane_colours(bctx);
    redraw_mark_menu(bctx);
    true
}

/// Build and return a redraw scene for a client.
fn redraw_make_scene(cid: ClientId) -> Option<Rc<redraw_scene>> {
    if with_client(cid, |c| c.flags.intersects(client_flag::SUSPENDED))? {
        return None;
    }
    let (mut bctx, panes) = redraw_set_context(cid)?;
    let w = bctx.w;
    let generation = redraw_scene_generation(w)?;

    if log_get_level() != 0 {
        log_debug!(
            "{}: building @{} scene ({}x{} {},{}; generation {})",
            String::from_utf8_lossy(&client_name_bytes(cid)),
            w.0,
            bctx.sx,
            bctx.sy,
            bctx.ox,
            bctx.oy,
            generation,
        );
    }

    if !redraw_build_cells(&mut bctx, &panes) {
        return None;
    }

    let lines = redraw_scene_lines(&mut bctx);

    if log_get_level() != 0 {
        log_debug!(
            "{}: finished building @{} scene",
            String::from_utf8_lossy(&client_name_bytes(cid)),
            w.0
        );
    }
    let visible_panes = redraw_scene_show_panes(&lines);
    Some(Rc::new(redraw_scene {
        w: bctx.w,
        lines,
        generation,
        sx: bctx.sx,
        sy: bctx.sy,
        ox: bctx.ox,
        oy: bctx.oy,
        visible_panes,
    }))
}

/// The lines of a scene: the cells of a line that have the same data are one span.
fn redraw_scene_lines(bctx: &mut redraw_build_ctx) -> Vec<redraw_line> {
    let mut lines = Vec::with_capacity(bctx.sy as usize);
    for y in 0..bctx.sy {
        let mut line = redraw_line::default();

        let mut x = 0;
        while x < bctx.sx {
            let x0 = x;
            let Some(first) = bctx.get_cell(x0, y).copied() else {
                break;
            };
            let mut last = first;
            x += 1;

            while x < bctx.sx {
                let Some(bc) = bctx.get_cell(x, y).copied() else {
                    break;
                };
                if !redraw_compare_data(&last, &bc) {
                    break;
                }
                last = bc;
                x += 1;
            }

            line.spans[first.redraw_span_type()].push(redraw_span {
                x: x0,
                width: x - x0,
                data: first,
            });
        }
        lines.push(line);
    }
    lines
}

/// The generation of the scenes of a window, or none if the window is gone.
fn redraw_scene_generation(w: WindowId) -> Option<u64> {
    with_state(|st| st.windows.with_any(w, |win| win.redraw_scene_generation))
}

/// Mark the cached redraw scenes of a window as out of date. What is under the mouse may have
/// changed too.
pub(crate) fn redraw_invalidate_scene(w: &mut window) {
    w.redraw_scene_generation = w.redraw_scene_generation.wrapping_add(1);
    w.flags |= window_flag::UPDATEPOINTER;
}

/// `redraw_invalidate_scene` for the ID of a window (nothing happens if it is gone).
pub fn redraw_invalidate_scene_id(w: WindowId) {
    with_state(|st| st.windows.with_mut_any(w, redraw_invalidate_scene));
}

/// With more damaged rectangles than this, they become one.
const REDRAW_DAMAGE_MAX: usize = 16;

/// Add a rectangle to the damage of a window of the size `(wsx, wsy)`: cut to the window, joined
/// with one that it touches if the result is not much larger, and all joined if there are too many.
fn redraw_add_damage(damage: &mut Vec<redraw_damage>, (wsx, wsy): (u32, u32), r: redraw_damage) {
    let redraw_damage { x, y, sx, sy, .. } = r;
    if x >= wsx || y >= wsy {
        return;
    }
    let (sx, sy) = (min(sx, wsx - x), min(sy, wsy - y));
    if sx == 0 || sy == 0 {
        return;
    }
    let join = |a: redraw_damage, b: redraw_damage| {
        let (x, y) = (min(a.x, b.x), min(a.y, b.y));
        redraw_damage {
            x,
            y,
            sx: max(a.x + a.sx, b.x + b.sx) - x,
            sy: max(a.y + a.sy, b.y + b.sy) - y,
            #[cfg(feature = "images")]
            scroll: a.scroll && b.scroll,
        }
    };
    let r = redraw_damage { sx, sy, ..r };
    let area = |r: redraw_damage| u64::from(r.sx) * u64::from(r.sy);

    for rd in damage.iter_mut() {
        if x > rd.x + rd.sx || rd.x > x + sx || y > rd.y + rd.sy || rd.y > y + sy {
            continue;
        }
        let both = join(r, *rd);
        if area(both) > 2 * (area(r) + area(*rd)) {
            continue;
        }
        *rd = both;
        return;
    }

    damage.push(r);
    if damage.len() > REDRAW_DAMAGE_MAX
        && let Some(all) = damage.iter().copied().reduce(join)
    {
        damage.clear();
        damage.push(all);
    }
}

/// Record that a rectangle of a window must be drawn again (nothing happens if it is gone).
pub fn redraw_damage_window(w: WindowId, x: u32, y: u32, sx: u32, sy: u32) {
    with_state(|st| {
        st.windows.with_mut_any(w, |win| {
            let size = (win.sx, win.sy);
            let r = redraw_damage {
                x,
                y,
                sx,
                sy,
                #[cfg(feature = "images")]
                scroll: false,
            };
            redraw_add_damage(&mut win.damage, size, r);
        })
    });
}

/// Record damage of a scroll. A terminal that did the scroll itself and moves the images with its
/// text does not draw it.
#[cfg(feature = "images")]
pub fn redraw_damage_scroll(w: WindowId, x: u32, y: u32, sx: u32, sy: u32) {
    with_state(|st| {
        st.windows.with_mut_any(w, |win| {
            if !win.scroll_pending {
                win.scroll_generation += 1;
                win.scroll_pending = true;
            }
            let size = (win.sx, win.sy);
            let scroll = true;
            redraw_add_damage(
                &mut win.damage,
                size,
                redraw_damage {
                    x,
                    y,
                    sx,
                    sy,
                    scroll,
                },
            );
        })
    });
}

/// Keep whether the terminal did the scroll of the pane of a command itself (`failed`: it draws
/// the lines again), for the damage of the scroll.
#[cfg(feature = "images")]
pub fn redraw_scroll_result(tty: &mut tty, ctx: &tty_ctx, failed: bool) {
    let (TtyTarget::Pane(id) | TtyTarget::PanePending(id)) = ctx.target else {
        return;
    };
    let pending = pane_window_id(id).and_then(|w| {
        with_state(|st| {
            st.windows.with_any(w, |win| {
                win.scroll_pending.then_some((w, win.scroll_generation))
            })
        })
        .flatten()
    });
    let Some((w, generation)) = pending else {
        return;
    };
    if tty.scroll_window != Some(w) || tty.scroll_generation != generation {
        tty.scroll_window = Some(w);
        tty.scroll_generation = generation;
        tty.scroll_failed = false;
    }
    tty.scroll_failed |= failed;
}

/// Did the terminal of the client do all the scrolls of the pending damage of the window itself,
/// and do its images move with its text?
#[cfg(feature = "images")]
fn redraw_client_scrolled(cid: ClientId, w: WindowId) -> bool {
    let Some(generation) = with_state(|st| st.windows.with_any(w, |win| win.scroll_generation))
    else {
        return false;
    };
    with_state(|st| {
        st.clients.with_mut_any(cid, |c| {
            crate::image_draw::image_backend_scrolls(&mut c.tty)
                && c.tty.scroll_window == Some(w)
                && c.tty.scroll_generation == generation
                && !c.tty.scroll_failed
        })
    }) == Some(true)
}

/// Does the cached scene of a client show this window?
pub fn redraw_client_has_window(cid: ClientId, w: WindowId) -> bool {
    with_client(cid, |c| c.redraw_scene.as_ref().is_some_and(|s| s.w == w)) == Some(true)
}

/// Mark all cached redraw scenes as out of date.
pub fn redraw_invalidate_all_scenes() {
    for w in all_window_ids().collect::<Vec<_>>() {
        redraw_invalidate_scene_id(w);
    }
}

/// Take the cached redraw scene out of the client, rebuilding it if needed. The caller puts it
/// back when it has finished with it, so nothing in the client is borrowed while the scene is
/// drawn.
fn redraw_get_scene(cid: ClientId) -> Option<Rc<redraw_scene>> {
    if !redraw_client_can_show(cid) {
        redraw_free_scene(cid);
        return None;
    }
    let scene = with_client(cid, |c| c.redraw_scene.clone()).flatten();
    let w = redraw_client_window(cid)?;
    let (ox, oy, sx, sy) = redraw_get_window_offset(cid)?;

    let reason = match &scene {
        None => Some("missing"),
        Some(scene) => scene.invalid_reason(w, redraw_scene_generation(w)?, (ox, oy, sx, sy)),
    };
    let Some(reason) = reason else {
        return scene;
    };
    if log_get_level() != 0 {
        log_debug!(
            "{}: @{} scene invalid: {}",
            String::from_utf8_lossy(&client_name_bytes(cid)),
            w.0,
            reason
        );
    }
    drop(scene);
    redraw_free_scene(cid);
    let scene = redraw_make_scene(cid);
    with_state(|st| {
        st.clients
            .with_mut_any(cid, |c| c.redraw_scene.clone_from(&scene))
    });
    scene
}

/// Draw a pane span.
fn redraw_draw_pane_span(dctx: &redraw_draw_ctx, span: &redraw_span, x: u32, y: u32, n: u32) {
    let redraw_span_data::Pane { wp: id, px, py } = span.data else {
        return;
    };

    // The colours can make the pane work out its styles, which runs outside any scope: they are
    // first, then the pane is read in a scope of its own.
    let Some((fg, bg, dim)) = tty_default_colours(id) else {
        return;
    };
    let defaults = grid_cell {
        fg,
        bg,
        ..GRID_DEFAULT_CELL
    };
    let px = px.saturating_add(x.saturating_sub(span.x));

    with_state(|st| {
        st.panes.with_any(id, |wp| {
            let draw = |s: &screen| {
                // The pane can be smaller than the scene says if the scene is about to be rebuilt.
                if py >= s.size_y() {
                    return;
                }
                let style_ctx = tty_style_ctx {
                    defaults,
                    palette: Some(wp.palette.clone()),
                    dim,
                    hyperlinks: s.hyperlinks,
                };
                dctx.draw_line(s, (px, py, n), (x, y), Some(&style_ctx));
            };
            // A pane whose mode is gone shows its base screen.
            if window_pane_with_shown_screen(wp, draw).is_none() {
                draw(&wp.base);
            }
        })
    });
}

/// Get default border style for spans without a pane.
fn redraw_get_default_border_style(dctx: &mut redraw_draw_ctx, gc: &mut grid_cell) -> pane_lines {
    if !dctx.default_set {
        let w = dctx.scene.w;
        let s = with_client(dctx.cid, client_session_id).flatten();
        let mut ft = FormatTree::new(None, None, FORMAT_NONE, format_flags::empty());
        ft.defaults(Some(dctx.cid), s, s.and_then(session_curw), None);
        dctx.default_gc = GRID_DEFAULT_CELL;
        dctx.default_dim = OptionsSource::Window(w)
            .style_apply_dim(&mut dctx.default_gc, c"pane-border-style", &mut ft)
            .unwrap_or(0);
        drop(ft);
        dctx.pane_lines = OptionsSource::Window(w)
            .number("pane-border-lines")
            .and_then(|n| pane_lines::try_from(n as i32).ok())
            .unwrap_or_default();
        dctx.default_set = true;
    }
    *gc = dctx.default_gc;
    dctx.pane_lines
}

/// For this border span, pick the pane whose border style should colour it. Prefer an explicitly
/// assigned style owner, then the active adjacent pane, then any adjacent pane.
fn redraw_get_pane_for_border_style(
    dctx: &redraw_draw_ctx,
    border: &redraw_border,
) -> Option<PaneId> {
    let active = dctx.active;

    if border.style_wp.is_some() {
        return border.style_wp;
    }
    if let Some(active) = active
        && border.has_pane(active)
    {
        return Some(active);
    }

    [
        border.top_wp,
        border.bottom_wp,
        border.left_wp,
        border.right_wp,
    ]
    .into_iter()
    .flatten()
    .next()
}

/// Draw arrow indicator if this border span is an arrow cell.
fn redraw_draw_border_arrow(dctx: &redraw_draw_ctx, border: &redraw_border, gc: &mut grid_cell) {
    let active = dctx.active;

    if active.is_none() || border.flags & REDRAW_BORDER_IS_ARROW == 0 {
        return;
    }

    let ch = if border.left_wp == active {
        b','
    } else if border.right_wp == active {
        b'+'
    } else if border.top_wp == active {
        b'-'
    } else if border.bottom_wp == active {
        b'.'
    } else {
        return;
    };

    utf8_set(&mut gc.data, ch);
    gc.attr |= grid_attr::GRID_ATTR_CHARSET;
}

/// Draw a border span.
fn redraw_draw_border_span(dctx: &mut redraw_draw_ctx, span: &redraw_span, x: u32, y: u32, n: u32) {
    let w = dctx.scene.w;
    let mut gc = grid_cell::ZERO;

    let (wp, cell_type) = match &span.data {
        redraw_span_data::Border(b) => (redraw_get_pane_for_border_style(dctx, b), b.cell_type),
        _ => (None, cell_type::CELL_NONE),
    };

    let dim;
    if let Some(wp) = wp {
        dim = window_pane_get_border_style(wp, dctx.cid, &mut gc);
        window_pane_get_border_cell(wp, cell_type, &mut gc);
    } else {
        let mut pane_lines = redraw_get_default_border_style(dctx, &mut gc);
        dim = dctx.default_dim;
        match span.data {
            redraw_span_data::Outside => window_get_fill_cell(w, false, &mut gc),
            redraw_span_data::Empty => window_get_fill_cell(w, true, &mut gc),
            _ => {
                if !matches!(span.data, redraw_span_data::Border(_)) {
                    pane_lines = pane_lines::PANE_LINES_SINGLE;
                }
                window_get_border_cell(None, pane_lines, cell_type, &mut gc);
            }
        }
    }

    if let redraw_span_data::Border(b) = &span.data {
        if dctx.active_border_only && !dctx.active.is_some_and(|active| b.has_pane(active)) {
            gc.attr &= !grid_attr::GRID_ATTR_CHARSET;
            utf8_set(&mut gc.data, b' ');
        } else {
            if dctx.marked.is_some_and(|marked| b.has_pane(marked)) {
                gc.attr ^= grid_attr::GRID_ATTR_REVERSE;
            }
            redraw_draw_border_arrow(dctx, b, &mut gc);
        }
    }

    let isolates = cell_type == cell_type::CELL_UD && dctx.isolates;
    dctx.cursor(x, y);
    if isolates {
        dctx.puts(REDRAW_END_ISOLATE);
    }
    let style_ctx = tty_style_ctx {
        defaults: GRID_DEFAULT_CELL,
        palette: None,
        dim,
        hyperlinks: None,
    };
    for _ in 0..n {
        dctx.with_tty(|tty| tty_cell(tty, &gc, Some(&style_ctx)));
    }
    if isolates {
        dctx.puts(REDRAW_START_ISOLATE);
    }
}

/// Draw a pane status span.
fn redraw_draw_status_span(dctx: &redraw_draw_ctx, span: &redraw_span, x: u32, y: u32, n: u32) {
    let redraw_span_data::Status { wp, offset, .. } = span.data else {
        return;
    };
    let px = offset.saturating_add(x.saturating_sub(span.x));
    with_state(|st| {
        st.panes.with_any(wp, |p| {
            let s = &p.status_screen;
            let sx = s.size_x();
            if px < sx {
                let style_ctx = tty_style_ctx {
                    defaults: GRID_DEFAULT_CELL,
                    palette: None,
                    dim: p.status_dim,
                    hyperlinks: s.hyperlinks,
                };
                dctx.draw_line(s, (px, 0, min(n, sx - px)), (x, y), Some(&style_ctx));
            }
        })
    });
}

/// Draw a scrollbar span.
fn redraw_draw_scrollbar_span(dctx: &redraw_draw_ctx, span: &redraw_span, x: u32, y: u32, n: u32) {
    let redraw_span_data::Scrollbar {
        wp: id,
        y: sb_y,
        height: sb_h,
        flags,
    } = span.data
    else {
        return;
    };
    let no_mode = window_pane_mode_id(id) == WINDOW_PANE_NO_MODE;
    let Some((gc, sb_w, sb_pad, screen_height)) = with_state(|st| {
        st.panes.with_any(id, |p| {
            let style = &p.scrollbar_style;
            // The screen is read in the scope of the pane (the screen of a mode is in the modes).
            let height = no_mode
                .then(|| {
                    window_pane_with_shown_screen(p, |s| {
                        u64::from(s.size_y()) + u64::from(s.hsize())
                    })
                })
                .flatten();
            (style.gc, style.width, style.pad, height)
        })
    }) else {
        return;
    };
    let mut slider_h: u32;
    let mut slider_y: u32;

    if no_mode {
        let total_height = screen_height.unwrap_or(0);
        if total_height == 0 {
            return;
        }
        let pct_view = f64::from(sb_h) / total_height as f64;
        slider_h = (f64::from(sb_h) * pct_view) as u32;
        slider_y = sb_h.saturating_sub(slider_h);
    } else {
        if window_pane_mode_first_id(id).is_none() {
            return;
        }
        let Some((cm_y, cm_size)) = window_copy_current_offset(id) else {
            return;
        };
        let total_height = u64::from(cm_size) + u64::from(sb_h);
        if total_height == 0 {
            return;
        }
        let pct_view = f64::from(sb_h) / total_height as f64;
        slider_h = (f64::from(sb_h) * pct_view) as u32;
        slider_y = (f64::from(sb_h + 1) * (f64::from(cm_y) / total_height as f64)) as u32;
    }

    if slider_h < 1 {
        slider_h = 1;
    }
    if slider_y >= sb_h {
        slider_y = sb_h.saturating_sub(1);
    }

    // Store current position and height of the slider.
    with_state(|st| {
        st.panes.with_mut_any(id, |p| {
            p.sb_slider_y = slider_y;
            p.sb_slider_h = slider_h;
        })
    });

    let mut slgc = gc;
    slgc.fg = gc.bg;
    slgc.bg = gc.fg;
    let Some((fg, bg, _)) = tty_default_colours(id) else {
        return;
    };
    let pad_gc = grid_cell {
        fg,
        bg,
        ..GRID_DEFAULT_CELL
    };

    let sb_w = u64::try_from(sb_w).unwrap_or(0);
    let sb_pad = u64::try_from(sb_pad).unwrap_or(0);
    let off = u64::from(x.saturating_sub(span.x));
    let on_slider = sb_y >= slider_y && u64::from(sb_y) < u64::from(slider_y) + u64::from(slider_h);

    dctx.cursor(x, y);
    for i in 0..u64::from(n) {
        let in_padding = if flags & REDRAW_SCROLLBAR_LEFT != 0 {
            off + i >= sb_w && off + i < sb_w + sb_pad
        } else {
            off + i < sb_pad
        };
        if in_padding {
            dctx.cell(&pad_gc);
            continue;
        }

        dctx.cell(if on_slider { &slgc } else { &gc });
    }
}

/// Draw the images of a pane span, over its text. The span is as in the scene, not yet moved to
/// the columns of the tty.
#[cfg(feature = "images")]
fn redraw_draw_image_span(dctx: &redraw_draw_ctx, span: &redraw_span, y: u32) {
    let redraw_span_data::Pane { wp: id, px, py } = span.data else {
        return;
    };
    let (x, n) = (span.x + dctx.left, span.width);
    with_state(|st| {
        st.panes.with_any(id, |wp| {
            let draw = |s: &screen| {
                dctx.with_tty(|tty| {
                    crate::image_draw::image_draw_line(tty, s, px, py, n, x, y);
                });
            };
            if window_pane_with_shown_screen(wp, draw).is_none() {
                draw(&wp.base);
            }
        })
    });
}

/// Draw a menu span.
fn redraw_draw_menu_span(dctx: &redraw_draw_ctx, span: &redraw_span, x: u32, y: u32, n: u32) {
    let redraw_span_data::Menu { md, px, py } = span.data else {
        return;
    };
    #[cfg(feature = "images")]
    dctx.image_redraw_start(x, y, n, 1);
    let px = px.wrapping_add(x.wrapping_sub(span.x));
    with_state(|st| {
        st.menus.with(md, |data| {
            dctx.draw_line(&data.s, (px, py, n), (x, y), None);
        })
    });
}

/// Draw a span.
fn redraw_draw_span(dctx: &mut redraw_draw_ctx, span: &redraw_span, y: u32) {
    if let redraw_span_data::Status { wp, .. } = span.data
        && !with_state(|st| {
            st.panes.with_any(wp, |p| {
                p.flags.intersects(window_pane_flags::PANE_NEWSTATUS)
            })
        })
        .unwrap_or(false)
    {
        return;
    }

    // The scene is in columns of the window area; on the tty they start after what is left of it.
    let shifted = redraw_span {
        x: span.x + dctx.left,
        width: span.width,
        data: span.data,
    };
    let span = &shifted;

    let (x, n) = (span.x, span.width);
    match span.data {
        redraw_span_data::Pane { .. } => redraw_draw_pane_span(dctx, span, x, y, n),
        redraw_span_data::Border(_) | redraw_span_data::Empty | redraw_span_data::Outside => {
            redraw_draw_border_span(dctx, span, x, y, n);
        }
        redraw_span_data::Status { .. } => redraw_draw_status_span(dctx, span, x, y, n),
        redraw_span_data::Scrollbar { .. } => redraw_draw_scrollbar_span(dctx, span, x, y, n),
        redraw_span_data::Menu { .. } => redraw_draw_menu_span(dctx, span, x, y, n),
    }
}

/// The line on the client for a line of the scene.
fn redraw_client_line(dctx: &redraw_draw_ctx, y: usize) -> u32 {
    let y = u32::try_from(y).unwrap_or(u32::MAX);
    if dctx.status_top {
        dctx.status_lines.saturating_add(y)
    } else {
        y
    }
}

/// Draw pane lines.
fn redraw_draw_pane_lines(dctx: &mut redraw_draw_ctx, wp: PaneId, flags: i32) {
    let scene = dctx.scene;
    let Some((yoff, psy)) = with_state(|st| {
        st.panes
            .with_any(wp, |p| (i64::from(p.yoff), i64::from(p.sy)))
    }) else {
        return;
    };
    let oy = i64::from(scene.oy);

    let top = max(yoff - oy, 0);
    let bottom = (yoff + psy - oy).clamp(0, i64::from(scene.sy));

    // The spans of the pane in the lines it covers.
    #[cfg(feature = "images")]
    let pane_spans = || {
        (top..bottom)
            .filter_map(|y| Some((y as usize, scene.lines.get(y as usize)?)))
            .flat_map(|(y, line)| {
                line.spans[REDRAW_SPAN_PANE]
                    .iter()
                    .filter(|span| {
                        matches!(span.data, redraw_span_data::Pane { wp: swp, .. } if swp == wp)
                    })
                    .map(move |span| (y, span))
            })
    };

    // Erase only the spans of the pane, so that panes over it stay.
    #[cfg(feature = "images")]
    if flags & REDRAW_PANE != 0 {
        for (y, span) in pane_spans() {
            let cy = redraw_client_line(dctx, y);
            dctx.image_redraw_start(span.x + dctx.left, cy, span.width, 1);
        }
    }

    for y in top..bottom {
        let Some(line) = scene.lines.get(y as usize) else {
            break;
        };
        let cy = redraw_client_line(dctx, y as usize);
        if flags & REDRAW_PANE != 0 {
            for span in &line.spans[REDRAW_SPAN_PANE] {
                if let redraw_span_data::Pane { wp: swp, .. } = span.data
                    && swp == wp
                {
                    redraw_draw_span(dctx, span, cy);
                }
            }
        }
        if flags & REDRAW_PANE_SCROLLBAR != 0 {
            for span in &line.spans[REDRAW_SPAN_SCROLLBAR] {
                if let redraw_span_data::Scrollbar { wp: swp, .. } = span.data
                    && swp == wp
                {
                    redraw_draw_span(dctx, span, cy);
                }
            }
        }
    }

    // The images go over the text of all lines.
    #[cfg(feature = "images")]
    {
        if flags & REDRAW_PANE != 0 {
            for (y, span) in pane_spans() {
                redraw_draw_image_span(dctx, span, redraw_client_line(dctx, y));
            }
        }
        dctx.image_draw_flush();
    }
}

/// Draw lines.
fn redraw_draw_lines(dctx: &mut redraw_draw_ctx, flags: i32) {
    let scene = dctx.scene;

    for (y, line) in scene.lines.iter().enumerate() {
        let cy = redraw_client_line(dctx, y);
        for (type_, spans) in line.spans.iter().enumerate() {
            if flags != REDRAW_ALL && flags & REDRAW_SPAN_OPERATION[type_] == 0 {
                continue;
            }
            for span in spans {
                redraw_draw_span(dctx, span, cy);
            }
        }
    }

    // The images go over the text of all lines.
    #[cfg(feature = "images")]
    {
        if flags == REDRAW_ALL || flags & REDRAW_SPAN_OPERATION[REDRAW_SPAN_PANE] != 0 {
            for (y, line) in scene.lines.iter().enumerate() {
                let cy = redraw_client_line(dctx, y);
                for span in &line.spans[REDRAW_SPAN_PANE] {
                    redraw_draw_image_span(dctx, span, cy);
                }
            }
        }
        dctx.image_draw_flush();
    }
}

/// Get line for pane status line.
fn redraw_pane_status_line(scene: &redraw_scene, wp: PaneId) -> Option<usize> {
    let pane_status = window_pane_get_pane_status_id(wp);
    if pane_status == pane_status::PANE_STATUS_OFF as i32 {
        return None;
    }

    let (yoff, psy) = with_state(|st| {
        st.panes
            .with_any(wp, |p| (i64::from(p.yoff), i64::from(p.sy)))
    })?;
    let wy = if pane_status == pane_status::PANE_STATUS_TOP as i32 {
        yoff - 1
    } else {
        yoff + psy
    };
    let (oy, sy) = (i64::from(scene.oy), i64::from(scene.sy));
    if wy < 0 || wy < oy || wy >= oy + sy {
        return None;
    }
    Some((wy - oy) as usize)
}

/// Get available width for pane status line, and the status spans of the line from the first of
/// the pane on. The width is 0 if the pane has no status line.
fn redraw_pane_status_width(scene: &redraw_scene, wp: PaneId) -> (u32, &[redraw_span]) {
    let Some(y) = redraw_pane_status_line(scene, wp) else {
        return (0, &[]);
    };
    let Some(line) = scene.lines.get(y) else {
        return (0, &[]);
    };

    let spans = &line.spans[REDRAW_SPAN_STATUS][..];
    let mut width = 0;
    let mut first = None;
    for (i, span) in spans.iter().enumerate() {
        if let redraw_span_data::Status {
            wp: swp, offset, ..
        } = span.data
            && swp == wp
        {
            first.get_or_insert(i);
            width = max(width, offset.saturating_add(span.width));
        }
    }
    match first {
        Some(first) => (width, &spans[first..]),
        None => (0, &[]),
    }
}

/// Set up draw context. The values of the client that the draw needs are copied here, once. None
/// if the client is gone, or has no session or window.
fn redraw_set_draw_context(cid: ClientId, scene: &redraw_scene) -> Option<redraw_draw_ctx<'_>> {
    let s = with_client(cid, client_session_id).flatten()?;
    let curw = session_curw(s)?;
    let w = winlink_window(curw)?;

    // The marked pane is the pane of the client if the mark is valid and in the window it shows.
    let mark = marked_state();
    let marked = (mark.s == Some(s) && mark.wl == Some(curw) && mark.is_valid())
        .then_some(mark.wp)
        .flatten();

    let (status_lines, left, side, isolates, tty_size, status_busy) = with_state(|st| {
        st.clients.with_any(cid, |c| {
            let side = u32::try_from(status_side_at_column(c))
                .ok()
                .map(|x| (x, status_side_size(c), status_side_rows(c)));
            (
                status_line_size_in(st, c),
                status_window_left(c),
                side,
                c.flags.intersects(client_flag::UTF8) && c.tty.term().has(tty_code_code::TTYC_BIDI),
                (c.tty.sx, c.tty.sy),
                c.message_string.is_some() || c.prompt_id.is_some(),
            )
        })
    })?;

    Some(redraw_draw_ctx {
        cid,
        scene,
        active: window_active_id(w),
        marked,
        status_lines,
        left,
        side,
        pane_lines: pane_lines::PANE_LINES_SINGLE,
        default_gc: grid_cell::ZERO,
        default_dim: 0,
        default_set: false,
        isolates,
        active_border_only: window_border_type_id(w) == PANE_BORDER_TYPE_SEPARATE_ACTIVE,
        status_top: OptionsSource::Session(s).number("status-position") == Some(0),
        tty_size,
        status_busy,
    })
}

/// Draw scene to client.
fn redraw_draw(cid: ClientId, wp: Option<PaneId>, mut flags: i32) {
    let Some(w) = redraw_client_window(cid) else {
        return;
    };
    let Some((suspended, message, prompt)) = with_client(cid, |c| {
        (
            c.flags.intersects(client_flag::SUSPENDED),
            c.message_string.is_some(),
            c.prompt_id.is_some(),
        )
    }) else {
        return;
    };

    if suspended {
        return;
    }

    if flags & REDRAW_STATUS != 0 {
        let redraw = if message {
            status_message_redraw(cid)
        } else if prompt {
            status_prompt_redraw(cid)
        } else {
            status_redraw(cid)
        };
        if redraw == 0 && flags != REDRAW_ALL {
            flags &= !REDRAW_STATUS;
            if flags == 0 {
                return;
            }
        }
    }

    if flags & REDRAW_SIDE_STATUS != 0 && !status_side_redraw(cid) && flags != REDRAW_ALL {
        flags &= !REDRAW_SIDE_STATUS;
        if flags == 0 {
            return;
        }
    }

    if log_get_level() != 0 {
        log_debug!(
            "{}: starting @{} redraw ({})",
            String::from_utf8_lossy(&client_name_bytes(cid)),
            w.0,
            redraw_flags_to_string(flags)
        );
    }

    let Some(scene) = redraw_get_scene(cid) else {
        return;
    };
    redraw_draw_scene(cid, wp, flags, &scene);
}

/// The size and place of a pane that has a prompt and is not empty.
fn redraw_pane_prompt_place(id: PaneId) -> Option<(u32, u32, i32, i32)> {
    with_state(|st| {
        st.panes.with_any(id, |p| {
            (p.prompt_id.is_some() && p.sx != 0 && p.sy != 0)
                .then_some((p.sx, p.sy, p.xoff, p.yoff))
        })
    })
    .flatten()
}

/// Build the screen of the prompt of a pane, one line of the width of the pane.
fn redraw_make_pane_prompt(id: PaneId) -> Option<screen> {
    let (prompt, psx, mut cursor) =
        with_state(|st| st.panes.with_any(id, |p| (p.prompt_id, p.sx, p.prompt_cx)))?;
    let prompt = prompt?;
    let mut screen = screen_new(psx, 1, 0);
    // The writer is stopped before the screen is drawn. The prompt code expands formats, so the
    // pane is not held while it draws; the column of the cursor is stored after.
    ScreenWriter::start(&mut screen).prompt(prompt, &mut cursor, 0, psx, 0);
    with_state(|st| st.panes.with_mut_any(id, |p| p.prompt_cx = cursor));
    Some(screen)
}

/// Draw the prompt of a pane over its content: on the last row of the pane, or the first one when
/// the status line is at the top. The positions are signed, as a pane can be partly outside the
/// part of the window that the client shows.
fn redraw_draw_pane_prompt(dctx: &redraw_draw_ctx, id: PaneId) {
    let scene = dctx.scene;
    let Some((psx, psy, pxoff, pyoff)) = redraw_pane_prompt_place(id) else {
        return;
    };
    let (ox, oy) = (scene.ox as i64, scene.oy as i64);
    let (sx, sy) = (scene.sx as i64, scene.sy as i64);
    let (xoff, wsx) = (pxoff as i64, psx as i64);

    let wy = if dctx.status_top {
        pyoff as i64
    } else {
        pyoff as i64 + psy as i64 - 1
    };
    if wy < oy || wy >= oy + sy {
        return;
    }
    let line = wy - oy;
    let cy = if dctx.status_top {
        dctx.status_lines as i64 + line
    } else {
        line
    };

    if xoff + wsx <= ox || xoff >= ox + sx {
        return;
    }
    let (offset, px) = if xoff < ox {
        (ox - xoff, 0)
    } else {
        (0, xoff - ox)
    };
    let mut width = wsx - offset;
    if px + width > sx {
        width = sx - px;
    }

    let Some(mut screen) = redraw_make_pane_prompt(id) else {
        return;
    };

    #[cfg(feature = "images")]
    dctx.image_redraw_start(px as u32 + dctx.left, cy as u32, width as u32, 1);

    // The first cell of the screen to draw, the line, the width, then where on the tty.
    dctx.draw_line(
        &screen,
        (offset as u32, 0, width as u32),
        (px as u32 + dctx.left, cy as u32),
        None,
    );
    screen_free(&mut screen);
}

/// Make the status screen of a pane again for a draw of damage, once for the draw `generation`.
fn redraw_damage_refresh_status(dctx: &redraw_draw_ctx, wp: PaneId, generation: u32) {
    let done = with_state(|st| {
        st.panes.with_any(wp, |p| {
            p.flags.intersects(window_pane_flags::PANE_NEWSTATUS)
                && p.status_generation == generation
        })
    });
    if done != Some(false) {
        return;
    }
    let (width, spans) = redraw_pane_status_width(dctx.scene, wp);
    if width != 0 {
        window_make_pane_status(wp, dctx.cid, width, spans);
        with_state(|st| {
            st.panes.with_mut_any(wp, |p| {
                p.flags |= window_pane_flags::PANE_NEWSTATUS;
                p.status_generation = generation;
            })
        });
    }
}

/// Draw the prompt of a pane over a damaged span of the pane.
fn redraw_damage_draw_pane_prompt(dctx: &redraw_draw_ctx, span: &redraw_span, y: u32) {
    let redraw_span_data::Pane { wp, px, py } = span.data else {
        return;
    };
    let Some((psx, psy, ..)) = redraw_pane_prompt_place(wp) else {
        return;
    };
    let prompt_y = if dctx.status_top { 0 } else { psy - 1 };
    if py != prompt_y {
        return;
    }
    let Some(mut screen) = redraw_make_pane_prompt(wp) else {
        return;
    };
    if px < psx {
        let (x, width) = (span.x + dctx.left, min(span.width, psx - px));
        #[cfg(feature = "images")]
        dctx.image_redraw_start(x, y, width, 1);
        dctx.draw_line(&screen, (px, 0, width), (x, y), None);
    }
    screen_free(&mut screen);
}

/// Draw the spans that a damaged rectangle of the scene (x, y, sx, sy) touches, each in full.
fn redraw_draw_damage_rectangle(
    dctx: &mut redraw_draw_ctx,
    (x, y, sx, sy): (u32, u32, u32, u32),
    generation: u32,
) {
    let scene = dctx.scene;
    let hit = |span: &&redraw_span| span.x < x + sx && span.x + span.width > x;
    let lines = || {
        scene
            .lines
            .iter()
            .enumerate()
            .skip(y as usize)
            .take(sy as usize)
    };

    // Clear old image pixels on all damaged spans.
    #[cfg(feature = "images")]
    for (yy, line) in lines() {
        let cy = redraw_client_line(dctx, yy);
        for (type_, spans) in line.spans.iter().enumerate() {
            if type_ == REDRAW_SPAN_STATUS {
                continue;
            }
            for span in spans.iter().filter(hit) {
                dctx.image_redraw_start(span.x + dctx.left, cy, span.width, 1);
            }
        }
    }

    for (yy, line) in lines() {
        let cy = redraw_client_line(dctx, yy);
        for (type_, spans) in line.spans.iter().enumerate() {
            if type_ == REDRAW_SPAN_STATUS {
                continue;
            }
            for span in spans.iter().filter(hit) {
                redraw_draw_span(dctx, span, cy);
            }
        }
    }

    #[cfg(feature = "images")]
    {
        for (yy, line) in lines() {
            let cy = redraw_client_line(dctx, yy);
            for span in line.spans[REDRAW_SPAN_PANE].iter().filter(hit) {
                redraw_draw_image_span(dctx, span, cy);
            }
        }
        dctx.image_draw_flush();
    }

    // Prompts and pane status lines last.
    for (yy, line) in lines() {
        let cy = redraw_client_line(dctx, yy);
        for span in line.spans[REDRAW_SPAN_PANE].iter().filter(hit) {
            redraw_damage_draw_pane_prompt(dctx, span, cy);
        }
        for span in line.spans[REDRAW_SPAN_STATUS].iter().filter(hit) {
            if let redraw_span_data::Status { wp, .. } = span.data {
                redraw_damage_refresh_status(dctx, wp, generation);
                redraw_draw_span(dctx, span, cy);
            }
        }
    }
    #[cfg(feature = "images")]
    dctx.image_redraw_finish();
}

/// Draw the damage of the window of a client (nothing happens if there is none).
pub fn redraw_client_damage(cid: ClientId) {
    static GENERATION: AtomicU32 = AtomicU32::new(0);

    let Some(w) = redraw_client_window(cid) else {
        return;
    };
    // The draw runs server code, so it works on a copy.
    let Some(damage) = with_state(|st| {
        st.windows.with_any(w, |win| {
            (!win.damage.is_empty()).then(|| win.damage.clone())
        })
    })
    .flatten() else {
        return;
    };
    let generation = GENERATION.fetch_add(1, Ordering::Relaxed).wrapping_add(1);

    let Some(scene) = redraw_get_scene(cid) else {
        return;
    };
    if let Some(mut dctx) = redraw_set_draw_context(cid, &scene)
        && let Some((ox, oy, sx, sy)) = redraw_get_window_offset(cid)
    {
        for wp in window_pane_ids_of(w, PaneList::Panes) {
            with_state(|st| {
                st.panes.with_mut_any(wp, |p| {
                    p.border_gc_set = 0;
                    p.active_border_gc_set = 0;
                })
            });
        }
        dctx.start();
        for rd in &damage {
            #[cfg(feature = "images")]
            if rd.scroll && redraw_client_scrolled(cid, w) {
                continue;
            }
            let (x0, y0) = (max(rd.x, ox), max(rd.y, oy));
            let x1 = min(rd.x + rd.sx, ox.saturating_add(sx));
            let y1 = min(rd.y + rd.sy, oy.saturating_add(sy));
            if x0 < x1 && y0 < y1 {
                let r = (x0 - ox, y0 - oy, x1 - x0, y1 - y0);
                redraw_draw_damage_rectangle(&mut dctx, r, generation);
            }
        }
    }
}

/// End the synchronized update of a pane and clear what is dirty in it.
fn redraw_pane_clean(id: PaneId) {
    // The stop does nothing for a pane that is not in sync mode.
    screen_write_stop_sync_id(id);
    screen_write_clear_pending(id);
}

/// Draw a scene to client.
fn redraw_draw_scene(cid: ClientId, wp: Option<PaneId>, mut flags: i32, scene: &redraw_scene) {
    let Some(mut dctx) = redraw_set_draw_context(cid, scene) else {
        return;
    };
    let w = scene.w;
    let menu = with_state(|st| st.windows.with_any(w, |win| win.menu)).flatten();

    if let Some(menu) = menu {
        menu_update(menu);
    }
    let panes = window_pane_ids_of(w, PaneList::Panes);
    let set_flags = |id: PaneId, f: fn(&mut window_pane_flags, bool)| {
        with_state(|st| {
            st.panes
                .with_mut_any(id, |p| f(&mut p.flags, flags == REDRAW_ALL))
        });
    };

    if flags & (REDRAW_PANE_BORDER | REDRAW_PANE_STATUS) != 0 {
        for &pane in &panes {
            with_state(|st| {
                st.panes.with_mut_any(pane, |p| {
                    p.border_gc_set = 0;
                    p.active_border_gc_set = 0;
                })
            });
        }
    }

    if flags & REDRAW_PANE_STATUS != 0 {
        let mut redraw = false;
        for &pane in &panes {
            set_flags(pane, |f, all| {
                if all {
                    *f |= window_pane_flags::PANE_NEWSTATUS;
                } else {
                    *f &= !window_pane_flags::PANE_NEWSTATUS;
                }
            });

            let (width, spans) = redraw_pane_status_width(scene, pane);
            if width == 0 {
                continue;
            }

            if window_make_pane_status(pane, cid, width, spans) {
                set_flags(pane, |f, _| *f |= window_pane_flags::PANE_NEWSTATUS);
                redraw = true;
            }
        }
        if !redraw && flags != REDRAW_ALL {
            flags &= !REDRAW_PANE_STATUS;
            if flags == 0 {
                return;
            }
        }
    }

    if flags & REDRAW_PANE != 0 {
        if let Some(wp) = wp {
            redraw_pane_clean(wp);
        } else {
            for &pane in &panes {
                if window_pane_is_visible_id(pane) {
                    redraw_pane_clean(pane);
                }
            }
        }
    }
    // The synchronized update ends in server_client_reset_state.
    dctx.with_tty(tty_sync_start);
    #[cfg(feature = "images")]
    if wp.is_none() && flags & REDRAW_PANE != 0 {
        let top = redraw_client_line(&dctx, 0);
        dctx.image_redraw_start(dctx.left, top, scene.sx, scene.sy);
    }
    dctx.hide_cursor();

    if let Some(wp) = wp {
        redraw_draw_pane_lines(&mut dctx, wp, flags);
    } else {
        redraw_draw_lines(&mut dctx, flags);
    }

    if flags & REDRAW_PANE != 0 {
        if let Some(wp) = wp {
            redraw_draw_pane_prompt(&dctx, wp);
        } else {
            for &pane in &panes {
                if window_pane_is_visible_id(pane) {
                    redraw_draw_pane_prompt(&dctx, pane);
                }
            }
        }
    }
    if menu.is_some() && flags & REDRAW_MENU != 0 {
        redraw_draw_lines(&mut dctx, REDRAW_MENU);
    }

    let (tty_sx, tty_sy) = dctx.tty_size;
    if flags & REDRAW_SIDE_STATUS != 0
        && let Some((x, width, rows)) = dctx.side
    {
        for i in 0..rows {
            dctx.draw_side_status_line((0, i, width), (x, redraw_client_line(&dctx, i as usize)));
        }
    }
    if flags & REDRAW_SIDEBAR != 0 {
        let rows = tty_sy.saturating_sub(dctx.status_lines);
        agent_sidebar_draw(cid, redraw_client_line(&dctx, 0), rows);
    }

    if flags & REDRAW_STATUS != 0 {
        let mut lines = dctx.status_lines;
        if dctx.status_busy {
            lines = max(lines, 1);
        }
        let y = if dctx.status_top {
            0
        } else {
            tty_sy.saturating_sub(lines)
        };
        for i in 0..lines {
            dctx.draw_status_line((0, i, tty_sx), (0, y.saturating_add(i)));
        }
    }

    #[cfg(feature = "images")]
    dctx.image_redraw_finish();
    dctx.reset();

    if log_get_level() != 0 {
        log_debug!(
            "{}: finished @{} redraw",
            String::from_utf8_lossy(&client_name_bytes(cid)),
            w.0
        );
    }
}

/// Get border cell type beneath the status cell at offset x in the pane status line. The spans are
/// the status spans of the line, starting with the first one of the pane, and `idx` is the span
/// found last (the offsets only go forward, so the search starts there). A cell that is not in a
/// span is a horizontal line.
pub fn redraw_get_status_border_cell_type(
    spans: &[redraw_span],
    idx: &mut usize,
    x: u32,
) -> cell_type {
    let Some(redraw_span_data::Status { wp, .. }) = spans.get(*idx).map(|span| span.data) else {
        return cell_type::CELL_LR;
    };

    for (i, span) in spans.iter().enumerate().skip(*idx) {
        let redraw_span_data::Status {
            wp: swp,
            offset,
            cell_type,
        } = span.data
        else {
            continue;
        };
        if swp != wp {
            continue;
        }

        let end = offset.saturating_add(span.width);
        if x >= offset && x < end {
            *idx = i;
            return cell_type;
        }
        if offset > x {
            *idx = i;
            return cell_type::CELL_LR;
        }
    }
    *idx = spans.len();
    cell_type::CELL_LR
}

/// Draw the screen of a client (nothing happens if the client is gone).
pub fn redraw_screen_id(id: ClientId) {
    // The values of the client that decide what to draw, copied once.
    let Some((client_flags, sidebar, side)) = with_client(id, |c| {
        (c.flags, sidebar_width(c) != 0, status_side_size(c) != 0)
    }) else {
        return;
    };
    let Some(menu) = redraw_window_has_menu(id) else {
        return;
    };
    let mut flags = 0;

    if client_flags.intersects(client_flag::REDRAWWINDOW) {
        redraw_draw(id, None, REDRAW_ALL);
        return;
    }

    if client_flags.intersects(client_flag::REDRAWBORDERS) {
        flags |= REDRAW_PANE_BORDER | REDRAW_PANE_STATUS;
    }
    if client_flags.intersects(client_flag::REDRAWSTATUS) {
        flags |= REDRAW_STATUS | REDRAW_PANE_STATUS;
        if side {
            flags |= REDRAW_SIDE_STATUS;
        }
        // Only with a sidebar: else nothing is drawn when the status line is the same.
        if sidebar {
            flags |= REDRAW_SIDEBAR;
        }
    }
    if client_flags.intersects(client_flag::REDRAWMENU) || menu {
        flags |= REDRAW_MENU;
    }
    if flags != 0 {
        redraw_draw(id, None, flags);
    }
}

/// Does the window that a client shows have a menu? None if the client is gone or has no window.
fn redraw_window_has_menu(cid: ClientId) -> Option<bool> {
    let w = redraw_client_window(cid)?;
    with_state(|st| st.windows.with_any(w, |win| win.menu.is_some()))
}

/// Draw a single pane of a client (nothing happens if the client is gone).
pub fn redraw_pane_id(id: ClientId, wp: PaneId) {
    redraw_draw(id, Some(wp), REDRAW_PANE | REDRAW_PANE_SCROLLBAR);
    if redraw_window_has_menu(id) == Some(true) {
        redraw_draw(id, None, REDRAW_MENU);
    }
}

/// Draw the scrollbar of a pane of a client (nothing happens if the client is gone).
pub fn redraw_pane_scrollbar_id(id: ClientId, wp: PaneId) {
    redraw_draw(id, Some(wp), REDRAW_PANE_SCROLLBAR);
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A pane ID that is compared but never looked up.
    fn pane(n: u32) -> PaneId {
        PaneId(n)
    }

    fn border(top: PaneId, bottom: PaneId) -> redraw_border {
        redraw_border {
            top_wp: Some(top),
            bottom_wp: Some(bottom),
            cell_type: cell_type::CELL_LR,
            cell_mask: REDRAW_BORDER_L | REDRAW_BORDER_R,
            ..redraw_border::EMPTY
        }
    }

    fn status(wp: PaneId, offset: u32, width: u32, cell_type: cell_type) -> redraw_span {
        redraw_span {
            x: 10 + offset,
            width,
            data: redraw_span_data::Status {
                wp,
                offset,
                cell_type,
            },
        }
    }

    #[test]
    fn cell_type_of_all_masks() {
        use cell_type::*;
        // The masks 0 to 15: bit 0 is left, 1 is right, 2 is up and 3 is down.
        let want = [
            CELL_NONE, CELL_LR, CELL_LR, CELL_LR, CELL_UD, CELL_LU, CELL_RU, CELL_LRU, CELL_UD,
            CELL_LD, CELL_RD, CELL_LRD, CELL_UD, CELL_ULD, CELL_URD, CELL_LRUD,
        ];
        for (mask, want) in want.into_iter().enumerate() {
            assert_eq!(redraw_get_cell_type(mask as i32), want, "mask {mask}");
        }
    }

    #[test]
    fn compare_pane_cells_need_the_next_column_of_the_same_line() {
        use redraw_span_data::*;
        let (a, b) = (pane(1), pane(2));
        let at = |wp, px, py| Pane { wp, px, py };

        assert!(redraw_compare_data(&at(a, 3, 4), &at(a, 4, 4)));
        assert!(!redraw_compare_data(&at(a, 3, 4), &at(a, 3, 4)));
        assert!(!redraw_compare_data(&at(a, 3, 4), &at(a, 5, 4)));
        assert!(!redraw_compare_data(&at(a, 3, 4), &at(a, 4, 5)));
        assert!(!redraw_compare_data(&at(a, 3, 4), &at(b, 4, 4)));
        // The next column of the last column does not exist.
        assert!(!redraw_compare_data(&at(a, u32::MAX, 4), &at(a, 0, 4)));
    }

    #[test]
    fn compare_border_cells_and_arrows() {
        use redraw_span_data::Border;
        let (a, b) = (pane(1), pane(2));

        let one = border(a, b);
        assert!(redraw_compare_data(&Border(one), &Border(one)));

        let mut other = one;
        other.bottom_wp = Some(a);
        assert!(!redraw_compare_data(&Border(one), &Border(other)));
        other = one;
        other.cell_type = cell_type::CELL_UD;
        assert!(!redraw_compare_data(&Border(one), &Border(other)));
        other = one;
        other.right_lines = pane_lines::PANE_LINES_HEAVY;
        assert!(!redraw_compare_data(&Border(one), &Border(other)));
        other = one;
        other.style_wp = Some(a);
        assert!(!redraw_compare_data(&Border(one), &Border(other)));

        // Arrow cells are never joined, not even to themselves.
        let mut arrow = one;
        arrow.flags = REDRAW_BORDER_IS_ARROW;
        assert!(!redraw_compare_data(&Border(arrow), &Border(arrow)));
        assert!(!redraw_compare_data(&Border(arrow), &Border(one)));
        assert!(!redraw_compare_data(&Border(one), &Border(arrow)));
    }

    #[test]
    fn compare_status_scrollbar_empty_and_outside() {
        use redraw_span_data::*;
        let (a, b) = (pane(1), pane(2));
        let st = |wp, offset, cell_type| Status {
            wp,
            offset,
            cell_type,
        };
        let sb = |wp, y, flags| Scrollbar {
            wp,
            y,
            height: 5,
            flags,
        };

        let lr = cell_type::CELL_LR;
        assert!(redraw_compare_data(&st(a, 0, lr), &st(a, 1, lr)));
        assert!(!redraw_compare_data(&st(a, 0, lr), &st(a, 2, lr)));
        assert!(!redraw_compare_data(&st(a, 0, lr), &st(b, 1, lr)));
        assert!(!redraw_compare_data(
            &st(a, 0, lr),
            &st(a, 1, cell_type::CELL_UD)
        ));

        assert!(redraw_compare_data(&sb(a, 2, 4), &sb(a, 2, 4)));
        assert!(!redraw_compare_data(&sb(a, 2, 4), &sb(a, 3, 4)));
        assert!(!redraw_compare_data(&sb(a, 2, 4), &sb(a, 2, 2)));
        assert!(!redraw_compare_data(&sb(a, 2, 4), &sb(b, 2, 4)));

        assert!(redraw_compare_data(&Empty, &Empty));
        assert!(redraw_compare_data(&Outside, &Outside));
        assert!(!redraw_compare_data(&Empty, &Outside));
        assert!(!redraw_compare_data(&Empty, &Border(border(a, b))));
    }

    #[test]
    fn span_types_are_drawn_in_c_order() {
        use redraw_span_data::*;
        let wp = pane(1);

        assert_eq!(Pane { wp, px: 0, py: 0 }.redraw_span_type(), 0);
        assert_eq!(Outside.redraw_span_type(), 1);
        assert_eq!(Empty.redraw_span_type(), 2);
        assert_eq!(
            Status {
                wp,
                offset: 0,
                cell_type: cell_type::CELL_LR
            }
            .redraw_span_type(),
            3
        );
        assert_eq!(Border(redraw_border::EMPTY).redraw_span_type(), 4);
        assert_eq!(
            Scrollbar {
                wp,
                y: 0,
                height: 1,
                flags: 0
            }
            .redraw_span_type(),
            5
        );
        assert_eq!(
            Menu {
                md: MenuId(0),
                px: 0,
                py: 0
            }
            .redraw_span_type(),
            6
        );
    }

    #[test]
    fn menu_cells_join_along_a_line_of_one_menu() {
        use redraw_span_data::Menu;
        let (a, b) = (MenuId(1), MenuId(0));
        let cell = |md, px, py| Menu { md, px, py };

        assert!(redraw_compare_data(&cell(a, 0, 1), &cell(a, 1, 1)));
        assert!(!redraw_compare_data(&cell(a, 0, 1), &cell(a, 2, 1)));
        assert!(!redraw_compare_data(&cell(a, 0, 1), &cell(a, 1, 2)));
        assert!(!redraw_compare_data(&cell(a, 0, 1), &cell(b, 1, 1)));
    }

    #[test]
    fn status_border_cell_type_walks_forward() {
        use cell_type::*;
        let (a, b) = (pane(1), pane(2));
        // The status line of pane a has the offsets 0 to 2 (cell type RD), a gap at 3 and 4, and
        // the offsets 5 to 6 (LRU). A span of pane b is between them in the line.
        let spans = [
            status(a, 0, 3, CELL_RD),
            status(b, 0, 9, CELL_UD),
            status(a, 5, 2, CELL_LRU),
        ];
        let mut idx = 0;

        assert_eq!(
            redraw_get_status_border_cell_type(&spans, &mut idx, 0),
            CELL_RD
        );
        assert_eq!(idx, 0);
        assert_eq!(
            redraw_get_status_border_cell_type(&spans, &mut idx, 2),
            CELL_RD
        );
        assert_eq!(idx, 0);
        // A gap: a horizontal line, the cursor is at the next span of the pane.
        assert_eq!(
            redraw_get_status_border_cell_type(&spans, &mut idx, 3),
            CELL_LR
        );
        assert_eq!(idx, 2);
        assert_eq!(
            redraw_get_status_border_cell_type(&spans, &mut idx, 4),
            CELL_LR
        );
        assert_eq!(idx, 2);
        assert_eq!(
            redraw_get_status_border_cell_type(&spans, &mut idx, 5),
            CELL_LRU
        );
        assert_eq!(
            redraw_get_status_border_cell_type(&spans, &mut idx, 6),
            CELL_LRU
        );
        assert_eq!(idx, 2);
        // Past the last span: horizontal lines, and the cursor stays at the end.
        assert_eq!(
            redraw_get_status_border_cell_type(&spans, &mut idx, 7),
            CELL_LR
        );
        assert_eq!(idx, 3);
        assert_eq!(
            redraw_get_status_border_cell_type(&spans, &mut idx, 8),
            CELL_LR
        );
        assert_eq!(idx, 3);
    }

    #[test]
    fn status_border_cell_type_never_goes_back() {
        use cell_type::*;
        let a = pane(1);
        let spans = [status(a, 0, 2, CELL_RD), status(a, 2, 2, CELL_LRD)];
        let mut idx = 1;

        // The cursor is at the second span, so the first one is not seen again.
        assert_eq!(
            redraw_get_status_border_cell_type(&spans, &mut idx, 0),
            CELL_LR
        );
        assert_eq!(idx, 1);
        assert_eq!(
            redraw_get_status_border_cell_type(&spans, &mut idx, 3),
            CELL_LRD
        );
    }

    #[test]
    fn status_border_cell_type_without_status_spans() {
        use cell_type::*;
        let a = pane(1);
        let mut idx = 0;

        assert_eq!(
            redraw_get_status_border_cell_type(&[], &mut idx, 0),
            CELL_LR
        );
        let spans = [redraw_span {
            x: 0,
            width: 4,
            data: redraw_span_data::Empty,
        }];
        assert_eq!(
            redraw_get_status_border_cell_type(&spans, &mut idx, 0),
            CELL_LR
        );
        let spans = [status(a, 0, 2, CELL_RD)];
        idx = 5;
        assert_eq!(
            redraw_get_status_border_cell_type(&spans, &mut idx, 0),
            CELL_LR
        );
    }

    fn scene() -> redraw_scene {
        redraw_scene {
            w: WindowId(7),
            lines: Vec::new(),
            generation: 3,
            sx: 80,
            sy: 23,
            ox: 5,
            oy: 6,
            visible_panes: Vec::new(),
        }
    }

    #[test]
    fn scene_is_valid_for_the_same_window_generation_offset_and_size() {
        let scene = scene();

        assert_eq!(scene.invalid_reason(scene.w, 3, (5, 6, 80, 23)), None);
    }

    #[test]
    fn scene_is_invalid_when_anything_changes() {
        let scene = scene();
        let other = WindowId(8);

        assert_eq!(
            scene.invalid_reason(other, 3, (5, 6, 80, 23)),
            Some("window changed")
        );
        assert_eq!(
            scene.invalid_reason(scene.w, 4, (5, 6, 80, 23)),
            Some("generation changed")
        );
        assert_eq!(
            scene.invalid_reason(scene.w, 3, (4, 6, 80, 23)),
            Some("offset changed")
        );
        assert_eq!(
            scene.invalid_reason(scene.w, 3, (5, 7, 80, 23)),
            Some("offset changed")
        );
        assert_eq!(
            scene.invalid_reason(scene.w, 3, (5, 6, 81, 23)),
            Some("size changed")
        );
        assert_eq!(
            scene.invalid_reason(scene.w, 3, (5, 6, 80, 24)),
            Some("size changed")
        );
    }

    fn rect(x: u32, y: u32, sx: u32, sy: u32) -> redraw_damage {
        redraw_damage {
            x,
            y,
            sx,
            sy,
            #[cfg(feature = "images")]
            scroll: false,
        }
    }

    #[test]
    fn damage_is_cut_joined_and_limited() {
        let size = (80, 24);
        let mut d = Vec::new();

        redraw_add_damage(&mut d, size, rect(80, 0, 1, 1));
        redraw_add_damage(&mut d, size, rect(0, 0, 0, 1));
        assert!(d.is_empty());
        redraw_add_damage(&mut d, size, rect(70, 20, 20, 10));
        assert_eq!(d, [rect(70, 20, 10, 4)]);

        // Rectangles that touch become one, unless it is more than twice their size.
        d.clear();
        redraw_add_damage(&mut d, size, rect(0, 0, 10, 2));
        redraw_add_damage(&mut d, size, rect(10, 0, 10, 2));
        assert_eq!(d, [rect(0, 0, 20, 2)]);
        redraw_add_damage(&mut d, size, rect(0, 2, 1, 20));
        assert_eq!(d, [rect(0, 0, 20, 2), rect(0, 2, 1, 20)]);

        // The 17th separate rectangle makes one of all.
        d.clear();
        for i in 0..17 {
            redraw_add_damage(&mut d, size, rect(i * 3, i, 1, 1));
        }
        assert_eq!(d, [rect(0, 0, 49, 17)]);
    }

    #[test]
    fn redraw_flags_are_named() {
        assert_eq!(redraw_flags_to_string(0), "");
        assert_eq!(
            redraw_flags_to_string(REDRAW_STATUS | REDRAW_PANE_BORDER | REDRAW_PANE_STATUS),
            "status border pane-status"
        );
        assert_eq!(
            redraw_flags_to_string(REDRAW_MENU | REDRAW_SIDEBAR),
            "menu sidebar"
        );
        assert!(redraw_flags_to_string(REDRAW_ALL).ends_with("all"));
    }
}
