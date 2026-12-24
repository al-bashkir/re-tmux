// Copyright (c) 2026 Michael Grant <mgrant@grant.org>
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

//! Drawing images on a terminal (C: the drawing half of image-grid.c). Each terminal has a
//! backend. It can change while the client lives (features, the size of a cell), so each entry
//! point selects it again first.

use std::os::fd::BorrowedFd;
use std::rc::Rc;

use crate::image_fallback::fallback_get_cell;
use crate::image_grid::{ImageAt, image_grid_get_at, image_grid_line_rects};
use crate::image_kitty::{KittyOutput, KittyTerm};
use crate::image_sixel::sixel_from_image;
use crate::image_store::{ImageRect, Limits, image_touch};
use crate::tty_::{
    tty_cursor, tty_margin_off, tty_putcode_i, tty_putn, tty_puts_, tty_raw, tty_region_off,
    tty_repeat_space,
};
use crate::*;

pub enum ImageBackend {
    Kitty(KittyOutput),
    /// With the rows of one image that are still to be sent.
    Sixel(Option<ImageRect>),
    Fallback,
}

/// The terminal of the Kitty backend.
struct KittyTty<'a, 'f> {
    tty: &'a mut tty,
    /// For a command to a terminal that is stopped.
    fd: Option<BorrowedFd<'f>>,
}

impl KittyTerm for KittyTty<'_, '_> {
    fn puts(&mut self, s: &[u8]) {
        tty_puts_(self.tty, s);
    }

    fn putn(&mut self, s: &[u8]) {
        tty_putn(self.tty, s, 0);
    }

    fn cursor(&mut self, x: u32, y: u32) {
        tty_cursor(self.tty, x, y);
    }

    fn delete(&mut self, s: &[u8]) {
        match self.fd {
            Some(fd) if !self.tty.flags.intersects(tty_flags::TTY_STARTED) => tty_raw(fd, s),
            _ => tty_puts_(self.tty, s),
        }
    }
}

/// Run `f` on the state of the Kitty backend, if the terminal has it.
fn with_kitty(tty: &mut tty, f: impl FnOnce(&mut KittyOutput, &mut KittyTty)) {
    if let Some(ImageBackend::Kitty(state)) = &mut tty.image_backend {
        let mut state = std::mem::take(state);
        f(&mut state, &mut KittyTty { tty, fd: None });
        tty.image_backend = Some(ImageBackend::Kitty(state));
    }
}

/// Select the backend of a terminal again. True if it changed.
pub fn image_tty_update(tty: &mut tty) -> bool {
    let flags = tty.term.as_ref().map(|t| t.flags);
    let has = |flag| flags.is_some_and(|f| f.intersects(flag));
    let kitty = has(term_flags::TERM_KITTYGRAPHICS);
    let sixel = !kitty && has(term_flags::TERM_SIXEL) && tty.xpixel != 0 && tty.ypixel != 0;
    match &tty.image_backend {
        Some(ImageBackend::Kitty(_)) if kitty => false,
        Some(ImageBackend::Sixel(_)) if sixel => false,
        Some(ImageBackend::Fallback) if !kitty && !sixel => false,
        _ => {
            image_tty_free(tty, None, true);
            tty.image_backend = Some(if kitty {
                ImageBackend::Kitty(KittyOutput::default())
            } else if sixel {
                ImageBackend::Sixel(None)
            } else {
                ImageBackend::Fallback
            });
            true
        }
    }
}

/// Drop the image state that does not fit a terminal of a new size.
pub fn image_tty_size_changed(tty: &mut tty) {
    if image_tty_update(tty) {
        return;
    }
    with_kitty(tty, |state, out| std::mem::take(state).free(out, true));
    if let Some(ImageBackend::Sixel(pending)) = &mut tty.image_backend {
        *pending = None;
    }
}

/// Drop the backend state of a terminal. With `send`, delete its uploads from the terminal: `fd`
/// writes to a terminal that is stopped.
pub fn image_tty_free(tty: &mut tty, fd: Option<BorrowedFd<'_>>, send: bool) {
    if let Some(ImageBackend::Kitty(state)) = tty.image_backend.take() {
        state.free(&mut KittyTty { tty, fd }, send);
    }
}

/// Do the images of a terminal move with its text when it scrolls? The text of the fallback does;
/// graphical images do with the `imagescroll` feature.
pub fn image_backend_scrolls(tty: &mut tty) -> bool {
    image_tty_update(tty);
    matches!(tty.image_backend, Some(ImageBackend::Fallback)) || tty.has(tty_code_code::TTYC_ISCRL)
}

/// Keep the images of a Kitty terminal in step with a scroll of its region (`x`, `y`, `sx`, `sy`)
/// by `n` lines.
pub fn image_scroll(tty: &mut tty, area: (u32, u32, u32, u32), n: i32) {
    image_tty_update(tty);
    if tty.has(tty_code_code::TTYC_ISCRL) {
        with_kitty(tty, |state, out| state.scroll(out, area, n));
    }
}

