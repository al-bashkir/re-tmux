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
//! One contract is for every `unsafe fn` here that takes a context `ctx` or a pane `wp`. The
//! unsafe blocks of these functions say "the contract of the module" for it.
//!
//! - `ctx` points to a context that `screen_write_start*` set up. (A context of zero bytes with
//!   `s` set is valid too: it has no pane and no write list, as the unit tests make it.)
//! - `ctx.s` points to a screen with a grid, and `ctx.wp` is null or points to a pane. None of
//!   them is freed during the call.
//! - The caller holds no reference to the context, the screen, its grid or the pane across the
//!   call: the call changes them, and `tty_write` and the callbacks reach the pane by a pointer.
//! - The other pointer arguments (a cell, a screen to copy from, a menu, a string) are valid for
//!   reads.
//!
//! Inside this file a reference to a screen, a grid or the write list lives for one statement or
//! one call. None is live across `tty_write`, a callback, or a call that can reach `wp.base` by a
//! pointer.
#![deny(clippy::undocumented_unsafe_blocks)]

use std::marker::PhantomData;

use crate::options_::options_get_number_;
use crate::*;

#[repr(i32)]
#[derive(Copy, Clone, Default, Eq, PartialEq)]
pub enum screen_write_citem_type {
    #[default]
    Text,
    Clear,
}

/// A run of collected cells (`Text`: `used` bytes at `x` in the data of the line, all with the
/// cell `gc`) or a run of cleared cells (`Clear`). An empty item is all zero.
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

    /// Make the data of the line: `sx` bytes of zero (once per line, so it stays out of `put`).
    #[cold]
    #[inline(never)]
    fn make_data(&mut self, sx: u32) {
        self.data = vec![0; sx as usize];
    }

    /// Trim the items for a new item at `x` with `used` cells: the items under the new item are
    /// removed or cut. Returns the position of the item that the new item goes before (none: at
    /// the end). `wrapped` is set if a removed item starts the line and wraps.
    fn trim(&mut self, x: u32, used: u32, wrapped: &mut bool) -> Option<usize> {
        let sx = x;
        let ex = x + used - 1;

        let mut i = 0;
        while let Some(ci) = self.items.get_mut(i) {
            let csx = ci.x;
            let cex = ci.x + ci.used - 1;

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
                    *wrapped = true;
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
        match self.trim(ci.x, ci.used, &mut ci.wrapped) {
            Some(before) => self.items.insert(before, ci),
            None => self.items.push(ci),
        }
    }

    /// Insert a clear for `nx` cells from `px` (nothing for no cells).
    fn insert_clear(&mut self, px: u32, nx: u32, bg: u32) {
        if nx != 0 {
            self.insert(screen_write_citem {
                x: px,
                used: nx,
                type_: screen_write_citem_type::Clear,
                bg,
                ..screen_write_citem::default()
            });
        }
    }
}

/// A `tty_ctx` of zero bytes: no pointer, no callback, no flag and no data (a count of 0).
fn screen_write_new_ttyctx() -> tty_ctx {
    // SAFETY: all zero bytes are a valid tty_ctx: the pointers are null, the callbacks are None,
    // the flags are empty, and the data is a count of 0 (a unit test pins it).
    unsafe { zeroed() }
}

/// The collected lines of the screen of the context (empty when the screen has no list).
///
/// # Safety
/// `ctx` and its screen are valid. The caller does not use the result across a call that can
/// reach the list of the screen (a write to the tty, a callback, a function of this file that
/// uses the list), and no other reference to the list is live.
unsafe fn screen_write_lines<'a>(ctx: *const screen_write_ctx) -> &'a mut [screen_write_cline] {
    // SAFETY: as the caller says. The lines are in the heap, so they stay where they are while
    // the screen keeps the list.
    match unsafe { (*(*ctx).s).write_list.as_deref_mut() } {
        Some(lines) => lines.as_mut_slice(),
        None => &mut [],
    }
}

/// The timer that delays the update of the offset of the clients after a cursor move (`arg` has
/// the ID of the window in the bits, see `id_bits`). A window that is gone does nothing.
extern "C-unwind" fn screen_write_offset_timer(_fd: i32, _events: i16, arg: *mut c_void) {
    let Some(w) = with_state(|st| st.windows.find(id_from_bits::<WindowId>(arg))) else {
        return;
    };
    // SAFETY: the entry is live, so the window is valid.
    unsafe { tty_update_window_offset(w.as_ptr()) };
}

/// Set cursor position.
unsafe fn screen_write_set_cursor(ctx: *mut screen_write_ctx, mut cx: i32, mut cy: i32) {
    // SAFETY: the contract of the module.
    unsafe {
        let wp = (*ctx).wp;
        let s = (*ctx).s;
        let tv: timeval = timeval {
            tv_usec: 10000,
            tv_sec: 0,
        };

        if cx != -1 && cx as u32 == (*s).cx && cy != -1 && cy as u32 == (*s).cy {
            return;
        }

        if cx != -1 {
            if cx as u32 > screen_size_x(s) {
                cx = screen_size_x(s) as i32 - 1;
            } // allow last column
            (*s).cx = cx as u32;
        }
        if cy != -1 {
            if cy as u32 > screen_size_y(s) - 1 {
                cy = screen_size_y(s) as i32 - 1;
            }
            (*s).cy = cy as u32;
        }

        if wp.is_null() {
            return;
        }
        let w = (*wp).window;

        if !(*w).offset_timer.initialized() {
            (*w).offset_timer
                .set(screen_write_offset_timer, id_bits(WindowId((*w).id)));
        }
        if !(*w).offset_timer.pending() {
            (*w).offset_timer.add(Some(&tv));
        }
    }
}

/// Do a full redraw.
unsafe fn screen_write_redraw_cb(ttyctx: *const tty_ctx) {
    // SAFETY: tty_write calls this with the tty_ctx that screen_write_initctx set up: its `arg` is
    // null or the pane of the context.
    unsafe {
        let wp: *mut window_pane = (*ttyctx).arg.cast();

        if !wp.is_null() {
            (*wp).flags |= window_pane_flags::PANE_REDRAW;
        }
    }
}

/// Update context for client.
unsafe fn screen_write_set_client_cb(ttyctx: *mut tty_ctx, c: *mut client) -> i32 {
    // SAFETY: tty_write calls this with the tty_ctx that screen_write_initctx set up (it set `arg`
    // to the pane of the context, which is not null when it set this callback) and with a client
    // that has a session.
    unsafe {
        let wp: *mut window_pane = (*ttyctx).arg.cast();

        if (*ttyctx)
            .flags
            .intersects(tty_ctx_flags::TTY_CTX_INVISIBLE_PANES)
        {
            if session_has((*c).session, (*wp).window) {
                return 1;
            }
            return 0;
        }

        if (*(*(*c).session).curw).window != (*wp).window {
            return 0;
        }
        if (*wp).layout_cell.is_none() {
            return 0;
        }

        if (*wp)
            .flags
            .intersects(window_pane_flags::PANE_REDRAW | window_pane_flags::PANE_DROP)
        {
            return -1;
        }
        if (*c).flags.intersects(client_flag::REDRAWWINDOW) {
            // Redraw is already deferred to redraw the window - redraw this
            // one also when that happens.
            // log_debug("%s: adding %%%u to deferred redraw", __func__, (*wp).id);
            (*wp).flags |= window_pane_flags::PANE_REDRAW | window_pane_flags::PANE_REDRAWSCROLLBAR;
            return -1;
        }

        if tty_window_offset(
            &raw mut (*c).tty,
            &raw mut (*ttyctx).wox,
            &raw mut (*ttyctx).woy,
            &raw mut (*ttyctx).wsx,
            &raw mut (*ttyctx).wsy,
        ) != 0
        {
            (*ttyctx).flags |= tty_ctx_flags::TTY_CTX_WINDOW_BIGGER;
        } else {
            (*ttyctx).flags &= !tty_ctx_flags::TTY_CTX_WINDOW_BIGGER;
        }

        // The sidebar takes columns of the terminal as the status lines take rows. The offset is
        // signed (a floating pane can be partly outside the window): the sum wraps.
        (*ttyctx).rxoff = (*wp).xoff as u32;
        (*ttyctx).xoff = ((*wp).xoff as u32).wrapping_add(sidebar_width(&*c));

        (*ttyctx).ryoff = (*wp).yoff as u32;
        (*ttyctx).yoff = (*wp).yoff as u32;

        if status_at_line(c) == 0 {
            (*ttyctx).yoff += status_line_size(c);
        }

        1
    }
}

/// Is there a floating window pane in front of this pane that overlaps it? The answer is kept in
/// the context: panes do not move while a context is in use.
unsafe fn screen_write_pane_is_obscured(ctx: *mut screen_write_ctx) -> bool {
    // SAFETY: the contract of the module. The pane has a window, and the panes of its window are
    // in the list of the window.
    unsafe {
        let base = (*ctx).wp;
        if base.is_null() {
            return false;
        }

        if (*ctx).flags & SCREEN_WRITE_CHECKED_IF_OBSCURED != 0 {
            return (*ctx).flags & SCREEN_WRITE_OBSCURED != 0;
        }
        (*ctx).flags |= SCREEN_WRITE_CHECKED_IF_OBSCURED;

        let (bxoff, byoff) = ((*base).xoff as i64, (*base).yoff as i64);
        let (bsx, bsy) = ((*base).sx as i64, (*base).sy as i64);

        // A pane that is not inside the window is cut off by the window.
        let w = (*base).window;
        if bxoff < 0 || byoff < 0 || bxoff + bsx > (*w).sx as i64 || byoff + bsy > (*w).sy as i64 {
            (*ctx).flags |= SCREEN_WRITE_OBSCURED;
            return true;
        }

        let mut wp = base;
        loop {
            wp = window_pane_z_prev(w, wp);
            if wp.is_null() {
                return false;
            }

            if window_pane_floating_overlaps(wp, base) {
                (*ctx).flags |= SCREEN_WRITE_OBSCURED;
                return true;
            }
        }
    }
}

/// Should we draw the lines `y` to `y + ny` to the TTY? Not when the pane is going to be redrawn
/// (or its output dropped): what is drawn now would be replaced. Not while the pane is in sync
/// mode either, but then the lines are marked dirty so that they are drawn when it stops.
unsafe fn screen_write_should_draw_lines(
    ctx: *mut screen_write_ctx,
    mut y: u32,
    mut ny: u32,
) -> bool {
    // SAFETY: the contract of the module. The dirty list of the pane has `sync_dirty_size` bytes
    // and is made again here when its size is not the height of the screen.
    unsafe {
        let wp = (*ctx).wp;
        let s = (*ctx).s;
        let sy = screen_size_y(s);

        if !wp.is_null()
            && (*wp)
                .flags
                .intersects(window_pane_flags::PANE_REDRAW | window_pane_flags::PANE_DROP)
        {
            return false;
        }
        if (*s).mode.intersects(mode_flag::MODE_SYNC) {
            if !wp.is_null() && y < sy && ny != 0 {
                ny = ny.min(sy - y);
                if (*wp).sync_dirty.is_null() || (*wp).sync_dirty_size != sy {
                    // A dirty list for a screen of another size is no use: redraw everything.
                    if !(*wp).sync_dirty.is_null() {
                        y = 0;
                        ny = sy;
                    }
                    free_((*wp).sync_dirty);
                    (*wp).sync_dirty = xcalloc_::<u8>(sy as usize).as_ptr();
                    (*wp).sync_dirty_size = sy;
                }
                // SAFETY: sync_dirty has sync_dirty_size == sy bytes and y + ny <= sy.
                std::slice::from_raw_parts_mut((*wp).sync_dirty.add(y as usize), ny as usize)
                    .fill(1);
            }
            return false;
        }
        true
    }
}

/// Should we draw this line to the TTY?
unsafe fn screen_write_should_draw_line(ctx: *mut screen_write_ctx, y: u32) -> bool {
    // SAFETY: the contract of the module.
    unsafe { screen_write_should_draw_lines(ctx, y, 1) }
}

