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

//! Images as text, for a terminal with no graphics (C: image-fallback.c). The average brightness
//! and colour of the part of the image in each cell pick the character and the colours.

use crate::colour::colour_join_rgb;
use crate::image_store::{Image, image_get_bounds};
use crate::utf8::{utf8_copy, utf8_set};
use crate::*;

static FALLBACK_SHADES: [utf8_data; 5] = [
    utf8_data::new([b' ', 0, 0, 0], 1, 1, 1),
    utf8_data::new([0o342, 0o226, 0o221, 0], 3, 3, 1),
    utf8_data::new([0o342, 0o226, 0o222, 0], 3, 3, 1),
    utf8_data::new([0o342, 0o226, 0o223, 0], 3, 3, 1),
    utf8_data::new([0o342, 0o226, 0o210, 0], 3, 3, 1),
];
static FALLBACK_HALF_LOWER: utf8_data = utf8_data::new([0o342, 0o226, 0o204, 0], 3, 3, 1);

/// The average colour and brightness of the cell `px`,`py` of an image of `pw` by `ph` cells.
fn fallback_sample(im: &Image, px: u32, py: u32, pw: u32, ph: u32) -> (i32, u8) {
    let Some(ib) = image_get_bounds(&im.geom, px, py, 1, 1, pw, ph) else {
        return (colour_join_rgb(0, 0, 0), 0);
    };
    let pixels = im.pixels();
    let (mut red, mut green, mut blue, mut sum) = (0.0, 0.0, 0.0, 0.0);

    for y in ib.top.floor() as u32..ib.bottom.ceil() as u32 {
        let wy = f64::from(y + 1).min(ib.bottom) - f64::from(y).max(ib.top);
        for x in ib.left.floor() as u32..ib.right.ceil() as u32 {
            let at = y as usize * im.stride + x as usize * 4;
            let p: [u8; 4] = pixels
                .get(at..)
                .and_then(|p| p.first_chunk())
                .copied()
                .unwrap_or_default();
            let wx = f64::from(x + 1).min(ib.right) - f64::from(x).max(ib.left);
            let weight = wx * wy;

            // The integer arithmetic of each pixel comes before the weight.
            let [r, g, b, a] = p.map(u32::from);
            red += f64::from(r * a / 255) * weight;
            green += f64::from(g * a / 255) * weight;
            blue += f64::from(b * a / 255) * weight;
            sum += f64::from((2126 * r + 7152 * g + 722 * b) / 10000 * a / 255) * weight;
        }
    }
    let average = |v: f64| (v / ib.area) as u8;
    (
        colour_join_rgb(average(red), average(green), average(blue)),
        average(sum),
    )
}

/// The cell for the part `x`,`y` of an image, in place of the cell `gc`.
pub(crate) fn fallback_get_cell(
    tty: &tty,
    im: &Image,
    x: u32,
    y: u32,
    gc: &grid_cell,
) -> grid_cell {
    const ASCII: &[u8; 10] = b" .:-=+*#%@";
    const BOLD_SHADES: [usize; 8] = [0, 1, 1, 2, 2, 3, 4, 4];
    let (sx, sy) = (im.geom.sx, im.geom.sy);

    let mut out = *gc;
    out.flags &= grid_flag::SELECTED;
    out.attr = grid_attr::empty();
    out.link = 0;
    if x >= sx || y >= sy {
        utf8_set(&mut out.data, b' ');
        return out;
    }

    if tty.acs_needed() {
        let brightness = u32::from(fallback_sample(im, x, y, sx, sy).1);
        utf8_set(&mut out.data, ASCII[(brightness * 9 / 255) as usize]);
        return out;
    }

    let flags = term_flags::TERM_RGBCOLOURS | term_flags::TERM_256COLOURS;
    let colours = if tty.term().flags.intersects(flags) {
        256
    } else {
        tty.number(tty_code_code::TTYC_COLORS)
    };
    if colours >= 16 {
        out.bg = fallback_sample(im, x, y * 2, sx, sy * 2).0;
        out.fg = fallback_sample(im, x, y * 2 + 1, sx, sy * 2).0;
        utf8_copy(&mut out.data, &FALLBACK_HALF_LOWER);
        return out;
    }

    let nlevels = if tty.has(tty_code_code::TTYC_NOBR) {
        5
    } else {
        8
    };
    let brightness = u32::from(fallback_sample(im, x, y, sx, sy).1);
    let level = ((brightness * (nlevels - 1) + 127) / 255) as usize;
    let shade = if nlevels == 8 {
        BOLD_SHADES[level]
    } else {
        level
    };
    utf8_copy(&mut out.data, &FALLBACK_SHADES[shade]);

    out.fg = 7;
    out.bg = 0;
    if nlevels == 8 && matches!(level, 2 | 4 | 7) {
        out.attr |= grid_attr::GRID_ATTR_BRIGHT;
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::image_store::{ImageGeom, ImageType, Limits, image_create};

    #[test]
    fn a_cell_has_the_average_of_its_pixels() {
        // 2 by 2 pixels: white, half transparent white, red, black.
        let pixels = [
            [255, 255, 255, 255],
            [255, 255, 255, 128],
            [255, 0, 0, 255],
            [0, 0, 0, 255],
        ];
        let geom = ImageGeom {
            src_x: 0,
            src_y: 0,
            src_w: 2,
            src_h: 2,
            canvas_width: 2,
            canvas_height: 2,
            canvas_xoff: 0,
            canvas_yoff: 0,
            scaled_width: 2.0,
            scaled_height: 2.0,
            sx: 1,
            sy: 1,
        };
        let limits = Limits {
            size: 1 << 20,
            count: 10,
            total: 1 << 20,
        };
        let im = image_create(&limits, ImageType::Sixel, geom, pixels.concat().into()).unwrap();
        // Red: 255 + 128 + 255 + 0 over 4; green and blue: 255 + 128 over 4.
        assert_eq!(
            fallback_sample(&im, 0, 0, 1, 1),
            (colour_join_rgb(159, 95, 95), 109)
        );
        // The lower half alone: red and black.
        assert_eq!(
            fallback_sample(&im, 0, 1, 1, 2),
            (colour_join_rgb(127, 0, 0), 27)
        );
        assert_eq!(
            fallback_sample(&im, 1, 0, 1, 1),
            (colour_join_rgb(0, 0, 0), 0)
        );
    }
}
