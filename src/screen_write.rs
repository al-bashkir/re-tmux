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

//! Write to a screen, and to the terminals that show it.
//!
//! # Safety
//!
//! The writes are safe methods of the context (`screen_write_ctx`), and the safe `ScreenWriter`
//! holds one. The context names its pane and its window by ID (`pane`, `window`) and looks them up
//! in the tables of the server state when it needs them: no pane or window pointer is kept. A scope
//! of a table never holds a call of other server code (see `AGENTS.md`), so a write must not start
//! inside a scope of the pane table, and the context must not be used inside one.
//!
//! The one pointer that is left is the screen of the context, `ctx.s`. Other code reads the screen
//! of a pane during a write (the tty code reads the cursor of the screen of the active pane for
//! each client, and the hooks that a write fires read the pane), so the screen cannot be taken out
//! of the pane or be borrowed for the whole write. The start functions make `s` from a borrow
//! (`screen_write_start_screen`), or from a screen that a table object owns (a pane or a mode); the
//! object is not freed while the context writes (the callers write and stop at once). `screen` and
//! `screen_mut` are the only places that make a reference of it, and a reference there lives for
//! one statement or one call: none is live across `tty_write`, a callback, or a call that can
//! reach the screen of the pane by another way.
//!
//! The copy functions take their source as a reference, and it is never the screen of the context.
#![deny(unsafe_code)]

use std::marker::PhantomData;

use crate::options_::options_global_number;
use crate::*;

#[repr(i32)]
#[derive(Copy, Clone, Default, Eq, PartialEq)]
pub enum screen_write_citem_type {
    #[default]
    Text,
    Clear,
    Redraw,
}

/// A run of collected cells (`Text`: `used` bytes at `x` in the data of the line, all with the
/// cell `gc`), a run of cleared cells (`Clear`) or a run of cells to draw again from the grid
/// (`Redraw`). An empty item is all zero.
#[derive(Copy, Clone)]
pub struct screen_write_citem {
    x: u32,
    wrapped: bool,

    type_: screen_write_citem_type,
    used: u32,
    bg: u32,

    gc: grid_cell,
}

impl Default for screen_write_citem {
    fn default() -> Self {
        Self {
            x: 0,
            wrapped: false,
            type_: screen_write_citem_type::Text,
            used: 0,
            bg: 0,
            gc: grid_cell::new(
                utf8_data::default(),
                grid_attr::empty(),
                grid_flag::empty(),
                0,
                0,
                0,
                0,
            ),
        }
    }
}

/// A collected line: the items by ascending `x`, and the bytes of the `Text` items (made at the
/// first use of the line with the width of the screen, so empty before).
#[derive(Default)]
pub struct screen_write_cline {
    items: Vec<screen_write_citem>,
    data: Vec<u8>,
}

impl screen_write_cline {
    /// Store the byte of a cell for a `Text` item at `at`. The data of the line (`sx` bytes) is
    /// made at the first use.
    #[inline]
    fn put(&mut self, sx: u32, at: usize, byte: u8) {
        if self.data.is_empty() {
            self.make_data(sx);
        }
        if let Some(slot) = self.data.get_mut(at) {
            *slot = byte;
        }
    }

    /// `put` for a run of bytes.
    fn put_run(&mut self, sx: u32, at: usize, run: &[u8]) {
        if self.data.is_empty() {
            self.make_data(sx);
        }
        if let Some(slot) = self.data.get_mut(at..at + run.len()) {
            slot.copy_from_slice(run);
        }
    }

    /// Make the data of the line: `sx` bytes of zero (once per line, so it stays out of `put`).
    #[cold]
    #[inline(never)]
    fn make_data(&mut self, sx: u32) {
        self.data = vec![0; sx as usize];
    }

    /// Trim the items for the new item: an item of the same kind that overlaps or touches it
    /// becomes a part of it, and the other items under it are removed or cut. Returns the
    /// position of the item that the new item goes before (none: at the end). The new item wraps
    /// if a removed item starts the line and wraps.
    fn trim(&mut self, new: &mut screen_write_citem) -> Option<usize> {
        let mut sx = new.x;
        let mut ex = sx + new.used - 1;

        let mut i = 0;
        while let Some(ci) = self.items.get_mut(i) {
            let csx = ci.x;
            let cex = ci.x + ci.used - 1;

            // Merge overlapping or adjacent items.
            if csx <= ex + 1 && cex + 1 >= sx && ci.type_ == new.type_ {
                let merge = match ci.type_ {
                    screen_write_citem_type::Redraw => true,
                    screen_write_citem_type::Clear => ci.bg == new.bg,
                    screen_write_citem_type::Text => {
                        grid_cells_look_equal(&ci.gc, &new.gc)
                            && (csx >= sx || !new.wrapped)
                            && (sx >= csx || !ci.wrapped)
                    }
                };
                if merge {
                    sx = sx.min(csx);
                    ex = ex.max(cex);
                    new.x = sx;
                    new.used = ex - sx + 1;
                    new.wrapped |= ci.wrapped;
                    self.items.remove(i);
                    continue;
                }
            }

            // Item is entirely before.
            if cex < sx {
                i += 1;
                continue;
            }

            // Item is entirely after.
            if csx > ex {
                return Some(i);
            }

            // Item is entirely inside.
            if csx >= sx && cex <= ex {
                if csx == 0 && ci.wrapped {
                    new.wrapped = true;
                }
                self.items.remove(i);
                continue;
            }

            // Item under the start.
            if csx < sx && cex >= sx && cex <= ex {
                ci.used = sx - csx;
                i += 1;
                continue;
            }

            // Item covers the end.
            if cex > ex && csx >= sx && csx <= ex {
                ci.x = ex + 1;
                ci.used = cex - ex;
                return Some(i);
            }

            // Item must cover both sides. The part after is a new item (it does not wrap).
            let after = screen_write_citem {
                x: ex + 1,
                wrapped: false,
                used: cex - ex,
                ..*ci
            };
            ci.used = sx - csx;
            self.items.insert(i + 1, after);
            return Some(i + 1);
        }
        None
    }

    /// Insert an item in the order of `x`, over the items that it covers.
    fn insert(&mut self, mut ci: screen_write_citem) {
        match self.trim(&mut ci) {
            Some(before) => self.items.insert(before, ci),
            None => self.items.push(ci),
        }
    }

    /// Is the whole line of `sx` cells drawn again already?
    fn is_full_redraw(&self, sx: u32) -> bool {
        self.items.first().is_some_and(|ci| {
            ci.type_ == screen_write_citem_type::Redraw && ci.x == 0 && ci.used == sx
        })
    }

    /// Insert a clear (or a redraw) for `nx` cells from `px` (nothing for no cells).
    fn insert_clear(&mut self, px: u32, nx: u32, bg: u32, type_: screen_write_citem_type) {
        if nx != 0 {
            self.insert(screen_write_citem {
                x: px,
                used: nx,
                type_,
                bg,
                ..screen_write_citem::default()
            });
        }
    }
}

/// The kind of the scroll that is not written yet: a scroll up of the region, or a deletion or
/// insertion of lines at `scroll_y`.
#[derive(Default, Clone, Copy, PartialEq, Eq)]
enum ScrollType {
    #[default]
    Up,
    DeleteLines,
    InsertLines,
}

/// The collected output of a screen: one line for each row, the rows `start` to `end` (not
/// included) that may have items (none if the two are equal), and the scroll of the region
/// `rupper` to `rlower` by `scrolled` lines with the background `bg` that is not written yet. It
/// stays here over the writes while the screen is in sync mode.
#[derive(Default)]
pub struct screen_write_list {
    lines: Vec<screen_write_cline>,
    start: u32,
    end: u32,
    scroll: ScrollType,
    /// The line of the cursor of a `DeleteLines` or `InsertLines`.
    scroll_y: u32,
    scrolled: u32,
    rupper: u32,
    rlower: u32,
    bg: u32,
}

impl screen_write_list {
    /// Insert an item on the line `y` (a line that is not in the list is not stored).
    fn insert(&mut self, y: u32, ci: screen_write_citem) {
        if let Some(cl) = self.lines.get_mut(y as usize) {
            cl.insert(ci);
            self.mark_lines(y, y + 1);
        }
    }

    /// Collect a redraw of the `nx` by `ny` cells at `(px, py)`, cut to the width `sx` and the
    /// lines of the list.
    fn redraw(&mut self, sx: u32, px: u32, py: u32, nx: u32, ny: u32) {
        let sy = self.lines.len() as u32;
        if px >= sx || py >= sy || nx == 0 || ny == 0 {
            return;
        }
        let item = screen_write_citem {
            x: px,
            used: nx.min(sx - px),
            type_: screen_write_citem_type::Redraw,
            ..screen_write_citem::default()
        };
        for y in py..py + ny.min(sy - py) {
            if !self
                .lines
                .get(y as usize)
                .is_some_and(|cl| cl.is_full_redraw(sx))
            {
                self.insert(y, item);
            }
        }
    }

    /// Throw away all that is collected.
    fn discard(&mut self) {
        for cl in &mut self.lines {
            cl.items.clear();
        }
        (self.start, self.end, self.scrolled) = (0, 0, 0);
    }

    /// The rows `from` to `to` (not included) may have items now.
    fn mark_lines(&mut self, from: u32, to: u32) {
        if self.start == self.end {
            (self.start, self.end) = (from, to);
        } else {
            self.start = self.start.min(from);
            self.end = self.end.max(to);
        }
    }
}

/// A `tty_ctx` with all fields zero: no target, no flag, no data (a count of 0), no palette, no
/// hyperlinks, and a default cell of zero bytes (colour 0, not the default colour).
impl Default for tty_ctx {
    fn default() -> Self {
        Self {
            target: TtyTarget::None,
            pane: None,
            flags: tty_ctx_flags::empty(),
            data: tty_ctx_data::None,
            ocx: 0,
            ocy: 0,
            orupper: 0,
            orlower: 0,
            xoff: 0,
            yoff: 0,
            rxoff: 0,
            ryoff: 0,
            sx: 0,
            sy: 0,
            bg: 0,
            style_ctx: tty_style_ctx {
                defaults: grid_cell::ZERO,
                palette: None,
                dim: 0,
                hyperlinks: None,
            },
            wox: 0,
            woy: 0,
            wsx: 0,
            wsy: 0,
        }
    }
}

impl tty_ctx {
    /// Set all fields as `tty_ctx::default` has them, in place (a new value that is moved into the
    /// old one costs a copy through the stack on each command).
    #[inline]
    fn reset(&mut self) {
        self.target = TtyTarget::None;
        self.pane = None;
        self.flags = tty_ctx_flags::empty();
        self.data = tty_ctx_data::None;
        self.ocx = 0;
        self.ocy = 0;
        self.orupper = 0;
        self.orlower = 0;
        self.xoff = 0;
        self.yoff = 0;
        self.rxoff = 0;
        self.ryoff = 0;
        self.sx = 0;
        self.sy = 0;
        self.bg = 0;
        self.style_ctx.defaults = grid_cell::ZERO;
        // A new context has no palette, so the drop (a call that the compiler does not inline) is
        // there for a reused context only.
        if self.style_ctx.palette.is_some() {
            self.style_ctx.palette = None;
        }
        self.style_ctx.dim = 0;
        self.style_ctx.hyperlinks = None;
        self.wox = 0;
        self.woy = 0;
        self.wsx = 0;
        self.wsy = 0;
    }
}

/// The timer that delays the update of the offset of the clients after a cursor move (`arg` has
/// the ID of the window in the bits, see `id_bits`). A window that is gone does nothing.
extern "C-unwind" fn screen_write_offset_timer(_fd: i32, _events: i16, arg: *mut c_void) {
    let w = id_from_bits::<WindowId>(arg);
    if !window_exists(w) {
        return;
    }
    tty_update_window_offset(w);
}

/// Update context for client. `id` is the pane of the context (`TtyTarget::Pane`). The result is 1
/// if the client shows the pane (the context is set for it), 0 if it does not (or the pane is
/// gone), and -1 to stop the walk over the clients. The client has a session.
///
/// The pane is read in one scope of the table of panes (or the context has the facts of the
/// pane, see `PaneFacts`), and the table is borrowed again to mark the pane for a redraw: no pane
/// may be in a scope of its table when this runs.
pub fn screen_write_set_client(id: PaneId, ttyctx: &mut tty_ctx, c: &client) -> i32 {
    // One scope of the state for the whole walk: this runs for each client of each write.
    with_state(|st| {
        // What does not depend on the client is in the context (read once for the write) while the
        // tables have not changed; else the pane is read now.
        let generation = (st.panes.generation(), st.windows.generation());
        let facts = match ttyctx.pane {
            Some(facts) if facts.generation == generation => facts,
            _ => {
                let Some(facts) = st.panes.with_any(id, |wp| PaneFacts::of(wp, generation)) else {
                    return 0;
                };
                facts
            }
        };
        let PaneFacts {
            window,
            has_layout,
            flags,
            xoff,
            yoff,
            ..
        } = facts;

        if ttyctx
            .flags
            .intersects(tty_ctx_flags::TTY_CTX_INVISIBLE_PANES)
        {
            return i32::from(
                c.session
                    .zip(window)
                    .is_some_and(|(s, w)| session_has_window(s, w)),
            );
        }

        // The session is read once: the current winlink, and the status line (position and size).
        let session = c.session.and_then(|s| {
            st.sessions.with_any(s, |s| {
                let side = (s.sidestatusat, s.sidestatuswidth);
                (s.curw_id, s.statusat, s.statuslines, side.0, side.1)
            })
        });
        // The window of the current winlink of the client against the window of the pane, by ID.
        let shown = session.and_then(|(curw, ..)| {
            st.winlinks
                .with(curw?, |x| x.window_ref.as_ref().map(Held::id))
                .flatten()
        });
        if shown.is_none() || shown != window {
            return 0;
        }
        if !has_layout {
            return 0;
        }

        if flags.intersects(window_pane_flags::PANE_REDRAW | window_pane_flags::PANE_DROP) {
            return -1;
        }
        if c.flags.intersects(client_flag::REDRAWWINDOW) {
            // Redraw is already deferred to redraw the window - redraw this
            // one also when that happens.
            // log_debug("%s: adding %%%u to deferred redraw", __func__, (*wp).id);
            st.panes.with_mut_any(id, |wp| {
                wp.flags |=
                    window_pane_flags::PANE_REDRAW | window_pane_flags::PANE_REDRAWSCROLLBAR;
            });
            return -1;
        }

        let (bigger, wox, woy, wsx, wsy) = tty_window_offset(&c.tty);
        (ttyctx.wox, ttyctx.woy, ttyctx.wsx, ttyctx.wsy) = (wox, woy, wsx, wsy);
        if bigger != 0 {
            ttyctx.flags |= tty_ctx_flags::TTY_CTX_WINDOW_BIGGER;
        } else {
            ttyctx.flags &= !tty_ctx_flags::TTY_CTX_WINDOW_BIGGER;
        }

        // A side status line and the sidebar take columns of the terminal as the status lines
        // take rows. The offset is signed (a floating pane can be partly outside the window): the
        // sum wraps.
        ttyctx.rxoff = xoff as u32;
        // As `status_window_left`, with the values of the session that is read above.
        let side = match session {
            Some((.., 0, width))
                if !c
                    .flags
                    .intersects(client_flag::SIDESTATUSOFF | client_flag::CONTROL) =>
            {
                width
            }
            _ => 0,
        };
        ttyctx.xoff = (xoff as u32).wrapping_add(side + sidebar_width(c));

        ttyctx.ryoff = yoff as u32;
        ttyctx.yoff = yoff as u32;

        // The status line is at the top only when it is on (a client with no status or a control
        // client has none): this is `status_at_line_in` and `status_line_size_in`, with the
        // values of the session that is read above.
        if let Some((_, statusat, lines, ..)) = session
            && !c
                .flags
                .intersects(client_flag::STATUSOFF | client_flag::CONTROL)
        {
            let at = if statusat == 1 {
                c.tty.sy as i32 - lines as i32
            } else {
                statusat
            };
            if at == 0 {
                ttyctx.yoff += lines;
            }
        }

        1
    })
}

/// Is this cell a single ASCII character?
fn screen_write_cell_is_single(gc: &grid_cell) -> bool {
    gc.data.width == 1
        && gc.data.size == 1
        && gc.data.data[0] >= 0x20
        && gc.data.data[0] != 0x7f
        && !gc
            .flags
            .intersects(grid_flag::CLEARED | grid_flag::PADDING | grid_flag::TAB)
}

/// Has the screen output that is not on the terminals yet (sync mode, or collected lines)?
pub fn screen_write_has_pending(s: &screen) -> bool {
    s.mode.intersects(mode_flag::MODE_SYNC) || screen_write_has_collected(s)
}

fn screen_write_has_collected(s: &screen) -> bool {
    let list = s.write_list.as_deref();
    list.is_some_and(|list| list.start != list.end || list.scrolled != 0)
}

/// Can the output of the pane be batched? Not on an alternate screen that had synchronized
/// output: that program says itself when to draw.
fn screen_write_can_batch(id: PaneId) -> bool {
    let can = with_state(|st| {
        st.panes.with_any(id, |wp| {
            // Images are drawn at once: a later redraw of the collected lines would cover them.
            #[cfg(feature = "images")]
            if wp.base.images.as_deref().is_some_and(|l| !l.is_empty()) {
                return false;
            }
            wp.base.saved_grid.is_none() || !wp.flags.intersects(window_pane_flags::PANE_SYNCSEEN)
        })
    });
    can == Some(true)
}

/// Draw what is batched now. A pane in sync mode keeps it until the update ends.
pub fn screen_write_flush_batch(id: PaneId) {
    let Some(sync) = with_state(|st| {
        st.panes.with_any(id, |wp| {
            wp.write_timer.del();
            wp.base.mode.intersects(mode_flag::MODE_SYNC)
        })
    }) else {
        return;
    };
    if window_pane_mode_first_id(id).is_some() {
        screen_write_clear_pending(id);
    } else if !sync {
        screen_write_flush_pending(id);
    }
}

/// The batch timer of a pane (`arg` has the ID of the pane in the bits, see `id_bits`): draw the
/// batch, and wait again while there is output.
extern "C-unwind" fn screen_write_batch_callback(_fd: i32, _events: i16, arg: *mut c_void) {
    let id: PaneId = id_from_bits(arg);
    let pending = with_state(|st| {
        st.panes
            .with_any(id, |wp| screen_write_has_collected(&wp.base))
    });
    screen_write_flush_batch(id);
    let sync = with_state(|st| {
        st.panes
            .with_any(id, |wp| wp.base.mode.intersects(mode_flag::MODE_SYNC))
    });
    if pending == Some(true) && sync == Some(false) && screen_write_can_batch(id) {
        screen_write_start_batch(id);
    }
}

/// Start the batch timer of a pane, if it does not run.
fn screen_write_start_batch(id: PaneId) {
    let tv = timeval {
        tv_sec: 0,
        tv_usec: 5000,
    };

    with_state(|st| {
        st.panes.with_mut_any(id, |wp| {
            if !wp.write_timer.initialized() {
                wp.write_timer.set(screen_write_batch_callback, id_bits(id));
            }
            if !wp.write_timer.pending() {
                wp.write_timer.add(Some(&tv));
            }
        })
    });
}

/// Write what was collected while the pane was in sync mode or batched. A pane that shows a mode
/// now does not get it: its base screen is not on the terminals. A pane that is gone has nothing.
fn screen_write_flush_pending(id: PaneId) {
    if window_pane_mode_first_id(id).is_some() {
        screen_write_clear_pending(id);
        return;
    }
    let pending = with_state(|st| {
        st.panes
            .with_any(id, |wp| screen_write_has_collected(&wp.base))
    });
    if pending != Some(true) {
        return;
    }
    // The pane stays while the context lives: the draw frees no pane.
    let Some(mut ctx) = screen_write_start_base_id(id) else {
        return;
    };
    ctx.flags |= SCREEN_WRITE_PENDING;
    ctx.stop();
}

/// Throw away what a pane (live or closed) has collected for sync mode. A pane that is gone has
/// nothing. No server code runs in the scope.
pub fn screen_write_clear_pending(id: PaneId) {
    with_state(|st| {
        st.panes.with_mut_any(id, |wp| {
            if let Some(list) = wp.base.write_list.as_deref_mut() {
                list.discard();
            }
        })
    });
}

/// Collect a redraw of the lines of the base screen of a pane that a scroll of pending output
/// moved, for a client that cannot scroll them itself: the flush draws them for all clients.
pub fn screen_write_collect_redraw_lines(id: PaneId, py: u32, ny: u32) {
    with_state(|st| {
        st.panes.with_mut_any(id, |wp| {
            let sx = wp.base.grid().sx;
            if let Some(list) = wp.base.write_list.as_deref_mut() {
                list.redraw(sx, 0, py, sx, ny);
            }
        })
    });
}

/// Record the lines `py` to `py + ny` of a pane as damage of its window (nothing happens if the
/// pane is gone).
pub fn screen_write_damage_lines(id: PaneId, py: u32, ny: u32) {
    // A pane with images is drawn in full: its images are sent with the redraw of the pane, and
    // not also by the writes that follow.
    #[cfg(feature = "images")]
    if with_state(|st| {
        st.panes.with_mut_any(id, |p| {
            let has = |l: &crate::image_::ImageList| l.as_deref().is_some_and(|l| !l.is_empty());
            let images = has(&p.base.images) || has(&p.base.saved_images);
            if images {
                p.flags |= window_pane_flags::PANE_REDRAW;
            }
            images
        })
    }) == Some(true)
    {
        return;
    }
    let Some((w, xoff, yoff, sx)) = with_state(|st| {
        st.panes
            .with_any(id, |p| (p.window_id, p.xoff, p.yoff, p.sx))
    }) else {
        return;
    };
    let Some(w) = w else {
        return;
    };
    // A pane can start left of or above the window.
    let (x, y) = (i64::from(xoff), i64::from(yoff) + i64::from(py));
    let (x1, y1) = (x + i64::from(sx), y + i64::from(ny));
    let (x0, y0) = (x.max(0), y.max(0));
    if x1 > x0 && y1 > y0 {
        redraw_damage_window(w, x0 as u32, y0 as u32, (x1 - x0) as u32, (y1 - y0) as u32);
    }
}