/// The visible parts (not covered by a floating pane in front) of the `nx` cells of line `yy` of
/// the context pane from column `cx`: (first column in the pane, width) pairs, never empty. C
/// computes this with window positions in the callers; the sums are done here in 64 bits so a pane
/// partly outside the window cannot overflow.
unsafe fn screen_write_visible_ranges(
    ctx: *mut screen_write_ctx,
    cx: u32,
    yy: u32,
    nx: u32,
) -> Vec<(u32, u32)> {
    // SAFETY: the contract of the module. A pane has a window.
    unsafe {
        let wp = (*ctx).wp;
        if wp.is_null() {
            return vec![(cx, nx)];
        }

        // Cells left of the window, above it or below it cannot be seen.
        let (xoff, wx, wy) = (
            (*wp).xoff as i64,
            (*wp).xoff as i64 + cx as i64,
            (*wp).yoff as i64 + yy as i64,
        );
        let start = wx.max(0);
        if wy >= (*(*wp).window).sy as i64 {
            return Vec::new();
        }
        let (Ok(px), Ok(py), Ok(width)) = (
            u32::try_from(start),
            u32::try_from(wy),
            u32::try_from(wx + nx as i64 - start),
        ) else {
            return Vec::new();
        };

        window_visible_ranges(wp, px, py, width, None)
            .ranges
            .iter()
            .filter(|ri| ri.nx != 0)
            .map(|ri| ((ri.px as i64 - xoff) as u32, ri.nx))
            .collect()
    }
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

/// Redraw all visible cells on a line. A range of more than one cell, or a cell that is not plain
/// ASCII (a tab, a wide character), is drawn as a line.
unsafe fn screen_write_redraw_line(ctx: *mut screen_write_ctx, ttyctx: *mut tty_ctx, yy: u32) {
    // SAFETY: the contract of the module. `ttyctx` is a tty_ctx that `screen_write_initctx` set
    // up for `ctx`. `ngc` and `gc` are locals: the pointers that are put in `ttyctx.cell` are used
    // only by the tty_write that follows.
    unsafe {
        let s = (*ctx).s;
        let sx = screen_size_x(s);
        // The selected cell is written to it before it is read.
        let mut ngc = GRID_DEFAULT_CELL;

        for (cx, nx) in screen_write_visible_ranges(ctx, 0, yy, sx) {
            if cx >= sx {
                continue;
            }
            let n = nx.min(sx - cx);
            if n == 0 {
                continue;
            }
            (*ttyctx).ocx = cx;
            (*ttyctx).ocy = yy;
            (*ttyctx).data = tty_ctx_data::N(n);

            if n != 1 {
                tty_write(tty_cmd_redrawline, ttyctx);
                continue;
            }

            let gc = grid_view_get_cell(&*screen_grid(s), cx, yy);
            if !screen_write_cell_is_single(&gc) {
                tty_write(tty_cmd_redrawline, ttyctx);
                continue;
            }
            // C ignores that there may be no selection (ngc is not set then).
            if gc.flags.intersects(grid_flag::SELECTED) && screen_select_cell(&*s, &mut ngc, &gc) {
                (*ttyctx).cell = &raw const ngc;
            } else {
                (*ttyctx).cell = &raw const gc;
            }
            tty_write(tty_cmd_cell, ttyctx);
        }
    }
}

/// Redraw the lines that changed while the pane was in sync mode.
unsafe fn screen_write_flush_dirty(wp: *mut window_pane) {
    // SAFETY: `wp` is a valid pane (the callers are the sync timer of the pane and its end of
    // sync). The context is made here from zero bytes, as the module allows, and started with the
    // base screen of the pane.
    unsafe {
        if (*wp).sync_dirty.is_null() {
            return;
        }

        let s = &raw mut (*wp).base;
        let mut ctx: screen_write_ctx = zeroed();
        let mut ttyctx = screen_write_new_ttyctx();
        let mut lines = 0;

        screen_write_start_pane(&raw mut ctx, wp, s);
        screen_write_initctx(&raw mut ctx, &raw mut ttyctx, 1, 1);

        // SAFETY: sync_dirty has sync_dirty_size bytes.
        let dirty = std::slice::from_raw_parts((*wp).sync_dirty, (*wp).sync_dirty_size as usize);
        for y in 0..screen_size_y(s) {
            if dirty.get(y as usize) == Some(&1) {
                screen_write_redraw_line(&raw mut ctx, &raw mut ttyctx, y);
                lines += 1;
            }
        }
        log_debug!(
            "screen_write_flush_dirty: %{} had {lines} dirty lines",
            (*wp).id
        );

        screen_write_stop(&raw mut ctx);
        screen_write_clear_dirty(wp);
    }
}

/// Clear any dirty lines.
pub unsafe fn screen_write_clear_dirty(wp: *mut window_pane) {
    // SAFETY: `wp` is null or a valid pane, and its dirty list is null or one that
    // `screen_write_should_draw_lines` made with xcalloc.
    unsafe {
        if !wp.is_null() && !(*wp).sync_dirty.is_null() {
            free_((*wp).sync_dirty);
            (*wp).sync_dirty = null_mut();
            (*wp).sync_dirty_size = 0;
        }
    }
}

/// Redraw all visible cells in a pane.
unsafe fn screen_write_redraw_pane(ctx: *mut screen_write_ctx, ttyctx: *mut tty_ctx) {
    // SAFETY: the contract of the module, and `ttyctx` is set up for `ctx`.
    unsafe {
        for yy in 0..screen_size_y((*ctx).s) {
            screen_write_redraw_line(ctx, ttyctx, yy);
        }
    }
}

/// Set up context for TTY command.
unsafe fn screen_write_initctx(
    ctx: *mut screen_write_ctx,
    ttyctx: *mut tty_ctx,
    is_sync: i32,
    check_obscured: i32,
) {
    // SAFETY: the contract of the module. `ttyctx` is valid for writes (the callers pass a local).
    // The callback of the context gets `ctx` and `ttyctx`, and no reference to either is live.
    unsafe {
        let s = (*ctx).s;

        memset0(ttyctx);

        (*ttyctx).s = s;
        (*ttyctx).sx = screen_size_x(s);
        (*ttyctx).sy = screen_size_y(s);

        (*ttyctx).ocx = (*s).cx;
        (*ttyctx).ocy = (*s).cy;
        (*ttyctx).orlower = (*s).rlower;
        (*ttyctx).orupper = (*s).rupper;

        if check_obscured != 0 && screen_write_pane_is_obscured(ctx) {
            (*ttyctx).flags |= tty_ctx_flags::TTY_CTX_PANE_OBSCURED;
        }

        memcpy__(&raw mut (*ttyctx).defaults, &raw const GRID_DEFAULT_CELL);
        (*ttyctx).style_ctx.defaults = &raw const (*ttyctx).defaults;
        (*ttyctx).style_ctx.hyperlinks = (*(*ctx).s).hyperlinks;

        if let Some(init_ctx_cb) = (*ctx).init_ctx_cb {
            init_ctx_cb(ctx, ttyctx);
            let palette = (*ttyctx).style_ctx.palette;
            if !palette.is_null() {
                if (*ttyctx).defaults.fg == 8 {
                    (*ttyctx).defaults.fg = (*palette).fg;
                }
                if (*ttyctx).defaults.bg == 8 {
                    (*ttyctx).defaults.bg = (*palette).bg;
                }
            }
        } else {
            (*ttyctx).redraw_cb = Some(screen_write_redraw_cb);
            if !(*ctx).wp.is_null() {
                tty_default_colours(
                    &raw mut (*ttyctx).defaults,
                    (*ctx).wp,
                    &raw mut (*ttyctx).style_ctx.dim,
                );
                (*ttyctx).style_ctx.palette = &raw mut (*(*ctx).wp).palette;
                (*ttyctx).set_client_cb = Some(screen_write_set_client_cb);
                (*ttyctx).arg = (*ctx).wp.cast();
            }
        }

        if (*ctx).flags & SCREEN_WRITE_SYNC == 0 {
            // For the active pane showing its base screen or for an
            // overlay (no pane), only use synchronized updates if
            // requested (commands that move the cursor); for other panes
            // or a pane in a mode, always use it, since the cursor will
            // have to move.
            if !(*ctx).wp.is_null()
                && ((*ctx).wp != (*(*(*ctx).wp).window).active
                    || (*(*ctx).wp).screen != &raw mut (*(*ctx).wp).base)
            {
                (*ttyctx).flags |= tty_ctx_flags::TTY_CTX_SYNC;
            } else {
                if (*ctx).wp.is_null() {
                    (*ttyctx).flags |= tty_ctx_flags::TTY_CTX_OVERLAY_SYNC;
                }
                if is_sync != 0 {
                    (*ttyctx).flags |= tty_ctx_flags::TTY_CTX_SYNC;
                }
            }
            tty_write(tty_cmd_syncstart, ttyctx);
            (*ctx).flags |= SCREEN_WRITE_SYNC;
        }
    }
}

/// Make write list.
pub fn screen_write_make_list(s: &mut screen) {
    let lines = (0..s.grid().sy)
        .map(|_| screen_write_cline::default())
        .collect();
    s.write_list = Some(Box::new(lines));
}

/// Set up for writing.
unsafe fn screen_write_init(ctx: *mut screen_write_ctx, s: *mut screen) {
    // SAFETY: `ctx` is valid for writes (it is set to zero bytes, a valid context) and `s` points
    // to a screen with a grid (the callers' contract). No other reference to `s` is live.
    unsafe {
        memset0(ctx);

        (*ctx).s = s;

        if (*s).write_list.is_none() {
            screen_write_make_list(&mut *s);
        }

        (*ctx).scrolled = 0;
        (*ctx).bg = 8;
    }
}

/// Initialize writing with a pane.
pub unsafe fn screen_write_start_pane(
    ctx: *mut screen_write_ctx,
    wp: *mut window_pane,
    mut s: *mut screen,
) {
    // SAFETY: `ctx` is valid for writes, `wp` is a valid pane, and `s` is null (then the screen of
    // the pane is used) or a screen with a grid.
    unsafe {
        if s.is_null() {
            s = (*wp).screen;
        }
        screen_write_init(ctx, s);
        (*ctx).wp = wp;

        if log_get_level() != 0 {
            // log_debug("%s: size %ux%u, pane %%%u (at %u,%u)", __func__, screen_size_x((*ctx).s), screen_size_y((*ctx).s), (*wp).id, (*wp).xoff, (*wp).yoff);
        }
    }
}

/// Initialize writing with a callback.
pub unsafe fn screen_write_start_callback(
    ctx: *mut screen_write_ctx,
    s: *mut screen,
    cb: screen_write_init_ctx_cb,
    arg: *mut c_void,
) {
    // SAFETY: `ctx` is valid for writes and `s` is a screen with a grid. `arg` is only kept for
    // the callback.
    unsafe {
        screen_write_init(ctx, s);

        (*ctx).init_ctx_cb = cb;
        (*ctx).arg = arg;

        if log_get_level() != 0 {
            // log_debug("%s: size %ux%u, with callback", __func__, screen_size_x((*ctx).s), screen_size_y((*ctx).s));
        }
    }
}

/// Initialize writing.
pub unsafe fn screen_write_start(ctx: *mut screen_write_ctx, s: *mut screen) {
    // SAFETY: `ctx` is valid for writes and `s` is a screen with a grid.
    unsafe {
        screen_write_init(ctx, s);

        if log_get_level() != 0 {
            // log_debug("%s: size %ux%u, no pane", __func__, screen_size_x((*ctx).s), screen_size_y((*ctx).s));
        }
    }
}

/// Finish writing.
pub unsafe fn screen_write_stop(ctx: *mut screen_write_ctx) {
    // SAFETY: the contract of the module.
    unsafe {
        screen_write_collect_end(ctx);
        screen_write_collect_flush(ctx, 0, "screen_write_stop");
    }
}

/// Set the external clipboard of the terminals that show a pane with `buf` (nothing happens if the
/// pane is gone). The context is the one of the pane, so the write goes to its terminals.
pub fn screen_write_pane_setselection(wp: PaneId, buf: &[u8]) {
    let wp = pane_ptr_any(wp);
    if wp.is_null() {
        return;
    }
    // SAFETY: all zero bytes are a valid context. `wp` is a pane of the table, so it is valid and
    // so is its screen. `buf` is valid for reads until the call ends, and `screen_write_setselection`
    // only reads it (it keeps the pointer for the `tty_write` of that call).
    unsafe {
        let mut ctx: screen_write_ctx = zeroed();
        screen_write_start_pane(&raw mut ctx, wp, null_mut());
        screen_write_setselection(
            &raw mut ctx,
            c!(""),
            buf.as_ptr().cast_mut(),
            buf.len() as u32,
        );
        screen_write_stop(&raw mut ctx);
    }
}

/// Move the cursor of a pane to a place of its screen and of its terminals (nothing happens if the
/// pane is gone). The context is the one of the pane, so the write goes to its terminals.
pub fn screen_write_pane_cursormove(wp: PaneId, x: i32, y: i32) {
    let wp = pane_ptr_any(wp);
    if wp.is_null() {
        return;
    }
    // SAFETY: all zero bytes are a valid context. `wp` is a pane of the table, so it is valid and
    // so is its screen.
    unsafe {
        let mut ctx: screen_write_ctx = zeroed();
        screen_write_start_pane(&raw mut ctx, wp, null_mut());
        screen_write_cursormove(&raw mut ctx, x, y, 0);
        screen_write_stop(&raw mut ctx);
    }
}

/// A writer for a screen that is not the screen of a pane: the context has no pane and no
/// callback, and the writer holds the screen for its whole life (the borrow). The writer stops
/// the context when it is dropped.
///
/// Such a context never reaches a terminal or another object: a write that goes to the terminals
/// goes through `tty_write`, and that does nothing when the `tty_ctx` has no `set_client_cb`.
/// `screen_write_initctx` sets that callback only from the callback of the context or from its
/// pane, and the writer has neither. The functions that the writer calls (`screen_write_start`,
/// `screen_write_cell`, `screen_write_clearendofline`, `screen_write_clearscreen`,
/// `screen_write_cursormove`, `screen_write_putc`, `screen_write_vnputs_`,
/// `screen_write_fast_copy`, `screen_write_preview` and `screen_write_stop`, with
/// `screen_write_init`, `screen_write_combine`, `screen_write_linefeed`, `screen_write_carriagereturn`,
/// `screen_write_set_cursor`, `screen_write_initctx`, `screen_write_should_draw_lines`,
/// `screen_write_visible_ranges`, `screen_write_collect_add`, `_insert`, `_insert_clear`,
/// `_clear`, `_end`, `_scroll`, `_flush`, `_flush_scrolled` and `_flush_line`) read or change the
/// pane only behind a check that `ctx.wp` is not null. `format_draw` and `prompt_draw_to` write to
/// the context with these functions and with `screen_write_clearcharacter`, which has the same
/// checks. `screen_write_box`, `screen_write_hline` and `screen_write_vline` write to it with
/// `screen_write_cell`, `screen_write_putc`, `screen_write_set_cursor`, `screen_write_cursormove`
/// and `format_draw`. They change the screen and its grid, write list, hyperlinks and images. They read the
/// global option `variation-selector-always-wide` and write to the log.
pub struct ScreenWriter<'a> {
    ctx: screen_write_ctx,
    screen: PhantomData<&'a mut screen>,
}

impl<'a> ScreenWriter<'a> {
    /// Start writing to a screen. This panics if the screen has no grid (it is not initialised).
    pub fn start(s: &'a mut screen) -> Self {
        // The panic is the one of `screen::grid`: every screen of the callers comes from
        // `screen_init`.
        s.grid();
        // SAFETY: all zero bytes are a valid context (`screen_write_init` sets it to zero bytes
        // too).
        let mut ctx: screen_write_ctx = unsafe { zeroed() };
        // SAFETY: `ctx` is valid for writes, and `s` is a screen with a grid (checked above) that
        // the writer keeps borrowed until it is dropped, so nothing else changes or frees it.
        unsafe { screen_write_start(&raw mut ctx, s) };
        Self {
            ctx,
            screen: PhantomData,
        }
    }

    /// The screen that the writer writes to.
    pub fn screen(&self) -> &screen {
        // SAFETY: `ctx.s` is the screen that the writer borrows for `'a` (set by `start`).
        unsafe { &*self.ctx.s }
    }

    /// Write a cell at the cursor.
    #[inline]
    pub fn cell(&mut self, gc: &grid_cell) {
        // SAFETY: the context is one that `start` made: its screen has a grid, and it has no pane
        // (see the type).
        unsafe { screen_write_cell(&raw mut self.ctx, gc) };
    }

    /// Clear from the cursor to the end of the line.
    #[inline]
    pub fn clearendofline(&mut self, bg: u32) {
        // SAFETY: as for `cell`.
        unsafe { screen_write_clearendofline(&raw mut self.ctx, bg) };
    }

    /// Clear the whole screen with a background colour.
    #[inline]
    pub fn clearscreen(&mut self, bg: u32) {
        // SAFETY: as for `cell`.
        unsafe { screen_write_clearscreen(&raw mut self.ctx, bg) };
    }

    /// Move the cursor to a column and a line of the screen.
    #[inline]
    pub fn cursormove(&mut self, px: i32, py: i32) {
        // SAFETY: as for `cell`.
        unsafe { screen_write_cursormove(&raw mut self.ctx, px, py, 0) };
    }

    /// Write one byte at the cursor with a cell.
    #[inline]
    pub fn putc(&mut self, gc: &grid_cell, ch: u8) {
        // SAFETY: as for `cell`.
        unsafe { screen_write_putc(&raw mut self.ctx, gc, ch) };
    }

    /// Write a string at the cursor with a cell, as `screen_write_puts` does.
    pub fn puts(&mut self, gc: &grid_cell, text: &str) {
        // SAFETY: as for `cell`.
        unsafe {
            screen_write_puts!(&raw mut self.ctx, gc, "{}", text);
        }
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
        // SAFETY: as for `cell`. `format_draw` writes to the context only, and keeps no pointer.
        unsafe {
            format_draw(
                &raw mut self.ctx,
                base,
                available,
                text,
                null_mut(),
                default_colours,
            );
        }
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
        // SAFETY: as for `cell`.
        unsafe { screen_write_clearcharacter(&raw mut self.ctx, nx, bg) };
    }

    /// Draw a box of `nx` by `ny` cells with the cursor at its corner, as `screen_write_box` does.
    pub fn draw_box(
        &mut self,
        nx: u32,
        ny: u32,
        lines: box_lines,
        gc: &grid_cell,
        title: Option<&str>,
    ) {
        // SAFETY: as for `cell`. `screen_write_box` writes cells and sets the cursor, and draws the
        // title with `format_draw`.
        unsafe { screen_write_box(&raw mut self.ctx, nx, ny, lines, gc, title) };
    }

    /// Draw a horizontal line of `nx` cells to the right of the cursor, as `screen_write_hline`
    /// does.
    pub fn hline(&mut self, nx: u32, left: i32, right: i32, lines: box_lines, gc: &grid_cell) {
        // SAFETY: as for `draw_box`.
        unsafe { screen_write_hline(&raw mut self.ctx, nx, left, right, lines, gc) };
    }

