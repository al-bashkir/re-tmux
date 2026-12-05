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
use crate::options_::options_get_number_;
use crate::*;

#[repr(i32)]
#[derive(Copy, Clone, Default, Eq, PartialEq)]
pub enum screen_write_citem_type {
    #[default]
    Text,
    Clear,
}

impl_tailq_entry!(screen_write_citem, entry, tailq_entry<screen_write_citem>);
#[repr(C)]
pub struct screen_write_citem {
    x: u32,
    wrapped: bool,

    type_: screen_write_citem_type,
    used: u32,
    bg: u32,

    gc: grid_cell,

    entry: tailq_entry<screen_write_citem>,
}

#[repr(C)]
pub struct screen_write_cline {
    data: *mut u8,
    items: tailq_head<screen_write_citem>,
}

pub static mut SCREEN_WRITE_CITEM_FREELIST: tailq_head<screen_write_citem> =
    TAILQ_HEAD_INITIALIZER!(SCREEN_WRITE_CITEM_FREELIST);

unsafe fn screen_write_get_citem() -> NonNull<screen_write_citem> {
    unsafe {
        if let Some(ci) = NonNull::new(tailq_first(&raw mut SCREEN_WRITE_CITEM_FREELIST)) {
            tailq_remove(&raw mut SCREEN_WRITE_CITEM_FREELIST, ci.as_ptr());
            memset0(ci.as_ptr());
            return ci;
        }
        NonNull::new(xcalloc1::<screen_write_citem>()).unwrap()
    }
}

unsafe fn screen_write_free_citem(ci: *mut screen_write_citem) {
    unsafe {
        tailq_insert_tail(&raw mut SCREEN_WRITE_CITEM_FREELIST, ci);
    }
}

unsafe extern "C-unwind" fn screen_write_offset_timer(_fd: i32, _events: i16, w: NonNull<window>) {
    unsafe {
        tty_update_window_offset(w.as_ptr());
    }
}

/// Set cursor position.
unsafe fn screen_write_set_cursor(ctx: *mut screen_write_ctx, mut cx: i32, mut cy: i32) {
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

        if event_initialized(&raw mut (*w).offset_timer) == 0 {
            evtimer_set(
                &raw mut (*w).offset_timer,
                screen_write_offset_timer,
                NonNull::new_unchecked(w),
            );
        }
        if evtimer_pending(&raw mut (*w).offset_timer, null_mut()) == 0 {
            evtimer_add(&raw mut (*w).offset_timer, &raw const tv);
        }
    }
}

/// Do a full redraw.
unsafe fn screen_write_redraw_cb(ttyctx: *const tty_ctx) {
    unsafe {
        let wp: *mut window_pane = (*ttyctx).arg.cast();

        if !wp.is_null() {
            (*wp).flags |= window_pane_flags::PANE_REDRAW;
        }
    }
}