/// The tty context of a write, and the redraw of lines.
impl screen_write_ctx<'_> {
    /// Redraw all visible cells on a line. A range of more than one cell, or a cell that is not
    /// plain ASCII (a tab, a wide character), is drawn as a line.
    fn redraw_line(&self, ttyctx: &mut tty_ctx, yy: u32) {
        let (sx, _) = self.size();
        // The selected cell is written to it before it is read.
        let mut ngc = GRID_DEFAULT_CELL;

        for &(cx, nx) in self.visible_ranges(0, yy, sx).iter() {
            if cx >= sx {
                continue;
            }
            let n = nx.min(sx - cx);
            if n == 0 {
                continue;
            }
            ttyctx.ocx = cx;
            ttyctx.ocy = yy;
            ttyctx.data = tty_ctx_data::N(n);

            if n != 1 {
                self.tty_send(tty_cmd_redrawline, ttyctx);
                continue;
            }

            let gc = grid_view_get_cell(self.screen().grid(), cx, yy);
            if !screen_write_cell_is_single(&gc) {
                self.tty_send(tty_cmd_redrawline, ttyctx);
                continue;
            }
            // C ignores that there may be no selection (ngc is not set then).
            if gc.flags.intersects(grid_flag::SELECTED)
                && screen_select_cell(self.screen(), &mut ngc, &gc)
            {
                self.tty_send_cell(tty_cmd_cell, ttyctx, &ngc);
            } else {
                self.tty_send_cell(tty_cmd_cell, ttyctx, &gc);
            }
        }
    }

    /// Redraw all visible cells in a pane.
    fn redraw_pane(&self, ttyctx: &mut tty_ctx) {
        let (_, sy) = self.size();
        for yy in 0..sy {
            self.redraw_line(ttyctx, yy);
        }
    }

    /// Set up context for TTY command.
    fn initctx(&mut self, ttyctx: &mut tty_ctx, is_sync: i32, check_obscured: i32) {
        let s = self.screen();
        let (sx, sy) = (s.grid().sx, s.grid().sy);
        let (cx, cy, rupper, rlower) = (s.cx, s.cy, s.rupper, s.rlower);
        let hyperlinks = s.hyperlinks;

        ttyctx.reset();

        ttyctx.sx = sx;
        ttyctx.sy = sy;

        ttyctx.ocx = cx;
        ttyctx.ocy = cy;
        ttyctx.orlower = rlower;
        ttyctx.orupper = rupper;

        if check_obscured != 0 && self.pane_is_obscured() {
            ttyctx.flags |= tty_ctx_flags::TTY_CTX_PANE_OBSCURED;
        }

        ttyctx.style_ctx.defaults = GRID_DEFAULT_CELL;
        ttyctx.style_ctx.hyperlinks = hyperlinks;

        // The pane is read once for the whole set-up: this runs for each line of output and for
        // each cell that is not plain ASCII.
        let needs_sync = match self.target {
            WriteTarget::Copy => {
                Self::palette_defaults(ttyctx);
                false
            }
            WriteTarget::None | WriteTarget::Pane => self.pane_tty_setup(ttyctx),
        };

        if self.flags & SCREEN_WRITE_SYNC == 0 {
            // For the active pane showing its base screen, only use synchronized updates if
            // requested (commands that move the cursor); for other panes or a pane in a mode,
            // always use it, since the cursor will have to move.
            if needs_sync || is_sync != 0 {
                ttyctx.flags |= tty_ctx_flags::TTY_CTX_SYNC;
            }
            self.tty_send(tty_cmd_syncstart, ttyctx);
            self.flags |= SCREEN_WRITE_SYNC;
        }
    }
}

/// Make write list.
pub fn screen_write_make_list(s: &mut screen) {
    let lines = (0..s.grid().sy)
        .map(|_| screen_write_cline::default())
        .collect();
    s.write_list = Some(Box::new(screen_write_list {
        lines,
        ..screen_write_list::default()
    }));
}

/// A screen of a mode, for a write context: the pointer of a screen that a mode keeps in its data
/// (see `screen_write_start_mode`). The mode code makes it inside the scope of the table of modes,
/// where it has the screen, and starts the context after the scope.
#[derive(Clone, Copy)]
pub struct ModeScreen(NonNull<screen>);

impl ModeScreen {
    /// The screen of a mode, which the mode keeps at one place (in a box) until it is freed.
    pub fn new(s: &mut screen) -> Self {
        Self(NonNull::from(s))
    }
}

/// Set up for writing: a context for the screen at `s` (a screen with a grid), with no pane and no
/// target. The caller is in this file: it gets the screen from a borrow, from a pane or from a mode,
/// and the screen stays valid, and nothing else changes it but the context and the code that reads
/// it (see `screen`), while the context (which has the lifetime that the caller gives it) writes.
fn screen_write_init<'a>(s: *mut screen) -> screen_write_ctx<'a> {
    let mut ctx = screen_write_ctx {
        pane: None,
        window: None,
        s,
        geometry: Cell::new(WriteGeometry::default()),
        offset_timer_armed: Cell::new(false),
        view_memo: RefCell::new(None),
        flags: 0,
        target: WriteTarget::None,
        item: screen_write_citem::default(),
        screen: PhantomData,
    };
    if ctx.screen().write_list.is_none() {
        screen_write_make_list(ctx.screen_mut());
    }
    ctx
}

/// Initialize writing with a pane, to the screen at `s` (the base screen of the pane or the screen
/// that it shows). A pane that is gone gives none.
fn screen_write_init_pane(id: PaneId, shown: bool) -> Option<screen_write_ctx<'static>> {
    let (window, base) = with_state(|st| {
        st.panes
            .with_any(id, |p| (p.window_id, (&raw const p.base).cast_mut()))
    })?;
    let s = if shown {
        window_pane_screen_ptr_id(id)
    } else {
        base
    };
    if s.is_null() {
        return None;
    }
    let mut ctx = screen_write_init(s);
    ctx.pane = Some(id);
    ctx.window = window;
    ctx.target = WriteTarget::Pane;
    Some(ctx)
}

/// Initialize writing with the base screen of a pane, for the parser of the pane. A pane in a mode
/// has a context with no pane (it writes to the screen only: the tty is not to update). A pane that
/// is gone gives none.
///
/// The pane stays in the table while the context lives: the callers (the parser of the pane, and
/// the reset of it) free no pane while they write, and they stop the context before they return.
pub fn screen_write_start_input_id(id: PaneId) -> Option<screen_write_ctx<'static>> {
    if window_pane_mode_first_id(id).is_none() {
        let mut ctx = screen_write_init_pane(id, false)?;
        ctx.flags |= SCREEN_WRITE_INPUT;
        ctx.update_batch();
        return Some(ctx);
    }
    let s = with_state(|st| st.panes.with_any(id, |p| (&raw const p.base).cast_mut()))?;
    Some(screen_write_init(s))
}

/// Initialize writing with the base screen of a pane, so a write goes to the terminals that show
/// the pane. None if the pane is gone. The pane stays in the table while the context lives.
pub fn screen_write_start_base_id(id: PaneId) -> Option<screen_write_ctx<'static>> {
    screen_write_init_pane(id, false)
}

/// Initialize writing with the screen that a pane shows, and no pane: a write goes to the screen
/// only. None if the pane is gone. The pane stays in the table while the context lives.
pub fn screen_write_start_shown_id(id: PaneId) -> Option<screen_write_ctx<'static>> {
    let s = window_pane_screen_ptr_id(id);
    if s.is_null() {
        return None;
    }
    Some(screen_write_init(s))
}

/// Initialize writing with a screen of a mode: a write goes to the screen only. The mode stays
/// while the context lives (the callers write and stop at once).
pub fn screen_write_start_mode(s: ModeScreen) -> screen_write_ctx<'static> {
    screen_write_init(s.0.as_ptr())
}

/// Initialize writing to a screen with a target that has no pane. The context holds the borrow of
/// the screen for its whole life, so nothing else changes or frees the screen while it writes. This
/// panics if the screen has no grid (it is not initialised).
pub fn screen_write_start_screen<'a>(
    s: &'a mut screen,
    target: WriteTarget,
) -> screen_write_ctx<'a> {
    // The panic is the one of `screen::grid`.
    s.grid();
    let mut ctx = screen_write_init(s);
    ctx.target = target;
    ctx
}

impl screen_write_ctx<'_> {
    /// Finish writing. The input of a pane leaves its output in the batch: it is drawn now if the
    /// batch timer does not run, else when the timer fires.
    pub fn stop(&mut self) {
        self.collect_end();
        self.collect_flush(0, "screen_write_stop");

        let Some(id) = self.pane else {
            return;
        };
        if self.flags & SCREEN_WRITE_INPUT == 0
            || self.screen().mode.intersects(mode_flag::MODE_SYNC)
        {
            return;
        }
        if self.flags & SCREEN_WRITE_BATCH == 0 {
            screen_write_flush_batch(id);
            return;
        }
        let waiting =
            with_state(|st| st.panes.with_any(id, |wp| wp.write_timer.pending())) == Some(true);
        if !waiting {
            screen_write_flush_pending(id);
        }
        screen_write_start_batch(id);
    }

    /// Set or clear `SCREEN_WRITE_BATCH`: the answer of `screen_write_can_batch` for the parser of
    /// a pane. It is asked again when the screen changes.
    pub fn update_batch(&mut self) {
        self.flags &= !SCREEN_WRITE_BATCH;
        if let Some(id) = self.pane
            && self.flags & SCREEN_WRITE_INPUT != 0
            && screen_write_can_batch(id)
        {
            self.flags |= SCREEN_WRITE_BATCH;
        }
    }

    /// Flush before an operation that cannot be collected.
    fn flush(&mut self) {
        self.collect_end();
        self.collect_flush(0, "screen_write_flush");
        if let Some(id) = self.pane {
            screen_write_flush_batch(id);
        }
    }

    /// Remember, or forget, that the alternate screen of the pane had synchronized output.
    fn pane_set_syncseen(&self, seen: bool) {
        let Some(id) = self.pane else {
            return;
        };
        with_state(|st| {
            st.panes.with_mut_any(id, |wp| {
                wp.flags.set(window_pane_flags::PANE_SYNCSEEN, seen);
            })
        });
    }
}

/// The context of the pane `id` for the screen that the pane shows, so a write goes to the
/// terminals that show the pane. None if the pane is gone.
///
/// The screen is not taken out of the pane for the writes (a reader of it can run in the middle of
/// a write: the tty code reads the cursor of the screen of the active pane for each client, and
/// the events that a write fires run hooks and other sinks that read the pane). The context keeps
/// a pointer to the screen, and the accessors `screen` and `screen_mut` are the only places that
/// make a reference of it. The pane stays in the table for the writes of the caller (the callers
/// write once and stop at once).
pub fn screen_write_start_pane_id(id: PaneId) -> Option<screen_write_ctx<'static>> {
    screen_write_init_pane(id, true)
}

/// Set the external clipboard of the terminals that show a pane with `buf` (nothing happens if the
/// pane is gone). The context is the one of the pane, so the write goes to its terminals.
pub fn screen_write_pane_setselection(wp: PaneId, buf: &[u8]) {
    screen_write_pane_setselection_clip(wp, b"", buf);
}

/// Set the external clipboard of the terminals that show a pane with `buf`, for the clipboards in
/// `clip` (the letters of the OSC 52 sequence). Nothing happens if the pane is gone.
pub fn screen_write_pane_setselection_clip(wp: PaneId, clip: &[u8], buf: &[u8]) {
    let Some(mut ctx) = screen_write_start_pane_id(wp) else {
        return;
    };
    ctx.setselection(clip, buf);
    ctx.stop();
}

/// Move the cursor of a pane to a place of its screen and of its terminals (nothing happens if the
/// pane is gone). The context is the one of the pane, so the write goes to its terminals.
pub fn screen_write_pane_cursormove(wp: PaneId, x: i32, y: i32) {
    let Some(mut ctx) = screen_write_start_pane_id(wp) else {
        return;
    };
    ctx.cursormove(x, y, 0);
    ctx.stop();
}

/// The screen of a context. These two functions are the only place that makes a reference of
/// `ctx.s`, so the references are a few lines long: no reference is live across a call that can
/// reach the screen by another way (`tty_write`, a callback, or a read of the pane).
#[expect(
    unsafe_code,
    reason = "the context holds the screen as a pointer, because other code (the tty, the pane) reads the screen during a write"
)]
impl screen_write_ctx<'_> {
    /// The screen that the context writes to.
    pub(crate) fn screen(&self) -> &screen {
        // SAFETY: `s` is the screen that the context was made for: it has a grid, and it is valid
        // for the whole life of the context (the start functions make it from a borrow that lives
        // as long, or from a screen of a pane or a mode that stays while the context writes).
        // `&self` means that the context makes no other reference of it now.
        unsafe { &*self.s }
    }

    /// The screen that the context writes to, to change.
    pub(crate) fn screen_mut(&mut self) -> &mut screen {
        // SAFETY: as for `screen`, and `&mut self` means that the context makes no other
        // reference of the screen now.
        unsafe { &mut *self.s }
    }
}

/// The cursor, the modes and the scroll region of the screen of a context. The methods are safe:
/// the pane of a context (if it has one) is valid for the life of the context (the start
/// functions say so), and they make no reference of the screen that lives across a call.
impl screen_write_ctx<'_> {
    /// Does the context have a pane?
    fn has_pane(&self) -> bool {
        self.pane.is_some()
    }

    /// The width and the height of the screen.
    fn size(&self) -> (u32, u32) {
        let gd = self.screen().grid();
        (gd.sx, gd.sy)
    }

    /// The column and the line of the cursor.
    fn cursor(&self) -> (u32, u32) {
        let s = self.screen();
        (s.cx, s.cy)
    }

    /// The collected lines of the screen (empty when the screen has no list). Nothing else may
    /// use the list while the result lives.
    fn lines_mut(&mut self) -> &mut [screen_write_cline] {
        match self.screen_mut().write_list.as_deref_mut() {
            Some(list) => list.lines.as_mut_slice(),
            None => &mut [],
        }
    }

    /// See `screen_write_list::mark_lines`.
    fn mark_lines(&mut self, from: u32, to: u32) {
        if let Some(list) = self.screen_mut().write_list.as_deref_mut() {
            list.mark_lines(from, to);
        }
    }

    /// Set cursor position.
    fn set_cursor(&mut self, mut cx: i32, mut cy: i32) {
        let tv: timeval = timeval {
            tv_usec: 10000,
            tv_sec: 0,
        };

        let s = self.screen_mut();
        if cx != -1 && cx as u32 == s.cx && cy != -1 && cy as u32 == s.cy {
            return;
        }

        let (sx, sy) = (s.grid().sx, s.grid().sy);
        if cx != -1 {
            if cx as u32 > sx {
                cx = sx as i32 - 1;
            } // allow last column
            s.cx = cx as u32;
        }
        if cy != -1 {
            if cy as u32 > sy - 1 {
                cy = sy as i32 - 1;
            }
            s.cy = cy as u32;
        }

        self.pane_arm_offset_timer(&tv);
    }

    /// Reset screen state.
    pub fn reset(&mut self) {
        self.flush();
        screen_reset_tabs(self.screen_mut());
        let sy = self.screen().grid().sy;
        self.scrollregion(0, sy - 1);

        let s = self.screen_mut();
        s.mode = mode_flag::MODE_CURSOR | mode_flag::MODE_WRAP;

        if Self::global_number("extended-keys") == 2 {
            s.mode = (s.mode & !EXTENDED_KEY_MODES) | mode_flag::MODE_KEYS_EXTENDED;
        }

        self.clearscreen(8);
        self.set_cursor(0, 0);
    }

    /// Set a mode.
    pub fn mode_set(&mut self, mode: mode_flag) {
        self.screen_mut().mode |= mode;
    }

    /// Clear a mode.
    pub fn mode_clear(&mut self, mode: mode_flag) {
        self.screen_mut().mode &= !mode;
    }

    /// Flush pending output before clearing sync mode (C b2de803871, taken early: without it the
    /// cells that arrive in the same read as the end of the update are drawn outside of it).
    pub fn end_sync(&mut self) {
        if !self.has_pane() {
            return;
        }
        if self.pane_in_sync() {
            self.collect_flush(0, "screen_write_end_sync");
        }
        self.pane_stop_sync();
    }

    /// Cursor up by ny.
    pub fn cursorup(&mut self, ny: u32) {
        let s = self.screen();
        let (cx, cy) = screen_write_cursorup_to(s.cx, s.cy, ny, s.rupper, s.grid().sx);

        self.set_cursor(cx as i32, cy as i32);
    }

    /// Cursor down by ny.
    pub fn cursordown(&mut self, ny: u32) {
        let s = self.screen();
        let to = screen_write_cursordown_to(s.cx, s.cy, ny, s.rlower, s.grid().sx, s.grid().sy);

        if let Some((cx, cy)) = to {
            self.set_cursor(cx as i32, cy as i32);
        }
    }

    /// Cursor right by nx.
    pub fn cursorright(&mut self, nx: u32) {
        let s = self.screen();
        let (cx, cy) = (screen_write_cursorright_to(s.cx, nx, s.grid().sx), s.cy);

        if let Some(cx) = cx {
            self.set_cursor(cx as i32, cy as i32);
        }
    }

    /// Cursor left by nx.
    pub fn cursorleft(&mut self, nx: u32) {
        let s = self.screen();
        let (cx, cy) = (screen_write_cursorleft_to(s.cx, nx), s.cy);

        if let Some(cx) = cx {
            self.set_cursor(cx as i32, cy as i32);
        }
    }

    /// Backspace; cursor left unless at start of wrapped line when can move up.
    pub fn backspace(&mut self) {
        let s = self.screen_mut();
        let mut cx = s.cx;
        let mut cy = s.cy;

        if cx == 0 {
            if cy == 0 {
                return;
            }
            let sx = s.grid().sx;
            let gd = s.grid_mut();
            let y = gd.hsize + cy - 1;
            let gl = grid_get_line(gd, y);
            if gl.flags.intersects(grid_line_flag::WRAPPED) {
                cy -= 1;
                cx = sx - 1;
            }
        } else {
            cx -= 1;
        }

        self.set_cursor(cx as i32, cy as i32);
    }

    /// Move cursor to px,py.
    pub fn cursormove(&mut self, px: i32, py: i32, origin: i32) {
        let s = self.screen();

        let (px, py) = screen_write_cursormove_to(
            px,
            py,
            origin != 0 && s.mode.intersects(mode_flag::MODE_ORIGIN),
            (s.rupper, s.rlower),
            (s.grid().sx, s.grid().sy),
        );

        // log_debug("%s: from %u,%u to %u,%u", __func__, (*s).cx, (*s).cy, px, py);
        self.set_cursor(px, py);
    }

    /// Set scroll region.
    pub fn scrollregion(&mut self, rupper: u32, rlower: u32) {
        let sy = self.screen().grid().sy;

        let Some((rupper, rlower)) = screen_write_scrollregion_to(rupper, rlower, sy) else {
            return;
        }; // cannot be one line

        self.collect_flush(0, "screen_write_scrollregion");

        // Cursor moves to top-left.
        self.set_cursor(0, 0);

        let s = self.screen_mut();
        s.rupper = rupper;
        s.rlower = rlower;
    }

    /// Carriage return (cursor to start of line).
    pub fn carriagereturn(&mut self) {
        self.set_cursor(0, -1);
    }
}

impl PaneFacts {
    /// Read the facts of the pane `wp`, for the tables that have the generations `generation`.
    fn of(wp: &window_pane, generation: (u32, u32)) -> Self {
        Self {
            generation,
            window: wp.window_id,
            has_layout: wp.layout_cell.is_some(),
            flags: wp.flags,
            xoff: wp.xoff,
            yoff: wp.yoff,
        }
    }
}

impl PaneView {
    /// Has the style of the pane changed (the colours are not cached)?
    fn style_changed(&self) -> bool {
        self.facts
            .flags
            .intersects(window_pane_flags::PANE_STYLECHANGED)
    }

    /// Must a write to the pane use synchronized updates? Yes for a pane that is not the active
    /// pane of its window, or that shows a mode: the cursor has to move for it.
    fn needs_sync(&self) -> bool {
        !self.active || !self.shown_base
    }
}

/// The result of `visible_ranges`: (first column in the pane, width) pairs. One range (the common
/// case) is kept in place, so that a write makes no Vec for it.
enum VisibleParts {
    One((u32, u32)),
    Many(Vec<(u32, u32)>),
}

impl std::ops::Deref for VisibleParts {
    type Target = [(u32, u32)];

    fn deref(&self) -> &Self::Target {
        match self {
            Self::One(part) => std::slice::from_ref(part),
            Self::Many(parts) => parts,
        }
    }
}