/// Send what a redraw changed in the images of a Kitty terminal.
pub fn image_redraw_finish(tty: &mut tty) {
    image_tty_update(tty);
    with_kitty(tty, |state, out| {
        state.redraw_finish(out, &Limits::from_options());
    });
}

/// Add a part of a line to the pending image of a SIXEL terminal. Rows that continue it are
/// joined to it; else it is sent first.
fn sixel_draw_rect(tty: &mut tty, rect: ImageRect) {
    if let Some(ImageBackend::Sixel(Some(last))) = &mut tty.image_backend
        && Rc::ptr_eq(&last.image, &rect.image)
        && last.src_x == rect.src_x
        && last.sx == rect.sx
        && last.dst_x == rect.dst_x
        && last.src_y + last.sy == rect.src_y
        && last.dst_y + last.sy == rect.dst_y
    {
        last.sy += rect.sy;
        return;
    }
    image_draw_flush(tty);
    if let Some(ImageBackend::Sixel(pending)) = &mut tty.image_backend {
        *pending = Some(rect);
    }
}

/// Draw the images of line `py` of a screen, in the columns `px` to `px + nx` of its grid, at
/// `atx`,`aty` of the terminal. The fallback text goes with the cells of the line.
pub fn image_draw_line(tty: &mut tty, s: &screen, px: u32, py: u32, nx: u32, atx: u32, aty: u32) {
    image_tty_update(tty);
    if matches!(tty.image_backend, Some(ImageBackend::Fallback)) {
        return;
    }
    let gd = s.grid();
    if py >= gd.sy {
        return;
    }
    // Read once for the line: it can have very many images.
    let mut limits = None;
    for rect in image_grid_line_rects(gd, gd.hsize + py, px, nx, atx, aty) {
        image_touch(&rect.image);
        let cell = (tty.xpixel, tty.ypixel);
        match &mut tty.image_backend {
            Some(ImageBackend::Kitty(state)) => {
                let limits = limits.get_or_insert_with(Limits::from_options);
                state.draw_rect(&rect, cell, limits);
            }
            _ => sixel_draw_rect(tty, rect),
        }
    }
}

/// Send the pending image of a SIXEL terminal.
pub fn image_draw_flush(tty: &mut tty) {
    image_tty_update(tty);
    let Some(ImageBackend::Sixel(pending)) = &mut tty.image_backend else {
        return;
    };
    let Some(rect) = pending.take() else {
        return;
    };
    let limits = Limits::from_options();
    let area = (rect.src_x, rect.src_y, rect.sx, rect.sy);
    let cell = (tty.xpixel, tty.ypixel);
    if let Some(data) = sixel_from_image(&limits, &rect.image, area, cell) {
        tty_region_off(tty);
        tty_margin_off(tty);
        tty_cursor(tty, rect.dst_x, rect.dst_y);
        tty.flags |= tty_flags::TTY_NOBLOCK;
        tty_putn(tty, &data, 0);
        tty.cx = u32::MAX;
        tty.cy = u32::MAX;
    }
}

/// Before an area is drawn again: erase it on a SIXEL terminal (text does not remove the pixels
/// on all terminals), and mark the images under it on a Kitty terminal.
pub fn image_redraw_start(tty: &mut tty, x: u32, y: u32, sx: u32, sy: u32) {
    image_tty_update(tty);
    match &mut tty.image_backend {
        Some(ImageBackend::Kitty(state)) => return state.redraw_start(x, y, sx, sy),
        Some(ImageBackend::Sixel(_)) => {}
        _ => return,
    }
    for yy in y..y + sy {
        tty_cursor(tty, x, yy);
        if tty.has(tty_code_code::TTYC_ECH) {
            tty_putcode_i(tty, tty_code_code::TTYC_ECH, sx as i32);
        } else {
            tty_repeat_space(tty, sx);
        }
    }
}

/// What stands for a grid cell on a terminal.
pub enum MappedCell {
    /// The cell of the grid.
    Keep,
    /// The line has images, and none of them has a visible pixel in this cell.
    Empty,
    /// The text for the part of an image in this cell.
    Image(grid_cell),
}

/// The text cell for the images at a grid position, with the fallback backend. The caller has
/// selected the backend.
pub fn image_map_cell(tty: &tty, gd: &grid, x: u32, y: u32, gc: &grid_cell) -> MappedCell {
    if !matches!(tty.image_backend, Some(ImageBackend::Fallback)) {
        return MappedCell::Keep;
    }
    match image_grid_get_at(gd, x, y) {
        ImageAt::NoLine => MappedCell::Keep,
        ImageAt::Nothing => MappedCell::Empty,
        ImageAt::Image(im, src_x, src_y) => {
            MappedCell::Image(fallback_get_cell(tty, &im, src_x, src_y, gc))
        }
    }
}