    /// Draw a vertical line of `ny` cells below the cursor, as `screen_write_vline` does.
    pub fn vline(&mut self, ny: u32, top: i32, bottom: i32, gc: &grid_cell) {
        // SAFETY: as for `draw_box`.
        unsafe { screen_write_vline(&raw mut self.ctx, ny, top, bottom, gc) };
    }

    /// Write bytes at the cursor with a cell, and stop after `max` cells (`-1` for no limit), as
    /// `screen_write_nputs` does with a C string.
    pub fn nputs(&mut self, max: isize, gc: &grid_cell, text: &[u8]) {
        // SAFETY: as for `cell`.
        unsafe {
            screen_write_nputs!(&raw mut self.ctx, max, gc, "{}", _b(text));
        }
    }

    /// The mode flags of the screen, to change (the cursor is shown or hidden with them).
    pub fn mode_mut(&mut self) -> &mut mode_flag {
        // SAFETY: `ctx.s` is the screen that the writer borrows (set by `start`), and `&mut self`
        // means that no other reference of it is live. The flags are plain bits that the context
        // reads when it writes.
        unsafe { &mut (*self.ctx.s).mode }
    }

    /// Copy `nx` by `ny` cells from `src` at (`px`, `py`) to the cursor. `src` is only read.
    #[inline]
    pub fn fast_copy(&mut self, src: &mut screen, px: u32, py: u32, nx: u32, ny: u32) {
        src.grid();
        // SAFETY: as for `cell`. `src` has a grid (checked above), and it is not the screen of
        // the writer (the writer borrows that one).
        unsafe { screen_write_fast_copy(&raw mut self.ctx, src, px, py, nx, ny) };
    }

    /// Copy a preview of `src`, `nx` by `ny` cells, to the cursor (the area around the cursor of
    /// `src` if it shows one, else the top left). `src` is only read.
    #[inline]
    pub fn preview(&mut self, src: &mut screen, nx: u32, ny: u32) {
        src.grid();
        // SAFETY: as for `fast_copy`.
        unsafe { screen_write_preview(&raw mut self.ctx, src, nx, ny) };
    }
}

impl Drop for ScreenWriter<'_> {
    fn drop(&mut self) {
        // SAFETY: as for `cell`.
        unsafe { screen_write_stop(&raw mut self.ctx) };
    }
}

impl PromptCanvas for ScreenWriter<'_> {
    fn cursor_x(&self) -> u32 {
        self.screen().cx
    }

    fn set_default_cursor(&mut self, cstyle: screen_cursor_style, mode: mode_flag, ccolour: i32) {
        // SAFETY: `ctx.s` is the screen that the writer borrows (set by `start`), and nothing else
        // uses it during the writes.
        unsafe {
            let s = self.ctx.s;
            (*s).default_cstyle = cstyle;
            (*s).default_mode = mode;
            (*s).default_ccolour = ccolour;
        }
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

/// A started context that a caller holds as a pointer, as the place where a prompt draws (adapter
/// for `prompt_draw_id`). The context can have a pane or a callback: a write goes where it went
/// before.
struct PromptCtx(*mut screen_write_ctx);

impl PromptCanvas for PromptCtx {
    fn cursor_x(&self) -> u32 {
        // SAFETY: `prompt_draw_id` makes the value from a started context with a valid screen
        // (its contract), and the value does not live longer than the call.
        unsafe { (*(*self.0).s).cx }
    }

    fn set_default_cursor(&mut self, cstyle: screen_cursor_style, mode: mode_flag, ccolour: i32) {
        // SAFETY: as for `cursor_x`.
        unsafe {
            let s = (*self.0).s;
            (*s).default_cstyle = cstyle;
            (*s).default_mode = mode;
            (*s).default_ccolour = ccolour;
        }
    }

    fn cursormove(&mut self, px: i32, py: i32) {
        // SAFETY: as for `cursor_x`.
        unsafe { screen_write_cursormove(self.0, px, py, 0) };
    }

    fn clearcharacter(&mut self, nx: u32, bg: u32) {
        // SAFETY: as for `cursor_x`.
        unsafe { screen_write_clearcharacter(self.0, nx, bg) };
    }

    fn cell(&mut self, gc: &grid_cell) {
        // SAFETY: as for `cursor_x`.
        unsafe { screen_write_cell(self.0, gc) };
    }

    fn draw_format(&mut self, base: &grid_cell, available: u32, text: &[u8], default_colours: i32) {
        // SAFETY: as for `cursor_x`.
        unsafe { format_draw(self.0, base, available, text, null_mut(), default_colours) };
    }
}

/// Draw prompt (adapter for the callers that hold a context pointer; `ScreenWriter::prompt` is
/// the form for the others).
///
/// # Safety
/// `pd` has a context that was started, with a valid screen, and a valid cursor. Nothing else uses
/// them during the call.
pub unsafe fn prompt_draw_id(id: PromptId, pd: &mut prompt_draw_data) {
    // SAFETY: as the caller says.
    let cursor_x = unsafe { &mut *pd.cursor_x };
    prompt_draw_to(
        id,
        &mut PromptCtx(pd.ctx),
        cursor_x,
        pd.area_x,
        pd.area_width,
        pd.prompt_line,
    );
}

/// Draw the prompt that a host keeps as a pointer (adapter for the host that gets the pointer of
/// the prompt, `ScreenWriter::prompt` for the ones that have the ID).
///
/// # Safety
/// `pr` points to an open prompt. `pd` has a context that was started, with a valid screen, and a
/// valid cursor. Nothing else uses them during the call.
pub unsafe fn prompt_draw(pr: *mut prompt, pd: &mut prompt_draw_data) {
    // SAFETY: as the caller says.
    unsafe { prompt_draw_id((*pr).id(), pd) }
}

/// Reset screen state.
pub unsafe fn screen_write_reset(ctx: *mut screen_write_ctx) {
    // SAFETY: the contract of the module.
    unsafe {
        let s = (*ctx).s;

        screen_reset_tabs(&mut *s);
        screen_write_scrollregion(ctx, 0, screen_size_y(s) - 1);

        (*s).mode = mode_flag::MODE_CURSOR | mode_flag::MODE_WRAP;

        if options_get_number_(GLOBAL_OPTIONS, "extended-keys") == 2 {
            (*s).mode = ((*s).mode & !EXTENDED_KEY_MODES) | mode_flag::MODE_KEYS_EXTENDED;
        }

        screen_write_clearscreen(ctx, 8);
        screen_write_set_cursor(ctx, 0, 0);
    }
}

/// Write character.
pub unsafe fn screen_write_putc(ctx: *mut screen_write_ctx, gcp: *const grid_cell, ch: u8) {
    // SAFETY: the contract of the module (`gcp` is valid for reads).
    unsafe {
        let mut gc = *gcp;

        utf8_set(&mut gc.data, ch);
        screen_write_cell(ctx, &gc);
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
                (screen_write_utf8::Char(ud), next) => {
                    size += ud.width as usize;
                    i = next;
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
        crate::screen_write::screen_write_vnputs_($ctx, $maxlen, $gcp, format_args!($fmt $(, $args)*))
    };
}
pub(crate) use screen_write_vnputs;

pub(crate) unsafe fn screen_write_vnputs_(
    ctx: *mut screen_write_ctx,
    maxlen: isize,
    gcp: *const grid_cell,
    args: std::fmt::Arguments,
) {
    // SAFETY: the contract of the module (`gcp` is valid for reads).
    unsafe {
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
                    (screen_write_utf8::Char(ud), next) => {
                        i = next;
                        gc.data = ud;
                        if maxlen > 0 && size + gc.data.width as usize > maxlen as usize {
                            while size < maxlen as usize {
                                screen_write_putc(ctx, &gc, b' ');
                                size += 1;
                            }
                            break;
                        }
                        size += gc.data.width as usize;
                        screen_write_cell(ctx, &gc);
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
                screen_write_linefeed(ctx, false, 8);
                screen_write_carriagereturn(ctx);
            } else if ch == b'\t' || (ch > 0x1f && ch < 0x7f) {
                size += 1;
                screen_write_putc(ctx, &gc, ch);
            }
            i += 1;
        }
    }
}

/// Copy from another screen but without the selection stuff. Assumes the target
/// region is already big enough.
pub unsafe fn screen_write_fast_copy(
    ctx: *mut screen_write_ctx,
    src: *mut screen,
    px: u32,
    py: u32,
    nx: u32,
    ny: u32,
) {
    // SAFETY: the contract of the module. `src` is a screen with a grid. A reference to its grid
    // lives for one expression, so it is no matter if `src` is the screen of the context.
    unsafe {
        let s = (*ctx).s;
        let mut ttyctx = screen_write_new_ttyctx();
        let gd = screen_grid(src);
        let mut gc: grid_cell;
        let cx = (*s).cx;
        let cy = (*s).cy;

        if nx == 0 || ny == 0 {
            return;
        }

        for yy in py..(py + ny) {
            if yy >= (*gd).hsize + (*gd).sy {
                break;
            }
            (*s).cx = cx;
            screen_write_initctx(ctx, &raw mut ttyctx, 0, 0);
            // The cells are copied to the cx column on, and only the visible ones are written. C
            // takes the ranges from the source column and stops the line at the first cell that
            // is not visible, which leaves the rest of the line out of the screen.
            let visible = screen_write_visible_ranges(ctx, cx, (*s).cy, nx);
            for xx in px..(px + nx) {
                if xx >= grid_get_line(&mut *gd, yy).cellsize as u32
                    && (*s).cx >= grid_get_line(&mut *screen_grid(s), (*s).cy).cellsize as u32
                {
                    break;
                }
                gc = grid_get_cell(&*gd, xx, yy);
                if xx + gc.data.width as u32 > px + nx {
                    break;
                }
                grid_view_set_cell(&mut *screen_grid(s), (*s).cx, (*s).cy, &gc);
                if visible
                    .iter()
                    .any(|&(c, n)| (*s).cx >= c && (*s).cx - c < n)
                {
                    ttyctx.cell = &gc;
                    ttyctx.flags &=
                        tty_ctx_flags::TTY_CTX_OVERLAY_SYNC | tty_ctx_flags::TTY_CTX_SYNC;
                    tty_write(tty_cmd_cell, &raw mut ttyctx);
                }
                ttyctx.ocx += 1;
                (*s).cx += 1;
            }
            (*s).cy += 1;
        }

        (*s).cx = cx;
        (*s).cy = cy;
    }
}

/// Select character set for drawing border lines.
fn screen_write_box_border_set(lines: box_lines, cell_type: cell_type, gc: &mut grid_cell) {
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

/// Draw a horizontal line on screen.
pub unsafe fn screen_write_hline(
    ctx: *mut screen_write_ctx,
    nx: u32,
    left: i32,
    right: i32,
    lines: box_lines,
    border_gc: *const grid_cell,
) {
    // SAFETY: the contract of the module (`border_gc` is null or valid for reads).
    unsafe {
        let s: *mut screen = (*ctx).s;
        // u_int cx, cy, i;

        let cx = (*s).cx;
        let cy = (*s).cy;

        let mut gc = if border_gc.is_null() {
            GRID_DEFAULT_CELL
        } else {
            *border_gc
        };
        gc.attr |= grid_attr::GRID_ATTR_CHARSET;

        if left != 0 {
            screen_write_box_border_set(lines, cell_type::CELL_URD, &mut gc);
        } else {
            screen_write_box_border_set(lines, cell_type::CELL_LR, &mut gc);
        }
        screen_write_cell(ctx, &gc);

        screen_write_box_border_set(lines, cell_type::CELL_LR, &mut gc);
        for _ in 1..(nx - 1) {
            screen_write_cell(ctx, &raw mut gc);
        }

        if right != 0 {
            screen_write_box_border_set(lines, cell_type::CELL_ULD, &mut gc);
        } else {
            screen_write_box_border_set(lines, cell_type::CELL_LR, &mut gc);
        }
        screen_write_cell(ctx, &raw const gc);

        screen_write_set_cursor(ctx, cx as i32, cy as i32);
    }
}

/// Draw a vertical line on screen.
pub unsafe fn screen_write_vline(
    ctx: *mut screen_write_ctx,
    ny: u32,
    top: i32,
    bottom: i32,
    gcp: *const grid_cell,
) {
    // SAFETY: the contract of the module (`gcp` is null or valid for reads).
    unsafe {
        let s = (*ctx).s;

        let cx = (*s).cx;
        let cy = (*s).cy;

        let mut gc = if gcp.is_null() {
            GRID_DEFAULT_CELL
        } else {
            *gcp
        };
        gc.attr |= grid_attr::GRID_ATTR_CHARSET;

        screen_write_putc(ctx, &raw const gc, if top != 0 { b'w' } else { b'x' });

        for i in 1..(ny - 1) {
            screen_write_set_cursor(ctx, cx as i32, (cy + i) as i32);
            screen_write_putc(ctx, &raw const gc, b'x');
        }
        screen_write_set_cursor(ctx, cx as i32, (cy + ny - 1) as i32);
        screen_write_putc(ctx, &raw const gc, if bottom != 0 { b'v' } else { b'x' });

        screen_write_set_cursor(ctx, cx as i32, cy as i32);
    }
}

/// Draw a box on screen.
pub unsafe fn screen_write_box(
    ctx: *mut screen_write_ctx,
    nx: u32,
    ny: u32,
    lines: box_lines,
    gcp: *const grid_cell,
    title: Option<&str>,
) {
    // SAFETY: the contract of the module (`gcp` is null or valid for reads).
    unsafe {
        let s = (*ctx).s;

        let cx = (*s).cx;
        let cy = (*s).cy;

        let mut gc = if gcp.is_null() {
            GRID_DEFAULT_CELL
        } else {
            *gcp
        };

        gc.attr |= grid_attr::GRID_ATTR_CHARSET;
        gc.flags |= grid_flag::NOPALETTE;

        // Draw top border
        screen_write_box_border_set(lines, cell_type::CELL_RD, &mut gc);
        screen_write_cell(ctx, &raw const gc);
        screen_write_box_border_set(lines, cell_type::CELL_LR, &mut gc);
        for _ in 1..(nx - 1) {
            screen_write_cell(ctx, &raw const gc);
        }
        screen_write_box_border_set(lines, cell_type::CELL_LD, &mut gc);
        screen_write_cell(ctx, &raw const gc);

        // Draw bottom border
        screen_write_set_cursor(ctx, cx as i32, (cy + ny - 1) as i32);
        screen_write_box_border_set(lines, cell_type::CELL_RU, &mut gc);
        screen_write_cell(ctx, &gc);
        screen_write_box_border_set(lines, cell_type::CELL_LR, &mut gc);
        for _ in 1..(nx - 1) {
            screen_write_cell(ctx, &raw const gc);
        }
        screen_write_box_border_set(lines, cell_type::CELL_LU, &mut gc);
        screen_write_cell(ctx, &raw const gc);

        // Draw sides
        screen_write_box_border_set(lines, cell_type::CELL_UD, &mut gc);
        for i in 1..(ny - 1) {
            // left side
            screen_write_set_cursor(ctx, cx as i32, (cy + i) as i32);
            screen_write_cell(ctx, &raw const gc);
            // right side
            screen_write_set_cursor(ctx, (cx + nx - 1) as i32, (cy + i) as i32);
            screen_write_cell(ctx, &raw const gc);
        }

        if let Some(title) = title {
            gc.attr &= !grid_attr::GRID_ATTR_CHARSET;
            screen_write_cursormove(ctx, (cx + 2) as i32, cy as i32, 0);
            // C `u_int`: for a box of less than 4 columns the width wraps to a huge one, and the
            // whole title is drawn (the screen cuts it at its edge).
            format_draw(
                ctx,
                &raw const gc,
                nx.wrapping_sub(4),
                title.as_bytes(),
                null_mut(),
                0,
            );
        }

        screen_write_set_cursor(ctx, cx as i32, cy as i32);
    }
}

/// Write a preview version of a window. Assumes target area is big enough and already cleared.
pub unsafe fn screen_write_preview(ctx: *mut screen_write_ctx, src: *mut screen, nx: u32, ny: u32) {
    // SAFETY: the contract of the module. `src` is a screen with a grid (a pane screen is read
    // here, so only a pointer is kept: its grid is not borrowed across the copy).
    unsafe {
        let s = (*ctx).s;

        let cx = (*s).cx;
        let cy = (*s).cy;

        // If the cursor is on, pick the area around the cursor, otherwise use
        // the top left.
        let mut px: u32;
        let mut py: u32;
        if (*src).mode.intersects(mode_flag::MODE_CURSOR) {
            px = (*src).cx;
            if px < nx / 3 {
                px = 0;
            } else {
                px -= nx / 3;
            }
            if px + nx > screen_size_x(src) {
                if nx > screen_size_x(src) {
                    px = 0;
                } else {
                    px = screen_size_x(src) - nx;
                }
            }
            py = (*src).cy;
            if py < ny / 3 {
                py = 0;
            } else {
                py -= ny / 3;
            }
            if py + ny > screen_size_y(src) {
                if ny > screen_size_y(src) {
                    py = 0;
                } else {
                    py = screen_size_y(src) - ny;
                }
            }
        } else {
            px = 0;
            py = 0;
        }

        screen_write_fast_copy(ctx, src, px, (*screen_grid(src)).hsize + py, nx, ny);

        if (*src).mode.intersects(mode_flag::MODE_CURSOR) {
            let mut gc = grid_view_get_cell(&*screen_grid(src), (*src).cx, (*src).cy);
            gc.attr |= grid_attr::GRID_ATTR_REVERSE;
            screen_write_set_cursor(
                ctx,
                cx as i32 + ((*src).cx - px) as i32,
                cy as i32 + ((*src).cy - py) as i32,
            );
            screen_write_cell(ctx, &raw const gc);
        }
    }
}

/// Set a mode.
pub unsafe fn screen_write_mode_set(ctx: *mut screen_write_ctx, mode: mode_flag) {
    // SAFETY: the contract of the module.
    unsafe {
        let s = (*ctx).s;

        (*s).mode |= mode;

        if log_get_level() != 0 {
            // log_debug("%s: %s", __func__, screen_mode_to_string(mode));
        }
    }
}

/// Clear a mode.
pub unsafe fn screen_write_mode_clear(ctx: *mut screen_write_ctx, mode: mode_flag) {
    // SAFETY: the contract of the module.
    unsafe {
        let s = (*ctx).s;

        (*s).mode &= !mode;

        if log_get_level() != 0 {
            // log_debug("%s: %s", __func__, screen_mode_to_string(mode));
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

            if wp.base.mode.intersects(mode_flag::MODE_SYNC) {
                wp.base.mode &= !mode_flag::MODE_SYNC;
                return Some(NonNull::from(wp));
            }
            None
        })
    })
    .flatten();
    if let Some(wp) = flush {
        // SAFETY: the table gave the pointer of a pane that it holds, and the scope is over.
        unsafe { screen_write_flush_dirty(wp.as_ptr()) };
    }
}