/// What the writes ask of the pane, the collected cells and the terminals of a context. The pane
/// is found in the table by its ID. A scope of the table never holds a call of another part of the
/// server: the values go out of the scope first.
impl screen_write_ctx<'_> {
    /// Ask for a redraw of the pane (nothing happens if the context has no pane).
    fn pane_redraw(&self) {
        if let Some(id) = self.pane {
            with_state(|st| {
                st.panes
                    .with_mut_any(id, |wp| wp.flags |= window_pane_flags::PANE_REDRAW);
            });
        }
    }

    /// Arm the timer that updates the offsets of the clients of the window of the pane, if it is
    /// not pending (nothing happens if the context has no pane). The context does this once: the
    /// timer is pending from then on (see `offset_timer_armed`).
    fn pane_arm_offset_timer(&self, tv: &timeval) {
        let Some(w) = self.window.filter(|_| self.pane.is_some()) else {
            return;
        };
        if self.offset_timer_armed.get() {
            return;
        }
        with_state(|st| {
            st.windows.with_mut_any(w, |win| {
                if !win.offset_timer.initialized() {
                    win.offset_timer
                        .set(screen_write_offset_timer, id_bits(WindowId(win.id)));
                }
                if !win.offset_timer.pending() {
                    win.offset_timer.add(Some(tv));
                }
            });
        });
        self.offset_timer_armed.set(true);
    }

    /// Is the base screen of the pane of the context in sync mode? False if there is no pane.
    fn pane_in_sync(&self) -> bool {
        self.pane.is_some_and(|id| {
            with_state(|st| {
                st.panes
                    .with_any(id, |wp| wp.base.mode.intersects(mode_flag::MODE_SYNC))
            }) == Some(true)
        })
    }

    /// Stop the sync mode of the pane of the context (nothing happens if the context has no pane).
    fn pane_stop_sync(&self) {
        if let Some(id) = self.pane {
            screen_write_stop_sync_id(id);
        }
    }

    /// Read the view of the pane of the context: what a write to the terminals reads of it, in one
    /// read of the tables. None if the context has no pane, or the pane is gone.
    fn read_pane_view(&self) -> Option<PaneView> {
        let (id, window) = (self.pane?, self.window);
        with_state(|st| {
            let generation = (st.panes.generation(), st.windows.generation());
            // The window is the one that the start function looked up.
            let active = window
                .and_then(|w| st.windows.with_any(w, |w| w.active_id == Some(id)))
                .unwrap_or(false);
            st.panes.with_any(id, |wp| PaneView {
                facts: PaneFacts::of(wp, generation),
                active,
                shown_base: wp.screen == ShownScreen::Base,
                colours: tty_cached_colours(wp, active),
                palette: wp.palette.clone(),
            })
        })
    }

    /// Run `f` on the view of the pane (None if the context has no pane, or the pane is gone).
    /// `f` runs no other code and does not touch the memo.
    ///
    /// The view is read once and kept: the next calls use it while the tables of panes and of
    /// windows have the generation that they had at the read (`Table::generation`). A write is
    /// made of many small steps (a cell that is not ASCII flushes, makes the tty context and
    /// checks the flags), and a lookup for each one is too slow. Every change of a pane or a
    /// window is made in a scope of its table with a mutable reference, and that moves the
    /// generation, so the view is read again after it.
    fn view_with<R>(&self, f: impl FnOnce(&PaneView) -> R) -> Option<R> {
        self.pane?;
        let generation = with_state(|st| (st.panes.generation(), st.windows.generation()));
        if let Some(view) = self.view_memo.borrow().as_ref()
            && view.facts.generation == generation
        {
            return Some(f(view));
        }
        let view = self.read_pane_view()?;
        let mut memo = self.view_memo.borrow_mut();
        Some(f(memo.insert(view)))
    }

    /// The colours, the palette and the target of the pane of the context go in `ttyctx` (nothing
    /// happens if the context has no pane). `ttyctx` is a `tty_ctx` that `initctx` is setting up
    /// (it has the default cell: only the colours change), and it keeps a copy of the palette of
    /// the pane. The result is whether a write to the pane must use synchronized updates (a pane
    /// that is not the active pane of its window, or that shows a mode: the cursor has to move
    /// for it).
    fn pane_tty_setup(&self, ttyctx: &mut tty_ctx) -> bool {
        let Some(id) = self.pane else {
            return false;
        };
        ttyctx.target = TtyTarget::Pane(id);
        // The palette is copied into the context inside the read: a copy that goes out of the
        // closure as a value is moved with wide loads that wait for the narrow stores that made it.
        let Some((needs_sync, active, style_changed, cached)) = self.view_with(|v| {
            // The context is new, so the old value is none: the drop is only for the other case.
            ttyctx.style_ctx.palette = Some(v.palette.clone());
            ttyctx.pane = Some(v.facts);
            (v.needs_sync(), v.active, v.style_changed(), v.colours)
        }) else {
            return false;
        };
        // The style of a pane is nearly always cached: that case has no other read.
        let colours = if style_changed {
            // The style is computed again, and the pane keeps the colours: the view is old.
            tty_default_colours_for(id, active)
        } else {
            Some(cached)
        };
        if let Some((fg, bg, dim)) = colours {
            ttyctx.style_ctx.defaults.fg = fg;
            ttyctx.style_ctx.defaults.bg = bg;
            ttyctx.style_ctx.dim = dim;
        }
        needs_sync
    }

    /// Take the default colours of the palette of the target of the `ttyctx`, where the defaults
    /// are the terminal default (8). A target with no palette keeps them.
    fn palette_defaults(ttyctx: &mut tty_ctx) {
        let style_ctx = &mut ttyctx.style_ctx;
        if let Some(palette) = &style_ctx.palette {
            if style_ctx.defaults.fg == 8 {
                style_ctx.defaults.fg = palette.fg;
            }
            if style_ctx.defaults.bg == 8 {
                style_ctx.defaults.bg = palette.bg;
            }
        }
    }

    /// Is there a menu or a floating window pane in front of this pane that overlaps it? The
    /// answer is kept in the context: panes do not move while a context is in use.
    fn pane_is_obscured(&mut self) -> bool {
        let Some(base) = self.pane else {
            return false;
        };

        if self.flags & SCREEN_WRITE_CHECKED_IF_OBSCURED != 0 {
            return self.flags & SCREEN_WRITE_OBSCURED != 0;
        }
        self.flags |= SCREEN_WRITE_CHECKED_IF_OBSCURED;

        // A pane has a window, and the panes of its window are in the list of the window.
        let (Some(g), Some(w)) = (self.geometry(), self.window) else {
            return false;
        };

        let (xoff, yoff) = (g.xoff as i64, g.yoff as i64);
        let menu = with_state(|st| st.windows.with_any(w, |win| win.menu)).flatten();
        if let Some((mx, my, msx, msy)) = menu.and_then(menu_rect)
            && i64::from(mx) < xoff + i64::from(g.sx)
            && i64::from(mx) + i64::from(msx) > xoff
            && i64::from(my) < yoff + i64::from(g.sy)
            && i64::from(my) + i64::from(msy) > yoff
        {
            self.flags |= SCREEN_WRITE_OBSCURED;
            return true;
        }

        // A pane that is not inside the window is cut off by the window.
        if xoff < 0
            || yoff < 0
            || xoff + g.sx as i64 > g.wsx as i64
            || yoff + g.sy as i64 > g.wsy as i64
        {
            self.flags |= SCREEN_WRITE_OBSCURED;
            return true;
        }

        let mut wp = base;
        while let Some(front) = window_pane_z_prev_id(w, wp) {
            if window_pane_floating_overlaps_id(front, base) {
                self.flags |= SCREEN_WRITE_OBSCURED;
                return true;
            }
            wp = front;
        }
        false
    }

    /// The geometry of the pane of the context, read at the first use and kept (see `geometry`).
    /// None if the context has no pane or the pane is gone.
    fn geometry(&self) -> Option<WriteGeometry> {
        let g = self.geometry.get();
        if g.known != 0 {
            return Some(g);
        }
        let (id, w) = (self.pane?, self.window?);
        let g = with_state(|st| {
            let (xoff, yoff, sx, sy) = st.panes.with_any(id, |p| (p.xoff, p.yoff, p.sx, p.sy))?;
            let (wsx, wsy, top) = st.windows.with_any(w, |win| {
                (
                    win.sx,
                    win.sy,
                    win.menu.is_none() && win.z_index.first().is_some_and(|item| item.id == id),
                )
            })?;
            Some(WriteGeometry {
                xoff,
                yoff,
                sx,
                sy,
                wsx,
                wsy,
                top: u32::from(top),
                known: 1,
            })
        })?;
        self.geometry.set(g);
        Some(g)
    }

    /// Does the pane of the context have one of the flags `flags`? False if the context has no
    /// pane.
    fn pane_has_flags(&self, flags: window_pane_flags) -> bool {
        self.view_with(|v| v.facts.flags.intersects(flags)) == Some(true)
    }

    /// Ask for the scrollbar of the pane to be redrawn (nothing happens if the context has no
    /// pane).
    fn pane_scrollbar_redraw(&self) {
        if let Some(id) = self.pane {
            window_pane_scrollbar_redraw_id(id);
        }
    }

    /// Is the scrollbar of the pane drawn over the text? False if the context has no pane.
    fn pane_scrollbar_overlay_visible(&self) -> bool {
        self.pane
            .is_some_and(window_pane_scrollbar_overlay_visible_id)
    }

    /// The value of the number option `name` of the global options.
    fn global_number(name: &str) -> i64 {
        options_global_number(name)
    }

    /// The value of the number option `name` of the pane of the context. None if the context has
    /// no pane, or the pane is gone. The read is in the scope of the table of panes: it runs no
    /// server code.
    fn pane_number(&self, name: &str) -> Option<i64> {
        let id = self.pane?;
        with_state(|st| st.panes.with_any(id, |wp| wp.options_ref().number(name)))
    }

    /// Does the option `alternate-screen` of the pane allow the alternate screen? Yes if the
    /// context has no pane.
    fn alternate_screen_allowed(&self) -> bool {
        !self.has_pane() || self.pane_number("alternate-screen") != Some(0)
    }

    /// The pane has switched to the alternate screen: its pending resizes are sent again, and the
    /// layout and the borders are updated (nothing happens if the context has no pane).
    fn pane_alternate_on(&self) {
        let (Some(id), Some(w)) = (self.pane, self.window) else {
            return;
        };
        let queued = || {
            with_state(|st| st.panes.with_any(id, |wp| !wp.resize_queue.is_empty())) == Some(true)
        };
        let pending = queued();
        window_pane_clear_resizes_id(id, false);
        with_state(|st| st.panes.with_any(id, |wp| wp.resize_timer.del()));
        layout_fix_panes(w, None);
        if pending || queued() {
            if let Some((sx, sy)) = with_state(|st| st.panes.with_any(id, |wp| (wp.sx, wp.sy))) {
                window_pane_send_resize_id(id, sx, sy);
            }
            window_pane_clear_resizes_id(id, false);
        }
        server_redraw_window_borders_id(w);
        // The layout can have moved the pane.
        self.geometry.set(WriteGeometry::default());
    }

    /// The pane has switched back from the alternate screen: the layout and the borders are
    /// updated (nothing happens if the context has no pane).
    fn pane_alternate_off(&self) {
        let Some(w) = self.window.filter(|_| self.pane.is_some()) else {
            return;
        };
        layout_fix_panes(w, None);
        server_redraw_window_borders_id(w);
        // The layout can have moved the pane.
        self.geometry.set(WriteGeometry::default());
    }

    /// Should the line `y` be drawn to the terminals? (See `should_draw_lines`.)
    fn should_draw_line(&mut self, y: u32) -> bool {
        self.should_draw_lines(y, 1)
    }

    /// The visible parts (not covered by a floating pane in front) of the `nx` cells of line `yy`
    /// of the context pane from column `cx`: (first column in the pane, width) pairs, never empty.
    /// C computes this with window positions in the callers; the sums are done here in 64 bits so
    /// a pane partly outside the window cannot overflow.
    fn visible_ranges(&self, cx: u32, yy: u32, nx: u32) -> VisibleParts {
        let Some(id) = self.pane else {
            return VisibleParts::One((cx, nx));
        };
        // A pane that is gone shows nothing.
        let Some(g) = self.geometry() else {
            return VisibleParts::Many(Vec::new());
        };

        // Cells left of the window, above it or below it cannot be seen.
        let (xoff, wx, wy) = (
            g.xoff as i64,
            g.xoff as i64 + cx as i64,
            g.yoff as i64 + yy as i64,
        );
        let start = wx.max(0);
        if wy >= g.wsy as i64 {
            return VisibleParts::Many(Vec::new());
        }
        let (Ok(px), Ok(py), Ok(width)) = (
            u32::try_from(start),
            u32::try_from(wy),
            u32::try_from(wx + nx as i64 - start),
        ) else {
            return VisibleParts::Many(Vec::new());
        };

        // This runs for each line of output of a pane, so the common case has no lookup and no
        // Vec: a pane that is the top pane of its window has no pane in front of it.
        if g.top != 0 {
            return match window_visible_whole((g.wsx, g.wsy), px, py, width) {
                Some(ri) if ri.nx != 0 => VisibleParts::One(((ri.px as i64 - xoff) as u32, ri.nx)),
                _ => VisibleParts::Many(Vec::new()),
            };
        }
        // The Vec of the ranges is reused for the result (same size of item).
        VisibleParts::Many(
            window_visible_ranges_id(id, px, py, width, None)
                .ranges
                .into_iter()
                .filter(|ri| ri.nx != 0)
                .map(|ri| ((ri.px as i64 - xoff) as u32, ri.nx))
                .collect(),
        )
    }

    /// Does the option `scroll-on-clear` of the pane say that a clear goes to the history? False
    /// if the context has no pane.
    fn scroll_on_clear(&self) -> bool {
        self.pane_number("scroll-on-clear").is_some_and(|v| v != 0)
    }

    /// Redraw the terminals that the write context `ttyctx` is for, in full.
    fn tty_redraw(&self, ttyctx: &tty_ctx) {
        ttyctx.target.redraw(0, ttyctx.sy);
    }

    /// Keep pending output until the end of a synchronized update or of a batch.
    fn keep_pending(&self) -> bool {
        self.flags & SCREEN_WRITE_BATCH != 0 || self.screen().mode.intersects(mode_flag::MODE_SYNC)
    }

    /// Should we draw the `nx` by `ny` cells at `(px, py)` to the TTY? Not when the pane is going
    /// to be redrawn (or its output dropped): what is drawn now would be replaced. Not while the
    /// output is kept pending either, but then a redraw of the cells is collected.
    fn should_draw_cells(&mut self, px: u32, py: u32, nx: u32, ny: u32) -> bool {
        if self.pane_has_flags(window_pane_flags::PANE_REDRAW | window_pane_flags::PANE_DROP) {
            return false;
        }
        if self.keep_pending() {
            if self.has_pane() {
                let (sx, _) = self.size();
                if let Some(list) = self.screen_mut().write_list.as_deref_mut() {
                    list.redraw(sx, px, py, nx, ny);
                }
            }
            return false;
        }
        true
    }

    /// `should_draw_cells` for the whole lines `y` to `y + ny`.
    fn should_draw_lines(&mut self, y: u32, ny: u32) -> bool {
        let (sx, _) = self.size();
        self.should_draw_cells(0, y, sx, ny)
    }

    /// Write a command to the terminals. The source of the command is the screen of the context.
    fn tty_send(&self, cmd: tty_cmd_fn, ttyctx: &mut tty_ctx) {
        tty_write(cmd, ttyctx, &tty_src::of_screen(self.screen()));
    }

    /// Write a command to the terminals, with the cell `gc` (a cell command).
    fn tty_send_cell(&self, cmd: tty_cmd_fn, ttyctx: &mut tty_ctx, gc: &grid_cell) {
        let src = tty_src {
            cell: Some(gc),
            ..tty_src::of_screen(self.screen())
        };
        tty_write(cmd, ttyctx, &src);
    }

    /// Write a command to the terminals, with bytes (and the clipboards of a selection).
    fn tty_send_bytes(
        &self,
        cmd: tty_cmd_fn,
        ttyctx: &mut tty_ctx,
        gc: Option<&grid_cell>,
        bytes: &[u8],
        clip: Option<&[u8]>,
    ) {
        let src = tty_src {
            cell: gc,
            bytes,
            clip,
            ..tty_src::of_screen(self.screen())
        };
        tty_write(cmd, ttyctx, &src);
    }

    /// The end of a write that changed the line `y`: write the command to the terminals, or
    /// redraw the line if the pane is obscured. Nothing is written if the line is not drawn.
    fn write_line(&mut self, cmd: tty_cmd_fn, ttyctx: &mut tty_ctx, y: u32) {
        if !self.should_draw_lines(y, 1) {
            return;
        }
        if !ttyctx
            .flags
            .intersects(tty_ctx_flags::TTY_CTX_PANE_OBSCURED)
        {
            self.tty_send(cmd, ttyctx);
            return;
        }

        self.redraw_line(ttyctx, y);
    }

    /// The end of a write that changed the lines `y` to `y + ny`: write the command to the
    /// terminals, or redraw the pane if it is obscured. Nothing is written if the lines are not
    /// drawn.
    fn write_lines(&mut self, cmd: tty_cmd_fn, ttyctx: &mut tty_ctx, y: u32, ny: u32) {
        if !self.should_draw_lines(y, ny) {
            return;
        }
        if !ttyctx
            .flags
            .intersects(tty_ctx_flags::TTY_CTX_PANE_OBSCURED)
        {
            self.tty_send(cmd, ttyctx);
            return;
        }

        self.redraw_pane(ttyctx);
    }
}

/// Insert, delete and clear characters and lines.
impl screen_write_ctx<'_> {
    /// Insert nx characters.
    pub fn insertcharacter(&mut self, mut nx: u32, bg: u32) {
        let mut ttyctx = tty_ctx::default();

        if nx == 0 {
            nx = 1;
        }

        let (sx, _) = self.size();
        let (cx, _) = self.cursor();
        nx = nx.min(sx.saturating_sub(cx));
        if nx == 0 {
            return;
        }

        if cx > sx - 1 {
            return;
        }

        #[cfg(feature = "images")]
        {
            let s = self.screen_mut();
            let cy = s.cy;
            if crate::image_::image_check_line(&mut s.images, cy, 1) {
                self.pane_redraw();
            }
        }

        self.initctx(&mut ttyctx, 0, 1);
        ttyctx.bg = bg;

        let s = self.screen_mut();
        let (cx, cy) = (s.cx, s.cy);
        let gd = s.grid_mut();
        screen_write_clear_padding(gd, cx, cy);
        screen_write_clear_padding(gd, sx - nx, cy);
        grid_view_insert_cells(gd, cx, cy, nx, bg);

        self.collect_flush(0, "screen_write_insertcharacter");
        ttyctx.data = tty_ctx_data::N(nx);

        let (_, cy) = self.cursor();
        self.write_line(tty_cmd_insertcharacter, &mut ttyctx, cy);
    }

    /// Delete nx characters.
    pub fn deletecharacter(&mut self, mut nx: u32, bg: u32) {
        let mut ttyctx = tty_ctx::default();

        if nx == 0 {
            nx = 1;
        }

        let (sx, _) = self.size();
        let (cx, _) = self.cursor();
        nx = nx.min(sx.saturating_sub(cx));
        if nx == 0 {
            return;
        }

        if cx > sx - 1 {
            return;
        }

        #[cfg(feature = "images")]
        {
            let s = self.screen_mut();
            let cy = s.cy;
            if crate::image_::image_check_line(&mut s.images, cy, 1) {
                self.pane_redraw();
            }
        }

        self.initctx(&mut ttyctx, 0, 1);
        ttyctx.bg = bg;

        let s = self.screen_mut();
        let (cx, cy) = (s.cx, s.cy);
        let gd = s.grid_mut();
        screen_write_clear_padding(gd, cx, cy);
        screen_write_clear_padding(gd, cx + nx, cy);
        grid_view_delete_cells(gd, cx, cy, nx, bg);

        self.collect_flush(0, "screen_write_deletecharacter");
        ttyctx.data = tty_ctx_data::N(nx);

        let (_, cy) = self.cursor();
        self.write_line(tty_cmd_deletecharacter, &mut ttyctx, cy);
    }

    /// Clear nx characters.
    pub fn clearcharacter(&mut self, mut nx: u32, bg: u32) {
        let mut ttyctx = tty_ctx::default();

        if nx == 0 {
            nx = 1;
        }

        let (sx, _) = self.size();
        let (cx, _) = self.cursor();
        nx = nx.min(sx.saturating_sub(cx));
        if nx == 0 {
            return;
        }

        if cx > sx - 1 {
            return;
        }

        #[cfg(feature = "images")]
        {
            let s = self.screen_mut();
            let cy = s.cy;
            if crate::image_::image_check_line(&mut s.images, cy, 1) {
                self.pane_redraw();
            }
        }

        self.initctx(&mut ttyctx, 0, 1);
        ttyctx.bg = bg;

        let s = self.screen_mut();
        let (cx, cy) = (s.cx, s.cy);
        let gd = s.grid_mut();
        screen_write_clear_padding(gd, cx, cy);
        screen_write_clear_padding(gd, cx + nx, cy);
        grid_view_clear(gd, cx, cy, nx, 1, bg);

        self.collect_flush(0, "screen_write_clearcharacter");
        ttyctx.data = tty_ctx_data::N(nx);

        let (_, cy) = self.cursor();
        self.write_line(tty_cmd_clearcharacter, &mut ttyctx, cy);
    }

    /// Insert ny lines.
    pub fn insertline(&mut self, mut ny: u32, bg: u32) {
        let mut ttyctx = tty_ctx::default();

        if ny == 0 {
            ny = 1;
        }

        #[cfg(feature = "images")]
        {
            let s = self.screen_mut();
            let (cy, sy) = (s.cy, s.grid().sy);
            if crate::image_::image_check_line(&mut s.images, cy, sy - cy) {
                self.pane_redraw();
            }
        }

        let s = self.screen();
        let (cy, rupper, rlower) = (s.cy, s.rupper, s.rlower);
        if cy < rupper || cy > rlower {
            return;
        }

        if ny > rlower + 1 - cy {
            ny = rlower + 1 - cy;
        }
        if ny == 0 {
            return;
        }

        self.initctx(&mut ttyctx, 1, 1);
        ttyctx.bg = bg;

        grid_view_insert_lines_region(self.screen_mut().grid_mut(), rlower, cy, ny, bg);

        if self.collect_scroll_lines(ScrollType::InsertLines, ny, bg) {
            return;
        }
        self.collect_flush(0, "screen_write_insertline");

        ttyctx.data = tty_ctx_data::N(ny);

        let (_, cy) = self.cursor();
        self.write_lines(tty_cmd_insertline, &mut ttyctx, cy, rlower + 1 - cy);
    }

    /// Delete ny lines.
    pub fn deleteline(&mut self, mut ny: u32, bg: u32) {
        let mut ttyctx = tty_ctx::default();

        if ny == 0 {
            ny = 1;
        }

        #[cfg(feature = "images")]
        {
            let (_, sy) = self.size();
            let s = self.screen_mut();
            let cy = s.cy;
            if crate::image_::image_check_line(&mut s.images, cy, sy - cy) {
                self.pane_redraw();
            }
        }

        let s = self.screen();
        let (cy, rupper, rlower) = (s.cy, s.rupper, s.rlower);
        if cy < rupper || cy > rlower {
            return;
        }

        if ny > rlower + 1 - cy {
            ny = rlower + 1 - cy;
        }
        if ny == 0 {
            return;
        }

        self.initctx(&mut ttyctx, 1, 1);
        ttyctx.bg = bg;

        grid_view_delete_lines_region(self.screen_mut().grid_mut(), rlower, cy, ny, bg);

        if self.collect_scroll_lines(ScrollType::DeleteLines, ny, bg) {
            return;
        }
        self.collect_flush(0, "screen_write_deleteline");
        ttyctx.data = tty_ctx_data::N(ny);

        let (_, cy) = self.cursor();
        self.write_lines(tty_cmd_deleteline, &mut ttyctx, cy, rlower + 1 - cy);
    }

    /// Clear line at cursor.
    pub fn clearline(&mut self, bg: u32) {
        let (sx, _) = self.size();
        let s = self.screen_mut();
        let cy = s.cy;

        let gd = s.grid_mut();
        let y = gd.hsize + cy;
        let gl = grid_get_line(gd, y);
        if gl.cellsize == 0 && COLOUR_DEFAULT(bg as i32) {
            return;
        }

        #[cfg(feature = "images")]
        {
            let s = self.screen_mut();
            if crate::image_::image_check_line(&mut s.images, cy, 1) {
                self.pane_redraw();
            }
        }

        let s = self.screen_mut();
        let gd = s.grid_mut();
        let gl = grid_get_line(gd, y);
        let flags = gl.flags & grid_line_flag::OSC133_FLAGS;
        let od = gl.osc133_data;
        grid_view_clear(gd, 0, cy, sx, 1, bg);
        let y = gd.hsize + cy;
        let gl = grid_get_line(gd, y);
        gl.flags |= flags;
        gl.osc133_data = od;

        self.collect_clear(cy, 1);
        let ci = screen_write_citem {
            x: 0,
            used: sx,
            type_: self.clear_type(),
            bg,
            ..self.item
        };
        if let Some(cl) = self.lines_mut().get_mut(cy as usize) {
            cl.items.push(ci);
        }
        self.mark_lines(cy, cy + 1);
        self.item = screen_write_citem::default();
    }

    /// Clear to end of line from cursor.
    pub fn clearendofline(&mut self, bg: u32) {
        let (sx, _) = self.size();
        let (cx, cy) = self.cursor();

        if cx == 0 {
            self.clearline(bg);
            return;
        }

        if cx > sx - 1 {
            return;
        }
        let s = self.screen_mut();
        let y = s.grid().hsize + cy;
        let gl = grid_get_line(s.grid_mut(), y);
        // Nothing to clear, but the line does not wrap any more.
        if cx >= gl.cellsize as u32 && COLOUR_DEFAULT(bg as i32) {
            gl.flags &= !grid_line_flag::WRAPPED;
            return;
        }

        #[cfg(feature = "images")]
        {
            let s = self.screen_mut();
            if crate::image_::image_check_line(&mut s.images, cy, 1) {
                self.pane_redraw();
            }
        }

        let gd = self.screen_mut().grid_mut();
        screen_write_clear_padding(gd, cx, cy);
        grid_view_clear(gd, cx, cy, sx - cx, 1, bg);

        self.collect_line_clear(cx, cy, sx - cx, bg);
    }

    /// Clear to start of line from cursor.
    pub fn clearstartofline(&mut self, bg: u32) {
        let (sx, _) = self.size();
        let (cx, cy) = self.cursor();

        if cx >= sx - 1 {
            self.clearline(bg);
            return;
        }

        #[cfg(feature = "images")]
        {
            let s = self.screen_mut();
            if crate::image_::image_check_line(&mut s.images, cy, 1) {
                self.pane_redraw();
            }
        }

        let gd = self.screen_mut().grid_mut();
        if cx > sx - 1 {
            grid_view_clear(gd, 0, cy, sx, 1, bg);
        } else {
            screen_write_clear_padding(gd, cx + 1, cy);
            grid_view_clear(gd, 0, cy, cx + 1, 1, bg);
        }

        self.collect_line_clear(0, cy, cx + 1, bg);
    }
}

