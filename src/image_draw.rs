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

use crate::image_fallback::fallback_get_cell;
use crate::image_grid::{ImageAt, image_grid_get_at};
use crate::*;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ImageBackend {
    Sixel,
    Fallback,
}

/// Select the backend of a terminal again. True if it changed.
pub fn image_tty_update(tty: &mut tty) -> bool {
    let sixel = tty
        .term
        .as_ref()
        .is_some_and(|t| t.flags.intersects(term_flags::TERM_SIXEL))
        && tty.xpixel != 0
        && tty.ypixel != 0;
    let backend = Some(if sixel {
        ImageBackend::Sixel
    } else {
        ImageBackend::Fallback
    });
    if tty.image_backend == backend {
        return false;
    }
    tty.image_backend = backend;
    true
}

/// Drop the backend state of a terminal.
pub fn image_tty_free(tty: &mut tty) {
    tty.image_backend = None;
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
    if tty.image_backend != Some(ImageBackend::Fallback) {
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