/// Start sync mode.
pub unsafe fn screen_write_start_sync(wp: *mut window_pane) {
    // SAFETY: `wp` is null or a valid pane. The timer is the field of the pane, and it is removed
    // when the pane is freed.
    unsafe {
        let tv = timeval {
            tv_sec: 1,
            tv_usec: 0,
        };

        if wp.is_null() {
            return;
        }

        (*wp).base.mode |= mode_flag::MODE_SYNC;
        if !(*wp).sync_timer.initialized() {
            (*wp)
                .sync_timer
                .set(screen_write_sync_callback, id_bits(PaneId((*wp).id)));
        }
        (*wp).sync_timer.add(Some(&tv));

        log_debug!("screen_write_start_sync: %{} started sync mode", (*wp).id);
    }
}

/// Stop sync mode.
pub unsafe fn screen_write_stop_sync(wp: *mut window_pane) {
    // SAFETY: `wp` is null or a valid pane.
    unsafe {
        if wp.is_null() || !(*wp).base.mode.intersects(mode_flag::MODE_SYNC) {
            return;
        }

        (*wp).sync_timer.del();
        (*wp).base.mode &= !mode_flag::MODE_SYNC;

        screen_write_flush_dirty(wp);

        log_debug!("screen_write_stop_sync: %{} stopped sync mode", (*wp).id);
    }
}