/// Scrolling and the clears of the screen.
impl screen_write_ctx<'_> {
    /// VT100 alignment test.
    pub fn alignmenttest(&mut self) {
        let mut ttyctx = tty_ctx::default();
        let mut gc = GRID_DEFAULT_CELL;
        utf8_set(&mut gc.data, b'E');

        #[cfg(feature = "images")]
        if crate::image_::image_free_all(&mut self.screen_mut().images) {
            self.pane_redraw();
        }

        let (sx, sy) = self.size();
        let gd = self.screen_mut().grid_mut();
        for yy in 0..sy {
            for xx in 0..sx {
                grid_view_set_cell(gd, xx, yy, &gc);
            }
        }

        self.set_cursor(0, 0);

        let s = self.screen_mut();
        s.rupper = 0;
        s.rlower = sy - 1;

        self.collect_clear(0, sy - 1);

        self.initctx(&mut ttyctx, 1, 1);

        self.write_lines(tty_cmd_alignmenttest, &mut ttyctx, 0, sy);
    }

    /// Reverse index (up with scroll).
    pub fn reverseindex(&mut self, bg: u32) {
        let mut ttyctx = tty_ctx::default();
        let s = self.screen();
        let (cy, rupper, rlower) = (s.cy, s.rupper, s.rlower);

        if cy == rupper {
            #[cfg(feature = "images")]
            if crate::image_::image_free_all(&mut self.screen_mut().images) {
                self.pane_redraw();
            }

            grid_view_scroll_region_down(self.screen_mut().grid_mut(), rupper, rlower, bg);
            self.collect_flush(0, "screen_write_reverseindex");

            self.initctx(&mut ttyctx, 1, 1);
            ttyctx.bg = bg;

            self.write_lines(
                tty_cmd_reverseindex,
                &mut ttyctx,
                rupper,
                rlower + 1 - rupper,
            );
        } else if cy > 0 {
            self.set_cursor(-1, cy as i32 - 1);
        }
    }

    /// Line feed.
    pub fn linefeed(&mut self, wrapped: bool, bg: u32) {
        let s = self.screen_mut();
        let (cx, cy, rupper, rlower) = (s.cx, s.cy, s.rupper, s.rlower);

        let gd = s.grid_mut();
        let y = gd.hsize + cy;
        let gl = grid_get_line(gd, y);
        if wrapped {
            gl.flags |= grid_line_flag::WRAPPED;
        }

        if wrapped && self.keep_pending() {
            // To reproduce the wrap, tty_draw_line needs full lines. Mark this line and, unless
            // scrolling will mark it, the next line.
            self.collect_flush(1, "screen_write_linefeed");
            self.should_draw_lines(cy, if cy == rlower { 1 } else { 2 });
        }

        log_debug!(
            "screen_write_linefeed: at {},{} (region {}-{})",
            cx,
            cy,
            rupper,
            rlower
        );

        if self.scroll_changes_background(bg) {
            self.collect_flush(1, "screen_write_linefeed");
        }

        let (_, sy) = self.size();
        if cy == rlower {
            #[cfg(feature = "images")]
            {
                let images = &mut self.screen_mut().images;
                let redraw = if rlower == sy - 1 {
                    crate::image_::image_scroll_up(images, 1)
                } else {
                    crate::image_::image_check_line(images, rupper, rlower - rupper)
                };
                if redraw {
                    self.pane_redraw();
                }
            }
            grid_view_scroll_region_up(self.screen_mut().grid_mut(), rupper, rlower, bg);
            self.collect_scroll(bg);
        } else if cy < sy - 1 {
            self.set_cursor(-1, cy as i32 + 1);
        }
    }

    /// Scroll up.
    pub fn scrollup(&mut self, mut lines: u32, bg: u32) {
        let s = self.screen();
        let (rupper, rlower) = (s.rupper, s.rlower);

        if lines == 0 {
            lines = 1;
        } else if lines > rlower - rupper + 1 {
            lines = rlower - rupper + 1;
        }

        if self.scroll_changes_background(bg) {
            self.collect_flush(1, "screen_write_scrollup");
        }

        #[cfg(feature = "images")]
        if crate::image_::image_scroll_up(&mut self.screen_mut().images, lines) {
            self.pane_redraw();
        }

        for _ in 0..lines {
            grid_view_scroll_region_up(self.screen_mut().grid_mut(), rupper, rlower, bg);
            self.collect_scroll(bg);
        }
    }

    /// Scroll down.
    pub fn scrolldown(&mut self, mut lines: u32, bg: u32) {
        let mut ttyctx = tty_ctx::default();

        self.initctx(&mut ttyctx, 1, 1);
        ttyctx.bg = bg;

        let s = self.screen();
        let (rupper, rlower) = (s.rupper, s.rlower);
        if lines == 0 {
            lines = 1;
        } else if lines > rlower - rupper + 1 {
            lines = rlower - rupper + 1;
        }

        #[cfg(feature = "images")]
        if crate::image_::image_free_all(&mut self.screen_mut().images) {
            self.pane_redraw();
        }

        for _ in 0..lines {
            grid_view_scroll_region_down(self.screen_mut().grid_mut(), rupper, rlower, bg);
        }

        self.collect_flush(0, "screen_write_scrolldown");
        ttyctx.data = tty_ctx_data::N(lines);

        self.write_lines(tty_cmd_scrolldown, &mut ttyctx, rupper, rlower + 1 - rupper);
    }

    /// Clear to end of screen from cursor.
    pub fn clearendofscreen(&mut self, bg: u32) {
        let mut ttyctx = tty_ctx::default();
        let (sx, sy) = self.size();
        let (cx, cy) = self.cursor();

        #[cfg(feature = "images")]
        if crate::image_::image_check_line(&mut self.screen_mut().images, cy, sy - cy) {
            self.pane_redraw();
        }

        self.initctx(&mut ttyctx, 1, 1);
        ttyctx.bg = bg;

        // Scroll into history if it is enabled and clearing entire screen.
        if cx == 0
            && cy == 0
            && (self.screen().grid().flags & GRID_HISTORY != 0)
            && self.scroll_on_clear()
        {
            grid_view_clear_history(self.screen_mut().grid_mut(), bg);
        } else {
            let gd = self.screen_mut().grid_mut();
            if cx < sx {
                screen_write_clear_padding(gd, cx, cy);
                grid_view_clear(gd, cx, cy, sx - cx, 1, bg);
            }
            grid_view_clear(gd, 0, cy + 1, sx, sy - (cy + 1), bg);
        }

        self.collect_clear(cy + 1, sy - (cy + 1));
        self.collect_flush(0, "screen_write_clearendofscreen");

        if !self.should_draw_lines(cy, sy - cy) {
            return;
        }
        if !ttyctx
            .flags
            .intersects(tty_ctx_flags::TTY_CTX_PANE_OBSCURED)
        {
            self.tty_send(tty_cmd_clearendofscreen, &mut ttyctx);
            return;
        }

        // Can't just clear screen, must avoid floating windows: collect clears, which the flush
        // cuts. First the line with the cursor, then below it to the bottom.
        if cx < sx {
            self.collect_insert_clear(cx, cy, sx - cx, bg);
        }
        for y in (cy + 1)..sy {
            self.collect_insert_clear(0, y, sx, bg);
        }
    }

    /// Clear to start of screen.
    pub fn clearstartofscreen(&mut self, bg: u32) {
        let mut ttyctx = tty_ctx::default();
        let (sx, _) = self.size();
        let (cx, cy) = self.cursor();

        #[cfg(feature = "images")]
        if crate::image_::image_check_line(&mut self.screen_mut().images, 0, cy + 1) {
            self.pane_redraw();
        }

        self.initctx(&mut ttyctx, 1, 1);
        ttyctx.bg = bg;

        let gd = self.screen_mut().grid_mut();
        if cy > 0 {
            grid_view_clear(gd, 0, 0, sx, cy, bg);
        }
        if cx > sx - 1 {
            grid_view_clear(gd, 0, cy, sx, 1, bg);
        } else {
            screen_write_clear_padding(gd, cx + 1, cy);
            grid_view_clear(gd, 0, cy, cx + 1, 1, bg);
        }

        self.collect_clear(0, cy);
        self.collect_flush(0, "screen_write_clearstartofscreen");

        if !self.should_draw_lines(0, cy + 1) {
            return;
        }
        if !ttyctx
            .flags
            .intersects(tty_ctx_flags::TTY_CTX_PANE_OBSCURED)
        {
            self.tty_send(tty_cmd_clearstartofscreen, &mut ttyctx);
            return;
        }

        // Can't just clear screen, must avoid floating windows: collect clears, which the flush
        // cuts. First the top to above the cursor, then the line with the cursor.
        for y in 0..cy {
            self.collect_insert_clear(0, y, sx, bg);
        }
        self.collect_insert_clear(0, cy, (cx + 1).min(sx), bg);
    }

    /// Clear entire screen.
    pub fn clearscreen(&mut self, bg: u32) {
        let mut ttyctx = tty_ctx::default();
        let (sx, sy) = self.size();

        #[cfg(feature = "images")]
        if crate::image_::image_free_all(&mut self.screen_mut().images) {
            self.pane_redraw();
        }

        self.initctx(&mut ttyctx, 1, 1);
        ttyctx.bg = bg;

        // Scroll into history if it is enabled.
        if (self.screen().grid().flags & GRID_HISTORY != 0) && self.scroll_on_clear() {
            grid_view_clear_history(self.screen_mut().grid_mut(), bg);
        } else {
            grid_view_clear(self.screen_mut().grid_mut(), 0, 0, sx, sy, bg);
        }

        self.collect_clear(0, sy);

        // The whole screen is cleared (C c5a7309966, taken early: 565db46a19 had the lines from
        // the cursor only).
        if !self.should_draw_lines(0, sy) {
            return;
        }
        if !ttyctx
            .flags
            .intersects(tty_ctx_flags::TTY_CTX_PANE_OBSCURED)
        {
            self.tty_send(tty_cmd_clearscreen, &mut ttyctx);
            return;
        }

        // Can't just clear screen, must avoid floating windows: collect clears, which the flush
        // cuts.
        for y in 0..sy {
            self.collect_insert_clear(0, y, sx, bg);
        }
    }

    /// Clear entire history.
    pub fn clearhistory(&mut self) {
        grid_clear_history(self.screen_mut().grid_mut());
    }

    /// Force a full redraw.
    pub fn fullredraw(&mut self) {
        let mut ttyctx = tty_ctx::default();

        self.collect_flush(0, "screen_write_fullredraw");

        self.initctx(&mut ttyctx, 1, 0);
        self.tty_redraw(&ttyctx);
    }
}

/// A writer for a screen that is not the screen of a pane: the context has no pane and no
/// callback, and the writer holds the screen for its whole life (the borrow). The writer stops
/// the context when it is dropped.
///
/// Such a context never reaches a terminal or another object: a write that goes to the terminals
/// goes through `tty_write`, and that does nothing when the `tty_ctx` has no target.
/// `initctx` sets a target only from the target of the context or from its pane, and the writer
/// has neither. The methods of the context that the writer calls read or change the pane only
/// behind a check that the context has a pane (`has_pane`). `format_draw` and `prompt_draw_to`
/// write to the context with these methods. The methods change the screen and its grid, write
/// list, hyperlinks and images. They read the global option `variation-selector-always-wide` and
/// write to the log.
pub struct ScreenWriter<'a> {
    ctx: screen_write_ctx<'a>,
}

impl<'a> ScreenWriter<'a> {
    /// Start writing to a screen. This panics if the screen has no grid (it is not initialised).
    pub fn start(s: &'a mut screen) -> Self {
        // The panic is the one of `screen::grid`: every screen of the callers comes from
        // `screen_new`.
        Self {
            ctx: screen_write_start_screen(s, WriteTarget::None),
        }
    }

    /// The screen that the writer writes to.
    pub fn screen(&self) -> &screen {
        self.ctx.screen()
    }

    /// Write a cell at the cursor.
    #[inline]
    pub fn cell(&mut self, gc: &grid_cell) {
        self.ctx.cell(gc);
    }

    /// Clear from the cursor to the end of the line.
    #[inline]
    pub fn clearendofline(&mut self, bg: u32) {
        self.ctx.clearendofline(bg);
    }

    /// Clear the whole screen with a background colour.
    #[inline]
    pub fn clearscreen(&mut self, bg: u32) {
        self.ctx.clearscreen(bg);
    }

    /// Move the cursor to a column and a line of the screen.
    #[inline]
    pub fn cursormove(&mut self, px: i32, py: i32) {
        self.ctx.cursormove(px, py, 0);
    }

    /// Write one byte at the cursor with a cell.
    #[inline]
    pub fn putc(&mut self, gc: &grid_cell, ch: u8) {
        self.ctx.putc(gc, ch);
    }

    /// Write a string at the cursor with a cell, as `screen_write_puts` does.
    pub fn puts(&mut self, gc: &grid_cell, text: &str) {
        screen_write_puts!(self.ctx, gc, "{}", text);
    }

    /// Draw a format that is expanded already, `available` cells wide, at the cursor, with a cell
    /// as the base (the style ranges are not kept).
    pub fn draw_format(
        &mut self,
        base: &grid_cell,
        available: u32,
        text: &[u8],
        default_colours: i32,
    ) {
        format_draw(
            &mut self.ctx,
            base,
            available,
            text,
            None,
            default_colours != 0,
        );
    }

    /// Draw a prompt in the line `prompt_line`, in the columns that begin at `area_x` and are
    /// `area_width` wide. `cursor_x` gets the column of the cursor of the prompt. The prompt is
    /// copied before it is drawn, so no scope of the table is open while it is.
    pub fn prompt(
        &mut self,
        id: PromptId,
        cursor_x: &mut u32,
        area_x: u32,
        area_width: u32,
        prompt_line: u32,
    ) {
        prompt_draw_to(id, self, cursor_x, area_x, area_width, prompt_line);
    }

    /// Clear `nx` cells from the cursor with a background colour.
    #[inline]
    pub fn clearcharacter(&mut self, nx: u32, bg: u32) {
        self.ctx.clearcharacter(nx, bg);
    }

    /// Draw a box of `nx` by `ny` cells with the cursor at its corner, as `screen_write_box` does.
    pub fn draw_box(&mut self, nx: u32, ny: u32, lines: box_lines, gc: &grid_cell) {
        self.ctx.draw_box(nx, ny, lines, Some(gc));
    }

    /// Draw a horizontal line of `nx` cells to the right of the cursor, as `screen_write_hline`
    /// does.
    pub fn hline(&mut self, nx: u32, left: i32, right: i32, lines: box_lines, gc: &grid_cell) {
        self.ctx.hline(nx, left, right, lines, Some(gc));
    }

    /// Draw a vertical line of `ny` cells below the cursor, as `screen_write_vline` does.
    pub fn vline(&mut self, ny: u32, top: i32, bottom: i32, gc: &grid_cell) {
        self.ctx.vline(ny, top, bottom, Some(gc));
    }

    /// Write bytes at the cursor with a cell, and stop after `max` cells (`-1` for no limit), as
    /// `screen_write_nputs` does with a C string.
    pub fn nputs(&mut self, max: isize, gc: &grid_cell, text: &[u8]) {
        screen_write_nputs!(self.ctx, max, gc, "{}", _b(text));
    }

    /// The mode flags of the screen, to change (the cursor is shown or hidden with them).
    pub fn mode_mut(&mut self) -> &mut mode_flag {
        &mut self.ctx.screen_mut().mode
    }

    /// Copy `nx` by `ny` cells from `src` at (`px`, `py`) to the cursor. `src` is only read.
    #[inline]
    pub fn fast_copy(&mut self, src: &screen, px: u32, py: u32, nx: u32, ny: u32) {
        self.ctx.fast_copy(src, px, py, nx, ny);
    }

    /// The writer as the target of a draw of a format (see `format_draw_to`).
    pub fn draw(&mut self) -> DrawCtx<'_, 'a> {
        DrawCtx::new(&mut self.ctx)
    }

    /// Copy a preview of `src`, `nx` by `ny` cells, to the cursor (the area around the cursor of
    /// `src` if it shows one, else the top left). `src` is only read.
    #[inline]
    pub fn preview(&mut self, src: &screen, nx: u32, ny: u32) {
        self.ctx.preview(src, nx, ny);
    }
}

impl Drop for ScreenWriter<'_> {
    fn drop(&mut self) {
        self.ctx.stop();
    }
}

impl PromptCanvas for ScreenWriter<'_> {
    fn set_default_cursor(&mut self, cstyle: screen_cursor_style, mode: mode_flag, ccolour: i32) {
        let s = self.ctx.screen_mut();
        s.default_cstyle = cstyle;
        s.default_mode = mode;
        s.default_ccolour = ccolour;
    }

    fn cursormove(&mut self, px: i32, py: i32) {
        ScreenWriter::cursormove(self, px, py);
    }

    fn clearcharacter(&mut self, nx: u32, bg: u32) {
        ScreenWriter::clearcharacter(self, nx, bg);
    }

    fn cell(&mut self, gc: &grid_cell) {
        ScreenWriter::cell(self, gc);
    }

    fn draw_format(&mut self, base: &grid_cell, available: u32, text: &[u8], default_colours: i32) {
        ScreenWriter::draw_format(self, base, available, text, default_colours);
    }
}