/// Update context for client.
unsafe fn screen_write_set_client_cb(ttyctx: *mut tty_ctx, c: *mut client) -> i32 {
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
        if (*wp).layout_cell.is_null() {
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

        (*ttyctx).rxoff = (*wp).xoff as u32;
        (*ttyctx).xoff = (*wp).xoff as u32;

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
            wp = tailq_prev::<_, _, discr_zentry>(wp);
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
    unsafe {
        let s = (*ctx).s;
        let sx = screen_size_x(s);
        let mut ngc: grid_cell = zeroed();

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
            if gc.flags.intersects(grid_flag::SELECTED)
                && screen_select_cell(s, &raw mut ngc, &raw const gc)
            {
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
    unsafe {
        if (*wp).sync_dirty.is_null() {
            return;
        }

        let s = &raw mut (*wp).base;
        let mut ctx: screen_write_ctx = zeroed();
        let mut ttyctx: tty_ctx = zeroed();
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
pub unsafe fn screen_write_make_list(s: *mut screen) {
    unsafe {
        (*s).write_list = xcalloc_(screen_size_y(s) as usize).as_ptr();
        for y in 0..screen_size_y(s) {
            tailq_init(&raw mut (*(*s).write_list.add(y as usize)).items);
        }
    }
}

/// Free write list.
pub unsafe fn screen_write_free_list(s: *mut screen) {
    unsafe {
        for y in 0..screen_size_y(s) {
            let cl = (*s).write_list.add(y as usize);
            for ci in tailq_foreach(&raw mut (*cl).items).map(NonNull::as_ptr) {
                tailq_remove(&raw mut (*cl).items, ci);
                screen_write_free_citem(ci);
            }
            free_((*cl).data);
        }
        free_((*s).write_list);
    }
}

/// Set up for writing.
unsafe fn screen_write_init(ctx: *mut screen_write_ctx, s: *mut screen) {
    unsafe {
        memset0(ctx);

        (*ctx).s = s;

        if (*(*ctx).s).write_list.is_null() {
            screen_write_make_list((*ctx).s);
        }
        (*ctx).item = screen_write_get_citem().as_ptr();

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
    unsafe {
        screen_write_init(ctx, s);

        if log_get_level() != 0 {
            // log_debug("%s: size %ux%u, no pane", __func__, screen_size_x((*ctx).s), screen_size_y((*ctx).s));
        }
    }
}

/// Finish writing.
pub unsafe fn screen_write_stop(ctx: *mut screen_write_ctx) {
    unsafe {
        screen_write_collect_end(ctx);
        screen_write_collect_flush(ctx, 0, "screen_write_stop");

        screen_write_free_citem((*ctx).item);
    }
}

/// Reset screen state.
pub unsafe fn screen_write_reset(ctx: *mut screen_write_ctx) {
    unsafe {
        let s = (*ctx).s;

        screen_reset_tabs(s);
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
    unsafe {
        let mut gc: grid_cell = zeroed();
        memcpy__(&raw mut gc, gcp);

        utf8_set(&mut gc.data, ch);
        screen_write_cell(ctx, &raw mut gc);
    }
}

macro_rules! screen_write_strlen {
   ($fmt:literal $(, $args:expr)* $(,)?) => {
        crate::screen_write::screen_write_strlen_(format_args!($fmt $(, $args)*))
    };
}
pub(crate) use screen_write_strlen;
/// Calculate string length.
pub unsafe fn screen_write_strlen_(args: std::fmt::Arguments) -> usize {
    unsafe {
        let mut ud: utf8_data = zeroed();

        let mut size: usize = 0;

        let mut msg = args.to_string();
        msg.push('\0');
        let mut ptr: *mut u8 = msg.as_mut_ptr();

        while *ptr != b'\0' {
            if *ptr > 0x7f && utf8_open(&mut ud, *ptr) == utf8_state::UTF8_MORE {
                ptr = ptr.add(1);

                let left = strlen(ptr.cast());
                if left < ud.size as usize - 1 {
                    break;
                }
                let mut more: utf8_state;
                while {
                    more = utf8_append(&mut ud, *ptr);
                    more == utf8_state::UTF8_MORE
                } {
                    ptr = ptr.add(1);
                }
                ptr = ptr.add(1);

                if more == utf8_state::UTF8_DONE {
                    size += ud.width as usize;
                }
            } else {
                if *ptr == b'\t' || (*ptr > 0x1f && *ptr < 0x7f) {
                    size += 1;
                }
                ptr = ptr.add(1);
            }
        }

        size
    }
}

macro_rules! screen_write_text {
   ($ctx:expr, $cx:expr, $width: expr, $lines: expr, $more: expr, $gcp: expr, $fmt:literal $(, $args:expr)* $(,)?) => {
        crate::screen_write::screen_write_text_($ctx, $cx, $width, $lines, $more, $gcp, format_args!($fmt $(, $args)*))
    };
}
pub(crate) use screen_write_text;

/// Write string wrapped over lines.
pub unsafe fn screen_write_text_(
    ctx: *mut screen_write_ctx,
    cx: u32,
    width: u32,
    lines: u32,
    more: i32,
    gcp: *const grid_cell,
    args: std::fmt::Arguments,
) -> bool {
    unsafe {
        let more = more != 0;
        let s = (*ctx).s;
        let cy = (*s).cy;
        let mut idx = 0;

        let mut gc: grid_cell = zeroed();
        memcpy__(&raw mut gc, gcp);

        // The text ends at a NUL, as a C string does.
        let tmp = args.to_string();
        let text = utf8_from_bytes(tmp.split('\0').next().unwrap_or_default().as_bytes());
        let is = |i: usize, ch: u8| text.get(i).is_some_and(|t| t.size == 1 && t.data[0] == ch);

        let mut left = (cx + width) - (*s).cx;
        loop {
            // Find the end of what can fit on the line.
            let mut at = 0;
            let mut end = idx;
            while let Some(t) = text.get(end) {
                if is(end, b'\n') {
                    break;
                }
                if at + t.width as u32 > left {
                    break;
                }
                at += t.width as u32;
                end += 1;
            }

            // If we're on a space, that's the end. If not, walk back to
            // try and find one.
            let next = if end >= text.len() {
                end
            } else if is(end, b'\n') || is(end, b' ') {
                end + 1
            } else {
                let mut i = end;
                while i > idx {
                    if is(i, b' ') {
                        break;
                    }
                    i -= 1;
                }
                if i != idx {
                    end = i;
                    i + 1
                } else {
                    end
                }
            };

            // Print the line.
            for t in text.get(idx..end).unwrap_or_default() {
                utf8_copy(&mut gc.data, t);
                screen_write_cell(ctx, &gc);
            }

            // If at the bottom, stop.
            idx = next;
            if (*s).cy == cy + lines - 1 || idx >= text.len() {
                break;
            }

            screen_write_cursormove(ctx, cx as i32, (*s).cy as i32 + 1, 0);
            left = width;
        }

        // Fail if on the last line and there is more to come or at the end, or
        // if the text was not entirely consumed.
        if ((*s).cy == cy + lines - 1 && (!more || (*s).cx == cx + width)) || idx < text.len() {
            return false;
        }

        // If no more to come, move to the next line. Otherwise, leave on
        // the same line (except if at the end).
        if !more || (*s).cx == cx + width {
            screen_write_cursormove(ctx, cx as i32, (*s).cy as i32 + 1, 0);
        }
        true
    }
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
    unsafe {
        let mut gc: grid_cell = zeroed();
        let ud: *mut utf8_data = &raw mut gc.data;
        let mut size: usize = 0;

        memcpy__(&raw mut gc, gcp);
        let mut msg = args.to_string();
        msg.push('\0');

        let mut ptr: *mut u8 = msg.as_mut_ptr();
        while *ptr != b'\0' {
            if *ptr > 0x7f && utf8_open(&mut *ud, *ptr) == utf8_state::UTF8_MORE {
                ptr = ptr.add(1);

                let left = strlen(ptr.cast());
                if left < (*ud).size as usize - 1 {
                    break;
                }
                let mut more: utf8_state;
                while {
                    more = utf8_append(&mut *ud, *ptr);
                    more == utf8_state::UTF8_MORE
                } {
                    ptr = ptr.add(1);
                }
                ptr = ptr.add(1);

                if more != utf8_state::UTF8_DONE {
                    continue;
                }
                if maxlen > 0 && size + (*ud).width as usize > maxlen as usize {
                    while size < maxlen as usize {
                        screen_write_putc(ctx, &raw const gc, b' ');
                        size += 1;
                    }
                    break;
                }
                size += (*ud).width as usize;
                screen_write_cell(ctx, &raw const gc);
            } else {
                if maxlen > 0 && size + 1 > maxlen as usize {
                    break;
                }

                if *ptr == b'\x01' {
                    gc.attr ^= grid_attr::GRID_ATTR_CHARSET;
                } else if *ptr == b'\n' {
                    screen_write_linefeed(ctx, false, 8);
                    screen_write_carriagereturn(ctx);
                } else if *ptr == b'\t' || (*ptr > 0x1f && *ptr < 0x7f) {
                    size += 1;
                    screen_write_putc(ctx, &gc, *ptr);
                }
                ptr = ptr.add(1);
            }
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
    unsafe {
        let s = (*ctx).s;
        let mut ttyctx: tty_ctx = zeroed();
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
unsafe fn screen_write_box_border_set(lines: box_lines, cell_type: cell_type, gc: *mut grid_cell) {
    unsafe {
        match lines {
            box_lines::BOX_LINES_NONE => (),
            box_lines::BOX_LINES_DOUBLE => {
                (*gc).attr &= !grid_attr::GRID_ATTR_CHARSET;
                utf8_copy(&mut (*gc).data, tty_acs_double_borders(cell_type));
            }
            box_lines::BOX_LINES_HEAVY => {
                (*gc).attr &= !grid_attr::GRID_ATTR_CHARSET;
                utf8_copy(&mut (*gc).data, tty_acs_heavy_borders(cell_type));
            }
            box_lines::BOX_LINES_ROUNDED => {
                (*gc).attr &= !grid_attr::GRID_ATTR_CHARSET;
                utf8_copy(&mut (*gc).data, tty_acs_rounded_borders(cell_type));
            }
            box_lines::BOX_LINES_SIMPLE => {
                (*gc).attr &= !grid_attr::GRID_ATTR_CHARSET;
                utf8_set(&mut (*gc).data, SIMPLE_BORDERS[cell_type as usize]);
            }
            box_lines::BOX_LINES_PADDED => {
                (*gc).attr &= !grid_attr::GRID_ATTR_CHARSET;
                utf8_set(&mut (*gc).data, PADDED_BORDERS[cell_type as usize]);
            }
            box_lines::BOX_LINES_SINGLE | box_lines::BOX_LINES_DEFAULT => {
                (*gc).attr |= grid_attr::GRID_ATTR_CHARSET;
                utf8_set(&mut (*gc).data, CELL_BORDERS[cell_type as usize]);
            }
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
    unsafe {
        let s: *mut screen = (*ctx).s;
        let mut gc: grid_cell = zeroed();
        // u_int cx, cy, i;

        let cx = (*s).cx;
        let cy = (*s).cy;

        if !border_gc.is_null() {
            memcpy__(&raw mut gc, border_gc);
        } else {
            memcpy__(&raw mut gc, &raw const GRID_DEFAULT_CELL);
        }
        gc.attr |= grid_attr::GRID_ATTR_CHARSET;

        if left != 0 {
            screen_write_box_border_set(lines, cell_type::CELL_URD, &raw mut gc);
        } else {
            screen_write_box_border_set(lines, cell_type::CELL_LR, &raw mut gc);
        }
        screen_write_cell(ctx, &gc);

        screen_write_box_border_set(lines, cell_type::CELL_LR, &raw mut gc);
        for _ in 1..(nx - 1) {
            screen_write_cell(ctx, &raw mut gc);
        }

        if right != 0 {
            screen_write_box_border_set(lines, cell_type::CELL_ULD, &raw mut gc);
        } else {
            screen_write_box_border_set(lines, cell_type::CELL_LR, &raw mut gc);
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
    unsafe {
        let s = (*ctx).s;
        let mut gc: grid_cell = zeroed();

        let cx = (*s).cx;
        let cy = (*s).cy;

        if gcp.is_null() {
            memcpy__(&raw mut gc, &raw const GRID_DEFAULT_CELL);
        } else {
            memcpy__(&raw mut gc, gcp);
        }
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

/// Draw a menu on screen.
pub unsafe fn screen_write_menu(
    ctx: *mut screen_write_ctx,
    menu: *mut menu,
    choice: i32,
    lines: box_lines,
    menu_gc: *const grid_cell,
    border_gc: *const grid_cell,
    choice_gc: *const grid_cell,
) {
    unsafe {
        let s = (*ctx).s;
        let mut default_gc: grid_cell = zeroed();
        let mut gc = &raw const default_gc;

        // u_int cx, cy, i, j;
        let width = (*menu).width;

        let cx = (*s).cx;
        let cy = (*s).cy;

        memcpy__(&raw mut default_gc, menu_gc);

        screen_write_box(
            ctx,
            (*menu).width + 4,
            (*menu).items.len() as u32 + 2,
            lines,
            border_gc,
            Some(&(*menu).title),
        );

        for (i, item) in (*menu).items.iter_mut().enumerate() {
            let name: &str = &item.name;
            // TODO double check this name.is_empty() was previously name.is_null()
            if name.is_empty() {
                screen_write_cursormove(ctx, cx as i32, (cy + 1 + i as u32) as i32, 0);
                screen_write_hline(ctx, width + 4, 1, 1, lines, border_gc);
                continue;
            }

            if choice >= 0 && i as u32 == choice as u32 && !name.starts_with('-') {
                gc = choice_gc;
            }

            screen_write_cursormove(ctx, cx as i32 + 1, (cy + 1 + i as u32) as i32, 0);
            for _ in 0..(width + 2) {
                screen_write_putc(ctx, gc, b' ');
            }

            screen_write_cursormove(ctx, cx as i32 + 2, (cy + 1 + i as u32) as i32, 0);
            if let Some(stripped) = name.strip_prefix('-') {
                default_gc.attr |= grid_attr::GRID_ATTR_DIM;
                format_draw(ctx, gc, width, stripped, null_mut(), 0);
                default_gc.attr &= !grid_attr::GRID_ATTR_DIM;
                continue;
            }

            format_draw(ctx, gc, width, name, null_mut(), 0);
            gc = &raw mut default_gc;
        }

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
    unsafe {
        let s = (*ctx).s;
        let mut gc: grid_cell = zeroed();

        let cx = (*s).cx;
        let cy = (*s).cy;

        if !gcp.is_null() {
            memcpy__(&raw mut gc, gcp);
        } else {
            memcpy__(&raw mut gc, &raw const GRID_DEFAULT_CELL);
        }

        gc.attr |= grid_attr::GRID_ATTR_CHARSET;
        gc.flags |= grid_flag::NOPALETTE;

        // Draw top border
        screen_write_box_border_set(lines, cell_type::CELL_RD, &raw mut gc);
        screen_write_cell(ctx, &raw const gc);
        screen_write_box_border_set(lines, cell_type::CELL_LR, &raw mut gc);
        for _ in 1..(nx - 1) {
            screen_write_cell(ctx, &raw const gc);
        }
        screen_write_box_border_set(lines, cell_type::CELL_LD, &raw mut gc);
        screen_write_cell(ctx, &raw const gc);

        // Draw bottom border
        screen_write_set_cursor(ctx, cx as i32, (cy + ny - 1) as i32);
        screen_write_box_border_set(lines, cell_type::CELL_RU, &raw mut gc);
        screen_write_cell(ctx, &gc);
        screen_write_box_border_set(lines, cell_type::CELL_LR, &raw mut gc);
        for _ in 1..(nx - 1) {
            screen_write_cell(ctx, &raw const gc);
        }
        screen_write_box_border_set(lines, cell_type::CELL_LU, &raw mut gc);
        screen_write_cell(ctx, &raw const gc);

        // Draw sides
        screen_write_box_border_set(lines, cell_type::CELL_UD, &raw mut gc);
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
            format_draw(ctx, &raw const gc, nx - 4, title, null_mut(), 0);
        }

        screen_write_set_cursor(ctx, cx as i32, cy as i32);
    }
}

/// Write a preview version of a window. Assumes target area is big enough and already cleared.
pub unsafe fn screen_write_preview(ctx: *mut screen_write_ctx, src: *mut screen, nx: u32, ny: u32) {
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
    unsafe {
        let s = (*ctx).s;

        (*s).mode &= !mode;

        if log_get_level() != 0 {
            // log_debug("%s: %s", __func__, screen_mode_to_string(mode));
        }
    }
}

/// Sync timeout callback.
unsafe extern "C-unwind" fn screen_write_sync_callback(
    _fd: i32,
    _events: i16,
    wp: NonNull<window_pane>,
) {
    unsafe {
        let wp = wp.as_ptr();

        log_debug!(
            "screen_write_sync_callback: %{} sync timer expired",
            (*wp).id
        );
        evtimer_del(&raw mut (*wp).sync_timer);

        if (*wp).base.mode.intersects(mode_flag::MODE_SYNC) {
            (*wp).base.mode &= !mode_flag::MODE_SYNC;
            screen_write_flush_dirty(wp);
        }
    }
}

/// Start sync mode.
pub unsafe fn screen_write_start_sync(wp: *mut window_pane) {
    unsafe {
        let tv = timeval {
            tv_sec: 1,
            tv_usec: 0,
        };

        if wp.is_null() {
            return;
        }

        (*wp).base.mode |= mode_flag::MODE_SYNC;
        if event_initialized(&raw mut (*wp).sync_timer) == 0 {
            evtimer_set(
                &raw mut (*wp).sync_timer,
                screen_write_sync_callback,
                NonNull::new_unchecked(wp),
            );
        }
        evtimer_add(&raw mut (*wp).sync_timer, &tv);

        log_debug!("screen_write_start_sync: %{} started sync mode", (*wp).id);
    }
}

/// Stop sync mode.
pub unsafe fn screen_write_stop_sync(wp: *mut window_pane) {
    unsafe {
        if wp.is_null() || !(*wp).base.mode.intersects(mode_flag::MODE_SYNC) {
            return;
        }

        if event_initialized(&raw mut (*wp).sync_timer) != 0 {
            evtimer_del(&raw mut (*wp).sync_timer);
        }
        (*wp).base.mode &= !mode_flag::MODE_SYNC;

        screen_write_flush_dirty(wp);

        log_debug!("screen_write_stop_sync: %{} stopped sync mode", (*wp).id);
    }
}

/// Flush pending output before clearing sync mode (C b2de803871, taken early: without it the
/// cells that arrive in the same read as the end of the update are drawn outside of it).
pub unsafe fn screen_write_end_sync(ctx: *mut screen_write_ctx) {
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

/// Cursor up by ny.
pub unsafe fn screen_write_cursorup(ctx: *mut screen_write_ctx, mut ny: u32) {
    unsafe {
        let s = (*ctx).s;
        let mut cx: u32 = (*s).cx;
        let mut cy: u32 = (*s).cy;

        if ny == 0 {
            ny = 1;
        }

        if cy < (*s).rupper {
            // Above region.
            if ny > cy {
                ny = cy;
            }
        } else {
            // Below region.
            if ny > cy - (*s).rupper {
                ny = cy - (*s).rupper;
            }
        }
        if cx == screen_size_x(s) {
            cx -= 1;
        }

        cy -= ny;

        screen_write_set_cursor(ctx, cx as i32, cy as i32);
    }
}

/// Cursor down by ny.
pub unsafe fn screen_write_cursordown(ctx: *mut screen_write_ctx, mut ny: u32) {
    unsafe {
        let s: *mut screen = (*ctx).s;
        let mut cx: u32 = (*s).cx;
        let mut cy: u32 = (*s).cy;

        if ny == 0 {
            ny = 1;
        }

        if cy > (*s).rlower {
            // Below region.
            if ny > screen_size_y(s) - 1 - cy {
                ny = screen_size_y(s) - 1 - cy;
            }
        } else {
            // Above region.
            if ny > (*s).rlower - cy {
                ny = (*s).rlower - cy;
            }
        }
        if cx == screen_size_x(s) {
            cx -= 1;
        } else if ny == 0 {
            return;
        }

        cy += ny;

        screen_write_set_cursor(ctx, cx as i32, cy as i32);
    }
}

/// Cursor right by nx.
pub unsafe fn screen_write_cursorright(ctx: *mut screen_write_ctx, mut nx: u32) {
    unsafe {
        let s = (*ctx).s;
        let mut cx: u32 = (*s).cx;
        let cy: u32 = (*s).cy;

        if nx == 0 {
            nx = 1;
        }

        if nx > screen_size_x(s) - 1 - cx {
            nx = screen_size_x(s) - 1 - cx;
        }
        if nx == 0 {
            return;
        }

        cx += nx;

        screen_write_set_cursor(ctx, cx as i32, cy as i32);
    }
}

/// Cursor left by nx.
pub unsafe fn screen_write_cursorleft(ctx: *mut screen_write_ctx, mut nx: u32) {
    unsafe {
        let s = (*ctx).s;
        let mut cx: u32 = (*s).cx;
        let cy: u32 = (*s).cy;

        if nx == 0 {
            nx = 1;
        }

        if nx > cx {
            nx = cx;
        }
        if nx == 0 {
            return;
        }

        cx -= nx;

        screen_write_set_cursor(ctx, cx as i32, cy as i32);
    }
}

/// Backspace; cursor left unless at start of wrapped line when can move up.
pub unsafe fn screen_write_backspace(ctx: *mut screen_write_ctx) {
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
    unsafe {
        let s = (*ctx).s;
        let mut ttyctx: tty_ctx = zeroed();
        let mut gc: grid_cell = zeroed();

        memcpy__(&raw mut gc, &raw const GRID_DEFAULT_CELL);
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
    unsafe {
        let s = (*ctx).s;
        let mut ttyctx: tty_ctx = zeroed();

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
    unsafe {
        let s = (*ctx).s;
        let mut ttyctx: tty_ctx = zeroed();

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
    unsafe {
        let s = (*ctx).s;
        let mut ttyctx: tty_ctx = zeroed();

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
    unsafe {
        let s = (*ctx).s;
        let gd = screen_grid(s);
        let mut ttyctx: tty_ctx = zeroed();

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
    unsafe {
        let s = (*ctx).s;
        let gd = screen_grid(s);
        let mut ttyctx: tty_ctx = zeroed();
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
    unsafe {
        let s = (*ctx).s;
        let sx = screen_size_x(s);
        let ci = (*ctx).item;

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
        (*ci).x = 0;
        (*ci).used = sx;
        (*ci).type_ = screen_write_citem_type::Clear;
        (*ci).bg = bg;
        tailq_insert_tail(
            &raw mut (*(*(*ctx).s).write_list.add((*s).cy as usize)).items,
            ci,
        );
        (*ctx).item = screen_write_get_citem().as_ptr();
    }
}

/// Clear to end of line from cursor.
pub unsafe fn screen_write_clearendofline(ctx: *mut screen_write_ctx, bg: u32) {
    unsafe {
        let s = (*ctx).s;
        let sx = screen_size_x(s);
        let ci = (*ctx).item;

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

        (*ci).x = (*s).cx;
        (*ci).used = sx - (*s).cx;
        (*ci).type_ = screen_write_citem_type::Clear;
        (*ci).bg = bg;
        screen_write_collect_insert(ctx, ci);
    }
}

/// Clear to start of line from cursor.
pub unsafe fn screen_write_clearstartofline(ctx: *mut screen_write_ctx, bg: u32) {
    unsafe {
        let s = (*ctx).s;
        let sx = screen_size_x(s);
        let ci = (*ctx).item;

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

        (*ci).x = 0;
        (*ci).used = (*s).cx + 1;
        (*ci).type_ = screen_write_citem_type::Clear;
        (*ci).bg = bg;
        screen_write_collect_insert(ctx, ci);
    }
}

/// Move cursor to px,py.
pub unsafe fn screen_write_cursormove(
    ctx: *mut screen_write_ctx,
    mut px: i32,
    mut py: i32,
    origin: i32,
) {
    unsafe {
        let s = (*ctx).s;

        if origin != 0 && py != -1 && (*s).mode.intersects(mode_flag::MODE_ORIGIN) {
            if py as u32 > (*s).rlower - (*s).rupper {
                py = (*s).rlower as i32;
            } else {
                py += (*s).rupper as i32;
            }
        }

        if px != -1 && px as u32 > screen_size_x(s) - 1 {
            px = screen_size_x(s) as i32 - 1;
        }
        if py != -1 && py as u32 > screen_size_y(s) - 1 {
            py = screen_size_y(s) as i32 - 1;
        }

        // log_debug("%s: from %u,%u to %u,%u", __func__, (*s).cx, (*s).cy, px, py);
        screen_write_set_cursor(ctx, px, py);
    }
}

/// Reverse index (up with scroll).
pub unsafe fn screen_write_reverseindex(ctx: *mut screen_write_ctx, bg: u32) {
    unsafe {
        let s = (*ctx).s;
        let mut ttyctx: tty_ctx = zeroed();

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

/// Set scroll region.
pub unsafe fn screen_write_scrollregion(
    ctx: *mut screen_write_ctx,
    mut rupper: u32,
    mut rlower: u32,
) {
    unsafe {
        let s = (*ctx).s;

        if rupper > screen_size_y(s) - 1 {
            rupper = screen_size_y(s) - 1;
        }
        if rlower > screen_size_y(s) - 1 {
            rlower = screen_size_y(s) - 1;
        }
        if rupper >= rlower {
            return;
        } // cannot be one line

        screen_write_collect_flush(ctx, 0, "screen_write_scrollregion");

        // Cursor moves to top-left.
        screen_write_set_cursor(ctx, 0, 0);

        (*s).rupper = rupper;
        (*s).rlower = rlower;
    }
}

/// Line feed.
pub unsafe fn screen_write_linefeed(ctx: *mut screen_write_ctx, wrapped: bool, bg: u32) {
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
    unsafe {
        let s = (*ctx).s;
        let gd = screen_grid(s);
        let mut ttyctx: tty_ctx = zeroed();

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
    unsafe {
        screen_write_set_cursor(ctx, 0, -1);
    }
}

/// Clear to end of screen from cursor.
pub unsafe fn screen_write_clearendofscreen(ctx: *mut screen_write_ctx, bg: u32) {
    unsafe {
        let s = (*ctx).s;
        let gd = screen_grid(s);
        let mut ttyctx: tty_ctx = zeroed();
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
            && options_get_number_((*(*ctx).wp).options, "scroll-on-clear") != 0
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
    unsafe {
        let s = (*ctx).s;
        let mut ttyctx: tty_ctx = zeroed();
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
    unsafe {
        let s = (*ctx).s;
        let mut ttyctx: tty_ctx = zeroed();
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
            && options_get_number_((*(*ctx).wp).options, "scroll-on-clear") != 0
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
    unsafe {
        grid_clear_history(&mut *screen_grid((*ctx).s));
    }
}

/// Force a full redraw.
pub unsafe fn screen_write_fullredraw(ctx: *mut screen_write_ctx) {
    unsafe {
        let mut ttyctx: tty_ctx = zeroed();

        screen_write_collect_flush(ctx, 0, "screen_write_fullredraw");

        screen_write_initctx(ctx, &raw mut ttyctx, 1, 0);
        if let Some(redraw_cb) = ttyctx.redraw_cb {
            redraw_cb(&raw const ttyctx);
        }
    }
}

/// Trim collected items.
pub unsafe fn screen_write_collect_trim(
    ctx: *mut screen_write_ctx,
    y: u32,
    x: u32,
    used: u32,
    wrapped: *mut bool,
) -> *mut screen_write_citem {
    unsafe {
        let cl = (*(*ctx).s).write_list.add(y as usize);
        let mut before = null_mut();
        let sx = x;
        let ex = x + used - 1;

        if tailq_empty(&raw const (*cl).items) {
            return null_mut();
        }
        for ci in tailq_foreach(&raw mut (*cl).items).map(NonNull::as_ptr) {
            let csx = (*ci).x;
            let cex = (*ci).x + (*ci).used - 1;

            // Item is entirely before.
            if cex < sx {
                continue;
            } // log_debug("%s: %p %u-%u before %u-%u", __func__, ci, csx, cex, sx, ex);

            // Item is entirely after.
            if csx > ex {
                // log_debug("%s: %p %u-%u after %u-%u", __func__, ci, csx, cex, sx, ex);
                before = ci;
                break;
            }

            // Item is entirely inside.
            if csx >= sx && cex <= ex {
                // log_debug("%s: %p %u-%u inside %u-%u", __func__, ci, csx, cex, sx, ex);
                tailq_remove(&raw mut (*cl).items, ci);
                screen_write_free_citem(ci);
                if csx == 0 && (*ci).wrapped && !wrapped.is_null() {
                    *wrapped = true;
                }
                continue;
            }

            // Item under the start.
            if csx < sx && cex >= sx && cex <= ex {
                // log_debug("%s: %p %u-%u start %u-%u", __func__, ci, csx, cex, sx, ex);
                (*ci).used = sx - csx;
                // log_debug("%s: %p now %u-%u", __func__, ci, (*ci).x, (*ci).x + (*ci).used + 1);
                continue;
            }

            // Item covers the end.
            if cex > ex && csx >= sx && csx <= ex {
                // log_debug("%s: %p %u-%u end %u-%u", __func__, ci, csx, cex, sx, ex);
                (*ci).x = ex + 1;
                (*ci).used = cex - ex;
                // log_debug("%s: %p now %u-%u", __func__, ci, (*ci).x, (*ci).x + (*ci).used + 1);
                before = ci;
                break;
            }

            // Item must cover both sides.
            // log_debug("%s: %p %u-%u under %u-%u", __func__, ci, csx, cex, sx, ex);
            let ci2 = screen_write_get_citem().as_ptr();
            (*ci2).type_ = (*ci).type_;
            (*ci2).bg = (*ci).bg;
            memcpy__(&raw mut (*ci2).gc, &raw mut (*ci).gc);
            tailq_insert_after(&raw mut (*cl).items, ci, ci2);

            (*ci).used = sx - csx;
            (*ci2).x = ex + 1;
            (*ci2).used = cex - ex;

            // log_debug("%s: %p now %u-%u (%p) and %u-%u (%p)", __func__, ci, (*ci).x, (*ci).x + (*ci).used - 1, ci, (*ci2).x, (*ci2).x + (*ci2).used - 1, ci2);
            before = ci2;
            break;
        }
        before
    }
}

/// Clear collected lines.
pub unsafe fn screen_write_collect_clear(ctx: *mut screen_write_ctx, y: u32, n: u32) {
    unsafe {
        for i in y..(y + n) {
            let cl = (*(*ctx).s).write_list.add(i as usize);
            tailq_concat(&raw mut SCREEN_WRITE_CITEM_FREELIST, &raw mut (*cl).items);
        }
    }
}

/// Scroll collected lines up.
pub unsafe fn screen_write_collect_scroll(ctx: *mut screen_write_ctx, bg: u32) {
    unsafe {
        let s = (*ctx).s;
        // log_debug("%s: at %u,%u (region %u-%u)", __func__, (*s).cx, (*s).cy, (*s).rupper, (*s).rlower);

        screen_write_collect_clear(ctx, (*s).rupper, 1);
        let saved = (*(*(*ctx).s).write_list.add((*s).rupper as usize)).data;
        for y in (*s).rupper..(*s).rlower {
            let cl = (*(*ctx).s).write_list.add(y as usize + 1);
            tailq_concat(
                &raw mut (*(*(*ctx).s).write_list.add(y as usize)).items,
                &raw mut (*cl).items,
            );
            (*(*(*ctx).s).write_list.add(y as usize)).data = (*cl).data;
        }
        (*(*(*ctx).s).write_list.add((*s).rlower as usize)).data = saved;

        let ci = screen_write_get_citem().as_ptr();
        (*ci).x = 0;
        (*ci).used = screen_size_x(s);
        (*ci).type_ = screen_write_citem_type::Clear;
        (*ci).bg = bg;
        tailq_insert_tail(
            &raw mut (*(*(*ctx).s).write_list.add((*s).rlower as usize)).items,
            ci,
        );
    }
}

/// Throw away the collected cells and the collected scrolling: they are not written, or the pane
/// was redrawn instead.
unsafe fn screen_write_collect_discard(ctx: *mut screen_write_ctx) {
    unsafe {
        let s = (*ctx).s;

        for y in 0..screen_size_y(s) {
            let cl = (*s).write_list.add(y as usize);
            for ci in tailq_foreach(&raw mut (*cl).items).map(NonNull::as_ptr) {
                tailq_remove(&raw mut (*cl).items, ci);
                screen_write_free_citem(ci);
            }
        }
        (*ctx).scrolled = 0;
        (*ctx).bg = 8;
    }
}

/// Flush collected scrolling. Returns false if the pane was redrawn instead (it is obscured).
unsafe fn screen_write_collect_flush_scrolled(ctx: *mut screen_write_ctx) -> bool {
    unsafe {
        let wp = (*ctx).wp;
        let s = (*ctx).s;
        let mut ttyctx: tty_ctx = zeroed();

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
    unsafe {
        let s = (*ctx).s;
        let cl = (*s).write_list.add(y as usize);
        let mut last = u32::MAX;
        let mut items = 0;
        let mut ttyctx: tty_ctx = zeroed();

        // C finds the ranges also for a line with nothing to write, but without an allocation.
        if tailq_empty(&raw mut (*cl).items) {
            return 0;
        }
        let ranges = screen_write_visible_ranges(ctx, 0, y, screen_size_x(s));
        for ci in tailq_foreach(&raw mut (*cl).items).map(NonNull::as_ptr) {
            log_debug!(
                "collect list: x={} (last {}), y={}, used={}",
                (*ci).x,
                last,
                y,
                (*ci).used
            );
            if last != u32::MAX && (*ci).x <= last {
                panic!("collect list not in order: {} <= {}", (*ci).x, last);
            } // fatalx("collect list not in order: %u <= %u", (*ci).x, last);

            let (c_start, c_end) = ((*ci).x, (*ci).x + (*ci).used);
            for &(rx, rn) in &ranges {
                let (w_start, w_end) = (c_start.max(rx), c_end.min(rx + rn));
                if w_end <= w_start {
                    continue;
                }
                let w_length = w_end - w_start;

                screen_write_set_cursor(ctx, w_start as i32, y as i32);
                if (*ci).type_ == screen_write_citem_type::Clear {
                    screen_write_initctx(ctx, &raw mut ttyctx, 1, 0);
                    ttyctx.bg = (*ci).bg;
                    ttyctx.data = tty_ctx_data::N(w_length);
                    tty_write(tty_cmd_clearcharacter, &raw mut ttyctx);
                } else {
                    screen_write_initctx(ctx, &raw mut ttyctx, 0, 0);
                    ttyctx.cell = &(*ci).gc;
                    if (*ci).wrapped && w_start == c_start {
                        ttyctx.flags |= tty_ctx_flags::TTY_CTX_WRAPPED;
                    }
                    ttyctx.data = tty_ctx_data::Data {
                        data: (*cl).data.add(w_start as usize),
                        size: w_length as usize,
                    };
                    tty_write(tty_cmd_cells, &raw mut ttyctx);
                }
                items += 1;
            }

            // An item that is not visible is not kept (C keeps it in the list): the pane is
            // redrawn when a floating pane moves.
            last = (*ci).x;
            tailq_remove(&raw mut (*cl).items, ci);
            screen_write_free_citem(ci);
        }
        items
    }
}

/// Flush collected lines.
pub unsafe fn screen_write_collect_flush(ctx: *mut screen_write_ctx, scroll_only: u32, from: &str) {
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
                let cl = (*s).write_list.add(y as usize);
                if !tailq_empty(&raw mut (*cl).items) {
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
unsafe fn screen_write_collect_insert(ctx: *mut screen_write_ctx, ci: *mut screen_write_citem) {
    unsafe {
        let s = (*ctx).s;
        let cl = (*s).write_list.add((*s).cy as usize);

        let before =
            screen_write_collect_trim(ctx, (*s).cy, (*ci).x, (*ci).used, &raw mut (*ci).wrapped);
        if before.is_null() {
            tailq_insert_tail(&raw mut (*cl).items, ci);
        } else {
            tailq_insert_before(before, ci);
        }
        (*ctx).item = screen_write_get_citem().as_ptr();
    }
}

/// Insert a clear for part of a line.
unsafe fn screen_write_collect_insert_clear(ctx: *mut screen_write_ctx, px: u32, nx: u32, bg: u32) {
    unsafe {
        let ci = (*ctx).item;

        if nx != 0 {
            (*ci).x = px;
            (*ci).used = nx;
            (*ci).type_ = screen_write_citem_type::Clear;
            (*ci).bg = bg;
            screen_write_collect_insert(ctx, ci);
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
    unsafe {
        screen_write_set_cursor(ctx, -1, y as i32);
        for (px, n) in screen_write_visible_ranges(ctx, cx, y, nx) {
            screen_write_collect_insert_clear(ctx, px, n, bg);
        }
    }
}

/// Clear a cell that is being broken up by a write over part of it, keeping the background so the
/// columns it covered do not lose their colour.
unsafe fn screen_write_clear_cell(gd: *mut grid, px: u32, py: u32) {
    unsafe {
        let bg = grid_view_get_cell(&*gd, px, py).bg;

        let mut gc: grid_cell = zeroed();
        memcpy__(&raw mut gc, &raw const GRID_DEFAULT_CELL);
        gc.bg = bg;
        grid_view_set_cell(&mut *gd, px, py, &gc);
    }
}

/// Insert clears for a range of cells already cleared in the grid. Adjacent cells may have come
/// from different characters and so have different backgrounds, so this is done in runs of the
/// same colour.
unsafe fn screen_write_insert_clears(ctx: *mut screen_write_ctx, px: u32, nx: u32) {
    unsafe {
        let s = (*ctx).s;
        let mut start = px;
        let mut bg: i32 = 8;

        let mut xx = px;
        while xx < px.wrapping_add(nx) {
            let gc = grid_view_get_cell(&*screen_grid(s), xx, (*s).cy);
            if xx == start {
                bg = gc.bg;
            } else if gc.bg != bg {
                let n = xx - start;
                log_debug!("screen_write_insert_clears: from {start}, size {n}");
                screen_write_collect_insert_clear(ctx, start, n, bg as u32);
                start = xx;
                bg = gc.bg;
            }
            xx += 1;
        }
        log_debug!(
            "screen_write_insert_clears: from {start}, size {}",
            xx - start
        );
        screen_write_collect_insert_clear(ctx, start, xx - start, bg as u32);
    }
}

/// Finish and store collected cells.
pub unsafe fn screen_write_collect_end(ctx: *mut screen_write_ctx) {
    unsafe {
        let s = (*ctx).s;
        let ci = (*ctx).item;
        let cl = (*s).write_list.add((*s).cy as usize);
        let mut gc: grid_cell = zeroed();
        let mut bx = 0;
        let mut bnx = 0;

        if (*ci).used == 0 {
            return;
        }

        (*ci).x = (*s).cx;
        screen_write_collect_insert(ctx, ci);

        // log_debug("%s: %u %.*s (at %u,%u)", __func__, (*ci).used, (int)(*ci).used, (*cl).data + (*ci).x, (*s).cx, (*s).cy);

        if (*s).cx != 0 {
            let mut xx = (*s).cx;
            while xx > 0 {
                gc = grid_view_get_cell(&*screen_grid(s), xx, (*s).cy);
                if !gc.flags.intersects(grid_flag::PADDING) {
                    break;
                }
                screen_write_clear_cell(screen_grid(s), xx, (*s).cy);
                log_debug!(
                    "screen_write_collect_end: padding erased (before) at {xx} (cx {})",
                    (*s).cx
                );
                xx -= 1;
            }
            if xx != (*s).cx {
                // The loop stops before it reads column 0.
                if xx == 0 {
                    gc = grid_view_get_cell(&*screen_grid(s), 0, (*s).cy);
                }
                if gc.data.width > 1 || gc.flags.intersects(grid_flag::PADDING) {
                    screen_write_clear_cell(screen_grid(s), xx, (*s).cy);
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
            if crate::image_::image_check_area(&mut (*s).images, (*s).cx, (*s).cy, (*ci).used, 1)
                && !(*ctx).wp.is_null()
            {
                (*(*ctx).wp).flags |= window_pane_flags::PANE_REDRAW;
            }
        }

        // SAFETY: collect_add wrote `used` bytes at `x` in the data of the line (it has sx bytes),
        // and nothing changes them while the cells are set.
        grid_view_set_cells(
            &mut *screen_grid(s),
            (*s).cx,
            (*s).cy,
            &(*ci).gc,
            std::slice::from_raw_parts((*cl).data.add((*ci).x as usize), (*ci).used as usize),
        );
        if bnx != 0 {
            screen_write_insert_clears(ctx, bx, bnx);
        }
        screen_write_set_cursor(ctx, ((*s).cx + (*ci).used) as i32, -1);

        let mut xx = (*s).cx;
        while xx < screen_size_x(s) {
            gc = grid_view_get_cell(&*screen_grid(s), xx, (*s).cy);
            if !gc.flags.intersects(grid_flag::PADDING) {
                break;
            }
            screen_write_clear_cell(screen_grid(s), xx, (*s).cy);
            log_debug!(
                "screen_write_collect_end: padding erased (after) at {xx} (cx {})",
                (*s).cx
            );
            xx += 1;
        }
        if xx != (*s).cx {
            screen_write_insert_clears(ctx, (*s).cx, xx - (*s).cx);
        }
    }
}

/// Write cell data, collecting if necessary.
pub unsafe fn screen_write_collect_add(ctx: *mut screen_write_ctx, gc: *const grid_cell) {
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
            || !(*s).sel.is_null()
        {
            screen_write_collect_end(ctx);
            screen_write_collect_flush(ctx, 0, "screen_write_collect_add");
            screen_write_cell(ctx, gc);
            return;
        }

        if (*s).cx > sx - 1 || (*(*ctx).item).used > sx - 1 - (*s).cx {
            screen_write_collect_end(ctx);
        }
        let ci = (*ctx).item; // may have changed

        if (*s).cx > sx - 1 {
            // log_debug!("%s: wrapped at %u,%u", __func__, (*s).cx, (*s).cy);
            (*ci).wrapped = true;
            screen_write_linefeed(ctx, true, 8);
            screen_write_set_cursor(ctx, 0, -1);
        }

        if (*ci).used == 0 {
            memcpy__(&raw mut (*ci).gc, gc);
        }
        if (*(*(*ctx).s).write_list.add((*s).cy as usize))
            .data
            .is_null()
        {
            (*(*(*ctx).s).write_list.add((*s).cy as usize)).data =
                xmalloc(screen_size_x((*ctx).s) as usize).as_ptr().cast();
        }
        *(*(*(*ctx).s).write_list.add((*s).cy as usize))
            .data
            .add(((*s).cx + (*ci).used) as usize) = (*gc).data.data[0];
        (*ci).used += 1;
    }
}

/// Write cell data.
pub unsafe fn screen_write_cell(ctx: *mut screen_write_ctx, gc: *const grid_cell) {
    unsafe {
        let s = (*ctx).s;
        let gd = screen_grid(s);
        let ud = &raw const (*gc).data;

        let mut tmp_gc: grid_cell = zeroed();
        let mut ttyctx: tty_ctx = zeroed();

        let sx = screen_size_x(s);
        let sy = screen_size_y(s);

        let width = (*ud).width as u32;
        // xx, not_wrap;
        let mut skip = true;
        let mut redraw = false;

        // Ignore padding cells.
        if (*gc).flags.intersects(grid_flag::PADDING) {
            return;
        }

        // Get the previous cell to check for combining.
        if screen_write_combine(ctx, gc) != 0 {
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

        // Handle overwriting of UTF-8 characters.
        let y = (*screen_grid(s)).hsize + (*s).cy;
        let gl: *mut grid_line = grid_get_line(&mut *screen_grid(s), y);
        if (*gl).flags.intersects(grid_line_flag::EXTENDED) {
            let mut now_gc = grid_view_get_cell(&*gd, (*s).cx, (*s).cy);
            if screen_write_overwrite(ctx, &raw mut now_gc, width) != 0 {
                redraw = true;
                skip = false;
            }
        }

        // If the new character is UTF-8 wide, fill in padding cells. Have
        // already ensured there is enough room.
        for xx in ((*s).cx + 1)..((*s).cx + width) {
            // log_debug("%s: new padding at %u,%u", __func__, xx, (*s).cy);
            grid_view_set_padding(&mut *gd, xx, (*s).cy, (*gc).bg);
            skip = false;
        }

        // If no change, do not draw.
        if skip {
            if (*s).cx >= (*gl).cellsize as u32 {
                skip = grid_cells_equal(&*gc, &GRID_DEFAULT_CELL);
            } else if let Some(gce) = (*gl).cell_entry((*s).cx)
                && (gce.flags.intersects(grid_flag::EXTENDED)
                    || (*gc).flags != gce.flags
                    || (*gc).attr.bits() != gce.attr() as u16
                    || (*gc).fg != gce.fg() as i32
                    || (*gc).bg != gce.bg() as i32
                    || (*gc).data.width != 1
                    || (*gc).data.size != 1
                    || gce.data() != (*gc).data.data[0])
            {
                skip = false;
            }
        }

        // Update the selected flag and set the cell.
        let selected = screen_check_selection(s, (*s).cx, (*s).cy) != 0;
        if selected && !(*gc).flags.intersects(grid_flag::SELECTED) {
            memcpy__(&raw mut tmp_gc, gc);
            tmp_gc.flags |= grid_flag::SELECTED;
            grid_view_set_cell(&mut *gd, (*s).cx, (*s).cy, &tmp_gc);
        } else if !selected && ((*gc).flags.intersects(grid_flag::SELECTED)) {
            memcpy__(&raw mut tmp_gc, gc);
            tmp_gc.flags &= !grid_flag::SELECTED;
            grid_view_set_cell(&mut *gd, (*s).cx, (*s).cy, &tmp_gc);
        } else if !skip {
            grid_view_set_cell(&mut *gd, (*s).cx, (*s).cy, &*gc);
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

        // Work out the cell attributes.
        if !(selected && screen_select_cell(s, &raw mut tmp_gc, gc)) {
            memcpy__(&raw mut tmp_gc, gc);
        }
        ttyctx.cell = &tmp_gc;

        // If the cell is fully visible, it can be written entirely.
        let vis: u32 = ranges.iter().map(|&(_, n)| n).sum();
        if vis >= width {
            tty_write(tty_cmd_cell, &raw mut ttyctx);
            return;
        }

        // Otherwise this is a wide character or tab partly obscured. Write spaces in the visible
        // regions.
        utf8_set(&mut tmp_gc.data, b' ');
        for (cx, nx) in ranges {
            for n in 0..nx {
                ttyctx.ocx = cx + n;
                tty_write(tty_cmd_cell, &raw mut ttyctx);
            }
        }
    }
}

/// Combine a UTF-8 zero-width character onto the previous if necessary.
pub unsafe fn screen_write_combine(ctx: *mut screen_write_ctx, gc: *const grid_cell) -> i32 {
    unsafe {
        let s = (*ctx).s;
        let gd = screen_grid(s);
        let ud: *const utf8_data = &raw const (*gc).data;
        let mut cx = (*s).cx;
        let cy = (*s).cy;

        let mut ttyctx: tty_ctx = zeroed();

        let mut force_wide = 0;
        let mut zero_width = 0;

        // Ignore U+3164 HANGUL_FILLER entirely.
        if utf8_is_hangul_filler(&*ud) {
            return 1;
        }

        // Is this character which makes no sense without being combined? If
        // this is true then flag it here and discard the character (return 1)
        // if we cannot combine it.
        if utf8_is_zwj(&*ud) {
            zero_width = 1;
        } else if utf8_is_vs(&*ud) {
            zero_width = 1;
            if options_get_number_(GLOBAL_OPTIONS, "variation-selector-always-wide") != 0 {
                force_wide = 1;
            }
        } else if (*ud).width == 0 {
            zero_width = 1;
        }

        // Cannot combine empty character or at left.
        if (*ud).size < 2 || cx == 0 {
            return zero_width;
        }
        // log_debug("%s: character %.*s at %u,%u (width %u)", __func__, (int)(*ud).size, (*ud).data, cx, cy, (*ud).width);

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
        if zero_width == 0 {
            match hanguljamo_check_state(&last.data, &*ud) {
                hanguljamo_state::HANGULJAMO_STATE_NOT_COMPOSABLE => return 1,
                hanguljamo_state::HANGULJAMO_STATE_CHOSEONG => return 0,
                hanguljamo_state::HANGULJAMO_STATE_COMPOSABLE => (),
                hanguljamo_state::HANGULJAMO_STATE_NOT_HANGULJAMO => {
                    if utf8_should_combine(&last.data, &*ud)
                        || utf8_should_combine(&*ud, &last.data)
                    {
                        force_wide = 1;
                    } else if !utf8_has_zwj(&last.data) {
                        return 0;
                    }
                }
            }
        }

        // Check if this combined character would be too long.
        if last.data.size + (*ud).size > UTF8_SIZE as u8 {
            return zero_width;
        }

        // Combining; flush any pending output.
        screen_write_collect_flush(ctx, 0, "screen_write_combine");

        // log_debug("%s: %.*s -> %.*s at %u,%u (offset %u, width %u)", __func__, (int)(*ud).size, (*ud).data, (int)last.data.size, last.data.data, cx - n, cy, n, last.data.width);

        // Append the data.
        libc::memcpy(
            (&raw mut last.data.data[last.data.size as usize]).cast(),
            (&raw const (*ud).data).cast(),
            (*ud).size as usize,
        );
        last.data.size += (*ud).size;

        // Force the width to 2 for modifiers and variation selector.
        if last.data.width == 1 && force_wide != 0 {
            last.data.width = 2;
            n = 2;
            cx += 1;
        } else {
            force_wide = 0;
        }

        // Set the new cell.
        grid_view_set_cell(&mut *gd, cx - n, cy, &last);
        if force_wide != 0 {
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
            return 1;
        }

        // Redraw the combined cell. If forcing the cell to width 2, reset the
        // cached cursor position in the tty, since we don't really know
        // whether the terminal thought the character was width 1 or width 2
        // and what it is going to do now.
        screen_write_set_cursor(ctx, cx as i32 - n as i32, cy as i32);
        screen_write_initctx(ctx, &raw mut ttyctx, 0, 0);
        ttyctx.cell = &raw const last;
        if force_wide != 0 {
            ttyctx.flags |= tty_ctx_flags::TTY_CTX_CELL_INVALIDATE;
        }
        if screen_write_should_draw_line(ctx, cy) {
            tty_write(tty_cmd_cell, &raw mut ttyctx);
        }
        screen_write_set_cursor(ctx, cx as i32, cy as i32);

        1
    }
}

// UTF-8 wide characters are a bit of an annoyance. They take up more than one
// cell on the screen, so following cells must not be drawn by marking them as
// padding.
//
// So far, so good. The problem is, when overwriting a padding cell, or a UTF-8
// character, it is necessary to also overwrite any other cells which covered
// by the same character.

pub unsafe fn screen_write_overwrite(
    ctx: *mut screen_write_ctx,
    gc: *mut grid_cell,
    width: u32,
) -> i32 {
    unsafe {
        let s = (*ctx).s;
        let gd = screen_grid(s);

        let mut done = 0;

        if (*gc).flags.intersects(grid_flag::PADDING) {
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
                screen_write_clear_cell(gd, xx, (*s).cy);
            }

            // Overwrite the character at the start of this padding.
            // log_debug("%s: character at %u,%u", __func__, xx, (*s).cy);
            screen_write_clear_cell(gd, xx, (*s).cy);
            done = 1;
        }

        // Overwrite any padding cells that belong to any UTF-8 characters
        // we'll be overwriting with the current character.
        if width != 1 || (*gc).data.width != 1 || (*gc).flags.intersects(grid_flag::PADDING) {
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
                screen_write_clear_cell(gd, xx, (*s).cy);
                done = 1;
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
    unsafe {
        let mut ttyctx: tty_ctx = zeroed();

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
    unsafe {
        let mut ttyctx: tty_ctx = zeroed();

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

    unsafe {
        let s = (*ctx).s;
        let gd = screen_grid(s);
        let mut ttyctx: tty_ctx = zeroed();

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
    unsafe {
        let mut ttyctx: tty_ctx = zeroed();
        let wp = (*ctx).wp;

        if !wp.is_null() && options_get_number_((*wp).options, "alternate-screen") == 0 {
            return;
        }

        screen_write_collect_flush(ctx, 0, "screen_write_alternateon");
        if !screen_alternate_on((*ctx).s, gc, cursor) {
            return;
        }
        if !wp.is_null() {
            let pending = !tailq_empty(&raw mut (*wp).resize_queue);
            window_pane_clear_resizes(wp, null_mut());
            if event_initialized(&raw mut (*wp).resize_timer) != 0 {
                evtimer_del(&raw mut (*wp).resize_timer);
            }
            layout_fix_panes((*wp).window, null_mut());
            if pending || !tailq_empty(&raw mut (*wp).resize_queue) {
                window_pane_send_resize(wp, (*wp).sx, (*wp).sy);
                window_pane_clear_resizes(wp, null_mut());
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
    unsafe {
        let mut ttyctx: tty_ctx = zeroed();
        let wp = (*ctx).wp;
        if !wp.is_null() && options_get_number_((*wp).options, "alternate-screen") == 0 {
            return;
        }

        screen_write_collect_flush(ctx, 0, "screen_write_alternateoff");
        if !screen_alternate_off((*ctx).s, gc, cursor) {
            return;
        }
        if !wp.is_null() {
            layout_fix_panes((*wp).window, null_mut());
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
        // SAFETY: a tty_ctx is made by zeroing, as screen_write_initctx does.
        let ttyctx: tty_ctx = unsafe { zeroed() };
        assert_eq!(ttyctx.data.n(), 0);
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
}