/// Flush pending output before clearing sync mode (C b2de803871, taken early: without it the
/// cells that arrive in the same read as the end of the update are drawn outside of it).
pub unsafe fn screen_write_end_sync(ctx: *mut screen_write_ctx) {
    // SAFETY: the contract of the module.
    unsafe {
        let wp = (*ctx).wp;

        if wp.is_null() {
            return;
        }
        if (*wp).base.mode.intersects(mode_flag::MODE_SYNC) {
            screen_write_collect_flush(ctx, 0, "screen_write_end_sync");
        }
        screen_write_stop_sync(wp);
    }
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

/// Cursor up by ny.
pub unsafe fn screen_write_cursorup(ctx: *mut screen_write_ctx, ny: u32) {
    // SAFETY: the contract of the module.
    unsafe {
        let s = (*ctx).s;
        let (cx, cy) =
            screen_write_cursorup_to((*s).cx, (*s).cy, ny, (*s).rupper, screen_size_x(s));

        screen_write_set_cursor(ctx, cx as i32, cy as i32);
    }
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

/// Cursor down by ny.
pub unsafe fn screen_write_cursordown(ctx: *mut screen_write_ctx, ny: u32) {
    // SAFETY: the contract of the module.
    unsafe {
        let s: *mut screen = (*ctx).s;
        let to = screen_write_cursordown_to(
            (*s).cx,
            (*s).cy,
            ny,
            (*s).rlower,
            screen_size_x(s),
            screen_size_y(s),
        );

        if let Some((cx, cy)) = to {
            screen_write_set_cursor(ctx, cx as i32, cy as i32);
        }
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

/// Cursor right by nx.
pub unsafe fn screen_write_cursorright(ctx: *mut screen_write_ctx, nx: u32) {
    // SAFETY: the contract of the module.
    unsafe {
        let s = (*ctx).s;

        if let Some(cx) = screen_write_cursorright_to((*s).cx, nx, screen_size_x(s)) {
            screen_write_set_cursor(ctx, cx as i32, (*s).cy as i32);
        }
    }
}

/// Where the cursor in column `cx` goes for cursor left by `nx` (0 is 1): not before column 0.
/// None: it does not move.
fn screen_write_cursorleft_to(cx: u32, nx: u32) -> Option<u32> {
    let nx = nx.max(1).min(cx);

    if nx == 0 { None } else { Some(cx - nx) }
}

/// Cursor left by nx.
pub unsafe fn screen_write_cursorleft(ctx: *mut screen_write_ctx, nx: u32) {
    // SAFETY: the contract of the module.
    unsafe {
        let s = (*ctx).s;

        if let Some(cx) = screen_write_cursorleft_to((*s).cx, nx) {
            screen_write_set_cursor(ctx, cx as i32, (*s).cy as i32);
        }
    }
}

/// Backspace; cursor left unless at start of wrapped line when can move up.
pub unsafe fn screen_write_backspace(ctx: *mut screen_write_ctx) {
    // SAFETY: the contract of the module.
    unsafe {
        let s = (*ctx).s;
        let mut cx = (*s).cx;
        let mut cy = (*s).cy;

        if cx == 0 {
            if cy == 0 {
                return;
            }
            let y = (*screen_grid(s)).hsize + cy - 1;
            let gl = grid_get_line(&mut *screen_grid(s), y);
            if gl.flags.intersects(grid_line_flag::WRAPPED) {
                cy -= 1;
                cx = screen_size_x(s) - 1;
            }
        } else {
            cx -= 1;
        }

        screen_write_set_cursor(ctx, cx as i32, cy as i32);
    }
}

/// VT100 alignment test.
pub unsafe fn screen_write_alignmenttest(ctx: *mut screen_write_ctx) {
    // SAFETY: the contract of the module.
    unsafe {
        let s = (*ctx).s;
        let mut ttyctx = screen_write_new_ttyctx();
        let mut gc = GRID_DEFAULT_CELL;
        utf8_set(&mut gc.data, b'E');

        #[cfg(feature = "sixel")]
        {
            if crate::image_::image_free_all(&mut (*s).images) && !(*ctx).wp.is_null() {
                (*(*ctx).wp).flags |= window_pane_flags::PANE_REDRAW;
            }
        }

        for yy in 0..screen_size_y(s) {
            for xx in 0..screen_size_x(s) {
                grid_view_set_cell(&mut *screen_grid(s), xx, yy, &gc);
            }
        }

        screen_write_set_cursor(ctx, 0, 0);

        (*s).rupper = 0;
        (*s).rlower = screen_size_y(s) - 1;

        screen_write_collect_clear(ctx, 0, screen_size_y(s) - 1);

        screen_write_initctx(ctx, &raw mut ttyctx, 1, 1);

        if !screen_write_should_draw_lines(ctx, 0, screen_size_y(s)) {
            return;
        }
        if !ttyctx
            .flags
            .intersects(tty_ctx_flags::TTY_CTX_PANE_OBSCURED)
        {
            tty_write(tty_cmd_alignmenttest, &raw mut ttyctx);
            return;
        }

        screen_write_redraw_pane(ctx, &raw mut ttyctx);
    }
}

/// Insert nx characters.
pub unsafe fn screen_write_insertcharacter(ctx: *mut screen_write_ctx, mut nx: u32, bg: u32) {
    // SAFETY: the contract of the module.
    unsafe {
        let s = (*ctx).s;
        let mut ttyctx = screen_write_new_ttyctx();

        if nx == 0 {
            nx = 1;
        }

        if nx > screen_size_x(s) - (*s).cx {
            nx = screen_size_x(s) - (*s).cx;
        }
        if nx == 0 {
            return;
        }

        if (*s).cx > screen_size_x(s) - 1 {
            return;
        }

        #[cfg(feature = "sixel")]
        {
            if crate::image_::image_check_line(&mut (*s).images, (*s).cy, 1) && !(*ctx).wp.is_null()
            {
                (*(*ctx).wp).flags |= window_pane_flags::PANE_REDRAW;
            }
        }

        screen_write_initctx(ctx, &raw mut ttyctx, 0, 1);
        ttyctx.bg = bg;

        grid_view_insert_cells(&mut *screen_grid(s), (*s).cx, (*s).cy, nx, bg);

        screen_write_collect_flush(ctx, 0, "screen_write_insertcharacter");
        ttyctx.data = tty_ctx_data::N(nx);

        if !screen_write_should_draw_line(ctx, (*s).cy) {
            return;
        }
        if !ttyctx
            .flags
            .intersects(tty_ctx_flags::TTY_CTX_PANE_OBSCURED)
        {
            tty_write(tty_cmd_insertcharacter, &raw mut ttyctx);
            return;
        }

        screen_write_redraw_line(ctx, &raw mut ttyctx, (*s).cy);
    }
}

/// Delete nx characters.
pub unsafe fn screen_write_deletecharacter(ctx: *mut screen_write_ctx, mut nx: u32, bg: u32) {
    // SAFETY: the contract of the module.
    unsafe {
        let s = (*ctx).s;
        let mut ttyctx = screen_write_new_ttyctx();

        if nx == 0 {
            nx = 1;
        }

        if nx > screen_size_x(s) - (*s).cx {
            nx = screen_size_x(s) - (*s).cx;
        }
        if nx == 0 {
            return;
        }

        if (*s).cx > screen_size_x(s) - 1 {
            return;
        }

        #[cfg(feature = "sixel")]
        {
            if crate::image_::image_check_line(&mut (*s).images, (*s).cy, 1) && !(*ctx).wp.is_null()
            {
                (*(*ctx).wp).flags |= window_pane_flags::PANE_REDRAW;
            }
        }

        screen_write_initctx(ctx, &raw mut ttyctx, 0, 1);
        ttyctx.bg = bg;

        grid_view_delete_cells(&mut *screen_grid(s), (*s).cx, (*s).cy, nx, bg);

        screen_write_collect_flush(ctx, 0, "screen_write_deletecharacter");
        ttyctx.data = tty_ctx_data::N(nx);

        if !screen_write_should_draw_line(ctx, (*s).cy) {
            return;
        }
        if !ttyctx
            .flags
            .intersects(tty_ctx_flags::TTY_CTX_PANE_OBSCURED)
        {
            tty_write(tty_cmd_deletecharacter, &raw mut ttyctx);
            return;
        }

        screen_write_redraw_line(ctx, &raw mut ttyctx, (*s).cy);
    }
}

/// Clear nx characters.
pub unsafe fn screen_write_clearcharacter(ctx: *mut screen_write_ctx, mut nx: u32, bg: u32) {
    // SAFETY: the contract of the module.
    unsafe {
        let s = (*ctx).s;
        let mut ttyctx = screen_write_new_ttyctx();

        if nx == 0 {
            nx = 1;
        }

        if nx > screen_size_x(s) - (*s).cx {
            nx = screen_size_x(s) - (*s).cx;
        }
        if nx == 0 {
            return;
        }

        if (*s).cx > screen_size_x(s) - 1 {
            return;
        }

        #[cfg(feature = "sixel")]
        {
            if crate::image_::image_check_line(&mut (*s).images, (*s).cy, 1) && !(*ctx).wp.is_null()
            {
                (*(*ctx).wp).flags |= window_pane_flags::PANE_REDRAW;
            }
        }

        screen_write_initctx(ctx, &raw mut ttyctx, 0, 1);
        ttyctx.bg = bg;

        grid_view_clear(&mut *screen_grid(s), (*s).cx, (*s).cy, nx, 1, bg);

        screen_write_collect_flush(ctx, 0, "screen_write_clearcharacter");
        ttyctx.data = tty_ctx_data::N(nx);

        if !screen_write_should_draw_line(ctx, (*s).cy) {
            return;
        }
        if !ttyctx
            .flags
            .intersects(tty_ctx_flags::TTY_CTX_PANE_OBSCURED)
        {
            tty_write(tty_cmd_clearcharacter, &raw mut ttyctx);
            return;
        }

        screen_write_redraw_line(ctx, &raw mut ttyctx, (*s).cy);
    }
}

/// Insert ny lines.
pub unsafe fn screen_write_insertline(ctx: *mut screen_write_ctx, mut ny: u32, bg: u32) {
    // SAFETY: the contract of the module.
    unsafe {
        let s = (*ctx).s;
        let gd = screen_grid(s);
        let mut ttyctx = screen_write_new_ttyctx();

        if ny == 0 {
            ny = 1;
        }

        #[cfg(feature = "sixel")]
        {
            let sy = screen_size_y(s);
            if crate::image_::image_check_line(&mut (*s).images, (*s).cy, sy - (*s).cy)
                && !(*ctx).wp.is_null()
            {
                (*(*ctx).wp).flags |= window_pane_flags::PANE_REDRAW;
            }
        }

        if (*s).cy < (*s).rupper || (*s).cy > (*s).rlower {
            if ny > screen_size_y(s) - (*s).cy {
                ny = screen_size_y(s) - (*s).cy;
            }
            if ny == 0 {
                return;
            }

            screen_write_initctx(ctx, &raw mut ttyctx, 1, 1);
            ttyctx.bg = bg;

            grid_view_insert_lines(&mut *gd, (*s).cy, ny, bg);

            screen_write_collect_flush(ctx, 0, "screen_write_insertline");
            ttyctx.data = tty_ctx_data::N(ny);

            if !screen_write_should_draw_lines(ctx, (*s).cy, screen_size_y(s) - (*s).cy) {
                return;
            }
            if !ttyctx
                .flags
                .intersects(tty_ctx_flags::TTY_CTX_PANE_OBSCURED)
            {
                tty_write(tty_cmd_insertline, &raw mut ttyctx);
                return;
            }

            screen_write_redraw_pane(ctx, &raw mut ttyctx);
            return;
        }

        if ny > (*s).rlower + 1 - (*s).cy {
            ny = (*s).rlower + 1 - (*s).cy;
        }
        if ny == 0 {
            return;
        }

        screen_write_initctx(ctx, &raw mut ttyctx, 1, 1);
        ttyctx.bg = bg;

        if (*s).cy < (*s).rupper || (*s).cy > (*s).rlower {
            grid_view_insert_lines(&mut *gd, (*s).cy, ny, bg);
        } else {
            grid_view_insert_lines_region(&mut *gd, (*s).rlower, (*s).cy, ny, bg);
        }

        screen_write_collect_flush(ctx, 0, "screen_write_insertline");

        ttyctx.data = tty_ctx_data::N(ny);

        if !screen_write_should_draw_lines(ctx, (*s).cy, (*s).rlower + 1 - (*s).cy) {
            return;
        }
        if !ttyctx
            .flags
            .intersects(tty_ctx_flags::TTY_CTX_PANE_OBSCURED)
        {
            tty_write(tty_cmd_insertline, &raw mut ttyctx);
            return;
        }

        screen_write_redraw_pane(ctx, &raw mut ttyctx);
    }
}

/// Delete ny lines.
pub unsafe fn screen_write_deleteline(ctx: *mut screen_write_ctx, mut ny: u32, bg: u32) {
    // SAFETY: the contract of the module.
    unsafe {
        let s = (*ctx).s;
        let gd = screen_grid(s);
        let mut ttyctx = screen_write_new_ttyctx();
        let sy = screen_size_y(s);

        if ny == 0 {
            ny = 1;
        }

        #[cfg(feature = "sixel")]
        {
            if crate::image_::image_check_line(&mut (*s).images, (*s).cy, sy - (*s).cy)
                && !(*ctx).wp.is_null()
            {
                (*(*ctx).wp).flags |= window_pane_flags::PANE_REDRAW;
            }
        }

        if (*s).cy < (*s).rupper || (*s).cy > (*s).rlower {
            if ny > sy - (*s).cy {
                ny = sy - (*s).cy;
            }
            if ny == 0 {
                return;
            }

            screen_write_initctx(ctx, &raw mut ttyctx, 1, 1);
            ttyctx.bg = bg;

            grid_view_delete_lines(&mut *gd, (*s).cy, ny, bg);

            screen_write_collect_flush(ctx, 0, "screen_write_deleteline");
            ttyctx.data = tty_ctx_data::N(ny);

            let ry = (*s).rlower + 1 - (*s).rupper;
            if !screen_write_should_draw_lines(ctx, (*s).rupper, ry) {
                return;
            }
            if !ttyctx
                .flags
                .intersects(tty_ctx_flags::TTY_CTX_PANE_OBSCURED)
            {
                tty_write(tty_cmd_deleteline, &raw mut ttyctx);
                return;
            }

            screen_write_redraw_pane(ctx, &raw mut ttyctx);
            return;
        }

        if ny > (*s).rlower + 1 - (*s).cy {
            ny = (*s).rlower + 1 - (*s).cy;
        }
        if ny == 0 {
            return;
        }

        screen_write_initctx(ctx, &raw mut ttyctx, 1, 1);
        ttyctx.bg = bg;

        if (*s).cy < (*s).rupper || (*s).cy > (*s).rlower {
            grid_view_delete_lines(&mut *gd, (*s).cy, ny, bg);
        } else {
            grid_view_delete_lines_region(&mut *gd, (*s).rlower, (*s).cy, ny, bg);
        }

        screen_write_collect_flush(ctx, 0, "screen_write_deleteline");
        ttyctx.data = tty_ctx_data::N(ny);

        if !screen_write_should_draw_lines(ctx, (*s).cy, (*s).rlower + 1 - (*s).cy) {
            return;
        }
        if !ttyctx
            .flags
            .intersects(tty_ctx_flags::TTY_CTX_PANE_OBSCURED)
        {
            tty_write(tty_cmd_deleteline, &raw mut ttyctx);
            return;
        }

        screen_write_redraw_pane(ctx, &raw mut ttyctx);
    }
}

/// Clear line at cursor.
pub unsafe fn screen_write_clearline(ctx: *mut screen_write_ctx, bg: u32) {
    // SAFETY: the contract of the module.
    unsafe {
        let s = (*ctx).s;
        let sx = screen_size_x(s);

        let y = (*screen_grid(s)).hsize + (*s).cy;
        let gl: *mut grid_line = grid_get_line(&mut *screen_grid(s), y);
        if (*gl).cellsize == 0 && COLOUR_DEFAULT(bg as i32) {
            return;
        }

        #[cfg(feature = "sixel")]
        {
            if crate::image_::image_check_line(&mut (*s).images, (*s).cy, 1) && !(*ctx).wp.is_null()
            {
                (*(*ctx).wp).flags |= window_pane_flags::PANE_REDRAW;
            }
        }

        let flags = (*gl).flags & grid_line_flag::OSC133_FLAGS;
        let od = (*gl).osc133_data;
        grid_view_clear(&mut *screen_grid(s), 0, (*s).cy, sx, 1, bg);
        let y = (*screen_grid(s)).hsize + (*s).cy;
        let gl = grid_get_line(&mut *screen_grid(s), y);
        gl.flags |= flags;
        gl.osc133_data = od;

        screen_write_collect_clear(ctx, (*s).cy, 1);
        let ci = screen_write_citem {
            x: 0,
            used: sx,
            type_: screen_write_citem_type::Clear,
            bg,
            ..(*ctx).item
        };
        // SAFETY: nothing else uses the list until the end of the statement.
        if let Some(cl) = screen_write_lines(ctx).get_mut((*s).cy as usize) {
            cl.items.push(ci);
        }
        (*ctx).item = screen_write_citem::default();
    }
}

/// Clear to end of line from cursor.
pub unsafe fn screen_write_clearendofline(ctx: *mut screen_write_ctx, bg: u32) {
    // SAFETY: the contract of the module.
    unsafe {
        let s = (*ctx).s;
        let sx = screen_size_x(s);

        if (*s).cx == 0 {
            screen_write_clearline(ctx, bg);
            return;
        }

        let y = (*screen_grid(s)).hsize + (*s).cy;
        let cellsize = grid_get_line(&mut *screen_grid(s), y).cellsize as u32;
        if (*s).cx > sx - 1 || ((*s).cx >= cellsize && COLOUR_DEFAULT(bg as i32)) {
            return;
        }

        #[cfg(feature = "sixel")]
        {
            if crate::image_::image_check_line(&mut (*s).images, (*s).cy, 1) && !(*ctx).wp.is_null()
            {
                (*(*ctx).wp).flags |= window_pane_flags::PANE_REDRAW;
            }
        }

        grid_view_clear(&mut *screen_grid(s), (*s).cx, (*s).cy, sx - (*s).cx, 1, bg);

        screen_write_collect_insert(
            ctx,
            screen_write_citem {
                x: (*s).cx,
                used: sx - (*s).cx,
                type_: screen_write_citem_type::Clear,
                bg,
                ..(*ctx).item
            },
        );
    }
}

/// Clear to start of line from cursor.
pub unsafe fn screen_write_clearstartofline(ctx: *mut screen_write_ctx, bg: u32) {
    // SAFETY: the contract of the module.
    unsafe {
        let s = (*ctx).s;
        let sx = screen_size_x(s);

        if (*s).cx >= sx - 1 {
            screen_write_clearline(ctx, bg);
            return;
        }

        #[cfg(feature = "sixel")]
        {
            if crate::image_::image_check_line(&mut (*s).images, (*s).cy, 1) && !(*ctx).wp.is_null()
            {
                (*(*ctx).wp).flags |= window_pane_flags::PANE_REDRAW;
            }
        }

        if (*s).cx > sx - 1 {
            grid_view_clear(&mut *screen_grid(s), 0, (*s).cy, sx, 1, bg);
        } else {
            grid_view_clear(&mut *screen_grid(s), 0, (*s).cy, (*s).cx + 1, 1, bg);
        }

        screen_write_collect_insert(
            ctx,
            screen_write_citem {
                x: 0,
                used: (*s).cx + 1,
                type_: screen_write_citem_type::Clear,
                bg,
                ..(*ctx).item
            },
        );
    }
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

/// Move cursor to px,py.
pub unsafe fn screen_write_cursormove(ctx: *mut screen_write_ctx, px: i32, py: i32, origin: i32) {
    // SAFETY: the contract of the module.
    unsafe {
        let s = (*ctx).s;

        let (px, py) = screen_write_cursormove_to(
            px,
            py,
            origin != 0 && (*s).mode.intersects(mode_flag::MODE_ORIGIN),
            ((*s).rupper, (*s).rlower),
            (screen_size_x(s), screen_size_y(s)),
        );

        // log_debug("%s: from %u,%u to %u,%u", __func__, (*s).cx, (*s).cy, px, py);
        screen_write_set_cursor(ctx, px, py);
    }
}

/// Reverse index (up with scroll).
pub unsafe fn screen_write_reverseindex(ctx: *mut screen_write_ctx, bg: u32) {
    // SAFETY: the contract of the module.
    unsafe {
        let s = (*ctx).s;
        let mut ttyctx = screen_write_new_ttyctx();

        if (*s).cy == (*s).rupper {
            #[cfg(feature = "sixel")]
            {
                if crate::image_::image_free_all(&mut (*s).images) && !(*ctx).wp.is_null() {
                    (*(*ctx).wp).flags |= window_pane_flags::PANE_REDRAW;
                }
            }

            grid_view_scroll_region_down(&mut *screen_grid(s), (*s).rupper, (*s).rlower, bg);
            screen_write_collect_flush(ctx, 0, "screen_write_reverseindex");

            screen_write_initctx(ctx, &raw mut ttyctx, 1, 1);
            ttyctx.bg = bg;

            if !screen_write_should_draw_lines(ctx, (*s).rupper, (*s).rlower + 1 - (*s).rupper) {
                return;
            }
            if !ttyctx
                .flags
                .intersects(tty_ctx_flags::TTY_CTX_PANE_OBSCURED)
            {
                tty_write(tty_cmd_reverseindex, &raw mut ttyctx);
                return;
            }

            screen_write_redraw_pane(ctx, &raw mut ttyctx);
        } else if (*s).cy > 0 {
            screen_write_set_cursor(ctx, -1, (*s).cy as i32 - 1);
        }
    }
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

/// Set scroll region.
pub unsafe fn screen_write_scrollregion(ctx: *mut screen_write_ctx, rupper: u32, rlower: u32) {
    // SAFETY: the contract of the module.
    unsafe {
        let s = (*ctx).s;

        let Some((rupper, rlower)) = screen_write_scrollregion_to(rupper, rlower, screen_size_y(s))
        else {
            return;
        }; // cannot be one line

        screen_write_collect_flush(ctx, 0, "screen_write_scrollregion");

        // Cursor moves to top-left.
        screen_write_set_cursor(ctx, 0, 0);

        (*s).rupper = rupper;
        (*s).rlower = rlower;
    }
}

/// Line feed.
pub unsafe fn screen_write_linefeed(ctx: *mut screen_write_ctx, wrapped: bool, bg: u32) {
    // SAFETY: the contract of the module.
    unsafe {
        let s = (*ctx).s;
        let gd = screen_grid(s);

        let rupper = (*s).rupper;
        let rlower = (*s).rlower;

        let y = (*gd).hsize + (*s).cy;
        let gl = grid_get_line(&mut *gd, y);
        if wrapped {
            gl.flags |= grid_line_flag::WRAPPED;
        }

        log_debug!(
            "screen_write_linefeed: at {},{} (region {}-{})",
            (*s).cx,
            (*s).cy,
            rupper,
            rlower
        );

        if bg != (*ctx).bg {
            screen_write_collect_flush(ctx, 1, "screen_write_linefeed");
            (*ctx).bg = bg;
        }

        if (*s).cy == (*s).rlower {
            #[cfg(feature = "sixel")]
            {
                let redraw = if rlower == screen_size_y(s) - 1 {
                    crate::image_::image_scroll_up(&mut (*s).images, 1)
                } else {
                    crate::image_::image_check_line(&mut (*s).images, rupper, rlower - rupper)
                };
                if redraw && !(*ctx).wp.is_null() {
                    (*(*ctx).wp).flags |= window_pane_flags::PANE_REDRAW;
                }
            }
            grid_view_scroll_region_up(&mut *gd, (*s).rupper, (*s).rlower, bg);
            screen_write_collect_scroll(ctx, bg);
            (*ctx).scrolled += 1;
        } else if (*s).cy < screen_size_y(s) - 1 {
            screen_write_set_cursor(ctx, -1, (*s).cy as i32 + 1);
        }
    }
}

/// Scroll up.
pub unsafe fn screen_write_scrollup(ctx: *mut screen_write_ctx, mut lines: u32, bg: u32) {
    // SAFETY: the contract of the module.
    unsafe {
        let s = (*ctx).s;
        let gd = screen_grid(s);

        if lines == 0 {
            lines = 1;
        } else if lines > (*s).rlower - (*s).rupper + 1 {
            lines = (*s).rlower - (*s).rupper + 1;
        }

        if bg != (*ctx).bg {
            screen_write_collect_flush(ctx, 1, "screen_write_scrollup");
            (*ctx).bg = bg;
        }

        #[cfg(feature = "sixel")]
        {
            if crate::image_::image_scroll_up(&mut (*s).images, lines) && !(*ctx).wp.is_null() {
                (*(*ctx).wp).flags |= window_pane_flags::PANE_REDRAW;
            }
        }

        for _ in 0..lines {
            grid_view_scroll_region_up(&mut *gd, (*s).rupper, (*s).rlower, bg);
            screen_write_collect_scroll(ctx, bg);
        }
        (*ctx).scrolled += lines;
    }
}

/// Scroll down.
pub unsafe fn screen_write_scrolldown(ctx: *mut screen_write_ctx, mut lines: u32, bg: u32) {
    // SAFETY: the contract of the module.
    unsafe {
        let s = (*ctx).s;
        let gd = screen_grid(s);
        let mut ttyctx = screen_write_new_ttyctx();

        screen_write_initctx(ctx, &raw mut ttyctx, 1, 1);
        ttyctx.bg = bg;

        if lines == 0 {
            lines = 1;
        } else if lines > (*s).rlower - (*s).rupper + 1 {
            lines = (*s).rlower - (*s).rupper + 1;
        }

        #[cfg(feature = "sixel")]
        {
            if crate::image_::image_free_all(&mut (*s).images) && !(*ctx).wp.is_null() {
                (*(*ctx).wp).flags |= window_pane_flags::PANE_REDRAW;
            }
        }

        for _ in 0..lines {
            grid_view_scroll_region_down(&mut *gd, (*s).rupper, (*s).rlower, bg);
        }

        screen_write_collect_flush(ctx, 0, "screen_write_scrolldown");
        ttyctx.data = tty_ctx_data::N(lines);

        if !screen_write_should_draw_lines(ctx, (*s).rupper, (*s).rlower + 1 - (*s).rupper) {
            return;
        }
        if !ttyctx
            .flags
            .intersects(tty_ctx_flags::TTY_CTX_PANE_OBSCURED)
        {
            tty_write(tty_cmd_scrolldown, &raw mut ttyctx);
            return;
        }

        screen_write_redraw_pane(ctx, &raw mut ttyctx);
    }
}

/// Carriage return (cursor to start of line).
pub unsafe fn screen_write_carriagereturn(ctx: *mut screen_write_ctx) {
    // SAFETY: the contract of the module.
    unsafe {
        screen_write_set_cursor(ctx, 0, -1);
    }
}

/// Clear to end of screen from cursor.
pub unsafe fn screen_write_clearendofscreen(ctx: *mut screen_write_ctx, bg: u32) {
    // SAFETY: the contract of the module.
    unsafe {
        let s = (*ctx).s;
        let gd = screen_grid(s);
        let mut ttyctx = screen_write_new_ttyctx();
        let sx = screen_size_x(s);
        let sy = screen_size_y(s);

        #[cfg(feature = "sixel")]
        {
            if crate::image_::image_check_line(&mut (*s).images, (*s).cy, sy - (*s).cy)
                && !(*ctx).wp.is_null()
            {
                (*(*ctx).wp).flags |= window_pane_flags::PANE_REDRAW;
            }
        }

        screen_write_initctx(ctx, &raw mut ttyctx, 1, 1);
        ttyctx.bg = bg;

        // Scroll into history if it is enabled and clearing entire screen.
        if (*s).cx == 0
            && (*s).cy == 0
            && ((*gd).flags & GRID_HISTORY != 0)
            && !(*ctx).wp.is_null()
            && options_get_number_((*(*ctx).wp).options_ptr(), "scroll-on-clear") != 0
        {
            grid_view_clear_history(&mut *gd, bg);
        } else {
            if (*s).cx < sx {
                grid_view_clear(&mut *gd, (*s).cx, (*s).cy, sx - (*s).cx, 1, bg);
            }
            grid_view_clear(&mut *gd, 0, (*s).cy + 1, sx, sy - ((*s).cy + 1), bg);
        }

        screen_write_collect_clear(ctx, (*s).cy + 1, sy - ((*s).cy + 1));
        screen_write_collect_flush(ctx, 0, "screen_write_clearendofscreen");

        if !screen_write_should_draw_lines(ctx, (*s).cy, sy - (*s).cy) {
            return;
        }
        if !ttyctx
            .flags
            .intersects(tty_ctx_flags::TTY_CTX_PANE_OBSCURED)
        {
            tty_write(tty_cmd_clearendofscreen, &raw mut ttyctx);
            return;
        }

        // Can't just clear screen, must avoid floating windows. First the line with the cursor,
        // then below it to the bottom.
        let (ocx, ocy) = ((*s).cx, (*s).cy);
        if ocx < sx {
            screen_write_clear_visible(ctx, ocx, ocy, sx - ocx, bg);
        }
        for y in (ocy + 1)..sy {
            screen_write_clear_visible(ctx, 0, y, sx, bg);
        }
        screen_write_set_cursor(ctx, ocx as i32, ocy as i32);
    }
}

/// Clear to start of screen.
pub unsafe fn screen_write_clearstartofscreen(ctx: *mut screen_write_ctx, bg: u32) {
    // SAFETY: the contract of the module.
    unsafe {
        let s = (*ctx).s;
        let mut ttyctx = screen_write_new_ttyctx();
        let sx = screen_size_x(s);

        #[cfg(feature = "sixel")]
        {
            if crate::image_::image_check_line(&mut (*s).images, 0, (*s).cy + 1)
                && !(*ctx).wp.is_null()
            {
                (*(*ctx).wp).flags |= window_pane_flags::PANE_REDRAW;
            }
        }

        screen_write_initctx(ctx, &raw mut ttyctx, 1, 1);
        ttyctx.bg = bg;

        if (*s).cy > 0 {
            grid_view_clear(&mut *screen_grid(s), 0, 0, sx, (*s).cy, bg);
        }
        if (*s).cx > sx - 1 {
            grid_view_clear(&mut *screen_grid(s), 0, (*s).cy, sx, 1, bg);
        } else {
            grid_view_clear(&mut *screen_grid(s), 0, (*s).cy, (*s).cx + 1, 1, bg);
        }

        screen_write_collect_clear(ctx, 0, (*s).cy);
        screen_write_collect_flush(ctx, 0, "screen_write_clearstartofscreen");

        if !screen_write_should_draw_lines(ctx, 0, (*s).cy + 1) {
            return;
        }
        if !ttyctx
            .flags
            .intersects(tty_ctx_flags::TTY_CTX_PANE_OBSCURED)
        {
            tty_write(tty_cmd_clearstartofscreen, &raw mut ttyctx);
            return;
        }

        // Can't just clear screen, must avoid floating windows. First the top to above the
        // cursor, then the line with the cursor. C loops on the cursor line, which the loop
        // moves, and takes the width of the last line from the moved cursor.
        let (ocx, ocy) = ((*s).cx, (*s).cy);
        for y in 0..ocy {
            screen_write_clear_visible(ctx, 0, y, sx, bg);
        }
        screen_write_clear_visible(ctx, 0, ocy, (ocx + 1).min(sx), bg);
        screen_write_set_cursor(ctx, ocx as i32, ocy as i32);
    }
}

/// Clear entire screen.
pub unsafe fn screen_write_clearscreen(ctx: *mut screen_write_ctx, bg: u32) {
    // SAFETY: the contract of the module.
    unsafe {
        let s = (*ctx).s;
        let mut ttyctx = screen_write_new_ttyctx();
        let sx = screen_size_x(s);
        let sy = screen_size_y(s);

        #[cfg(feature = "sixel")]
        {
            if crate::image_::image_free_all(&mut (*s).images) && !(*ctx).wp.is_null() {
                (*(*ctx).wp).flags |= window_pane_flags::PANE_REDRAW;
            }
        }

        screen_write_initctx(ctx, &raw mut ttyctx, 1, 1);
        ttyctx.bg = bg;

        // Scroll into history if it is enabled.
        if ((*screen_grid(s)).flags & GRID_HISTORY != 0)
            && !(*ctx).wp.is_null()
            && options_get_number_((*(*ctx).wp).options_ptr(), "scroll-on-clear") != 0
        {
            grid_view_clear_history(&mut *screen_grid(s), bg);
        } else {
            grid_view_clear(&mut *screen_grid(s), 0, 0, sx, sy, bg);
        }

        screen_write_collect_clear(ctx, 0, sy);

        // The whole screen is cleared (C c5a7309966, taken early: 565db46a19 had the lines from
        // the cursor only).
        if !screen_write_should_draw_lines(ctx, 0, sy) {
            return;
        }
        if !ttyctx
            .flags
            .intersects(tty_ctx_flags::TTY_CTX_PANE_OBSCURED)
        {
            tty_write(tty_cmd_clearscreen, &raw mut ttyctx);
            return;
        }

        // Can't just clear screen, must avoid floating windows. Clear every line.
        let (ocx, ocy) = ((*s).cx, (*s).cy);
        for y in 0..sy {
            screen_write_clear_visible(ctx, 0, y, sx, bg);
        }
        screen_write_set_cursor(ctx, ocx as i32, ocy as i32);
    }
}

/// Clear entire history.
pub unsafe fn screen_write_clearhistory(ctx: *mut screen_write_ctx) {
    // SAFETY: the contract of the module.
    unsafe {
        grid_clear_history(&mut *screen_grid((*ctx).s));
    }
}

/// Force a full redraw.
pub unsafe fn screen_write_fullredraw(ctx: *mut screen_write_ctx) {
    // SAFETY: the contract of the module.
    unsafe {
        let mut ttyctx = screen_write_new_ttyctx();

        screen_write_collect_flush(ctx, 0, "screen_write_fullredraw");

        screen_write_initctx(ctx, &raw mut ttyctx, 1, 0);
        if let Some(redraw_cb) = ttyctx.redraw_cb {
            redraw_cb(&raw const ttyctx);
        }
    }
}

/// Clear collected lines.
pub unsafe fn screen_write_collect_clear(ctx: *mut screen_write_ctx, y: u32, n: u32) {
    unsafe {
        // SAFETY: nothing else uses the list in this function.
        for cl in screen_write_lines(ctx)
            .iter_mut()
            .skip(y as usize)
            .take(n as usize)
        {
            cl.items.clear();
        }
    }
}

/// Scroll collected lines up.
pub unsafe fn screen_write_collect_scroll(ctx: *mut screen_write_ctx, bg: u32) {
    // SAFETY: the contract of the module. The list of lines is a slice that lives for this call;
    // nothing in it reaches the list again.
    unsafe {
        let s = (*ctx).s;
        let region = (*s).rupper as usize..=(*s).rlower as usize;
        let item = screen_write_citem {
            used: screen_size_x(s),
            type_: screen_write_citem_type::Clear,
            bg,
            ..screen_write_citem::default()
        };

        // The first line of the region goes to the end of it with its data, as the rest go up. A
        // line that is not in the list is not scrolled.
        // SAFETY: nothing else uses the list in this function.
        if let Some(lines) = screen_write_lines(ctx).get_mut(region)
            && let Some(first) = lines.first_mut()
        {
            first.items.clear();
            lines.rotate_left(1);
            if let Some(last) = lines.last_mut() {
                last.items.push(item);
            }
        }
    }
}

/// Throw away the collected cells and the collected scrolling: they are not written, or the pane
/// was redrawn instead.
unsafe fn screen_write_collect_discard(ctx: *mut screen_write_ctx) {
    unsafe {
        // SAFETY: nothing else uses the list in this function.
        for cl in screen_write_lines(ctx) {
            cl.items.clear();
        }
        (*ctx).scrolled = 0;
        (*ctx).bg = 8;
    }
}

/// Flush collected scrolling. Returns false if the pane was redrawn instead (it is obscured).
unsafe fn screen_write_collect_flush_scrolled(ctx: *mut screen_write_ctx) -> bool {
    // SAFETY: the contract of the module.
    unsafe {
        let wp = (*ctx).wp;
        let s = (*ctx).s;
        let mut ttyctx = screen_write_new_ttyctx();

        screen_write_initctx(ctx, &raw mut ttyctx, 1, 1);
        if ttyctx
            .flags
            .intersects(tty_ctx_flags::TTY_CTX_PANE_OBSCURED)
            && !wp.is_null()
        {
            screen_write_redraw_pane(ctx, &raw mut ttyctx);
            // The scrollbar is not redrawn with the borders any more (95afd7549c), so the pane
            // asks for it as when it scrolls without being obscured.
            window_pane_scrollbar_redraw(wp);
            return false;
        }
        // The scrolled lines would go under an overlay scrollbar: redraw the pane.
        if !wp.is_null() && window_pane_scrollbar_overlay_visible(wp) {
            (*wp).flags |= window_pane_flags::PANE_REDRAW;
            return false;
        }

        log_debug!(
            "screen_write_collect_flush_scrolled: scrolled {} (region {}-{})",
            (*ctx).scrolled,
            (*s).rupper,
            (*s).rlower
        );
        if (*ctx).scrolled > (*s).rlower - (*s).rupper + 1 {
            (*ctx).scrolled = (*s).rlower - (*s).rupper + 1;
        }

        // C also cuts orlower for a pane that reaches below the window here; such a pane is
        // obscured, so it was redrawn above.
        ttyctx.data = tty_ctx_data::N((*ctx).scrolled);
        ttyctx.bg = (*ctx).bg;
        tty_write(tty_cmd_scrollup, &raw mut ttyctx);

        if !wp.is_null() {
            window_pane_scrollbar_redraw(wp);
        }
        true
    }
}

/// Flush a collected line: every item is written in the parts of the line that are visible, not
/// covered by a floating pane. Returns the number of items written. The positions of C are mixed
/// window and pane columns, the ranges here are pane columns (`screen_write_visible_ranges`).
unsafe fn screen_write_collect_flush_line(ctx: *mut screen_write_ctx, y: u32) -> u32 {
    // SAFETY: the contract of the module. The items of the line are taken out of the list before
    // the writes, so no reference to the list is live across `tty_write`. The data pointer is into
    // a buffer that the list keeps until the items are put back.
    unsafe {
        let s = (*ctx).s;
        let mut last = u32::MAX;
        let mut items = 0;

        // The items are taken out of the line while they are written, so no reference to the
        // list is live across tty_write. The data of the line stays where it is (the Vec is not
        // changed), so the pointer into it stays valid.
        // C finds the ranges also for a line with nothing to write, but without an allocation.
        // SAFETY: the reference does not live past the statement.
        let (mut collected, data) = match screen_write_lines(ctx).get_mut(y as usize) {
            Some(cl) if !cl.items.is_empty() => (std::mem::take(&mut cl.items), cl.data.as_ptr()),
            _ => return 0,
        };
        let mut ttyctx = screen_write_new_ttyctx();
        let ranges = screen_write_visible_ranges(ctx, 0, y, screen_size_x(s));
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
            for &(rx, rn) in &ranges {
                let (w_start, w_end) = (c_start.max(rx), c_end.min(rx + rn));
                if w_end <= w_start {
                    continue;
                }
                let w_length = w_end - w_start;

                screen_write_set_cursor(ctx, w_start as i32, y as i32);
                if ci.type_ == screen_write_citem_type::Clear {
                    screen_write_initctx(ctx, &raw mut ttyctx, 1, 0);
                    ttyctx.bg = ci.bg;
                    ttyctx.data = tty_ctx_data::N(w_length);
                    tty_write(tty_cmd_clearcharacter, &raw mut ttyctx);
                } else {
                    screen_write_initctx(ctx, &raw mut ttyctx, 0, 0);
                    ttyctx.cell = &ci.gc;
                    if ci.wrapped && w_start == c_start {
                        ttyctx.flags |= tty_ctx_flags::TTY_CTX_WRAPPED;
                    }
                    ttyctx.data = tty_ctx_data::Data {
                        data: data.wrapping_add(w_start as usize),
                        size: w_length as usize,
                    };
                    tty_write(tty_cmd_cells, &raw mut ttyctx);
                }
                items += 1;
            }

            // An item that is not visible is not kept (C keeps it in the list): the pane is
            // redrawn when a floating pane moves.
            last = ci.x;
        }

        // The line has no items now. The Vec is put back with its room for the next write.
        collected.clear();
        // SAFETY: the reference does not live past the statement.
        if let Some(cl) = screen_write_lines(ctx).get_mut(y as usize) {
            cl.items = collected;
        }
        items
    }
}

/// Flush collected lines.
pub unsafe fn screen_write_collect_flush(ctx: *mut screen_write_ctx, scroll_only: u32, from: &str) {
    // SAFETY: the contract of the module.
    unsafe {
        let s = (*ctx).s;
        let mut items = 0;

        let wp = (*ctx).wp;
        if !wp.is_null()
            && (*wp)
                .flags
                .intersects(window_pane_flags::PANE_REDRAW | window_pane_flags::PANE_DROP)
        {
            screen_write_collect_discard(ctx);
            return;
        }
        if (*s).mode.intersects(mode_flag::MODE_SYNC) {
            // Mark the lines that have changed (all the scroll region if it scrolled, as C
            // d33d5b7de8 does later) so that they are drawn when the sync stops.
            if (*ctx).scrolled != 0 {
                screen_write_should_draw_lines(ctx, (*s).rupper, (*s).rlower + 1 - (*s).rupper);
            }
            for y in 0..screen_size_y(s) {
                // SAFETY: the reference does not live past the statement.
                let has_items = screen_write_lines(ctx)
                    .get(y as usize)
                    .is_some_and(|cl| !cl.items.is_empty());
                if has_items {
                    screen_write_should_draw_line(ctx, y);
                }
            }
            screen_write_collect_discard(ctx);
            return;
        }

        if (*ctx).scrolled != 0 {
            if !screen_write_collect_flush_scrolled(ctx) {
                screen_write_collect_discard(ctx);
                return;
            }
            (*ctx).scrolled = 0;
        }
        (*ctx).bg = 8;

        if scroll_only != 0 {
            return;
        }

        let cx = (*s).cx;
        let cy = (*s).cy;
        for y in 0..screen_size_y(s) {
            items += screen_write_collect_flush_line(ctx, y);
        }
        (*s).cx = cx;
        (*s).cy = cy;

        log_debug!("screen_write_collect_flush: flushed {items} items ({from})",);
    }
}

/// Insert an item on current line.
unsafe fn screen_write_collect_insert(ctx: *mut screen_write_ctx, ci: screen_write_citem) {
    // SAFETY: the contract of the module. The list is looked up once and its slice lives for this
    // call.
    unsafe {
        let cy = (*(*ctx).s).cy;

        // SAFETY: nothing else uses the list until the end of the statement.
        if let Some(cl) = screen_write_lines(ctx).get_mut(cy as usize) {
            cl.insert(ci);
        }
        (*ctx).item = screen_write_citem::default();
    }
}

/// Insert a clear for part of a line.
unsafe fn screen_write_collect_insert_clear(ctx: *mut screen_write_ctx, px: u32, nx: u32, bg: u32) {
    // SAFETY: the contract of the module. The list is looked up once and its slice lives for this
    // call.
    unsafe {
        if nx != 0 {
            screen_write_collect_insert(
                ctx,
                screen_write_citem {
                    x: px,
                    used: nx,
                    type_: screen_write_citem_type::Clear,
                    bg,
                    ..(*ctx).item
                },
            );
        }
    }
}

/// Clear the visible cells (not covered by a floating pane) of the `nx` cells of line `y` from
/// column `cx`. The clears are collected, so they are written at the next flush.
unsafe fn screen_write_clear_visible(
    ctx: *mut screen_write_ctx,
    cx: u32,
    y: u32,
    nx: u32,
    bg: u32,
) {
    // SAFETY: the contract of the module.
    unsafe {
        screen_write_set_cursor(ctx, -1, y as i32);
        for (px, n) in screen_write_visible_ranges(ctx, cx, y, nx) {
            screen_write_collect_insert_clear(ctx, px, n, bg);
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

/// Insert clears in the line `cl` (the line `y` of the grid) for a range of cells already cleared
/// in the grid. Adjacent cells may have come from different characters and so have different
/// backgrounds, so this is done in runs of the same colour.
fn screen_write_insert_clears(cl: &mut screen_write_cline, gd: &grid, y: u32, px: u32, nx: u32) {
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
            cl.insert_clear(start, n, bg as u32);
            start = xx;
            bg = gc.bg;
        }
        xx += 1;
    }
    log_debug!(
        "screen_write_insert_clears: from {start}, size {}",
        xx - start
    );
    cl.insert_clear(start, xx - start, bg as u32);
}

/// Finish and store collected cells.
pub unsafe fn screen_write_collect_end(ctx: *mut screen_write_ctx) {
    // SAFETY: the contract of the module. The line of the list lives to the end of the function;
    // nothing called in it reaches the list again.
    unsafe {
        let s = (*ctx).s;
        let mut ci = (*ctx).item;
        let mut bx = 0;
        let mut bnx = 0;

        if ci.used == 0 {
            return;
        }

        ci.x = (*s).cx;
        let cy = (*s).cy;

        // The line is looked up once, and the reference lives to the end of the function: no call
        // in it uses the list (the writes are made at the flush, not here).
        // SAFETY: no other reference to the list is live, and tty_write is not called.
        let Some(cl) = screen_write_lines(ctx).get_mut(cy as usize) else {
            (*ctx).item = screen_write_citem::default();
            return;
        };
        cl.insert(ci);
        (*ctx).item = screen_write_citem::default();

        if (*s).cx != 0 {
            let mut xx = (*s).cx;
            while xx > 0 {
                let gc = grid_view_get_cell(&*screen_grid(s), xx, cy);
                if !gc.flags.intersects(grid_flag::PADDING) {
                    break;
                }
                screen_write_clear_cell(&mut *screen_grid(s), xx, cy);
                log_debug!(
                    "screen_write_collect_end: padding erased (before) at {xx} (cx {})",
                    (*s).cx
                );
                xx -= 1;
            }
            if xx != (*s).cx {
                // The loop stops before it reads column 0. At another column it stopped at a
                // cell that is not padding, which the loop did not change.
                let gc = grid_view_get_cell(&*screen_grid(s), xx, cy);
                if gc.data.width > 1 || gc.flags.intersects(grid_flag::PADDING) {
                    screen_write_clear_cell(&mut *screen_grid(s), xx, cy);
                    log_debug!(
                        "screen_write_collect_end: padding erased (before) at {xx} (cx {})",
                        (*s).cx
                    );
                }
                bx = xx;
                bnx = (*s).cx - xx;
            }
        }

        #[cfg(feature = "sixel")]
        {
            if crate::image_::image_check_area(&mut (*s).images, (*s).cx, (*s).cy, ci.used, 1)
                && !(*ctx).wp.is_null()
            {
                (*(*ctx).wp).flags |= window_pane_flags::PANE_REDRAW;
            }
        }

        // collect_add wrote `used` bytes at `x` in the data of the line (it has sx bytes).
        if let Some(bytes) = cl.data.get(ci.x as usize..(ci.x + ci.used) as usize) {
            grid_view_set_cells(&mut *screen_grid(s), (*s).cx, cy, &ci.gc, bytes);
        }
        if bnx != 0 {
            screen_write_insert_clears(cl, &*screen_grid(s), cy, bx, bnx);
        }
        screen_write_set_cursor(ctx, ((*s).cx + ci.used) as i32, -1);

        let mut xx = (*s).cx;
        while xx < screen_size_x(s) {
            let gc = grid_view_get_cell(&*screen_grid(s), xx, cy);
            if !gc.flags.intersects(grid_flag::PADDING) {
                break;
            }
            screen_write_clear_cell(&mut *screen_grid(s), xx, cy);
            log_debug!(
                "screen_write_collect_end: padding erased (after) at {xx} (cx {})",
                (*s).cx
            );
            xx += 1;
        }
        if xx != (*s).cx {
            screen_write_insert_clears(cl, &*screen_grid(s), cy, (*s).cx, xx - (*s).cx);
        }
    }
}

/// Write cell data, collecting if necessary.
pub unsafe fn screen_write_collect_add(ctx: *mut screen_write_ctx, gc: *const grid_cell) {
    // SAFETY: the contract of the module (`gc` is valid for reads).
    unsafe {
        let s = (*ctx).s;
        let sx = screen_size_x(s);

        // Don't need to check that the attributes and whatnot are still the
        // same - input_parse will end the collection when anything that isn't
        // a plain character is encountered.

        if ((*gc).data.width != 1 || (*gc).data.size != 1 || (*gc).data.data[0] >= 0x7f)
            || (*gc).flags.intersects(grid_flag::TAB)
            || (*gc).attr.intersects(grid_attr::GRID_ATTR_CHARSET)
            || !(*s).mode.intersects(mode_flag::MODE_WRAP)
            || (*s).mode.intersects(mode_flag::MODE_INSERT)
            || (*s).sel.is_some()
        {
            screen_write_collect_end(ctx);
            screen_write_collect_flush(ctx, 0, "screen_write_collect_add");
            screen_write_cell(ctx, gc);
            return;
        }

        // A screen of no columns wraps `sx - 1`, as the u_int of C does (the byte is not stored
        // then: the data of the line has no room for it).
        let last = sx.wrapping_sub(1);
        if (*s).cx > last || (*ctx).item.used > last.wrapping_sub((*s).cx) {
            screen_write_collect_end(ctx);
        }

        if (*s).cx > last {
            // log_debug!("%s: wrapped at %u,%u", __func__, (*s).cx, (*s).cy);
            (*ctx).item.wrapped = true;
            screen_write_linefeed(ctx, true, 8);
            screen_write_set_cursor(ctx, 0, -1);
        }

        if (*ctx).item.used == 0 {
            (*ctx).item.gc = *gc;
        }
        let at = ((*s).cx + (*ctx).item.used) as usize;
        // SAFETY: nothing else uses the list until the end of the statement.
        if let Some(cl) = screen_write_lines(ctx).get_mut((*s).cy as usize) {
            cl.put(sx, at, (*gc).data.data[0]);
        }
        (*ctx).item.used += 1;
    }
}

/// Write cell data.
pub unsafe fn screen_write_cell(ctx: *mut screen_write_ctx, gcp: *const grid_cell) {
    // SAFETY: the contract of the module (`gcp` is valid for reads).
    unsafe {
        let s = (*ctx).s;
        let gd = screen_grid(s);
        // The cell belongs to the caller: nothing here writes to it, and it is not in the grid
        // (a grid keeps entries, not cells).
        let gc = &*gcp;

        let mut ttyctx = screen_write_new_ttyctx();

        let sx = screen_size_x(s);
        let sy = screen_size_y(s);

        let width = gc.data.width as u32;
        // xx, not_wrap;
        let mut skip = true;
        let mut redraw = false;

        // Ignore padding cells.
        if gc.flags.intersects(grid_flag::PADDING) {
            return;
        }

        // Get the previous cell to check for combining.
        if screen_write_combine(ctx, gc) {
            return;
        }

        // Flush any existing scrolling.
        screen_write_collect_flush(ctx, 1, "screen_write_cell");

        // If this character doesn't fit, ignore it.
        if !(*s).mode.intersects(mode_flag::MODE_WRAP)
            && width > 1
            && (width > sx || ((*s).cx != sx && (*s).cx > sx - width))
        {
            return;
        }

        // If in insert mode, make space for the cells.
        if (*s).mode.intersects(mode_flag::MODE_INSERT) {
            grid_view_insert_cells(&mut *screen_grid(s), (*s).cx, (*s).cy, width, 8);
            skip = false;
        }

        // Check this will fit on the current line and wrap if not.
        if (*s).mode.intersects(mode_flag::MODE_WRAP) && width <= sx && (*s).cx > sx - width {
            // log_debug("%s: wrapped at %u,%u", __func__, (*s).cx, (*s).cy);
            screen_write_linefeed(ctx, true, 8);
            screen_write_set_cursor(ctx, 0, -1);
            screen_write_collect_flush(ctx, 0, "screen_write_cell");
        }

        // Sanity check cursor position. (A character wider than the screen is ignored: C wraps
        // sx - width here and writes the padding cells beyond the line.)
        if width > sx || (*s).cx > sx - width || (*s).cy > sy - 1 {
            return;
        }
        screen_write_initctx(ctx, &raw mut ttyctx, 0, 0);

        // Handle overwriting of UTF-8 characters. The line is read once: if nothing changes it
        // below (skip stays true), these are still what the line holds at the cursor.
        let y = (*gd).hsize + (*s).cy;
        let (extended, cellsize, entry) = {
            let gl = grid_get_line(&mut *gd, y);
            (
                gl.flags.intersects(grid_line_flag::EXTENDED),
                gl.cellsize as u32,
                gl.cell_entry((*s).cx).copied(),
            )
        };
        if extended {
            let now_gc = grid_view_get_cell(&*gd, (*s).cx, (*s).cy);
            if screen_write_overwrite(ctx, &now_gc, width) {
                redraw = true;
                skip = false;
            }
        }

        // If the new character is UTF-8 wide, fill in padding cells. Have
        // already ensured there is enough room.
        for xx in ((*s).cx + 1)..((*s).cx + width) {
            // log_debug("%s: new padding at %u,%u", __func__, xx, (*s).cy);
            grid_view_set_padding(&mut *gd, xx, (*s).cy, gc.bg);
            skip = false;
        }

        // If no change, do not draw.
        if skip {
            if (*s).cx >= cellsize {
                skip = grid_cells_equal(gc, &GRID_DEFAULT_CELL);
            } else if let Some(gce) = entry
                && (gce.flags.intersects(grid_flag::EXTENDED)
                    || gc.flags != gce.flags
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
        let selected = screen_check_selection(&*s, (*s).cx, (*s).cy);
        if selected && !gc.flags.intersects(grid_flag::SELECTED) {
            let gc = grid_cell {
                flags: gc.flags | grid_flag::SELECTED,
                ..*gc
            };
            grid_view_set_cell(&mut *gd, (*s).cx, (*s).cy, &gc);
        } else if !selected && gc.flags.intersects(grid_flag::SELECTED) {
            let gc = grid_cell {
                flags: gc.flags & !grid_flag::SELECTED,
                ..*gc
            };
            grid_view_set_cell(&mut *gd, (*s).cx, (*s).cy, &gc);
        } else if !skip {
            grid_view_set_cell(&mut *gd, (*s).cx, (*s).cy, gc);
        }
        if selected {
            skip = false;
        }

        // Get visible ranges for the character before moving the cursor.
        let ranges = screen_write_visible_ranges(ctx, (*s).cx, (*s).cy, width);

        // Move the cursor. If not wrapping, stick at the last character and
        // replace it.
        let not_wrap = !((*s).mode.intersects(mode_flag::MODE_WRAP)) as i32;
        if (*s).cx <= (sx as i32 - not_wrap - width as i32) as u32 {
            screen_write_set_cursor(ctx, ((*s).cx + width) as i32, -1);
        } else {
            screen_write_set_cursor(ctx, sx as i32 - not_wrap, -1);
        }

        // Create space for character in insert mode.
        if (*s).mode.intersects(mode_flag::MODE_INSERT) {
            screen_write_collect_flush(ctx, 0, "screen_write_cell");
            ttyctx.data = tty_ctx_data::N(width);
            if screen_write_should_draw_line(ctx, (*s).cy) {
                tty_write(tty_cmd_insertcharacter, &raw mut ttyctx);
            }
        }

        // If not writing, done now.
        if skip || !screen_write_should_draw_line(ctx, (*s).cy) {
            return;
        }

        // Do a full line redraw if needed.
        if redraw && !(*ctx).wp.is_null() {
            screen_write_redraw_line(ctx, &raw mut ttyctx, (*s).cy);
            return;
        }

        // Work out the cell attributes. (A selection that is hidden gives no cell and leaves the
        // copy as it is.)
        let mut tmp_gc = *gc;
        if selected {
            screen_select_cell(&*s, &mut tmp_gc, gc);
        }

        // If the cell is fully visible, it can be written entirely.
        let vis: u32 = ranges.iter().map(|&(_, n)| n).sum();
        if vis >= width {
            ttyctx.cell = &raw const tmp_gc;
            tty_write(tty_cmd_cell, &raw mut ttyctx);
            return;
        }

        // Otherwise this is a wide character or tab partly obscured. Write spaces in the visible
        // regions.
        utf8_set(&mut tmp_gc.data, b' ');
        ttyctx.cell = &raw const tmp_gc;
        for (cx, nx) in ranges {
            for n in 0..nx {
                ttyctx.ocx = cx + n;
                tty_write(tty_cmd_cell, &raw mut ttyctx);
            }
        }
    }
}

/// Combine a UTF-8 zero-width character onto the previous if necessary.
///
/// Gives true if the character was used (or has to be ignored) and false if the caller writes it.
pub unsafe fn screen_write_combine(ctx: *mut screen_write_ctx, gc: &grid_cell) -> bool {
    // SAFETY: the contract of the module.
    unsafe {
        let s = (*ctx).s;
        let gd = screen_grid(s);
        let ud = &gc.data;
        let mut cx = (*s).cx;
        let cy = (*s).cy;

        let mut ttyctx = screen_write_new_ttyctx();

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
            if options_get_number_(GLOBAL_OPTIONS, "variation-selector-always-wide") != 0 {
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
        let mut last = grid_view_get_cell(&*gd, cx - n, cy);
        if cx != 1 && last.flags.intersects(grid_flag::PADDING) {
            n = 2;
            last = grid_view_get_cell(&*gd, cx - n, cy);
        }
        if n != last.data.width as u32 || last.flags.intersects(grid_flag::PADDING) {
            return zero_width;
        }

        // Check if we need to combine characters. This could be a Korean
        // Hangul Jamo character, zero width (set above), a modifier character
        // (with an existing Unicode character) or a previous ZWJ.
        if !zero_width {
            match hanguljamo_check_state(&last.data, ud) {
                hanguljamo_state::HANGULJAMO_STATE_NOT_COMPOSABLE => return true,
                hanguljamo_state::HANGULJAMO_STATE_CHOSEONG => return false,
                hanguljamo_state::HANGULJAMO_STATE_COMPOSABLE => (),
                hanguljamo_state::HANGULJAMO_STATE_NOT_HANGULJAMO => {
                    if utf8_should_combine(&last.data, ud) || utf8_should_combine(ud, &last.data) {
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
        screen_write_collect_flush(ctx, 0, "screen_write_combine");

        // log_debug("%s: %.*s -> %.*s at %u,%u (offset %u, width %u)", __func__, (int)ud.size, ud.data, (int)last.data.size, last.data.data, cx - n, cy, n, last.data.width);

        // Append the data. (The sizes are checked above: they fit in the data.)
        let (at, add) = (last.data.size as usize, ud.size as usize);
        if let (Some(to), Some(from)) = (last.data.data.get_mut(at..at + add), ud.data.get(..add)) {
            to.copy_from_slice(from);
        }
        last.data.size += ud.size;

        // Force the width to 2 for modifiers and variation selector.
        if last.data.width == 1 && force_wide {
            last.data.width = 2;
            n = 2;
            cx += 1;
        } else {
            force_wide = false;
        }

        // Set the new cell.
        grid_view_set_cell(&mut *gd, cx - n, cy, &last);
        if force_wide {
            grid_view_set_padding(&mut *gd, cx - 1, cy, last.bg);
        }

        // Check if all of this character is visible. No character will be obscured in the middle,
        // only on left or right, but there could be an empty range in the visible ranges so we add
        // them all up. If part of it is obscured, it is not redrawn (the screen is changed).
        let vis: u32 = screen_write_visible_ranges(ctx, cx - n, cy, n)
            .iter()
            .map(|&(_, width)| width)
            .sum();
        if vis < n {
            return true;
        }

        // Redraw the combined cell. If forcing the cell to width 2, reset the
        // cached cursor position in the tty, since we don't really know
        // whether the terminal thought the character was width 1 or width 2
        // and what it is going to do now.
        screen_write_set_cursor(ctx, cx as i32 - n as i32, cy as i32);
        screen_write_initctx(ctx, &raw mut ttyctx, 0, 0);
        ttyctx.cell = &raw const last;
        if force_wide {
            ttyctx.flags |= tty_ctx_flags::TTY_CTX_CELL_INVALIDATE;
        }
        if screen_write_should_draw_line(ctx, cy) {
            tty_write(tty_cmd_cell, &raw mut ttyctx);
        }
        screen_write_set_cursor(ctx, cx as i32, cy as i32);

        true
    }
}

// UTF-8 wide characters are a bit of an annoyance. They take up more than one
// cell on the screen, so following cells must not be drawn by marking them as
// padding.
//
// So far, so good. The problem is, when overwriting a padding cell, or a UTF-8
// character, it is necessary to also overwrite any other cells which covered
// by the same character.

/// Clear the padding cells around the cell `gc` at the cursor, which a cell of `width` cells is
/// going to overwrite. Gives true if a cell was cleared.
pub unsafe fn screen_write_overwrite(
    ctx: *mut screen_write_ctx,
    gc: &grid_cell,
    width: u32,
) -> bool {
    // SAFETY: the contract of the module.
    unsafe {
        let s = (*ctx).s;
        let gd = screen_grid(s);

        let mut done = false;

        if gc.flags.intersects(grid_flag::PADDING) {
            // A padding cell, so clear any following and leading padding
            // cells back to the character. Don't overwrite the current
            // cell as that happens later anyway.
            let mut xx = (*s).cx + 1;
            while {
                xx -= 1;
                xx > 0
            } {
                let tmp_gc = grid_view_get_cell(&*gd, xx, (*s).cy);
                if !tmp_gc.flags.intersects(grid_flag::PADDING) {
                    break;
                }
                // log_debug("%s: padding at %u,%u", __func__, xx, (*s).cy);
                screen_write_clear_cell(&mut *gd, xx, (*s).cy);
            }

            // Overwrite the character at the start of this padding.
            // log_debug("%s: character at %u,%u", __func__, xx, (*s).cy);
            screen_write_clear_cell(&mut *gd, xx, (*s).cy);
            done = true;
        }

        // Overwrite any padding cells that belong to any UTF-8 characters
        // we'll be overwriting with the current character.
        if width != 1 || gc.data.width != 1 || gc.flags.intersects(grid_flag::PADDING) {
            let mut xx = (*s).cx + width - 1;
            while {
                xx += 1;
                xx < screen_size_x(s)
            } {
                let tmp_gc = grid_view_get_cell(&*gd, xx, (*s).cy);
                if !tmp_gc.flags.intersects(grid_flag::PADDING) {
                    break;
                }
                // log_debug("%s: overwrite at %u,%u", __func__, xx, (*s).cy);
                screen_write_clear_cell(&mut *gd, xx, (*s).cy);
                done = true;
            }
        }

        done
    }
}

/// Set external clipboard.
pub unsafe fn screen_write_setselection(
    ctx: *mut screen_write_ctx,
    flags: *const u8,
    str: *mut u8,
    len: u32,
) {
    // SAFETY: the contract of the module. `flags` and `str` (`len` bytes) stay valid for reads
    // until the call ends: `ttyctx` only holds the pointers for the `tty_write` of this call.
    unsafe {
        let mut ttyctx = screen_write_new_ttyctx();

        screen_write_initctx(ctx, &raw mut ttyctx, 0, 0);
        ttyctx.data = tty_ctx_data::Sel {
            clip: flags,
            data: str,
            size: len as usize,
        };

        tty_write(tty_cmd_setselection, &raw mut ttyctx);
    }
}

/// Write unmodified string.
pub unsafe fn screen_write_rawstring(
    ctx: *mut screen_write_ctx,
    str: *mut u8,
    len: u32,
    allow_invisible_panes: i32,
) {
    // SAFETY: the contract of the module. `str` (`len` bytes) stays valid for reads until the call
    // ends: `ttyctx` only holds the pointer for the `tty_write` of this call.
    unsafe {
        let mut ttyctx = screen_write_new_ttyctx();

        screen_write_initctx(ctx, &raw mut ttyctx, 0, 0);
        if allow_invisible_panes != 0 {
            ttyctx.flags |= tty_ctx_flags::TTY_CTX_INVISIBLE_PANES;
        }
        ttyctx.data = tty_ctx_data::Data {
            data: str,
            size: len as usize,
        };

        tty_write(tty_cmd_rawstring, &raw mut ttyctx);
    }
}

/// Write a SIXEL image.
#[cfg(feature = "sixel")]
pub(crate) unsafe fn screen_write_sixelimage(
    ctx: *mut screen_write_ctx,
    mut si: Box<sixel_image>,
    bg: u32,
) {
    use crate::image_::{image_scroll_up, image_store};
    use crate::image_sixel::{sixel_scale, sixel_size_in_cells};

    // SAFETY: the contract of the module. The grid is used through `gd` for one call at a time, and
    // no such reference is live across `screen_write_collect_scroll`, the cursor moves or
    // `tty_write`.
    unsafe {
        let s = (*ctx).s;
        let gd = screen_grid(s);
        let mut ttyctx = screen_write_new_ttyctx();

        let sx: u32;
        let mut sy: u32;
        let cx: u32 = (*s).cx;
        let cy: u32 = (*s).cy;

        if screen_size_y(s) == 1 {
            return;
        }

        let (mut x, mut y) = sixel_size_in_cells(&si);
        if x > screen_size_x(s) || y > screen_size_y(s) - 1 {
            if x > screen_size_x(s) - cx {
                sx = screen_size_x(s) - cx;
            } else {
                sx = x;
            }
            if y > screen_size_y(s) - 1 {
                sy = screen_size_y(s) - 1;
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

        sy = screen_size_y(s) - cy;
        if sy <= y {
            let lines = y - sy + 1;
            if image_scroll_up(&mut (*s).images, lines) && !(*ctx).wp.is_null() {
                (*(*ctx).wp).flags |= window_pane_flags::PANE_REDRAW;
            }
            for _ in 0..lines {
                grid_view_scroll_region_up(&mut *gd, 0, screen_size_y(s) - 1, bg);
                screen_write_collect_scroll(ctx, bg);
            }
            (*ctx).scrolled += lines;
            if lines > cy {
                screen_write_cursormove(ctx, -1, 0, 0);
            } else {
                screen_write_cursormove(ctx, -1, cy as i32 - lines as i32, 0);
            }
        }
        screen_write_collect_flush(ctx, 0, "screen_write_sixelimage");

        log_debug!("before screen_write_initctx");
        screen_write_initctx(ctx, &raw mut ttyctx, 0, 0);
        log_debug!("before image_store");
        ttyctx.data = tty_ctx_data::Image(image_store(&mut (*s).images, (*s).cx, (*s).cy, si));

        log_debug!("before tty_write");
        tty_write(crate::tty_::tty_cmd_sixelimage, &raw mut ttyctx);

        log_debug!("before screen_write_cursormove");
        screen_write_cursormove(ctx, 0, (cy + y) as i32, 0);
    }
}

/// Turn alternate screen on.
pub unsafe fn screen_write_alternateon(
    ctx: *mut screen_write_ctx,
    gc: *mut grid_cell,
    cursor: i32,
) {
    // SAFETY: the contract of the module (`gc` is valid for reads). The reference to the screen
    // lives for the call of `screen_alternate_on` only.
    unsafe {
        let mut ttyctx = screen_write_new_ttyctx();
        let wp = (*ctx).wp;

        if !wp.is_null() && options_get_number_((*wp).options_ptr(), "alternate-screen") == 0 {
            return;
        }

        screen_write_collect_flush(ctx, 0, "screen_write_alternateon");
        if !screen_alternate_on(&mut *(*ctx).s, &*gc, cursor != 0) {
            return;
        }
        if !wp.is_null() {
            let pending = !(*wp).resize_queue.is_empty();
            window_pane_clear_resizes_id(PaneId((*wp).id), false);
            (*wp).resize_timer.del();
            layout_fix_panes(window_id_of((*wp).window), None);
            if pending || !(*wp).resize_queue.is_empty() {
                window_pane_send_resize(wp, (*wp).sx, (*wp).sy);
                window_pane_clear_resizes_id(PaneId((*wp).id), false);
            }
            server_redraw_window_borders((*wp).window);
        }

        screen_write_initctx(ctx, &raw mut ttyctx, 1, 0);
        if let Some(redraw_cb) = ttyctx.redraw_cb {
            redraw_cb(&raw const ttyctx);
        }
    }
}

/// Turn alternate screen off.
pub unsafe fn screen_write_alternateoff(
    ctx: *mut screen_write_ctx,
    gc: *mut grid_cell,
    cursor: i32,
) {
    // SAFETY: the contract of the module (`gc` is valid for reads). The reference to the screen
    // lives for the call of `screen_alternate_off` only.
    unsafe {
        let mut ttyctx = screen_write_new_ttyctx();
        let wp = (*ctx).wp;
        if !wp.is_null() && options_get_number_((*wp).options_ptr(), "alternate-screen") == 0 {
            return;
        }

        screen_write_collect_flush(ctx, 0, "screen_write_alternateoff");
        if !screen_alternate_off(&mut *(*ctx).s, gc.as_mut(), cursor != 0) {
            return;
        }
        if !wp.is_null() {
            layout_fix_panes(window_id_of((*wp).window), None);
            server_redraw_window_borders((*wp).window);
        }

        screen_write_initctx(ctx, &raw mut ttyctx, 1, 0);
        if let Some(redraw_cb) = ttyctx.redraw_cb {
            redraw_cb(&raw mut ttyctx);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tty_ctx_data_zeroed_is_no_count() {
        let ttyctx = screen_write_new_ttyctx();
        assert_eq!(ttyctx.data.n(), 0);
        assert!(ttyctx.set_client_cb.is_none() && ttyctx.redraw_cb.is_none());
        assert_eq!(tty_ctx_data::N(7).n(), 7);
        assert_eq!(
            tty_ctx_data::Data {
                data: std::ptr::null(),
                size: 3
            }
            .n(),
            0
        );
    }

    /// A one line screen (no options needed) with `text` in its cells.
    unsafe fn line_screen(sx: u32, text: &[u8]) -> screen {
        // SAFETY: all zero bytes are a valid screen (the module relies on it), and the grid is set
        // before it is read.
        unsafe {
            let mut s: screen = zeroed();
            s.grid = Some(grid_create(sx, 1, 0));
            for (x, ch) in text.iter().enumerate() {
                let mut gc: grid_cell = GRID_DEFAULT_CELL;
                utf8_set(&mut gc.data, *ch);
                grid_set_cell(&mut *screen_grid(&raw const s), x as u32, 0, &gc);
            }
            s
        }
    }

    /// The first byte of each of the `n` cells of the line of `s`.
    unsafe fn line_text(s: &screen, n: u32) -> Vec<u8> {
        // SAFETY: `s` has a grid with a line of `n` cells (the caller's contract).
        unsafe {
            (0..n)
                .map(|x| grid_get_cell(&*screen_grid(s), x, 0).data.data[0])
                .collect()
        }
    }

    /// Copy `nx` cells of a line with `src` to a line with `dst`: what the target holds.
    fn fast_copy(src: &[u8], dst: &[u8], nx: u32) -> Vec<u8> {
        // SAFETY: the screens and their grids live until the end of the call; the
        // context has no pane, so nothing is written to a terminal.
        unsafe {
            let mut s = line_screen(8, src);
            let mut d = line_screen(8, dst);
            let mut ctx: screen_write_ctx = zeroed();
            ctx.s = &raw mut d;
            screen_write_fast_copy(&raw mut ctx, &raw mut s, 0, 0, nx, 1);
            // The grids of `s` and `d` are dropped with them.
            line_text(&d, 8)
        }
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

    /// A cell with the byte `ch` as its text.
    fn byte_cell(ch: u8) -> grid_cell {
        let mut gc = GRID_DEFAULT_CELL;
        utf8_set(&mut gc.data, ch);
        gc
    }

    #[test]
    fn a_writer_writes_cells_and_copies_from_a_screen() {
        // SAFETY: `line_screen` gives screens with a grid of one line, and `line_text` reads
        // cells of it.
        unsafe {
            let mut s = line_screen(8, b"");
            let mut src = line_screen(8, b"xyz");
            {
                let mut w = ScreenWriter::start(&mut s);
                w.cell(&byte_cell(b'a'));
                w.cell(&byte_cell(b'b'));
                assert_eq!(w.screen().cx, 2);
                w.fast_copy(&mut src, 0, 0, 3, 1);
                assert_eq!(w.screen().cx, 2);
            }
            assert_eq!(line_text(&s, 6), b"abxyz ");
        }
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

    fn run(x: u32, used: u32, clear: bool, wrapped: bool) -> screen_write_citem {
        screen_write_citem {
            x,
            used,
            wrapped,
            type_: if clear {
                screen_write_citem_type::Clear
            } else {
                screen_write_citem_type::Text
            },
            ..screen_write_citem::default()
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
        cl.insert_clear(1, 0, 8);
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
}