/// Characters, strings, lines and boxes.
impl screen_write_ctx<'_> {
    /// Write character.
    pub fn putc(&mut self, gcp: &grid_cell, ch: u8) {
        let mut gc = *gcp;

        utf8_set(&mut gc.data, ch);
        self.cell(&gc);
    }

    /// Write a string with a length limit (`maxlen` 0 or less: no limit). It is the function of
    /// the `screen_write_puts`, `screen_write_nputs` and `screen_write_vnputs` macros.
    pub(crate) fn vnputs(&mut self, maxlen: isize, gcp: &grid_cell, args: std::fmt::Arguments) {
        let mut gc = *gcp;
        let mut size: usize = 0;

        let text = args.to_string();
        let msg = screen_write_c_str(&text);

        let mut i = 0;
        while let Some(&ch) = msg.get(i) {
            if ch > 0x7f {
                match screen_write_read_utf8(msg, i) {
                    (screen_write_utf8::Cut, _) => break,
                    (screen_write_utf8::Invalid, next) => {
                        i = next;
                        continue;
                    }
                    (screen_write_utf8::Char(mut ud), next) => {
                        i = next + utf8_join_cluster(&mut ud, msg.get(next..).unwrap_or_default());
                        gc.data = ud;
                        if maxlen > 0 && size + gc.data.width as usize > maxlen as usize {
                            while size < maxlen as usize {
                                self.putc(&gc, b' ');
                                size += 1;
                            }
                            break;
                        }
                        size += gc.data.width as usize;
                        self.cell(&gc);
                        continue;
                    }
                    (screen_write_utf8::Plain, _) => (),
                }
            }

            if maxlen > 0 && size + 1 > maxlen as usize {
                break;
            }

            if ch == b'\x01' {
                gc.attr ^= grid_attr::GRID_ATTR_CHARSET;
            } else if ch == b'\n' {
                self.linefeed(false, 8);
                self.carriagereturn();
            } else if ch == b'\t' || (ch > 0x1f && ch < 0x7f) {
                size += 1;
                self.putc(&gc, ch);
            }
            i += 1;
        }
    }

    /// Draw a horizontal line on screen. The cell `border_gc` is for the cells of the line (none:
    /// the default cell).
    pub fn hline(
        &mut self,
        nx: u32,
        left: i32,
        right: i32,
        lines: box_lines,
        border_gc: Option<&grid_cell>,
    ) {
        let (cx, cy) = self.cursor();

        let mut gc = border_gc.copied().unwrap_or(GRID_DEFAULT_CELL);
        gc.attr |= grid_attr::GRID_ATTR_CHARSET;

        if left != 0 {
            screen_write_box_border_set(lines, cell_type::CELL_URD, &mut gc);
        } else {
            screen_write_box_border_set(lines, cell_type::CELL_LR, &mut gc);
        }
        self.cell(&gc);

        screen_write_box_border_set(lines, cell_type::CELL_LR, &mut gc);
        for _ in 1..(nx - 1) {
            self.cell(&gc);
        }

        if right != 0 {
            screen_write_box_border_set(lines, cell_type::CELL_ULD, &mut gc);
        } else {
            screen_write_box_border_set(lines, cell_type::CELL_LR, &mut gc);
        }
        self.cell(&gc);

        self.set_cursor(cx as i32, cy as i32);
    }

    /// Draw a vertical line on screen. The cell `gc` is for the cells of the line (none: the
    /// default cell).
    pub fn vline(&mut self, ny: u32, top: i32, bottom: i32, gc: Option<&grid_cell>) {
        let (cx, cy) = self.cursor();

        let mut gc = gc.copied().unwrap_or(GRID_DEFAULT_CELL);
        gc.attr |= grid_attr::GRID_ATTR_CHARSET;

        self.putc(&gc, if top != 0 { b'w' } else { b'x' });

        for i in 1..(ny - 1) {
            self.set_cursor(cx as i32, (cy + i) as i32);
            self.putc(&gc, b'x');
        }
        self.set_cursor(cx as i32, (cy + ny - 1) as i32);
        self.putc(&gc, if bottom != 0 { b'v' } else { b'x' });

        self.set_cursor(cx as i32, cy as i32);
    }

    /// Draw a box on screen. The cell `gc` is for the cells of the box (none: the default cell).
    /// The title is not drawn here: the format code draws it (`DrawCtx::box_`).
    pub fn draw_box(&mut self, nx: u32, ny: u32, lines: box_lines, gc: Option<&grid_cell>) {
        let (cx, cy) = self.cursor();

        let mut gc = gc.copied().unwrap_or(GRID_DEFAULT_CELL);

        gc.attr |= grid_attr::GRID_ATTR_CHARSET;
        gc.flags |= grid_flag::NOPALETTE;

        // Draw top border
        screen_write_box_border_set(lines, cell_type::CELL_RD, &mut gc);
        self.cell(&gc);
        screen_write_box_border_set(lines, cell_type::CELL_LR, &mut gc);
        for _ in 1..(nx - 1) {
            self.cell(&gc);
        }
        screen_write_box_border_set(lines, cell_type::CELL_LD, &mut gc);
        self.cell(&gc);

        // Draw bottom border
        self.set_cursor(cx as i32, (cy + ny - 1) as i32);
        screen_write_box_border_set(lines, cell_type::CELL_RU, &mut gc);
        self.cell(&gc);
        screen_write_box_border_set(lines, cell_type::CELL_LR, &mut gc);
        for _ in 1..(nx - 1) {
            self.cell(&gc);
        }
        screen_write_box_border_set(lines, cell_type::CELL_LU, &mut gc);
        self.cell(&gc);

        // Draw sides
        screen_write_box_border_set(lines, cell_type::CELL_UD, &mut gc);
        for i in 1..(ny - 1) {
            // left side
            self.set_cursor(cx as i32, (cy + i) as i32);
            self.cell(&gc);
            // right side
            self.set_cursor((cx + nx - 1) as i32, (cy + i) as i32);
            self.cell(&gc);
        }

        self.set_cursor(cx as i32, cy as i32);
    }
}

/// The bytes of a C string: the text up to the first NUL.
fn screen_write_c_str(text: &str) -> &[u8] {
    text.as_bytes()
        .split(|&b| b == 0)
        .next()
        .unwrap_or_default()
}

/// What `screen_write_read_utf8` found.
enum screen_write_utf8 {
    /// The byte does not begin a character: it is a plain byte.
    Plain,
    /// The string ends inside the character.
    Cut,
    /// The bytes are not a character.
    Invalid,
    Char(utf8_data),
}

/// Read the UTF-8 character that begins at `msg[at]`, a byte above 0x7f. Gives what was found and
/// the position after the bytes that were read (`at` for a plain byte).
fn screen_write_read_utf8(msg: &[u8], at: usize) -> (screen_write_utf8, usize) {
    let mut ud = utf8_data::default();
    let byte = |i: usize| msg.get(i).copied().unwrap_or(0);

    if utf8_open(&mut ud, byte(at)) != utf8_state::UTF8_MORE {
        return (screen_write_utf8::Plain, at);
    }
    let mut i = at + 1;
    if msg.len().saturating_sub(i) < ud.size as usize - 1 {
        return (screen_write_utf8::Cut, i);
    }
    let mut more;
    while {
        more = utf8_append(&mut ud, byte(i));
        more == utf8_state::UTF8_MORE
    } {
        i += 1;
    }
    i += 1;

    if more == utf8_state::UTF8_DONE {
        (screen_write_utf8::Char(ud), i)
    } else {
        (screen_write_utf8::Invalid, i)
    }
}

macro_rules! screen_write_strlen {
   ($fmt:literal $(, $args:expr)* $(,)?) => {
        crate::screen_write::screen_write_strlen_(format_args!($fmt $(, $args)*))
    };
}
pub(crate) use screen_write_strlen;
/// Calculate string length.
pub fn screen_write_strlen_(args: std::fmt::Arguments) -> usize {
    let text = args.to_string();
    screen_write_text_width(screen_write_c_str(&text))
}

/// The number of cells that a string takes: a tab and a printable ASCII byte take one, a UTF-8
/// character takes its width, other bytes take none. A cut character ends the string.
fn screen_write_text_width(msg: &[u8]) -> usize {
    let mut size: usize = 0;
    let mut i = 0;

    while let Some(&ch) = msg.get(i) {
        if ch > 0x7f {
            match screen_write_read_utf8(msg, i) {
                (screen_write_utf8::Cut, _) => break,
                (screen_write_utf8::Char(mut ud), next) => {
                    i = next + utf8_join_cluster(&mut ud, msg.get(next..).unwrap_or_default());
                    size += ud.width as usize;
                    continue;
                }
                (screen_write_utf8::Invalid, next) => {
                    i = next;
                    continue;
                }
                (screen_write_utf8::Plain, _) => (),
            }
        }
        if ch == b'\t' || (ch > 0x1f && ch < 0x7f) {
            size += 1;
        }
        i += 1;
    }

    size
}

/// Write simple string (no maximum length).
macro_rules! screen_write_puts {
   ($ctx:expr, $gcp:expr, $fmt:literal $(, $args:expr)* $(,)?) => {
        crate::screen_write::screen_write_vnputs!($ctx, -1, $gcp, $fmt $(, $args)*);
   }
}
pub(crate) use screen_write_puts;

/// Write string with length limit (-1 for unlimited).
macro_rules! screen_write_nputs {
   ($ctx:expr, $maxlen:expr, $gcp:expr, $fmt:literal $(, $args:expr)* $(,)?) => {
        crate::screen_write::screen_write_vnputs!($ctx, $maxlen, $gcp, $fmt $(, $args)*);
   }
}
pub(crate) use screen_write_nputs;

macro_rules! screen_write_vnputs {
   ($ctx:expr, $maxlen:expr, $gcp:expr, $fmt:literal $(, $args:expr)* $(,)?) => {
        $ctx.vnputs($maxlen, $gcp, format_args!($fmt $(, $args)*))
    };
}
pub(crate) use screen_write_vnputs;

impl screen_write_ctx<'_> {
    /// Draw a copied cell at the column `px`: a wide character or tab that is partly hidden
    /// gives spaces in its visible columns.
    fn fast_copy_cell(
        &self,
        ttyctx: &mut tty_ctx,
        visible: &[(u32, u32)],
        px: u32,
        mut gc: grid_cell,
    ) {
        if gc.flags.intersects(grid_flag::PADDING) {
            return;
        }
        let width = u32::from(gc.data.width).max(1);
        let shown = |x: u32| visible.iter().any(|&(c, n)| x >= c && x - c < n);
        let columns = (0..width).filter(|i| shown(px + i)).count() as u32;
        if columns == 0 {
            return;
        }
        if columns == width {
            ttyctx.flags &= tty_ctx_flags::TTY_CTX_SYNC;
            self.tty_send_cell(tty_cmd_cell, ttyctx, &gc);
            return;
        }
        utf8_set(&mut gc.data, b' ');
        gc.flags.remove(grid_flag::TAB);
        let ocx = ttyctx.ocx;
        for i in (0..width).filter(|i| shown(px + i)) {
            ttyctx.ocx = ocx + i;
            ttyctx.flags &= tty_ctx_flags::TTY_CTX_SYNC;
            self.tty_send_cell(tty_cmd_cell, ttyctx, &gc);
        }
        ttyctx.ocx = ocx;
    }

    /// Copy from another screen but without the selection stuff: `nx` by `ny` cells from `src` at
    /// (`px`, `py`) to the cursor. Assumes the target region is already big enough. `src` is only
    /// read. It is never the screen of the context: the callers write to a screen of their own
    /// (the context borrows it, or the pane that owns it is not in a scope), and read another one.
    /// This stops the process if it is (the copy would read what it writes).
    pub fn fast_copy(&mut self, src: &screen, px: u32, py: u32, nx: u32, ny: u32) {
        assert!(
            !std::ptr::eq(src, self.s),
            "screen_write_fast_copy: the source is the screen of the context"
        );
        let mut ttyctx = tty_ctx::default();
        let gd = src.grid();
        let (cx, cy) = self.cursor();

        if nx == 0 || ny == 0 {
            return;
        }

        for yy in py..(py + ny) {
            if yy >= gd.hsize + gd.sy {
                break;
            }
            self.screen_mut().cx = cx;
            self.initctx(&mut ttyctx, 0, 0);
            // The cells are copied to the cx column on, and only the visible ones are written. C
            // takes the ranges from the source column and stops the line at the first cell that
            // is not visible, which leaves the rest of the line out of the screen.
            let visible = self.visible_ranges(cx, self.screen().cy, nx);
            for xx in px..(px + nx) {
                let (scx, scy) = self.cursor();
                if xx >= gd.linedata[yy as usize].cellsize as u32
                    && scx >= grid_get_line(self.screen_mut().grid_mut(), scy).cellsize as u32
                {
                    break;
                }
                let gc = grid_get_cell(gd, xx, yy);
                if xx + gc.data.width as u32 > px + nx {
                    break;
                }
                grid_view_set_cell(self.screen_mut().grid_mut(), scx, scy, &gc);
                self.fast_copy_cell(&mut ttyctx, &visible, scx, gc);
                ttyctx.ocx += 1;
                self.screen_mut().cx += 1;
            }
            self.screen_mut().cy += 1;
        }

        let s = self.screen_mut();
        s.cx = cx;
        s.cy = cy;
    }
}

/// Select character set for drawing border lines.
fn screen_write_box_border_set(mut lines: box_lines, cell_type: cell_type, gc: &mut grid_cell) {
    // The Unicode lines have ambiguous width: draw them with ACS when that is wide.
    if utf8_ambiguous_is_wide()
        && matches!(
            lines,
            box_lines::BOX_LINES_DOUBLE | box_lines::BOX_LINES_HEAVY | box_lines::BOX_LINES_ROUNDED
        )
    {
        lines = box_lines::BOX_LINES_DEFAULT;
    }
    match lines {
        box_lines::BOX_LINES_NONE => (),
        box_lines::BOX_LINES_DOUBLE => {
            gc.attr &= !grid_attr::GRID_ATTR_CHARSET;
            utf8_copy(&mut gc.data, tty_acs_double_borders(cell_type));
        }
        box_lines::BOX_LINES_HEAVY => {
            gc.attr &= !grid_attr::GRID_ATTR_CHARSET;
            utf8_copy(&mut gc.data, tty_acs_heavy_borders(cell_type));
        }
        box_lines::BOX_LINES_ROUNDED => {
            gc.attr &= !grid_attr::GRID_ATTR_CHARSET;
            utf8_copy(&mut gc.data, tty_acs_rounded_borders(cell_type));
        }
        box_lines::BOX_LINES_SIMPLE => {
            gc.attr &= !grid_attr::GRID_ATTR_CHARSET;
            utf8_set(&mut gc.data, SIMPLE_BORDERS[cell_type as usize]);
        }
        box_lines::BOX_LINES_PADDED => {
            gc.attr &= !grid_attr::GRID_ATTR_CHARSET;
            utf8_set(&mut gc.data, PADDED_BORDERS[cell_type as usize]);
        }
        box_lines::BOX_LINES_SINGLE | box_lines::BOX_LINES_DEFAULT => {
            gc.attr |= grid_attr::GRID_ATTR_CHARSET;
            utf8_set(&mut gc.data, CELL_BORDERS[cell_type as usize]);
        }
    }
}

impl screen_write_ctx<'_> {
    /// Write a preview version of a window: `nx` by `ny` cells of `src` to the cursor (the area
    /// around the cursor of `src` if it shows one, else the top left). Assumes target area is big
    /// enough and already cleared. `src` is only read (see `fast_copy`).
    pub fn preview(&mut self, src: &screen, nx: u32, ny: u32) {
        // A screen with no grid stops the process here, as it does in `fast_copy`.
        let hsize = src.grid().hsize;
        let (cx, cy) = self.cursor();

        // If the cursor is on, pick the area around the cursor, otherwise use
        // the top left.
        let mut px: u32;
        let mut py: u32;
        if src.mode.intersects(mode_flag::MODE_CURSOR) {
            px = src.cx;
            if px < nx / 3 {
                px = 0;
            } else {
                px -= nx / 3;
            }
            if px + nx > src.size_x() {
                if nx > src.size_x() {
                    px = 0;
                } else {
                    px = src.size_x() - nx;
                }
            }
            py = src.cy;
            if py < ny / 3 {
                py = 0;
            } else {
                py -= ny / 3;
            }
            if py + ny > src.size_y() {
                if ny > src.size_y() {
                    py = 0;
                } else {
                    py = src.size_y() - ny;
                }
            }
        } else {
            px = 0;
            py = 0;
        }

        self.fast_copy(src, px, hsize + py, nx, ny);

        if src.mode.intersects(mode_flag::MODE_CURSOR) {
            let mut gc = grid_view_get_cell(src.grid(), src.cx, src.cy);
            gc.attr |= grid_attr::GRID_ATTR_REVERSE;
            self.set_cursor(
                cx as i32 + (src.cx - px) as i32,
                cy as i32 + (src.cy - py) as i32,
            );
            self.cell(&gc);
        }
    }
}

/// Sync timeout callback (`arg` has the ID of the pane in the bits, see `id_bits`). A pane that is
/// gone does nothing.
extern "C-unwind" fn screen_write_sync_callback(_fd: i32, _events: i16, arg: *mut c_void) {
    let id: PaneId = id_from_bits(arg);
    // Leave the scope before the flush: it draws on the clients.
    let flush = with_state(|st| {
        st.panes.with_mut_any(id, |wp| {
            log_debug!("screen_write_sync_callback: %{} sync timer expired", wp.id);
            wp.sync_timer.del();

            let in_sync = wp.base.mode.intersects(mode_flag::MODE_SYNC);
            wp.base.mode &= !mode_flag::MODE_SYNC;
            in_sync
        })
    });
    if flush == Some(true) {
        screen_write_flush_pending(id);
    }
}

/// Start sync mode of a pane. A pane that is gone does nothing.
pub fn screen_write_start_sync_id(id: PaneId) {
    let tv = timeval {
        tv_sec: 1,
        tv_usec: 0,
    };

    screen_write_flush_batch(id);

    with_state(|st| {
        st.panes.with_mut_any(id, |wp| {
            if wp.base.saved_grid.is_some() {
                wp.flags |= window_pane_flags::PANE_SYNCSEEN;
            }
            wp.base.mode |= mode_flag::MODE_SYNC;
            if !wp.sync_timer.initialized() {
                wp.sync_timer.set(screen_write_sync_callback, id_bits(id));
            }
            wp.sync_timer.add(Some(&tv));

            log_debug!("screen_write_start_sync: %{} started sync mode", wp.id);
        })
    });
}

/// Stop sync mode of a pane. A pane that is gone does nothing.
pub fn screen_write_stop_sync_id(id: PaneId) {
    // The scope ends before the flush: it draws on the clients.
    let stopped = with_state(|st| {
        st.panes.with_mut_any(id, |wp| {
            if !wp.base.mode.intersects(mode_flag::MODE_SYNC) {
                return false;
            }
            wp.sync_timer.del();
            wp.base.mode &= !mode_flag::MODE_SYNC;
            true
        })
    });
    if stopped != Some(true) {
        return;
    }

    screen_write_flush_pending(id);

    log_debug!("screen_write_stop_sync: %{} stopped sync mode", id.0);
}

/// Where the cursor at (`cx`, `cy`) goes for cursor up by `ny` (0 is 1): not above the region
/// that it is in (`rupper` is its first row) and, after the last column, back to it.
fn screen_write_cursorup_to(cx: u32, cy: u32, ny: u32, rupper: u32, sx: u32) -> (u32, u32) {
    let mut ny = ny.max(1);

    if cy < rupper {
        // Above region.
        if ny > cy {
            ny = cy;
        }
    } else {
        // Below region.
        if ny > cy - rupper {
            ny = cy - rupper;
        }
    }
    (if cx == sx { cx - 1 } else { cx }, cy - ny)
}

/// Where the cursor at (`cx`, `cy`) goes for cursor down by `ny` (0 is 1): not below the region
/// that it is in (`rlower` is its last row) and, after the last column, back to it. None: it does
/// not move.
fn screen_write_cursordown_to(
    cx: u32,
    cy: u32,
    ny: u32,
    rlower: u32,
    sx: u32,
    sy: u32,
) -> Option<(u32, u32)> {
    let mut ny = ny.max(1);

    if cy > rlower {
        // Below region.
        if ny > sy - 1 - cy {
            ny = sy - 1 - cy;
        }
    } else {
        // Above region.
        if ny > rlower - cy {
            ny = rlower - cy;
        }
    }
    if cx == sx {
        Some((cx - 1, cy + ny))
    } else if ny == 0 {
        None
    } else {
        Some((cx, cy + ny))
    }
}

/// Where the cursor in column `cx` goes for cursor right by `nx` (0 is 1): not past the last
/// column. None: it does not move. The cursor can be after the last column (`cx` is the width).
/// The room wraps then, as the `u_int` of C does, so `nx` is not cut and the column that the
/// cursor goes to is cut by `screen_write_set_cursor`.
fn screen_write_cursorright_to(cx: u32, nx: u32, sx: u32) -> Option<u32> {
    let nx = nx.max(1).min(sx.wrapping_sub(1).wrapping_sub(cx));

    if nx == 0 { None } else { Some(cx + nx) }
}

/// Where the cursor in column `cx` goes for cursor left by `nx` (0 is 1): not before column 0.
/// None: it does not move.
fn screen_write_cursorleft_to(cx: u32, nx: u32) -> Option<u32> {
    let nx = nx.max(1).min(cx);

    if nx == 0 { None } else { Some(cx - nx) }
}

/// The column and row (-1 for no change) for a cursor move to `px`, `py` in a screen of `sx` by
/// `sy`. With `origin` (origin mode on) the row is in the scroll region (`rupper` to `rlower`).
/// Both are cut to the screen.
fn screen_write_cursormove_to(
    mut px: i32,
    mut py: i32,
    origin: bool,
    (rupper, rlower): (u32, u32),
    (sx, sy): (u32, u32),
) -> (i32, i32) {
    if origin && py != -1 {
        if py as u32 > rlower - rupper {
            py = rlower as i32;
        } else {
            py += rupper as i32;
        }
    }

    if px != -1 && px as u32 > sx - 1 {
        px = sx as i32 - 1;
    }
    if py != -1 && py as u32 > sy - 1 {
        py = sy as i32 - 1;
    }
    (px, py)
}

/// The scroll region (first and last row) for the rows `rupper` and `rlower` in a screen of `sy`
/// rows: both are cut to the screen. None: the region would be one line (or less).
fn screen_write_scrollregion_to(rupper: u32, rlower: u32, sy: u32) -> Option<(u32, u32)> {
    let (rupper, rlower) = (rupper.min(sy - 1), rlower.min(sy - 1));

    if rupper >= rlower {
        return None;
    }
    Some((rupper, rlower))
}

/// The collected lines, the flush of them, and the writes of cells.
impl screen_write_ctx<'_> {
    /// Clear collected lines.
    fn collect_clear(&mut self, y: u32, n: u32) {
        for cl in self
            .lines_mut()
            .iter_mut()
            .skip(y as usize)
            .take(n as usize)
        {
            cl.items.clear();
        }
    }

    /// The kind of item for a whole line that is cleared.
    fn clear_type(&self) -> screen_write_citem_type {
        if self.keep_pending() {
            screen_write_citem_type::Redraw
        } else {
            screen_write_citem_type::Clear
        }
    }

    /// Is there collected scrolling with another background than `bg`?
    fn scroll_changes_background(&self, bg: u32) -> bool {
        let list = self.screen().write_list.as_deref();
        list.is_some_and(|list| list.scrolled != 0 && list.bg != bg)
    }

    /// Scroll collected lines up.
    fn collect_scroll(&mut self, bg: u32) {
        let (sx, _) = self.size();
        let s = self.screen();
        let (rupper, rlower) = (s.rupper, s.rlower);
        let item = screen_write_citem {
            used: sx,
            type_: self.clear_type(),
            bg,
            ..screen_write_citem::default()
        };
        let Some(list) = self.screen_mut().write_list.as_deref_mut() else {
            return;
        };

        // Only one scroll of one region can be held: draw all again for another one.
        if list.scrolled != 0
            && (list.scroll != ScrollType::Up
                || (list.rupper, list.rlower, list.bg) != (rupper, rlower, bg))
        {
            list.redraw(sx, 0, 0, sx, u32::MAX);
            list.scrolled = 0;
        }
        if list.scrolled == 0 {
            list.scroll = ScrollType::Up;
            (list.rupper, list.rlower, list.bg) = (rupper, rlower, bg);
        }
        if list.scrolled < rlower + 1 - rupper {
            list.scrolled += 1;
        }

        // The first line of the region goes to the end of it with its data, as the rest go up. A
        // line that is not in the list is not scrolled.
        if let Some(lines) = list.lines.get_mut(rupper as usize..=rlower as usize)
            && let Some(first) = lines.first_mut()
        {
            first.items.clear();
            lines.rotate_left(1);
            if let Some(last) = lines.last_mut() {
                last.items.push(item);
            }
        }
        list.mark_lines(rupper, rlower + 1);
    }

    /// Can a deletion or insertion of lines wait for the flush? Only for the base screen that a
    /// pane shows, with nothing drawn over it.
    fn can_scroll_lines(&self) -> bool {
        let Some(id) = self.pane else {
            return false;
        };
        #[cfg(feature = "images")]
        if self
            .screen()
            .images
            .as_deref()
            .is_some_and(|l| !l.is_empty())
        {
            return false;
        }
        self.screen().sel.is_none()
            && !window_pane_has_prompt_id(id)
            && window_pane_mode_first_id(id).is_none()
    }

    /// In a synchronized update, keep a deletion or insertion of `ny` lines at the cursor for the
    /// flush, and collect a redraw of the lines that it exposes. False if the caller draws it now:
    /// another scroll or collected cells are in the way.
    fn collect_scroll_lines(&mut self, scroll: ScrollType, ny: u32, bg: u32) -> bool {
        if !self.screen().mode.intersects(mode_flag::MODE_SYNC) || !self.can_scroll_lines() {
            return false;
        }
        let (sx, _) = self.size();
        let s = self.screen();
        let (cy, rupper, rlower) = (s.cy, s.rupper, s.rlower);
        let Some(list) = self.screen_mut().write_list.as_deref_mut() else {
            return false;
        };

        // A second deletion or insertion draws the lines of the first again.
        if list.scrolled != 0 {
            if list.scroll != ScrollType::Up {
                let (y, ny) = (list.scroll_y, list.rlower + 1 - list.scroll_y);
                list.redraw(sx, 0, y, sx, ny);
                list.scrolled = 0;
            }
            return false;
        }
        // All the lines from the cursor go, or collected items are on some of them.
        if ny >= rlower + 1 - cy
            || (list.start != list.end && list.start <= rlower && list.end > cy)
        {
            return false;
        }

        (list.scroll, list.scrolled, list.scroll_y) = (scroll, ny, cy);
        (list.rupper, list.rlower, list.bg) = (rupper, rlower, bg);

        // Draw the exposed lines, and mark all for a client that cannot scroll.
        let y = if scroll == ScrollType::InsertLines {
            cy
        } else {
            rlower + 1 - ny
        };
        list.redraw(sx, 0, y, sx, ny);
        list.mark_lines(cy, rlower + 1);
        true
    }

    /// Throw away the collected cells and the collected scrolling: they are not written, or the
    /// pane was redrawn instead.
    fn collect_discard(&mut self) {
        if let Some(list) = self.screen_mut().write_list.as_deref_mut() {
            list.discard();
        }
    }

    /// Flush collected scrolling. Returns false if the pane was redrawn instead (it is obscured).
    fn collect_flush_scrolled(&mut self) -> bool {
        let mut ttyctx = tty_ctx::default();

        self.initctx(&mut ttyctx, 1, 1);
        let list = self.screen().write_list.as_deref();
        let Some((scroll, scroll_y, scrolled, rupper, rlower, bg)) =
            list.map(|l| (l.scroll, l.scroll_y, l.scrolled, l.rupper, l.rlower, l.bg))
        else {
            return true;
        };
        let obscured = ttyctx
            .flags
            .intersects(tty_ctx_flags::TTY_CTX_PANE_OBSCURED);
        // A deletion or insertion that cannot scroll now is drawn line by line.
        if scroll != ScrollType::Up && (obscured || !self.can_scroll_lines()) {
            let (sx, _) = self.size();
            if let Some(list) = self.screen_mut().write_list.as_deref_mut() {
                list.redraw(sx, 0, scroll_y, sx, rlower + 1 - scroll_y);
            }
            return true;
        }
        if obscured && self.has_pane() {
            self.redraw_pane(&mut ttyctx);
            // The scrollbar is not redrawn with the borders any more (95afd7549c), so the pane
            // asks for it as when it scrolls without being obscured.
            self.pane_scrollbar_redraw();
            return false;
        }
        // The scrolled lines would go under an overlay scrollbar: redraw the pane.
        if self.pane_scrollbar_overlay_visible() {
            self.pane_redraw();
            return false;
        }

        log_debug!(
            "screen_write_collect_flush_scrolled: scrolled {scrolled} (region {rupper}-{rlower})"
        );

        // C also cuts orlower for a pane that reaches below the window here; such a pane is
        // obscured, so it was redrawn above.
        (ttyctx.orupper, ttyctx.orlower) = (rupper, rlower);
        ttyctx.data = tty_ctx_data::N(scrolled);
        ttyctx.bg = bg;
        // The flush of pending output: a client that cannot scroll gets redraws of the lines in
        // the same flush.
        if self.flags & SCREEN_WRITE_PENDING != 0
            && let Some(id) = self.pane
        {
            ttyctx.target = TtyTarget::PanePending(id);
        }
        match scroll {
            ScrollType::Up => self.tty_send(tty_cmd_scrollup, &mut ttyctx),
            _ => {
                (ttyctx.ocx, ttyctx.ocy) = (0, scroll_y);
                let cmd = if scroll == ScrollType::DeleteLines {
                    tty_cmd_deleteline
                } else {
                    tty_cmd_insertline
                };
                self.tty_send(cmd, &mut ttyctx);
            }
        }

        self.pane_scrollbar_redraw();
        true
    }

    /// Flush a collected line: every item is written in the parts of the line that are visible,
    /// not covered by a floating pane. Returns the number of items written. The positions of C
    /// are mixed window and pane columns, the ranges here are pane columns (`visible_ranges`).
    fn collect_flush_line(&mut self, y: u32) -> u32 {
        let mut last = u32::MAX;
        let mut items = 0;

        // The items and the data are taken out of the line while they are written, so no
        // reference to the line is live across the writes. They are put back when the writes end.
        // C finds the ranges also for a line with nothing to write, but without an allocation.
        let (mut collected, data) = match self.lines_mut().get_mut(y as usize) {
            Some(cl) if !cl.items.is_empty() => {
                (std::mem::take(&mut cl.items), std::mem::take(&mut cl.data))
            }
            _ => return 0,
        };
        let mut ttyctx = tty_ctx::default();
        let (sx, _) = self.size();
        let ranges = self.visible_ranges(0, y, sx);
        // A redraw of a pane with a prompt is left to the redraw of the window, which draws the
        // prompt over the line.
        let prompt = collected
            .iter()
            .any(|ci| ci.type_ == screen_write_citem_type::Redraw)
            && self.pane.is_some_and(window_pane_has_prompt_id);
        for ci in &collected {
            log_debug!(
                "collect list: x={} (last {}), y={}, used={}",
                ci.x,
                last,
                y,
                ci.used
            );
            if last != u32::MAX && ci.x <= last {
                panic!("collect list not in order: {} <= {}", ci.x, last);
            } // fatalx("collect list not in order: %u <= %u", ci.x, last);

            let (c_start, c_end) = (ci.x, ci.x + ci.used);
            for &(rx, rn) in ranges.iter() {
                let (w_start, w_end) = (c_start.max(rx), c_end.min(rx + rn));
                if w_end <= w_start {
                    continue;
                }
                let w_length = w_end - w_start;

                self.set_cursor(w_start as i32, y as i32);
                if ci.type_ == screen_write_citem_type::Clear {
                    self.initctx(&mut ttyctx, 1, 0);
                    ttyctx.bg = ci.bg;
                    ttyctx.data = tty_ctx_data::N(w_length);
                    self.tty_send(tty_cmd_clearcharacter, &mut ttyctx);
                } else if ci.type_ == screen_write_citem_type::Redraw {
                    self.initctx(&mut ttyctx, 1, 1);
                    ttyctx.data = tty_ctx_data::N(w_length);
                    match self.pane {
                        Some(id) if prompt => screen_write_damage_lines(id, y, 1),
                        _ => self.tty_send(tty_cmd_redrawline, &mut ttyctx),
                    }
                } else {
                    self.initctx(&mut ttyctx, 0, 1);
                    if ttyctx
                        .flags
                        .intersects(tty_ctx_flags::TTY_CTX_PANE_OBSCURED)
                    {
                        ttyctx.data = tty_ctx_data::N(w_length);
                        self.tty_send(tty_cmd_redrawline, &mut ttyctx);
                    } else {
                        if ci.wrapped && w_start == c_start {
                            ttyctx.flags |= tty_ctx_flags::TTY_CTX_WRAPPED;
                        }
                        let cells = data
                            .get(w_start as usize..w_end as usize)
                            .unwrap_or_default();
                        self.tty_send_bytes(tty_cmd_cells, &mut ttyctx, Some(&ci.gc), cells, None);
                    }
                }
                items += 1;
            }

            // An item that is not visible is not kept: the pane is redrawn when a floating pane
            // moves.
            last = ci.x;
        }

        // The line has no items now. The Vec is put back with its room for the next write.
        collected.clear();
        if let Some(cl) = self.lines_mut().get_mut(y as usize) {
            cl.items = collected;
            cl.data = data;
        }
        items
    }

    /// The rows that may have collected items.
    fn marked_rows(&self) -> (u32, u32) {
        let list = self.screen().write_list.as_deref();
        list.map_or((0, 0), |list| (list.start, list.end))
    }

    /// Flush collected lines.
    fn collect_flush(&mut self, scroll_only: u32, from: &str) {
        let mut items = 0;

        if self.pane_has_flags(window_pane_flags::PANE_REDRAW | window_pane_flags::PANE_DROP) {
            self.collect_discard();
            return;
        }
        let (_, sy) = self.size();
        let (_, end) = self.marked_rows();
        if self.keep_pending() {
            return;
        }

        let list = self.screen().write_list.as_deref();
        if list.is_some_and(|list| list.scrolled != 0) {
            if !self.collect_flush_scrolled() {
                self.collect_discard();
                return;
            }
            if let Some(list) = self.screen_mut().write_list.as_deref_mut() {
                list.scrolled = 0;
            }
        }

        if scroll_only != 0 {
            return;
        }

        let (cx, cy) = self.cursor();
        let (start, _) = self.marked_rows();
        for y in start..end.min(sy) {
            items += self.collect_flush_line(y);
        }
        let s = self.screen_mut();
        if let Some(list) = s.write_list.as_deref_mut() {
            (list.start, list.end) = (0, 0);
        }
        s.cx = cx;
        s.cy = cy;

        log_debug!("screen_write_collect_flush: flushed {items} items ({from})",);
    }

    /// Insert an item on line `y`. It becomes a redraw while output is kept pending.
    fn collect_insert(&mut self, y: u32, mut ci: screen_write_citem) {
        if self.keep_pending() {
            ci.type_ = screen_write_citem_type::Redraw;
        }
        if let Some(list) = self.screen_mut().write_list.as_deref_mut() {
            list.insert(y, ci);
        }
        self.item = screen_write_citem::default();
    }

    /// `collect_line_clear` for a clear of more than a part of a line: a line that is drawn again
    /// in full does not get it.
    fn collect_insert_clear(&mut self, px: u32, y: u32, nx: u32, bg: u32) {
        let (sx, _) = self.size();
        let full = self
            .lines_mut()
            .get_mut(y as usize)
            .is_some_and(|cl| cl.is_full_redraw(sx));
        if !full {
            self.collect_line_clear(px, y, nx, bg);
        }
    }

    /// Insert a clear for part of line `y`. The flush cuts it to the visible cells (not covered
    /// by a floating pane).
    fn collect_line_clear(&mut self, px: u32, y: u32, nx: u32, bg: u32) {
        if nx != 0 {
            let item = screen_write_citem {
                x: px,
                used: nx,
                type_: screen_write_citem_type::Clear,
                bg,
                ..self.item
            };
            self.collect_insert(y, item);
        }
    }
}

/// Clear a cell that is being broken up by a write over part of it, keeping the background so the
/// columns it covered do not lose their colour.
fn screen_write_clear_cell(gd: &mut grid, px: u32, py: u32) {
    let gc = grid_cell {
        bg: grid_view_get_cell(gd, px, py).bg,
        ..GRID_DEFAULT_CELL
    };
    grid_view_set_cell(gd, px, py, &gc);
}

/// If the cell at `px` is padding, it belongs to a tab or wide character that starts to its left
/// and is about to be cut in two. Replace it and its padding with blank cells: a tab keeps its
/// attributes, a wide character only its background. Gives true if cells were replaced.
fn screen_write_clear_padding(gd: &mut grid, px: u32, py: u32) -> bool {
    let sx = gd.sx;
    if px >= sx {
        return false;
    }
    let mut gc = grid_view_get_cell(gd, px, py);
    if !gc.flags.intersects(grid_flag::PADDING) {
        return false;
    }

    // Find the leading cell.
    let mut xx = px;
    while xx > 0 {
        xx -= 1;
        gc = grid_view_get_cell(gd, xx, py);
        if !gc.flags.intersects(grid_flag::PADDING) {
            break;
        }
    }

    let blank = gc.flags.intersects(grid_flag::TAB).then(|| {
        let mut blank = gc;
        blank.flags.remove(grid_flag::TAB);
        utf8_set(&mut blank.data, b' ');
        blank
    });
    loop {
        match &blank {
            Some(blank) => grid_view_set_cell(gd, xx, py, blank),
            None => screen_write_clear_cell(gd, xx, py),
        }
        xx += 1;
        if xx == sx
            || !grid_view_get_cell(gd, xx, py)
                .flags
                .intersects(grid_flag::PADDING)
        {
            return true;
        }
    }
}

/// Insert clears in the line `cl` (the line `y` of the grid) for a range of cells already cleared
/// in the grid. Adjacent cells may have come from different characters and so have different
/// backgrounds, so this is done in runs of the same colour.
fn screen_write_insert_clears(
    cl: &mut screen_write_cline,
    gd: &grid,
    y: u32,
    px: u32,
    nx: u32,
    type_: screen_write_citem_type,
) {
    // A line that is drawn again in full needs no clears.
    if cl.is_full_redraw(gd.sx) {
        return;
    }
    let mut start = px;
    let mut bg: i32 = 8;

    let mut xx = px;
    while xx < px.wrapping_add(nx) {
        let gc = grid_view_get_cell(gd, xx, y);
        if xx == start {
            bg = gc.bg;
        } else if gc.bg != bg {
            let n = xx - start;
            log_debug!("screen_write_insert_clears: from {start}, size {n}");
            cl.insert_clear(start, n, bg as u32, type_);
            start = xx;
            bg = gc.bg;
        }
        xx += 1;
    }
    log_debug!(
        "screen_write_insert_clears: from {start}, size {}",
        xx - start
    );
    cl.insert_clear(start, xx - start, bg as u32, type_);
}

/// The grid and the collected lines of a screen (the lines are empty when the screen has no
/// list), to change together.
fn screen_write_grid_and_lines(s: &mut screen) -> (&mut grid, &mut [screen_write_cline]) {
    let lines = match s.write_list.as_deref_mut() {
        Some(list) => list.lines.as_mut_slice(),
        None => &mut [],
    };
    (
        s.grid.as_deref_mut().expect("screen not initialised"),
        lines,
    )
}

/// Collected cells.
impl screen_write_ctx<'_> {
    /// Finish and store collected cells.
    pub fn collect_end(&mut self) {
        let mut ci = self.item;

        if ci.used == 0 {
            return;
        }
        self.item = screen_write_citem::default();

        let (cx, cy) = self.cursor();
        ci.x = cx;

        // A line that is not in the list is not stored.
        if self.lines_mut().get(cy as usize).is_none() {
            return;
        }

        // The input of a pane does not draw cells again that do not change. A wrapped run and a
        // screen with images are written in full.
        let mut check = self.has_pane() && self.flags & SCREEN_WRITE_INPUT != 0 && !ci.wrapped;

        #[cfg(feature = "images")]
        {
            check &= self.screen().images.as_deref().is_none_or(Vec::is_empty);
            if crate::image_::image_check_area(&mut self.screen_mut().images, cx, cy, ci.used, 1) {
                self.pane_redraw();
            }
        }

        // The line is looked up once, and the reference lives until the cursor moves: nothing in
        // between uses the list (the writes are made at the flush, not here).
        let pending = self.keep_pending();
        let clear = self.clear_type();
        let (gd, lines) = screen_write_grid_and_lines(self.screen_mut());
        let Some(cl) = lines.get_mut(cy as usize) else {
            return;
        };

        // A line that is drawn again in full takes the cells in the grid only.
        let redraw = cl.is_full_redraw(gd.sx);

        // Break up the tabs and wide characters that either end of the cells cuts, and clear
        // the parts of a wide character that are outside the cells.
        let end = cx + ci.used;
        for px in [cx, end] {
            if px >= gd.sx {
                continue;
            }
            let mut gc = grid_view_get_cell(gd, px, cy);
            if !gc.flags.intersects(grid_flag::PADDING) {
                continue;
            }
            let mut bx = px;
            while bx > 0 {
                bx -= 1;
                gc = grid_view_get_cell(gd, bx, cy);
                if !gc.flags.intersects(grid_flag::PADDING) {
                    break;
                }
            }
            let ex = bx + u32::from(gc.data.width);
            check = false;
            screen_write_clear_padding(gd, px, cy);
            if !gc.flags.intersects(grid_flag::TAB) {
                if bx < cx {
                    screen_write_insert_clears(cl, gd, cy, bx, cx - bx, clear);
                }
                if ex > end {
                    screen_write_insert_clears(cl, gd, cy, end, ex - end, clear);
                }
            }
        }

        // collect_add wrote `used` bytes at `x` in the data of the line (it has sx bytes).
        let mut changed = true;
        if let Some(bytes) = cl.data.get(ci.x as usize..(ci.x + ci.used) as usize) {
            // Only the changed part of the run goes into the list.
            match grid_view_set_cells(gd, cx, cy, &ci.gc, bytes, check) {
                Some(part) => {
                    ci.x += part.start as u32;
                    ci.used = part.len() as u32;
                }
                None => changed = false,
            }
        }
        if changed && !redraw {
            // The item goes in after the grid has its cells: it may take in the items next to
            // it.
            if pending {
                ci.type_ = screen_write_citem_type::Redraw;
            }
            cl.insert(ci);
            self.mark_lines(cy, cy + 1);
        }
        self.set_cursor(end as i32, -1);
    }

    /// Collect the printable ASCII at the start of `data` that fits before the next wrap or a
    /// cell that `collect_add` has to handle. Returns the number of bytes taken.
    pub fn collect_multiple(&mut self, gc: &grid_cell, data: &[u8]) -> usize {
        let (sx, _) = self.size();
        let s = self.screen();
        let (cx, cy, mode) = (s.cx, s.cy, s.mode);
        if gc.flags.intersects(grid_flag::TAB)
            || gc.attr.intersects(grid_attr::GRID_ATTR_CHARSET)
            || mode.intersects(mode_flag::MODE_INSERT)
            || s.sel.is_some()
            || cx >= sx
            || self.item.used >= sx - cx
        {
            return 0;
        }
        let mut available = sx - cx - self.item.used;
        if !mode.intersects(mode_flag::MODE_WRAP) {
            // The last column goes through `cell`.
            available -= 1;
        }
        let data = &data[..data.len().min(available as usize)];
        let n = data
            .iter()
            .position(|c| !(0x20..=0x7e).contains(c))
            .unwrap_or(data.len());
        let Some(run) = data.get(..n).filter(|run| !run.is_empty()) else {
            return 0;
        };

        if self.item.used == 0 {
            self.item.gc = *gc;
            utf8_set(&mut self.item.gc.data, run[0]);
        }
        let at = (cx + self.item.used) as usize;
        if let Some(cl) = self.lines_mut().get_mut(cy as usize) {
            cl.put_run(sx, at, run);
        }
        self.item.used += n as u32;
        n
    }

    /// Write cell data, collecting if necessary.
    pub fn collect_add(&mut self, gc: &grid_cell) {
        let (sx, _) = self.size();

        // Don't need to check that the attributes and whatnot are still the
        // same - input_parse will end the collection when anything that isn't
        // a plain character is encountered.
        //
        // Without wrapping, collect up to but not including the last column. Leave that cell to
        // `cell` so repeated writes overwrite it and the cursor remains at the right edge.

        let s = self.screen();
        if (gc.data.width != 1 || gc.data.size != 1 || gc.data.data[0] >= 0x7f)
            || gc.flags.intersects(grid_flag::TAB)
            || gc.attr.intersects(grid_attr::GRID_ATTR_CHARSET)
            || (!s.mode.intersects(mode_flag::MODE_WRAP)
                && s.cx.wrapping_add(self.item.used) >= sx.wrapping_sub(1))
            || s.mode.intersects(mode_flag::MODE_INSERT)
            || s.sel.is_some()
        {
            self.collect_end();
            self.collect_flush(0, "screen_write_collect_add");
            self.cell(gc);
            return;
        }

        // A screen of no columns wraps `sx - 1`, as the u_int of C does (the byte is not stored
        // then: the data of the line has no room for it).
        let last = sx.wrapping_sub(1);
        let (cx, _) = self.cursor();
        if cx > last || self.item.used > last.wrapping_sub(cx) {
            self.collect_end();
        }

        let (cx, _) = self.cursor();
        if cx > last {
            // log_debug!("%s: wrapped at %u,%u", __func__, cx, cy);
            self.item.wrapped = true;
            self.linefeed(true, 8);
            self.set_cursor(0, -1);
        }

        if self.item.used == 0 {
            self.item.gc = *gc;
        }
        let (cx, cy) = self.cursor();
        let at = (cx + self.item.used) as usize;
        if let Some(cl) = self.lines_mut().get_mut(cy as usize) {
            cl.put(sx, at, gc.data.data[0]);
        }
        self.item.used += 1;
    }
}

/// The writes of single cells.
impl screen_write_ctx<'_> {
    /// Write cell data.
    pub fn cell(&mut self, gc: &grid_cell) {
        // Ignore padding cells.
        if gc.flags.intersects(grid_flag::PADDING) {
            return;
        }

        // Get the previous cell to check for combining.
        if self.combine(gc) {
            return;
        }
        self.cell1(gc, 0);
    }

    /// Write a cell, replacing the `old_width` columns already written for its base.
    fn cell1(&mut self, gc: &grid_cell, old_width: u32) {
        let mut ttyctx = tty_ctx::default();

        let (sx, sy) = self.size();

        let width = gc.data.width as u32;
        // xx, not_wrap;
        let mut skip = true;
        let mut redraw = false;

        // If this character is wider than the screen, ignore it.
        if width > sx {
            return;
        }

        // Flush any existing scrolling.
        self.collect_flush(1, "screen_write_cell");

        // If this character doesn't fit, ignore it.
        let s = self.screen();
        let (cx, mode) = (s.cx, s.mode);
        if !mode.intersects(mode_flag::MODE_WRAP) && width > 1 && cx != sx && cx > sx - width {
            return;
        }

        // Do not insert again for columns already written on this line.
        let mut ins_width = width;
        if cx <= sx - width {
            ins_width = ins_width.saturating_sub(old_width);
        }

        // Check this will fit on the current line and wrap if not.
        let mut wrapped = false;
        if mode.intersects(mode_flag::MODE_WRAP) && cx > sx - width {
            // log_debug("%s: wrapped at %u,%u", __func__, cx, cy);
            self.linefeed(true, 8);
            self.set_cursor(0, -1);
            self.collect_flush(0, "screen_write_cell");
            wrapped = true;
        }

        // Sanity check cursor position.
        let (cx, cy) = self.cursor();
        if cx > sx - width || cy > sy - 1 {
            return;
        }

        // If in insert mode, make space for the new columns.
        if mode.intersects(mode_flag::MODE_INSERT) && ins_width != 0 {
            let gd = self.screen_mut().grid_mut();
            let px = cx + width - ins_width;
            redraw |= screen_write_clear_padding(gd, px, cy);
            redraw |= screen_write_clear_padding(gd, sx - ins_width, cy);
            grid_view_insert_cells(gd, px, cy, ins_width, 8);
            skip = false;
        }

        // Clear tabs and wide characters cut by either end of the write. The line is read once:
        // if nothing changes it below (skip stays true), these are still what the line holds at
        // the cursor.
        // A UTF-8 cell that the pane writes again is compared too, unless it is a part of a
        // combined character or wraps.
        let check_utf8 =
            old_width == 0 && !wrapped && self.has_pane() && self.flags & SCREEN_WRITE_INPUT != 0;
        let gd = self.screen_mut().grid_mut();
        let y = gd.hsize + cy;
        let (extended, cellsize, entry) = {
            let gl = grid_get_line(gd, y);
            (
                gl.flags.intersects(grid_line_flag::EXTENDED),
                gl.cellsize as u32,
                gl.cell_entry(cx).copied(),
            )
        };
        if extended {
            let start = screen_write_clear_padding(gd, cx, cy);
            let end = screen_write_clear_padding(gd, cx + width, cy);
            if start || end {
                redraw = true;
                skip = false;
            }
        }

        // If the new character is UTF-8 wide, fill in padding cells. Have
        // already ensured there is enough room.
        for xx in (cx + 1)..(cx + width) {
            // log_debug("%s: new padding at %u,%u", __func__, xx, cy);
            grid_view_set_padding(self.screen_mut().grid_mut(), xx, cy, gc.bg);
            skip = false;
        }

        // If no change, do not draw.
        if skip {
            if cx >= cellsize {
                skip = grid_cells_equal(gc, &GRID_DEFAULT_CELL);
            } else if let Some(gce) = entry
                && gce.flags().intersects(grid_flag::EXTENDED)
            {
                skip = check_utf8
                    && !gc
                        .flags
                        .intersects(grid_flag::TAB | grid_flag::PADDING | grid_flag::SELECTED)
                    && gc.data.width == 1
                    && (2..=3).contains(&gc.data.size)
                    && {
                        let gl = grid_get_line(self.screen_mut().grid_mut(), y);
                        cx < gl.cellused as u32 && gl.extd_matches(gce.offset(), gc)
                    };
            } else if let Some(gce) = entry
                && (gc.flags != gce.flags()
                    || gc.attr.bits() != gce.attr() as u16
                    || gc.fg != gce.fg() as i32
                    || gc.bg != gce.bg() as i32
                    || gc.data.width != 1
                    || gc.data.size != 1
                    || gce.data() != gc.data.data[0])
            {
                skip = false;
            }
        }

        // Update the selected flag and set the cell.
        let selected = screen_check_selection(self.screen(), cx, cy);
        if selected && !gc.flags.intersects(grid_flag::SELECTED) {
            let gc = grid_cell {
                flags: gc.flags | grid_flag::SELECTED,
                ..*gc
            };
            grid_view_set_cell(self.screen_mut().grid_mut(), cx, cy, &gc);
        } else if !selected && gc.flags.intersects(grid_flag::SELECTED) {
            let gc = grid_cell {
                flags: gc.flags & !grid_flag::SELECTED,
                ..*gc
            };
            grid_view_set_cell(self.screen_mut().grid_mut(), cx, cy, &gc);
        } else if !skip {
            grid_view_set_cell(self.screen_mut().grid_mut(), cx, cy, gc);
        }
        if selected {
            skip = false;
        }

        // Move the cursor. If not wrapping, stick at the last character and
        // replace it.
        let not_wrap = !(mode.intersects(mode_flag::MODE_WRAP)) as i32;
        if width as i32 <= sx as i32 - not_wrap
            && cx <= (sx as i32 - not_wrap - width as i32) as u32
        {
            self.set_cursor((cx + width) as i32, -1);
        } else {
            self.set_cursor(sx as i32 - not_wrap, -1);
        }

        // If not writing, done now.
        if skip {
            return;
        }
        let insert = mode.intersects(mode_flag::MODE_INSERT) && ins_width != 0;
        let draw = if insert {
            self.collect_flush(0, "screen_write_cell");
            self.should_draw_line(cy)
        } else if redraw {
            self.should_draw_line(cy)
        } else {
            self.should_draw_cells(cx, cy, width, 1)
        };
        if !draw {
            return;
        }

        // The command is for the column that was written, not for the cursor.
        self.initctx(&mut ttyctx, 0, 0);
        ttyctx.ocx = cx;
        if old_width != 0 {
            ttyctx.flags |= tty_ctx_flags::TTY_CTX_CELL_INVALIDATE;
        }

        // Create space for character in insert mode.
        if insert {
            if self.pane_is_obscured() {
                self.redraw_line(&mut ttyctx, cy);
                return;
            }
            ttyctx.ocx += width - ins_width;
            ttyctx.data = tty_ctx_data::N(ins_width);
            self.tty_send(tty_cmd_insertcharacter, &mut ttyctx);
            ttyctx.ocx -= width - ins_width;
        }

        // Do a full line redraw if needed.
        if redraw && self.has_pane() {
            self.redraw_line(&mut ttyctx, cy);
            return;
        }

        // Work out the cell attributes. (A selection that is hidden gives no cell and leaves the
        // copy as it is.)
        let mut tmp_gc = *gc;
        if selected {
            screen_select_cell(self.screen(), &mut tmp_gc, gc);
        }

        // If the cell is fully visible, it can be written entirely.
        let ranges = self.visible_ranges(cx, cy, width);
        let vis: u32 = ranges.iter().map(|&(_, n)| n).sum();
        if vis >= width {
            self.tty_send_cell(tty_cmd_cell, &mut ttyctx, &tmp_gc);
            return;
        }

        // Otherwise this is a wide character or tab partly obscured. Write spaces in the visible
        // regions.
        utf8_set(&mut tmp_gc.data, b' ');
        for &(cx, nx) in ranges.iter() {
            for n in 0..nx {
                ttyctx.ocx = cx + n;
                self.tty_send_cell(tty_cmd_cell, &mut ttyctx, &tmp_gc);
            }
        }
    }

    /// Combine a UTF-8 zero-width character onto the previous if necessary.
    ///
    /// Gives true if the character was used (or has to be ignored) and false if the caller writes
    /// it.
    fn combine(&mut self, gc: &grid_cell) -> bool {
        let ud = &gc.data;
        let (cx, cy) = self.cursor();

        let mut ttyctx = tty_ctx::default();

        let mut force_wide = false;
        let mut zero_width = false;

        // Ignore U+3164 HANGUL_FILLER entirely.
        if utf8_is_hangul_filler(ud) {
            return true;
        }

        // Is this character which makes no sense without being combined? If
        // this is true then flag it here and discard the character (return true)
        // if we cannot combine it.
        if utf8_is_zwj(ud) {
            zero_width = true;
        } else if utf8_is_vs(ud) {
            zero_width = true;
            if Self::global_number("variation-selector-always-wide") != 0 {
                force_wide = true;
            }
        } else if ud.width == 0 {
            zero_width = true;
        }

        // Cannot combine empty character or at left.
        if ud.size < 2 || cx == 0 {
            return zero_width;
        }
        // log_debug("%s: character %.*s at %u,%u (width %u)", __func__, (int)ud.size, ud.data, cx, cy, ud.width);

        // Find the cell to combine with.
        let mut n = 1;
        let mut last = grid_view_get_cell(self.screen().grid(), cx - n, cy);
        if cx != 1 && last.flags.intersects(grid_flag::PADDING) {
            n = 2;
            last = grid_view_get_cell(self.screen().grid(), cx - n, cy);
        }
        if n != last.data.width as u32 || last.flags.intersects(grid_flag::PADDING) {
            return zero_width;
        }

        // Check if we need to combine characters. This could be an Indic conjunct or spacing
        // mark, a Korean Hangul Jamo character, zero width (set above), a modifier character
        // (with an existing Unicode character) or a previous ZWJ.
        if let Some(width) = utf8_join(&last.data, ud) {
            if width > last.data.width {
                force_wide = true;
            }
        } else if !zero_width {
            match hanguljamo_check_state(&last.data, ud) {
                hanguljamo_state::HANGULJAMO_STATE_NOT_COMPOSABLE => return true,
                hanguljamo_state::HANGULJAMO_STATE_CHOSEONG => return false,
                hanguljamo_state::HANGULJAMO_STATE_COMPOSABLE => (),
                hanguljamo_state::HANGULJAMO_STATE_NOT_HANGULJAMO => {
                    if utf8_should_combine(ud, &last.data) {
                        force_wide = true;
                    } else if !utf8_has_zwj(&last.data) {
                        return false;
                    }
                }
            }
        }

        // Check if this combined character would be too long.
        if last.data.size + ud.size > UTF8_SIZE as u8 {
            return zero_width;
        }

        // Combining; flush any pending output.
        self.collect_flush(0, "screen_write_combine");

        // log_debug("%s: %.*s -> %.*s at %u,%u (offset %u, width %u)", __func__, (int)ud.size, ud.data, (int)last.data.size, last.data.data, cx - n, cy, n, last.data.width);

        // Append the data. (The sizes are checked above: they fit in the data.)
        let (at, add) = (last.data.size as usize, ud.size as usize);
        if let (Some(to), Some(from)) = (last.data.data.get_mut(at..at + add), ud.data.get(..add)) {
            to.copy_from_slice(from);
        }
        last.data.size += ud.size;

        // Force the width to 2 for modifiers and variation selector.
        if last.data.width == 1 && force_wide {
            let (sx, _) = self.size();
            let wrap = self.screen().mode.intersects(mode_flag::MODE_WRAP);
            if sx < 2 || (cx == sx && !wrap) {
                return true;
            }
            last.data.width = 2;

            // Clear the old character before moving to the next line.
            if cx == sx {
                let mut tmp_gc = last;
                utf8_set(&mut tmp_gc.data, b' ');
                self.set_cursor(cx as i32 - 1, cy as i32);
                self.cell1(&tmp_gc, 1);
            }

            // Write through the normal path.
            self.set_cursor(cx as i32 - 1, cy as i32);
            self.cell1(&last, 1);
            return true;
        }

        // Set the new cell.
        grid_view_set_cell(self.screen_mut().grid_mut(), cx - n, cy, &last);

        // Check if all of this character is visible. No character will be obscured in the middle,
        // only on left or right, but there could be an empty range in the visible ranges so we add
        // them all up. If part of it is obscured, it is not redrawn (the screen is changed).
        let vis: u32 = self
            .visible_ranges(cx - n, cy, n)
            .iter()
            .map(|&(_, width)| width)
            .sum();
        if vis < n {
            return true;
        }

        // Redraw the combined cell.
        self.set_cursor(cx as i32 - n as i32, cy as i32);
        self.initctx(&mut ttyctx, 0, 0);
        if self.should_draw_line(cy) {
            self.tty_send_cell(tty_cmd_cell, &mut ttyctx, &last);
        }
        self.set_cursor(cx as i32, cy as i32);

        true
    }
}

/// The selection, raw strings, images and the alternate screen.
impl screen_write_ctx<'_> {
    /// Set external clipboard: `clip` is the flags of the clipboards (a few bytes) and `data` is
    /// what to set.
    pub fn setselection(&mut self, clip: &[u8], data: &[u8]) {
        let mut ttyctx = tty_ctx::default();

        // The terminal code reads the flags as a C string, so they are a copy that ends in a NUL
        // (the last byte of the copy stays 0).
        let mut flags = [0u8; 16];
        for (to, from) in flags.iter_mut().zip(clip.iter().take(15)) {
            *to = *from;
        }

        self.initctx(&mut ttyctx, 0, 0);
        self.tty_send_bytes(
            tty_cmd_setselection,
            &mut ttyctx,
            None,
            data,
            Some(until_nul(&flags)),
        );
    }

    /// Write unmodified string.
    pub fn rawstring(&mut self, data: &[u8], allow_invisible_panes: bool) {
        let mut ttyctx = tty_ctx::default();

        self.flush();
        self.initctx(&mut ttyctx, 0, 0);
        if allow_invisible_panes {
            ttyctx.flags |= tty_ctx_flags::TTY_CTX_INVISIBLE_PANES;
        }

        self.tty_send_bytes(tty_cmd_rawstring, &mut ttyctx, None, data, None);
    }

    /// Write a SIXEL image.
    #[cfg(feature = "images")]
    pub(crate) fn sixelimage(&mut self, mut si: Box<sixel_image>, bg: u32) {
        use crate::image_::{image_scroll_up, image_store};
        use crate::image_sixel::{sixel_scale, sixel_size_in_cells};

        let mut ttyctx = tty_ctx::default();

        let sx: u32;
        let mut sy: u32;
        let (cx, cy) = self.cursor();
        let (screen_sx, screen_sy) = self.size();

        if screen_sy == 1 {
            return;
        }

        let (mut x, mut y) = sixel_size_in_cells(&si);
        if x > screen_sx || y > screen_sy - 1 {
            if x > screen_sx - cx {
                sx = screen_sx - cx;
            } else {
                sx = x;
            }
            if y > screen_sy - 1 {
                sy = screen_sy - 1;
            } else {
                sy = y;
            }
            // Bail out if the image cannot be scaled.
            let Some(new) = sixel_scale(&si, 0, 0, 0, y - sy, sx, sy, 1) else {
                return;
            };
            #[expect(unused_assignments)]
            {
                (x, y) = sixel_size_in_cells(&new);
            }
            si = new;
        }

        sy = screen_sy - cy;
        if sy <= y {
            let lines = y - sy + 1;
            if image_scroll_up(&mut self.screen_mut().images, lines) {
                self.pane_redraw();
            }
            for _ in 0..lines {
                grid_view_scroll_region_up(self.screen_mut().grid_mut(), 0, screen_sy - 1, bg);
                self.collect_scroll(bg);
            }
            if lines > cy {
                self.cursormove(-1, 0, 0);
            } else {
                self.cursormove(-1, cy as i32 - lines as i32, 0);
            }
        }
        // The image is not collected: what is batched goes before it.
        self.flush();

        log_debug!("before screen_write_initctx");
        self.initctx(&mut ttyctx, 0, 0);
        log_debug!("before image_store");
        let s = self.screen_mut();
        let (icx, icy) = (s.cx, s.cy);
        ttyctx.data = tty_ctx_data::Image(image_store(&mut s.images, icx, icy, si));

        log_debug!("before tty_write");
        self.tty_send(crate::tty_::tty_cmd_sixelimage, &mut ttyctx);
        self.update_batch();

        log_debug!("before screen_write_cursormove");
        self.cursormove(0, (cy + y) as i32, 0);
    }

    /// Turn alternate screen on.
    pub fn alternateon(&mut self, gc: &grid_cell, cursor: bool) {
        let mut ttyctx = tty_ctx::default();

        if !self.alternate_screen_allowed() {
            return;
        }

        self.flush();
        if !screen_alternate_on(self.screen_mut(), gc, cursor) {
            return;
        }
        self.pane_set_syncseen(self.screen().mode.intersects(mode_flag::MODE_SYNC));
        self.update_batch();
        self.pane_alternate_on();

        self.initctx(&mut ttyctx, 1, 0);
        self.tty_redraw(&ttyctx);
    }

    /// Turn alternate screen off.
    pub fn alternateoff(&mut self, gc: Option<&mut grid_cell>, cursor: bool) {
        let mut ttyctx = tty_ctx::default();

        if !self.alternate_screen_allowed() {
            return;
        }

        self.flush();
        if !screen_alternate_off(self.screen_mut(), gc, cursor) {
            return;
        }
        self.pane_set_syncseen(false);
        self.update_batch();
        self.pane_alternate_off();

        self.initctx(&mut ttyctx, 1, 0);
        self.tty_redraw(&ttyctx);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::options_::{OptionsOwner, options_read, options_set_default};

    /// A pane of 4 by 2 cells at (3, 1) in a window of 10 by 5 cells, both in the tables. The pane
    /// is the active pane of the window if `active` is set. The tables are per thread, and each
    /// test runs in its own thread.
    fn table_pane(id: u32, active: bool) -> PaneId {
        let wid = WindowId(id);
        let mut w = window::new(id, 10, 5, 0, 0, Some(options::new_root()));
        if active {
            w.active_id = Some(PaneId(id));
        }
        with_state(|st| st.windows.insert(wid, Box::new(w), 1));
        let mut p = window_pane::new(id, Some(wid), Some(options::new_root()), 4, 2);
        p.xoff = 3;
        p.yoff = 1;
        p.base = screen {
            grid: Some(grid_create(4, 2, 0)),
            ..Default::default()
        };
        with_state(|st| st.panes.insert(PaneId(id), Box::new(p), 1));
        PaneId(id)
    }

    #[test]
    fn a_context_for_a_pane_that_is_gone_is_none() {
        let id = PaneId(4400);
        assert!(screen_write_start_pane_id(id).is_none());
        assert!(screen_write_start_base_id(id).is_none());
        assert!(screen_write_start_input_id(id).is_none());
        assert!(screen_write_start_shown_id(id).is_none());
    }

    #[test]
    fn a_context_for_a_pane_reads_the_pane_by_its_id() {
        let id = table_pane(1, true);
        let mut ctx = screen_write_start_base_id(id).expect("the pane is in the table");
        let view = ctx.view_with(|v| (v.active, v.shown_base, v.needs_sync()));
        assert_eq!(view, Some((true, true, false)));

        let g = ctx.geometry().expect("the pane has a window");
        assert_eq!(
            (g.xoff, g.yoff, g.sx, g.sy, g.wsx, g.wsy, g.top),
            (3, 1, 4, 2, 10, 5, 0)
        );

        assert!(!ctx.pane_has_flags(window_pane_flags::PANE_REDRAW));
        ctx.pane_redraw();
        assert!(ctx.pane_has_flags(window_pane_flags::PANE_REDRAW));
        // The redraw is queued: a write is not collected for the terminals.
        assert!(!ctx.should_draw_lines(0, 1));
        ctx.stop();
    }

    #[test]
    fn the_view_of_a_pane_is_read_again_after_a_change_of_the_pane_through_the_table() {
        let id = table_pane(5, true);
        let ctx = screen_write_start_base_id(id).expect("the pane is in the table");
        // The first read is kept.
        assert!(!ctx.pane_has_flags(window_pane_flags::PANE_REDRAW));
        assert!(ctx.view_memo.borrow().is_some());
        // A change that the context did not make (the redraw of a client, a command): the next
        // read sees it.
        with_state(|st| {
            st.panes
                .with_mut_any(id, |p| p.flags |= window_pane_flags::PANE_REDRAW)
        });
        assert!(ctx.pane_has_flags(window_pane_flags::PANE_REDRAW));
        // The active pane of the window changes the same way.
        assert_eq!(ctx.view_with(|v| v.active), Some(true));
        with_state(|st| st.windows.with_mut_any(WindowId(5), |w| w.active_id = None));
        assert_eq!(ctx.view_with(|v| v.active), Some(false));
        assert_eq!(ctx.view_with(PaneView::needs_sync), Some(true));
    }

    #[test]
    fn a_pane_that_is_not_active_needs_synchronized_updates() {
        let id = table_pane(2, false);
        let ctx = screen_write_start_base_id(id).expect("the pane is in the table");
        assert_eq!(ctx.view_with(PaneView::needs_sync), Some(true));
        // A context for the screen only has no pane and no view.
        let mut s = screen {
            grid: Some(grid_create(4, 2, 0)),
            ..Default::default()
        };
        let ctx = screen_write_start_screen(&mut s, WriteTarget::None);
        assert!(ctx.view_with(|_| ()).is_none() && !ctx.has_pane());
    }

    #[test]
    fn the_visible_ranges_of_a_pane_are_the_same_for_the_top_pane_and_for_one_in_the_list() {
        let id = table_pane(6, true);
        let ctx = screen_write_start_base_id(id).expect("the pane is in the table");
        let parts = |cx, yy, nx| ctx.visible_ranges(cx, yy, nx).to_vec();
        // The pane (at 3, 1) is not the top pane of its window: nothing is in front of it.
        assert_eq!(parts(0, 0, 4), [(0, 4)]);
        // A line below the window and a range past its right edge (x 3 + 9 = 12 of 10).
        assert_eq!(parts(0, 4, 4), []);
        assert_eq!(parts(0, 0, 9), [(0, 7)]);
        assert_eq!(parts(7, 0, 1), []);

        // The same pane as the top pane (the first of the list in z order).
        with_state(|st| {
            st.windows.with_mut_any(WindowId(6), |w| {
                w.z_index.push(PaneItem { id });
            })
        });
        ctx.geometry.set(WriteGeometry::default());
        assert_eq!(parts(0, 0, 4), [(0, 4)]);
        assert_eq!(parts(0, 4, 4), []);
        assert_eq!(parts(0, 0, 9), [(0, 7)]);
        assert_eq!(parts(7, 0, 1), []);
    }

    #[test]
    fn the_end_of_the_sync_mode_draws_the_lines_that_changed_with_no_scope_open() {
        let id = table_pane(3, true);
        with_state(|st| {
            st.panes
                .with_mut_any(id, |p| p.base.mode |= mode_flag::MODE_SYNC)
        });
        let mut ctx = screen_write_start_base_id(id).expect("the pane is in the table");
        assert!(ctx.pane_in_sync());
        // The line is not drawn: a redraw of it is collected.
        assert!(!ctx.should_draw_lines(1, 1));
        let pending = || {
            with_state(|st| {
                st.panes.with_any(id, |p| {
                    let list = p.base.write_list.as_deref().expect("a list");
                    (list.start, list.end)
                })
            })
        };
        assert_eq!(pending(), Some((1, 2)));

        // The stop starts a context to draw the line: a scope of the table that is still open
        // would make that panic.
        screen_write_stop_sync_id(id);
        assert!(!ctx.pane_in_sync());
        assert_eq!(pending(), Some((0, 0)));
    }

    #[test]
    fn redraws_of_a_line_are_merged_and_cut_to_the_screen() {
        let mut list = screen_write_list::default();
        list.lines.resize_with(3, screen_write_cline::default);
        list.redraw(10, 2, 1, 3, 1);
        list.redraw(10, 5, 1, 20, 7);
        assert_eq!((list.start, list.end), (1, 3));
        let spans = |y: usize| -> Vec<(u32, u32)> {
            list.lines[y]
                .items
                .iter()
                .map(|ci| (ci.x, ci.used))
                .collect()
        };
        assert_eq!(spans(0), []);
        assert_eq!(spans(1), [(2, 8)]);
        assert_eq!(spans(2), [(5, 5)]);
    }

    #[test]
    fn tty_ctx_data_zeroed_is_no_count() {
        let ttyctx = tty_ctx::default();
        assert_eq!(ttyctx.data.n(), 0);
        assert!(matches!(ttyctx.target, TtyTarget::None));
        assert_eq!(tty_ctx_data::N(7).n(), 7);
        assert_eq!(tty_ctx_data::None.n(), 0);
    }

    #[test]
    fn tty_ctx_reset_is_a_new_tty_ctx() {
        let mut ttyctx = tty_ctx {
            target: TtyTarget::Pane(PaneId(77)),
            flags: tty_ctx_flags::TTY_CTX_PANE_OBSCURED,
            data: tty_ctx_data::N(5),
            ocx: 1,
            xoff: 2,
            sy: 3,
            bg: 4,
            wsy: 5,
            style_ctx: tty_style_ctx {
                defaults: GRID_DEFAULT_CELL,
                palette: Some(colour_palette_init()),
                dim: 1,
                hyperlinks: None,
            },
            ..tty_ctx::default()
        };
        ttyctx.reset();

        let new = tty_ctx::default();
        assert!(matches!(ttyctx.target, TtyTarget::None));
        assert!(ttyctx.flags.is_empty() && new.flags.is_empty());
        assert_eq!(ttyctx.data.n(), 0);
        assert_eq!(
            (ttyctx.ocx, ttyctx.xoff, ttyctx.sy, ttyctx.bg, ttyctx.wsy),
            (0, 0, 0, 0, 0)
        );
        assert!(ttyctx.style_ctx.palette.is_none());
        assert_eq!(ttyctx.style_ctx.dim, 0);
        assert_eq!(ttyctx.style_ctx.defaults.fg, new.style_ctx.defaults.fg);
        assert_eq!(ttyctx.style_ctx.defaults.bg, new.style_ctx.defaults.bg);
    }

    /// A one line screen (no options needed) with `text` in its cells.
    fn line_screen(sx: u32, text: &[u8]) -> screen {
        let mut s = screen {
            grid: Some(grid_create(sx, 1, 0)),
            ..Default::default()
        };
        for (x, ch) in text.iter().enumerate() {
            let mut gc: grid_cell = GRID_DEFAULT_CELL;
            utf8_set(&mut gc.data, *ch);
            grid_set_cell(s.grid_mut(), x as u32, 0, &gc);
        }
        s
    }

    /// The first byte of each of the `n` cells of the line of `s`. `s` has a grid with a line of
    /// `n` cells (the caller's contract).
    fn line_text(s: &screen, n: u32) -> Vec<u8> {
        (0..n)
            .map(|x| grid_get_cell(s.grid(), x, 0).data.data[0])
            .collect()
    }

    /// Copy `nx` cells of a line with `src` to a line with `dst`: what the target holds.
    fn fast_copy(src: &[u8], dst: &[u8], nx: u32) -> Vec<u8> {
        let s = line_screen(8, src);
        let mut d = line_screen(8, dst);
        let mut ctx = screen_write_start_screen(&mut d, WriteTarget::None);
        ctx.fast_copy(&s, 0, 0, nx, 1);
        ctx.stop();
        line_text(&d, 8)
    }

    #[test]
    fn fast_copy_clears_the_target_past_a_short_source() {
        // The source line has 3 cells and the target 6: the blank cells of the source
        // are copied over the old text.
        assert_eq!(fast_copy(b"abc", b"XXXXXX", 6), b"abc     ");
    }

    #[test]
    fn fast_copy_stops_at_the_width() {
        assert_eq!(fast_copy(b"abc", b"XXXXXX", 4), b"abc XX  ");
        assert_eq!(fast_copy(b"abc", b"XY", 6), b"abc     ");
    }

    #[test]
    fn a_preview_shows_the_top_left_or_the_area_around_the_cursor() {
        let mut src = line_screen(8, b"abcdefgh");
        let mut dst = line_screen(8, b"");
        screen_write_start_screen(&mut dst, WriteTarget::None).preview(&src, 4, 1);
        assert_eq!(line_text(&dst, 4), b"abcd");

        // The area starts a third of its width before the cursor.
        src.mode |= mode_flag::MODE_CURSOR;
        src.cx = 5;
        let mut dst = line_screen(8, b"");
        screen_write_start_screen(&mut dst, WriteTarget::None).preview(&src, 3, 1);
        assert_eq!(line_text(&dst, 3), b"efg");
        // The cell under the cursor is written again with the reverse attribute.
        let attr = grid_get_cell(dst.grid(), 1, 0).attr;
        assert!(attr.intersects(grid_attr::GRID_ATTR_REVERSE));
    }

    /// A cell with the byte `ch` as its text.
    fn byte_cell(ch: u8) -> grid_cell {
        let mut gc = GRID_DEFAULT_CELL;
        utf8_set(&mut gc.data, ch);
        gc
    }

    #[test]
    fn a_writer_writes_cells_and_copies_from_a_screen() {
        let mut s = line_screen(8, b"");
        let src = line_screen(8, b"xyz");
        {
            let mut w = ScreenWriter::start(&mut s);
            w.cell(&byte_cell(b'a'));
            w.cell(&byte_cell(b'b'));
            assert_eq!(w.screen().cx, 2);
            w.fast_copy(&src, 0, 0, 3, 1);
            assert_eq!(w.screen().cx, 2);
        }
        assert_eq!(line_text(&s, 6), b"abxyz ");
    }

    #[test]
    fn a_cell_is_single_for_one_printable_ascii_byte() {
        assert!(screen_write_cell_is_single(&GRID_DEFAULT_CELL));
        for ch in *b" a~" {
            assert!(screen_write_cell_is_single(&byte_cell(ch)), "{ch:#x}");
        }
        for ch in [0, b'\t', 0x1f, 0x7f] {
            assert!(!screen_write_cell_is_single(&byte_cell(ch)), "{ch:#x}");
        }
        // A byte above 0x7f is not a character of one byte of ASCII, but the test does
        // not look at it: only the size and the width are one.
        assert!(screen_write_cell_is_single(&byte_cell(0xc3)));
    }

    #[test]
    fn a_cell_is_not_single_with_another_size_or_width() {
        let mut gc = byte_cell(b'a');
        gc.data.width = 2;
        assert!(!screen_write_cell_is_single(&gc));
        gc.data.width = 0;
        assert!(!screen_write_cell_is_single(&gc));
        gc.data.width = 1;
        gc.data.size = 2;
        assert!(!screen_write_cell_is_single(&gc));
        gc.data.size = 0;
        assert!(!screen_write_cell_is_single(&gc));
    }

    #[test]
    fn a_cell_is_not_single_when_cleared_padding_or_a_tab() {
        for flag in [grid_flag::CLEARED, grid_flag::PADDING, grid_flag::TAB] {
            let mut gc = byte_cell(b'a');
            gc.flags = flag;
            assert!(!screen_write_cell_is_single(&gc), "{:#x}", flag.bits());
        }
        // The other flags do not matter.
        for flag in [
            grid_flag::FG256,
            grid_flag::BG256,
            grid_flag::EXTENDED,
            grid_flag::SELECTED,
            grid_flag::NOPALETTE,
        ] {
            let mut gc = byte_cell(b'a');
            gc.flags = flag;
            assert!(screen_write_cell_is_single(&gc), "{:#x}", flag.bits());
        }
    }

    #[test]
    fn the_cursor_up_stops_at_the_region_and_leaves_the_column_after_the_last() {
        // (cx, cy, ny, rupper, sx)
        assert_eq!(screen_write_cursorup_to(5, 10, 0, 3, 80), (5, 9));
        assert_eq!(screen_write_cursorup_to(5, 10, 100, 3, 80), (5, 3));
        // Above the region the cursor stops at the top of the screen.
        assert_eq!(screen_write_cursorup_to(5, 2, 5, 4, 80), (5, 0));
        assert_eq!(screen_write_cursorup_to(80, 5, 1, 0, 80), (79, 4));
    }

    #[test]
    fn the_cursor_down_stops_at_the_region_and_at_the_screen() {
        // (cx, cy, ny, rlower, sx, sy)
        let down = screen_write_cursordown_to;
        assert_eq!(down(5, 3, 0, 10, 80, 24), Some((5, 4)));
        assert_eq!(down(5, 3, 100, 10, 80, 24), Some((5, 10)));
        // Below the region the cursor stops at the bottom of the screen.
        assert_eq!(down(5, 12, 100, 10, 80, 24), Some((5, 23)));
        // At the end of the region it does not move, but after the last column it does.
        assert_eq!(down(5, 10, 3, 10, 80, 24), None);
        assert_eq!(down(80, 10, 3, 10, 80, 24), Some((79, 10)));
    }

    #[test]
    fn the_cursor_right_and_left_stop_at_the_edges() {
        assert_eq!(screen_write_cursorright_to(0, 0, 80), Some(1));
        assert_eq!(screen_write_cursorright_to(78, 5, 80), Some(79));
        assert_eq!(screen_write_cursorright_to(79, 1, 80), None);
        // After the last column the room wraps as in C: nx is not cut (the caller cuts the
        // column).
        assert_eq!(screen_write_cursorright_to(80, 3, 80), Some(83));

        assert_eq!(screen_write_cursorleft_to(5, 0), Some(4));
        assert_eq!(screen_write_cursorleft_to(3, 10), Some(0));
        assert_eq!(screen_write_cursorleft_to(0, 1), None);
    }

    #[test]
    fn a_cursor_move_is_cut_to_the_screen_and_in_origin_mode_to_the_region() {
        let to =
            |px, py, origin, region| screen_write_cursormove_to(px, py, origin, region, (80, 24));
        assert_eq!(to(3, 4, false, (0, 23)), (3, 4));
        assert_eq!(to(100, 100, false, (0, 23)), (79, 23));
        assert_eq!(to(-1, -1, false, (0, 23)), (-1, -1));
        // The row is counted from the top of the region, and cut to its bottom.
        assert_eq!(to(0, 2, true, (5, 10)), (0, 7));
        assert_eq!(to(0, 9, true, (5, 10)), (0, 10));
        assert_eq!(to(0, -1, true, (5, 10)), (0, -1));
    }

    #[test]
    fn a_scroll_region_is_cut_to_the_screen_and_has_two_lines() {
        assert_eq!(screen_write_scrollregion_to(0, 23, 24), Some((0, 23)));
        assert_eq!(screen_write_scrollregion_to(5, 100, 24), Some((5, 23)));
        assert_eq!(screen_write_scrollregion_to(5, 5, 24), None);
        assert_eq!(screen_write_scrollregion_to(30, 40, 24), None);
    }

    #[test]
    fn the_width_of_a_string_counts_its_cells() {
        crate::libc::set_utf8_locale();
        let width = |text: &[u8]| screen_write_text_width(text);
        assert_eq!(width(b"abc"), 3);
        // A tab takes one cell, other control bytes none.
        assert_eq!(width(b"a\tb"), 3);
        assert_eq!(width(b"a\x01\x1fb"), 2);
        assert_eq!(width("é".as_bytes()), 1);
        assert_eq!(width("漢字".as_bytes()), 4);
        // A byte that begins no character, and a bad continuation, take none.
        assert_eq!(width(b"a\xffb"), 2);
        assert_eq!(width(b"a\xc3(b"), 2);
        // A string that ends inside a character ends there.
        assert_eq!(width(b"ab\xe6\xbc"), 2);
        // A string ends at a NUL.
        assert_eq!(width(screen_write_c_str("ab\0cd")), 2);
        assert_eq!(screen_write_strlen_(format_args!("{}", "漢a")), 3);
    }

    #[test]
    fn a_utf8_character_is_read_with_the_position_after_it() {
        crate::libc::set_utf8_locale();
        assert!(matches!(
            screen_write_read_utf8("é!".as_bytes(), 0),
            (screen_write_utf8::Char(ud), 2) if ud.size == 2 && ud.width == 1
        ));
        assert!(matches!(
            screen_write_read_utf8(b"\x80", 0),
            (screen_write_utf8::Plain, 0)
        ));
        assert!(matches!(
            screen_write_read_utf8(b"\xc3(", 0),
            (screen_write_utf8::Invalid, 2)
        ));
        assert!(matches!(
            screen_write_read_utf8(b"a\xe6\xbc", 1),
            (screen_write_utf8::Cut, 2)
        ));
    }

    #[test]
    fn a_border_set_picks_the_character_set_and_the_character() {
        let mut gc = GRID_DEFAULT_CELL;
        screen_write_box_border_set(box_lines::BOX_LINES_SINGLE, cell_type::CELL_LR, &mut gc);
        assert!(gc.attr.intersects(grid_attr::GRID_ATTR_CHARSET));
        assert_eq!(gc.data.data[0], CELL_BORDERS[cell_type::CELL_LR as usize]);

        screen_write_box_border_set(box_lines::BOX_LINES_DOUBLE, cell_type::CELL_LR, &mut gc);
        assert!(!gc.attr.intersects(grid_attr::GRID_ATTR_CHARSET));
        assert_eq!(gc.data.data[..gc.data.size as usize], *"═".as_bytes());

        screen_write_box_border_set(box_lines::BOX_LINES_SIMPLE, cell_type::CELL_UD, &mut gc);
        assert_eq!(gc.data.data[0], SIMPLE_BORDERS[cell_type::CELL_UD as usize]);
        assert_eq!(gc.data.size, 1);

        // No border leaves the cell as it is.
        let before = gc.data.data;
        screen_write_box_border_set(box_lines::BOX_LINES_NONE, cell_type::CELL_LR, &mut gc);
        assert_eq!(gc.data.data, before);
    }

    /// The runs of a line as (x, used, text or clear, wrapped).
    fn runs(cl: &screen_write_cline) -> Vec<(u32, u32, bool, bool)> {
        let clear = screen_write_citem_type::Clear;
        cl.items
            .iter()
            .map(|ci| (ci.x, ci.used, ci.type_ == clear, ci.wrapped))
            .collect()
    }

    /// An item of a background of its own, so it is not merged with an item next to it.
    fn run(x: u32, used: u32, clear: bool, wrapped: bool) -> screen_write_citem {
        let mut gc = screen_write_citem::default().gc;
        gc.bg = x as i32;
        screen_write_citem {
            x,
            used,
            wrapped,
            bg: x,
            gc,
            type_: if clear {
                screen_write_citem_type::Clear
            } else {
                screen_write_citem_type::Text
            },
        }
    }

    #[test]
    fn an_item_inserted_in_a_line_cuts_or_removes_the_items_under_it() {
        let mut cl = screen_write_cline::default();
        cl.insert(run(0, 4, false, false));
        cl.insert(run(10, 5, false, false));
        // Before, after and in the middle of the others.
        cl.insert(run(5, 2, true, false));
        assert_eq!(
            runs(&cl),
            [
                (0, 4, false, false),
                (5, 2, true, false),
                (10, 5, false, false)
            ]
        );
        // Over the end of the first item and the start of the clear: the first is cut, the
        // clear is cut at its start.
        cl.insert(run(3, 3, true, false));
        assert_eq!(
            runs(&cl),
            [
                (0, 3, false, false),
                (3, 3, true, false),
                (6, 1, true, false),
                (10, 5, false, false)
            ]
        );
        // In the middle of an item: it is cut in two, and the part after does not wrap.
        cl.insert(run(11, 2, true, false));
        assert_eq!(
            runs(&cl)[3..],
            [
                (10, 1, false, false),
                (11, 2, true, false),
                (13, 2, false, false)
            ]
        );
        // Over all the items: they are removed.
        cl.insert(run(0, 20, true, false));
        assert_eq!(runs(&cl), [(0, 20, true, false)]);
    }

    #[test]
    fn an_item_that_replaces_the_item_that_starts_the_line_keeps_its_wrap() {
        let mut cl = screen_write_cline::default();
        cl.insert(run(0, 5, false, true));
        cl.insert(run(2, 2, false, false));
        // The wrapped item is cut, not removed: the new item is not wrapped.
        assert_eq!(
            runs(&cl),
            [
                (0, 2, false, true),
                (2, 2, false, false),
                (4, 1, false, false)
            ]
        );
        cl.insert(run(0, 5, false, false));
        assert_eq!(runs(&cl), [(0, 5, false, true)]);
        // A clear of no cells is not inserted.
        cl.insert_clear(1, 0, 8, screen_write_citem_type::Clear);
        assert_eq!(runs(&cl), [(0, 5, false, true)]);
    }

    #[test]
    fn the_data_of_a_line_is_made_at_the_first_byte() {
        let mut cl = screen_write_cline::default();
        assert!(cl.data.is_empty());
        cl.put(4, 2, b'x');
        assert_eq!(cl.data, [0, 0, b'x', 0]);
        // A byte past the end is not stored.
        cl.put(4, 4, b'y');
        assert_eq!(cl.data, [0, 0, b'x', 0]);
        // A line of no columns has no data.
        let mut cl = screen_write_cline::default();
        cl.put(0, 0, b'x');
        assert!(cl.data.is_empty());
    }

    /// What `format_draw` draws on a line of `sx` cells: the first byte of each cell.
    fn drawn(text: &[u8], sx: u32, available: u32) -> Vec<u8> {
        // `format_draw` makes screens, and a new screen reads the global server options. The
        // options are per thread, and each test runs in its own thread.
        if options_read(&[OptionsOwner::Server], |_| ()).is_none() {
            set_global_options(options::new_root());
            for oe in &OPTIONS_TABLE {
                if oe.scope & OPTIONS_TABLE_SERVER != 0 {
                    options_set_default(OptionsOwner::Server, oe);
                }
            }
        }
        let mut s = line_screen(sx, b"");
        // The context has no pane, so nothing is written to a terminal.
        let mut ctx = screen_write_start_screen(&mut s, WriteTarget::None);
        format_draw(&mut ctx, &GRID_DEFAULT_CELL, available, text, None, false);
        ctx.stop();
        line_text(&s, sx)
    }

    #[test]
    fn a_text_is_drawn_to_the_width_that_is_given() {
        assert_eq!(drawn(b"abc", 6, 6), b"abc   ");
        assert_eq!(drawn(b"abc", 6, 2), b"ab    ");
        assert_eq!(drawn(b"#[fg=red]ab#[default]c", 6, 6), b"abc   ");
        assert_eq!(drawn(b"a##b", 6, 6), b"a#b   ");
    }

    #[test]
    fn a_text_is_drawn_to_the_first_nul() {
        assert_eq!(drawn(b"ab\0cd", 6, 6), b"ab    ");
        assert_eq!(drawn(b"\0ab", 6, 6), b"      ");
    }
}
