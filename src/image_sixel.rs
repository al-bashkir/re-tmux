// Copyright (c) 2019 Nicholas Marriott <nicholas.marriott@gmail.com>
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
// The conversion to and from the RGBA image has no caller yet.
#![cfg_attr(not(test), expect(dead_code))]

//! SIXEL (C: image-sixel.c).
//!
//! The parser builds rows of palette indexes. `sixel_to_image` makes the common RGBA image of
//! them. For output, the image is converted at the cell size of the client: a palette from the
//! visible colours, then dithering to palette indexes, which `sixel_print` encodes.

use std::collections::BTreeMap;
use std::rc::Rc;

use crate::image_store::{
    Image, ImageGeom, ImageRef, ImageType, Limits, image_create, image_get_pixel,
    image_size_in_cells,
};
use crate::server_state::with_image_store_mut;

pub const SIXEL_COLOUR_REGISTERS: u32 = 1024;
const SIXEL_WIDTH_LIMIT: u32 = 10000;
const SIXEL_HEIGHT_LIMIT: u32 = 10000;

/// Number of colours in a generated palette.
const SIXEL_PALETTE_SIZE: usize = 256;
/// Number of histogram levels for each RGB component.
const SIXEL_HGRAM_LEVELS: u32 = 32;
/// Number of bins in the RGB histogram.
const SIXEL_HGRAM_SIZE: usize = 32 * 32 * 32;
/// Maximum number of bytes in the output cache.
const SIXEL_CACHE_SIZE_LIMIT: usize = 64 * 1024 * 1024;

/// One pixel row of the image: the colour register plus one of each pixel (0 for none).
#[derive(Default)]
struct sixel_line {
    data: Vec<u16>,
}

#[derive(Default)]
pub struct sixel_image {
    /// The width in pixels.
    x: u32,
    xpixel: u32,
    ypixel: u32,

    /// Raster attributes from the image (they may be smaller than the data).
    set_ra: bool,
    ra_x: u32,
    ra_y: u32,

    colours: Vec<u32>,
    /// The highest colour register used by the data plus one (it may be undefined).
    used_colours: u32,
    /// The P2 parameter of the DCS, passed on when the image is printed.
    p2: u32,
    dx: u32,
    dy: u32,
    dc: u32,

    lines: Vec<sixel_line>,
    /// The bytes of the pixel rows, and the limit for them and for the RGBA image.
    allocated: u64,
    limit: u64,
}

impl sixel_image {
    /// The height in pixels.
    fn y(&self) -> u32 {
        self.lines.len() as u32
    }
}

/// The byte at `i`; the end of the slice reads as NUL, as the end of the C string does.
fn sixel_byte(buf: &[u8], i: usize) -> u8 {
    buf.get(i).copied().unwrap_or(0)
}

/// strtoul(buf + start, &end, 10) of glibc in the C locale (the parser takes the same
/// numbers as C does). Returns the value and the index where the number ends; with no digit
/// the end is `start`. The end of the slice reads as NUL.
fn sixel_strtoul(buf: &[u8], start: usize) -> (u64, usize) {
    let mut i = start;
    while matches!(sixel_byte(buf, i), b' ' | b'\t'..=b'\r') {
        i += 1;
    }
    let negative = sixel_byte(buf, i) == b'-';
    if matches!(sixel_byte(buf, i), b'-' | b'+') {
        i += 1;
    }
    let first = i;
    let mut value: Option<u64> = Some(0);
    while sixel_byte(buf, i).is_ascii_digit() {
        let digit = (sixel_byte(buf, i) - b'0') as u64;
        value = value
            .and_then(|v| v.checked_mul(10))
            .and_then(|v| v.checked_add(digit));
        i += 1;
    }
    if i == first {
        return (0, start);
    }
    match value {
        Some(v) if negative => (v.wrapping_neg(), i),
        Some(v) => (v, i),
        // ULONG_MAX, also with a minus sign.
        None => (u64::MAX, i),
    }
}

/// Make the image `y` pixel rows high. Returns true if it is then over a limit.
fn sixel_parse_expand_lines(si: &mut sixel_image, y: u32) -> bool {
    let height = y.max(si.y());
    if height > SIXEL_HEIGHT_LIMIT || u64::from(si.x) * u64::from(height) > si.limit / 4 {
        return true;
    }
    if y > si.y() {
        si.lines.resize_with(y as usize, Default::default);
    }
    false
}

/// Make the row `y` of the image `x` pixels wide. Returns true if it is then over a limit.
fn sixel_parse_expand_line(si: &mut sixel_image, y: usize, x: u32) -> bool {
    let width = x.max(si.x);
    if width > SIXEL_WIDTH_LIMIT || u64::from(width) * u64::from(si.y()) > si.limit / 4 {
        return true;
    }
    let Some(sl) = si.lines.get_mut(y) else {
        return false;
    };
    if x as usize <= sl.data.len() {
        return false;
    }
    let added = (u64::from(width) - sl.data.len() as u64) * 2;
    if added > (si.limit / 2).saturating_sub(si.allocated) {
        return true;
    }
    si.x = width;
    sl.data.resize(width as usize, 0);
    si.allocated += added;
    false
}

fn sixel_get_pixel(si: &sixel_image, x: u32, y: u32) -> u32 {
    si.lines
        .get(y as usize)
        .and_then(|sl| sl.data.get(x as usize))
        .map_or(0, |&c| c as u32)
}

fn sixel_set_pixel(si: &mut sixel_image, x: u32, y: u32, c: u32) -> bool {
    if x >= SIXEL_WIDTH_LIMIT || y >= SIXEL_HEIGHT_LIMIT {
        return true;
    }
    if sixel_parse_expand_lines(si, y + 1) {
        return true;
    }
    if sixel_parse_expand_line(si, y as usize, x + 1) {
        return true;
    }
    if let Some(p) = si
        .lines
        .get_mut(y as usize)
        .and_then(|sl| sl.data.get_mut(x as usize))
    {
        *p = c as u16;
    }

    false
}

fn sixel_parse_write(si: &mut sixel_image, ch: u32) -> bool {
    for i in 0..6 {
        if ch & (1 << i) != 0 && sixel_set_pixel(si, si.dx, si.dy.wrapping_add(i), si.dc) {
            return true;
        }
    }
    false
}

/// The end of the run of digits and ";" that starts at `cp`.
fn sixel_parameters_end(buf: &[u8], cp: usize) -> usize {
    let mut last = cp;
    while last != buf.len() && (buf[last] == b';' || buf[last].is_ascii_digit()) {
        last += 1;
    }
    last
}

/// The number that starts at `start`, and the index where it ends; None with no digit there or
/// for a number that does not fit in a `u32`.
fn sixel_parse_number(buf: &[u8], start: usize) -> Option<(u32, usize)> {
    let mut i = start;
    let mut value: u32 = 0;
    while sixel_byte(buf, i).is_ascii_digit() {
        value = value
            .checked_mul(10)?
            .checked_add(u32::from(sixel_byte(buf, i) - b'0'))?;
        i += 1;
    }
    (i != start).then_some((value, i))
}

/// Parse the raster attributes that start at `cp`. Returns the end of them, or None for an
/// image to refuse.
fn sixel_parse_attributes(si: &mut sixel_image, buf: &[u8], cp: usize) -> Option<usize> {
    let last = sixel_parameters_end(buf, cp);

    let (_, end) = sixel_strtoul(buf, cp);
    if end == last || sixel_byte(buf, end) != b';' {
        return Some(last);
    }
    let (_, end) = sixel_strtoul(buf, end + 1);
    if end == last {
        return Some(last);
    }
    if sixel_byte(buf, end) != b';' {
        // log_debug("%s: missing ;", __func__);
        return None;
    }

    let (x, end) = sixel_parse_number(buf, end + 1)?;
    if end == last || sixel_byte(buf, end) != b';' {
        // log_debug("%s: missing ;", __func__);
        return None;
    }
    if x > SIXEL_WIDTH_LIMIT {
        // log_debug("%s: image is too wide", __func__);
        return None;
    }
    let (y, end) = sixel_parse_number(buf, end + 1)?;
    if end != last {
        // log_debug("%s: extra ;", __func__);
        return None;
    }
    if y > SIXEL_HEIGHT_LIMIT {
        // log_debug("%s: image is too tall", __func__);
        return None;
    }

    si.x = x;
    if sixel_parse_expand_lines(si, y) {
        return None;
    }

    si.set_ra = true;
    si.ra_x = x;
    si.ra_y = y;

    Some(last)
}

/// Parse the colour register that starts at `cp`. Returns the end of it, or None for an image
/// to refuse.
fn sixel_parse_colour(si: &mut sixel_image, buf: &[u8], cp: usize) -> Option<usize> {
    let last = sixel_parameters_end(buf, cp);

    let (c, end) = sixel_parse_number(buf, cp)?;
    if c > SIXEL_COLOUR_REGISTERS {
        log_debug!("sixel_parse_colour: too many colours");
        return None;
    }
    if si.used_colours <= c {
        si.used_colours = c + 1;
    }
    si.dc = c + 1;
    if end == last || sixel_byte(buf, end) != b';' {
        return Some(last);
    }

    let (type_, end) = sixel_parse_number(buf, end + 1)?;
    if end == last || sixel_byte(buf, end) != b';' {
        log_debug!("sixel_parse_colour: missing ;");
        return None;
    }
    let (c1, end) = sixel_parse_number(buf, end + 1)?;
    if end == last || sixel_byte(buf, end) != b';' {
        log_debug!("sixel_parse_colour: missing ;");
        return None;
    }
    let (c2, end) = sixel_parse_number(buf, end + 1)?;
    if end == last || sixel_byte(buf, end) != b';' {
        log_debug!("sixel_parse_colour: missing ;");
        return None;
    }
    let (c3, end) = sixel_parse_number(buf, end + 1)?;
    if end != last {
        log_debug!("sixel_parse_colour: missing ;");
        return None;
    }

    // The first component of the HLS space (type 1) is a hue up to 360.
    if (type_ != 1 && type_ != 2)
        || (type_ == 1 && (c1 > 360 || c2 > 100 || c3 > 100))
        || (type_ == 2 && (c1 > 100 || c2 > 100 || c3 > 100))
    {
        log_debug!("sixel_parse_colour: invalid color {type_};{c1};{c2};{c3}");
        return None;
    }

    if c as usize + 1 > si.colours.len() {
        si.colours.resize(c as usize + 1, 0);
    }
    si.colours[c as usize] = (type_ << 25) | (c1 << 16) | (c2 << 8) | c3;
    Some(last)
}

/// Parse the repeat count that starts at `cp` and the data byte after it. Returns the end of
/// them, or None for an image to refuse.
fn sixel_parse_repeat(si: &mut sixel_image, buf: &[u8], cp: usize) -> Option<usize> {
    // At most 30 digits.
    let mut last = cp;
    while last != buf.len() && buf[last].is_ascii_digit() {
        last += 1;
        if last - cp == 31 {
            log_debug!("sixel_parse_repeat: repeat not terminated");
            return None;
        }
    }
    if last == cp || last == buf.len() {
        log_debug!("sixel_parse_repeat: repeat not terminated");
        return None;
    }

    // The digits are the whole count: the value must be 1 to SIXEL_WIDTH_LIMIT.
    let n = buf[cp..last]
        .iter()
        .try_fold(0u32, |n, &d| {
            n.checked_mul(10)?.checked_add((d - b'0') as u32)
        })
        .filter(|n| (1..=SIXEL_WIDTH_LIMIT).contains(n));
    let Some(n) = n else {
        log_debug!("sixel_parse_repeat: repeat too wide");
        return None;
    };

    // Also a repeat that sets no pixel stops at the width limit.
    if si.dx > SIXEL_WIDTH_LIMIT || n > SIXEL_WIDTH_LIMIT - si.dx {
        log_debug!("sixel_parse_repeat: width limit reached");
        return None;
    }

    // As C: `u_char` arithmetic wraps for a byte below '?', and sixel_parse_write reads only
    // the six low bits.
    let ch = buf[last].wrapping_sub(0x3f);
    last += 1;
    for _ in 0..n {
        if sixel_parse_write(si, ch as u32) {
            log_debug!("sixel_parse_repeat: width limit reached");
            return None;
        }
        si.dx = si.dx.wrapping_add(1);
    }

    Some(last)
}

/// Parse the data of a sixel image from the `q` (the end of the slice reads as NUL).
pub fn sixel_parse(buf: &[u8], p2: u32, xpixel: u32, ypixel: u32) -> Option<Box<sixel_image>> {
    if buf.len() < 2 || buf[0] != b'q' {
        log_debug!("sixel_parse: empty image");
        return None;
    }
    let mut cp = 1;

    let mut si = Box::new(sixel_image {
        xpixel,
        ypixel,
        p2,
        limit: u64::MAX,
        ..Default::default()
    });

    while cp != buf.len() {
        let ch = buf[cp];
        cp += 1;
        match ch {
            b'"' => cp = sixel_parse_attributes(&mut si, buf, cp)?,
            b'#' => cp = sixel_parse_colour(&mut si, buf, cp)?,
            b'!' => cp = sixel_parse_repeat(&mut si, buf, cp)?,
            b'-' => {
                // dy is at most the limit here, so the sum does not overflow.
                if si.dy + 6 > SIXEL_HEIGHT_LIMIT {
                    return None;
                }
                si.dx = 0;
                si.dy += 6;
            }
            b'$' => si.dx = 0,
            // Any other byte outside the range of the data is ignored.
            0x3f..=0x7e => {
                if sixel_parse_write(&mut si, u32::from(ch - 0x3f)) {
                    // log_debug("%s: size limit reached", __func__);
                    return None;
                }
                si.dx = si.dx.wrapping_add(1);
            }
            _ => (),
        }
    }

    if si.x == 0 || si.y() == 0 {
        return None;
    }
    Some(si)
}

pub fn sixel_size_in_cells(si: &sixel_image) -> (u32, u32) {
    (si.x.div_ceil(si.xpixel), si.y().div_ceil(si.ypixel))
}

/// Scale the part of the image at `ox`,`oy` (in cells) that is `sx` by `sy` cells. None if the
/// part starts outside the image.
pub fn sixel_scale(
    si: &sixel_image,
    mut xpixel: u32,
    mut ypixel: u32,
    ox: u32,
    oy: u32,
    mut sx: u32,
    mut sy: u32,
    colours: i32,
) -> Option<Box<sixel_image>> {
    log_debug!("sixel_scale");

    // We want to get the section of the image at ox,oy in image cells and
    // map it onto the same size in terminal cells.

    let (cx, cy) = sixel_size_in_cells(si);
    if ox >= cx {
        return None;
    }
    if oy >= cy {
        return None;
    }
    if ox + sx >= cx {
        sx = cx - ox;
    }
    if oy + sy >= cy {
        sy = cy - oy;
    }

    if xpixel == 0 {
        xpixel = si.xpixel;
    }
    if ypixel == 0 {
        ypixel = si.ypixel;
    }

    let pox = ox * si.xpixel;
    let poy = oy * si.ypixel;
    let psx = sx * si.xpixel;
    let psy = sy * si.ypixel;

    let tsx = sx * xpixel;
    let tsy = sy * ypixel;

    let mut new = Box::new(sixel_image {
        xpixel,
        ypixel,
        p2: si.p2,
        used_colours: si.used_colours,
        set_ra: si.set_ra,
        limit: u64::MAX,
        ..Default::default()
    });

    // Subtract the slice origin, clamp to the slice size and resize.
    let ra_x = si.ra_x.saturating_sub(pox).min(psx);
    let ra_y = si.ra_y.saturating_sub(poy).min(psy);
    new.ra_x = (ra_x as u64 * xpixel as u64 / si.xpixel as u64) as u32;
    new.ra_y = (ra_y as u64 * ypixel as u64 / si.ypixel as u64) as u32;

    for y in 0..tsy {
        let py: u32 = poy + ((y as f64) * psy as f64 / tsy as f64) as u32;
        for x in 0..tsx {
            let px: u32 = pox + (x as f64 * psx as f64 / tsx as f64) as u32;
            sixel_set_pixel(&mut new, x, y, sixel_get_pixel(si, px, py));
        }
    }

    if colours != 0 {
        new.colours.clone_from(&si.colours);
    }
    Some(new)
}

/// Append `ch` repeated `count` times, using the `!` repeat introducer for more than three.
fn sixel_print_repeat(out: &mut Vec<u8>, count: u32, ch: u8) {
    match count {
        0 => {}
        1..=3 => out.extend(std::iter::repeat_n(ch, count as usize)),
        _ => {
            out.extend_from_slice(format!("!{count}").as_bytes());
            out.push(ch);
        }
    }
}

/// The compressed sixel pattern of one colour for the band being printed.
#[derive(Default)]
struct sixel_chunk {
    next_x: u32,
    next_y: u32,

    count: u32,
    pattern: u8,
    next_pattern: u8,

    data: Vec<u8>,
}

/// First pass over a band of six lines: build the compressed pattern of each
/// colour and note which colours (in order of first use) are active.
fn sixel_print_compress_colors(
    chunks: &mut [sixel_chunk],
    width: u32,
    height: u32,
    pixel: &impl Fn(u32, u32) -> u32,
    y: u32,
    active: &mut Vec<usize>,
) {
    for x in 0..width {
        let mut colours = [0usize; 6];
        for (i, colour) in colours.iter_mut().enumerate() {
            let i = i as u32;
            if y + i < height {
                // A colour without a register is not drawn.
                let c = pixel(x, y + i) as usize;
                if (1..=chunks.len()).contains(&c) {
                    *colour = c;
                    chunks[c - 1].next_pattern |= 1 << i;
                }
            }
        }

        for c in colours.into_iter().filter(|&c| c != 0).map(|c| c - 1) {
            let chunk = &mut chunks[c];
            if chunk.next_x == x + 1 {
                continue;
            }

            if chunk.next_y < y + 1 {
                chunk.next_y = y + 1;
                active.push(c);
            }

            let dx = x - chunk.next_x;
            if chunk.pattern != chunk.next_pattern || dx != 0 {
                sixel_print_repeat(&mut chunk.data, chunk.count, chunk.pattern + 0x3f);
                sixel_print_repeat(&mut chunk.data, dx, b'?');
                chunk.pattern = chunk.next_pattern;
                chunk.count = 0;
            }
            chunk.count += 1;
            chunk.next_pattern = 0;
            chunk.next_x = x + 1;
        }
    }
}

/// Encode a `width` x `height` image as a sixel DCS string with P2 `p2`, and
/// the raster attributes `ra` if there are any. `pixel` gives the colour
/// register plus one at each position (0 for no colour), `colours` the
/// register definitions and `used_colours` the number of registers the pixels
/// can use (which may be more than `colours`).
fn sixel_print_data(
    width: u32,
    height: u32,
    p2: u32,
    ra: Option<(u32, u32)>,
    colours: &[u32],
    used_colours: u32,
    pixel: impl Fn(u32, u32) -> u32,
) -> Vec<u8> {
    let mut out = Vec::with_capacity(8192);
    out.extend_from_slice(format!("\x1bP9;{p2}q").as_bytes());
    if let Some((ra_x, ra_y)) = ra {
        out.extend_from_slice(format!("\"1;1;{ra_x};{ra_y}").as_bytes());
    }

    for (i, c) in colours.iter().enumerate() {
        out.extend_from_slice(
            format!(
                "#{};{};{};{};{}",
                i,
                c >> 25,
                (c >> 16) & 0x1ff,
                (c >> 8) & 0xff,
                c & 0xff
            )
            .as_bytes(),
        );
    }

    let mut chunks: Vec<sixel_chunk> = std::iter::repeat_with(Default::default)
        .take(used_colours as usize)
        .collect();
    let mut active = Vec::new();
    for y in (0..height).step_by(6) {
        active.clear();
        sixel_print_compress_colors(&mut chunks, width, height, &pixel, y, &mut active);

        for &c in &active {
            let chunk = &mut chunks[c];
            out.extend_from_slice(format!("#{c}").as_bytes());
            out.append(&mut chunk.data);
            sixel_print_repeat(&mut out, chunk.count, chunk.pattern + 0x3f);
            out.push(b'$');
            chunk.next_x = 0;
            chunk.count = 0;
        }

        if out.last() == Some(&b'$') {
            out.pop();
        }
        out.push(b'-');
    }
    if out.last() == Some(&b'-') {
        out.pop();
    }

    out.extend_from_slice(b"\x1b\\");
    out
}

/// Print an image as a sixel string, with the colour registers of `map` if there is one. None
/// if the image uses no colour register.
pub(crate) fn sixel_print(si: &sixel_image, map: Option<&sixel_image>) -> Option<Vec<u8>> {
    let colours = map.map_or(&si.colours, |map| &map.colours);

    let used_colours = si.used_colours;
    if used_colours == 0 {
        return None;
    }

    let ra = si.set_ra.then_some((si.ra_x, si.ra_y));
    Some(sixel_print_data(
        si.x,
        si.y(),
        si.p2,
        ra,
        colours,
        used_colours,
        |x, y| sixel_get_pixel(si, x, y),
    ))
}

/// Convert one HLS component to RGB.
fn sixel_hue(p: f64, q: f64, mut t: f64) -> f64 {
    if t < 0.0 {
        t += 1.0;
    }
    if t > 1.0 {
        t -= 1.0;
    }
    if t < 1.0 / 6.0 {
        return p + (q - p) * 6.0 * t;
    }
    if t < 1.0 / 2.0 {
        return q;
    }
    if t < 2.0 / 3.0 {
        return p + (q - p) * (2.0 / 3.0 - t) * 6.0;
    }
    p
}

/// Convert a colour register to RGB.
fn sixel_colour_to_rgb(c: u32) -> [u8; 3] {
    let kind = c >> 25;
    if kind == 2 {
        return [(c >> 16) & 0xff, (c >> 8) & 0xff, c & 0xff].map(|v| ((v * 255 + 50) / 100) as u8);
    }
    if kind != 1 {
        return [0; 3];
    }

    let h = f64::from((c >> 16) & 0x1ff) / 360.0;
    let l = f64::from((c >> 8) & 0xff) / 100.0;
    let s = f64::from(c & 0xff) / 100.0;
    if s == 0.0 {
        return [(l * 255.0 + 0.5) as u8; 3];
    }
    let q = if l < 0.5 {
        l * (1.0 + s)
    } else {
        l + s - l * s
    };
    let p = 2.0 * l - q;

    // SIXEL HLS has blue at 0, red at 120 and green at 240 degrees.
    [h, h - 1.0 / 3.0, h + 1.0 / 3.0].map(|t| (sixel_hue(p, q, t) * 255.0 + 0.5) as u8)
}

/// Convert a parsed image into the common RGBA image.
pub(crate) fn sixel_to_image(si: &sixel_image, limits: &Limits) -> Option<ImageRef> {
    if u64::from(si.x) * u64::from(si.y()) > limits.size / 4 {
        return None;
    }
    let xpixel = if si.xpixel == 0 { 8 } else { si.xpixel };
    let ypixel = if si.ypixel == 0 { 16 } else { si.ypixel };
    let (sx, sy) = image_size_in_cells(si.x, si.y(), xpixel, ypixel);
    let canvas_width = sx.checked_mul(xpixel)?;
    let canvas_height = sy.checked_mul(ypixel)?;

    let width = si.x as usize;
    let size = width.checked_mul(si.y() as usize)?.checked_mul(4)?;
    let mut pixels = vec![0u8; size];
    for (y, row) in pixels.chunks_exact_mut((width * 4).max(1)).enumerate() {
        for (x, pixel) in row.as_chunks_mut::<4>().0.iter_mut().enumerate() {
            let c = sixel_get_pixel(si, x as u32, y as u32);
            if c == 0 {
                pixel[3] = if si.p2 == 1 { 0 } else { 255 };
                continue;
            }
            let rgb = si
                .colours
                .get(c as usize - 1)
                .map_or([0; 3], |&c| sixel_colour_to_rgb(c));
            *pixel = [rgb[0], rgb[1], rgb[2], 255];
        }
    }

    let geom = ImageGeom {
        src_x: 0,
        src_y: 0,
        src_w: si.x,
        src_h: si.y(),
        canvas_width,
        canvas_height,
        canvas_xoff: 0,
        canvas_yoff: 0,
        scaled_width: f64::from(si.x),
        scaled_height: f64::from(si.y()),
        sx,
        sy,
    };
    image_create(limits, ImageType::Sixel, geom, pixels.into())
}

/// RGB histogram entry.
#[derive(Clone, Copy, Default)]
struct sixel_hgram {
    count: u32,
    r: u64,
    g: u64,
    b: u64,
}

/// Bounds (red, green, blue) and population of one palette region.
#[derive(Clone, Copy)]
struct sixel_box {
    min: [u32; 3],
    max: [u32; 3],
    count: u32,
}

impl sixel_box {
    /// The histogram bins of the box, with their level of each component.
    fn bins(&self) -> impl Iterator<Item = ([u32; 3], usize)> {
        let [rmin, gmin, bmin] = self.min;
        let [rmax, gmax, bmax] = self.max;
        (rmin..=rmax).flat_map(move |r| {
            (gmin..=gmax).flat_map(move |g| {
                (bmin..=bmax).map(move |b| ([r, g, b], ((r << 10) | (g << 5) | b) as usize))
            })
        })
    }

    fn ranges(&self) -> [u32; 3] {
        [0, 1, 2].map(|i| self.max[i] - self.min[i])
    }

    /// Update the occupied bounds and the pixel count.
    fn update(&mut self, hg: &[sixel_hgram]) {
        let mut min = [SIXEL_HGRAM_LEVELS; 3];
        let mut max = [0; 3];
        let mut count = 0;
        for (level, index) in self.bins() {
            let n = hg[index].count;
            if n != 0 {
                for i in 0..3 {
                    min[i] = min[i].min(level[i]);
                    max[i] = max[i].max(level[i]);
                }
                count += n;
            }
        }
        self.count = count;
        if count != 0 {
            (self.min, self.max) = (min, max);
        }
    }

    /// Split at the weighted median of the widest component. The upper part is returned.
    fn split(&mut self, hg: &[sixel_hgram]) -> Option<sixel_box> {
        let [rrange, grange, brange] = self.ranges();
        if rrange == 0 && grange == 0 && brange == 0 {
            return None;
        }
        let channel = if grange >= rrange && grange >= brange {
            1
        } else if rrange >= brange {
            0
        } else {
            2
        };
        let mut levels = [0u32; SIXEL_HGRAM_LEVELS as usize];
        for (level, index) in self.bins() {
            levels[level[channel] as usize] += hg[index].count;
        }
        let (first, last) = (self.min[channel], self.max[channel]);

        // Find the weighted median without emptying either resulting box.
        let mut count = 0;
        let mut level = first;
        while level < last {
            count += levels[level as usize];
            if count >= self.count / 2 {
                break;
            }
            level += 1;
        }
        // Keep the maximum occupied level in the new box. The range is not empty.
        if level == last {
            level -= 1;
        }
        let mut new = *self;
        self.max[channel] = level;
        new.min[channel] = level + 1;
        self.update(hg);
        new.update(hg);
        (self.count != 0 && new.count != 0).then_some(new)
    }
}

/// Build an adaptive palette from an RGB histogram.
fn sixel_make_palette(hg: &[sixel_hgram]) -> Vec<[u8; 3]> {
    let mut first = sixel_box {
        min: [0; 3],
        max: [SIXEL_HGRAM_LEVELS - 1; 3],
        count: 0,
    };
    first.update(hg);
    if first.count == 0 {
        return Vec::new();
    }
    let mut boxes = vec![first];

    // Repeatedly split the most populated and varied colour region.
    while boxes.len() < SIXEL_PALETTE_SIZE {
        let mut best = None;
        let mut best_score = 0;
        for (i, b) in boxes.iter().enumerate() {
            let squares: u32 = b.ranges().iter().map(|r| r * r).sum();
            let score = u64::from(b.count) * u64::from(squares);
            if score > best_score {
                best = Some(i);
                best_score = score;
            }
        }
        let Some(new) = best.and_then(|i| boxes[i].split(hg)) else {
            break;
        };
        boxes.push(new);
    }

    // Average each region's colours into one palette entry.
    boxes
        .iter()
        .map(|b| {
            let (mut sum, mut count) = ([0u64; 3], 0u64);
            for (_, index) in b.bins() {
                let entry = &hg[index];
                sum[0] += entry.r;
                sum[1] += entry.g;
                sum[2] += entry.b;
                count += u64::from(entry.count);
            }
            sum.map(|v| ((v + count / 2) / count.max(1)) as u8)
        })
        .collect()
}

/// Find the closest palette entry for an RGB colour.
fn sixel_nearest_colour(palette: &[[u8; 3]], cache: &mut [u16], rgb: [i32; 3]) -> usize {
    let index = rgb.iter().fold(0, |n, &v| (n << 5) | (v as usize >> 3));
    if cache[index] != u16::MAX {
        return usize::from(cache[index]);
    }
    let mut best = 0;
    let mut best_distance = u64::MAX;
    for (i, p) in palette.iter().enumerate() {
        let [dr, dg, db] = [0, 1, 2].map(|c| i64::from(rgb[c] - i32::from(p[c])));
        let distance = (3 * dr * dr + 6 * dg * dg + db * db) as u64;
        if distance < best_distance {
            best = i;
            best_distance = distance;
        }
    }
    cache[index] = best as u16;
    best
}

/// Choose an indexed colour for a pixel and diffuse the error to the current and the next row,
/// at the position `at` of the pixel.
fn sixel_dither_pixel(
    palette: &[[u8; 3]],
    cache: &mut [u16],
    pixel: [u8; 4],
    current: &mut [i32],
    next: &mut [i32],
    at: usize,
) -> u32 {
    // Dither alpha to SIXEL's binary transparency.
    let alpha = (i32::from(pixel[3]) + current[at + 3] / 16).clamp(0, 255);
    let alphaerr = if alpha >= 128 { alpha - 255 } else { alpha };
    current[at + 7] += alphaerr * 7;
    next[at - 1] += alphaerr * 3;
    next[at + 3] += alphaerr * 5;
    next[at + 7] += alphaerr;
    if alpha < 128 {
        return 0;
    }

    let rgb = [0, 1, 2].map(|c| (i32::from(pixel[c]) + current[at + c] / 16).clamp(0, 255));
    let c = sixel_nearest_colour(palette, cache, rgb);

    // Diffuse the colour error with the 7:3:5:1 kernel.
    for i in 0..3 {
        let err = rgb[i] - i32::from(palette[c][i]);
        current[at + 4 + i] += err * 7;
        next[at - 4 + i] += err * 3;
        next[at + i] += err * 5;
        next[at + 4 + i] += err;
    }
    c as u32 + 1
}

/// Make an indexed image from the cells `cx`,`cy` to `csx` by `csy` of an image, for cells of
/// `cw` by `ch` pixels.
fn sixel_make_image(
    limits: &Limits,
    im: &Image,
    (cx, cy, csx, csy): (u32, u32, u32, u32),
    (cw, ch): (u32, u32),
) -> Option<sixel_image> {
    let ig = &im.geom;

    // Work out the requested cell crop in destination pixel coordinates.
    let dst_w = ig.sx.checked_mul(cw)?;
    let dst_h = ig.sy.checked_mul(ch)?;
    let content = |off: u32, scaled: f64, dst: u32, canvas: u32| {
        let n = (((f64::from(off) + scaled) * f64::from(dst)) / f64::from(canvas)).ceil();
        (n as u64).min(u64::from(dst))
    };
    let content_width = content(ig.canvas_xoff, ig.scaled_width, dst_w, ig.canvas_width);
    let content_height = content(ig.canvas_yoff, ig.scaled_height, dst_h, ig.canvas_height);

    // Clip the requested cell rectangle to output pixel bounds.
    let left = u64::from(cx) * u64::from(cw);
    let top = u64::from(cy) * u64::from(ch);
    let right = ((u64::from(cx) + u64::from(csx)) * u64::from(cw)).min(content_width);
    let bottom = ((u64::from(cy) + u64::from(csy)) * u64::from(ch)).min(content_height);
    if right <= left || bottom <= top {
        return None;
    }
    let sx = (right - left) as u32;
    let sy = (bottom - top) as u32;
    if sx > SIXEL_WIDTH_LIMIT
        || sy > SIXEL_HEIGHT_LIMIT
        || u64::from(sx) * u64::from(sy) > limits.size / 4
    {
        return None;
    }

    // Map output pixels using their position in the full canvas.
    let pixel = |x: u32, y: u32| image_get_pixel(im, left as u32 + x, top as u32 + y, dst_w, dst_h);

    // Build an adaptive palette from the visible pixels.
    let mut hg = vec![sixel_hgram::default(); SIXEL_HGRAM_SIZE];
    for y in 0..sy {
        for x in 0..sx {
            let [r, g, b, a] = pixel(x, y);
            if a == 0 {
                continue;
            }
            let index =
                (usize::from(r >> 3) << 10) | (usize::from(g >> 3) << 5) | usize::from(b >> 3);
            let entry = &mut hg[index];
            entry.count += 1;
            entry.r += u64::from(r);
            entry.g += u64::from(g);
            entry.b += u64::from(b);
        }
    }
    let palette = sixel_make_palette(&hg);
    if palette.is_empty() {
        return None;
    }

    let nc = palette.len() as u32;
    let mut si = sixel_image {
        p2: 1,
        set_ra: true,
        ra_x: sx,
        ra_y: sy,
        used_colours: nc,
        limit: limits.size,
        colours: palette
            .iter()
            .map(|p| {
                let [r, g, b] = p.map(|v| (u32::from(v) * 100 + 127) / 255);
                (2 << 25) | (r << 16) | (g << 8) | b
            })
            .collect(),
        ..Default::default()
    };

    // Dither colour and alpha into the indexed image.
    let mut cache = vec![u16::MAX; SIXEL_HGRAM_SIZE];
    let width = (sx as usize + 2) * 4;
    let (mut current, mut next) = (vec![0i32; width], vec![0i32; width]);
    for y in 0..sy {
        for x in 0..sx {
            let c = sixel_dither_pixel(
                &palette,
                &mut cache,
                pixel(x, y),
                &mut current,
                &mut next,
                (x as usize + 1) * 4,
            );
            if c != 0 && sixel_set_pixel(&mut si, x, y, c) {
                return None;
            }
        }
        std::mem::swap(&mut current, &mut next);
        next.fill(0);
    }
    Some(si)
}

/// The bytes of an indexed image, for the size of the cache.
fn sixel_image_size(si: &sixel_image) -> usize {
    size_of::<sixel_image>()
        + si.lines.len() * size_of::<sixel_line>()
        + si.allocated as usize
        + si.colours.len() * size_of::<u32>()
}

/// The converted images, by image ID and cell size. The least recently used one goes first.
pub(crate) struct SixelCache {
    items: BTreeMap<(u32, u32, u32), SixelItem>,
    size: usize,
    clock: u64,
}

struct SixelItem {
    image: Rc<sixel_image>,
    size: usize,
    used: u64,
}

impl SixelCache {
    pub(crate) const fn new() -> Self {
        Self {
            items: BTreeMap::new(),
            size: 0,
            clock: 0,
        }
    }

    fn get(&mut self, key: (u32, u32, u32)) -> Option<Rc<sixel_image>> {
        self.clock += 1;
        let item = self.items.get_mut(&key)?;
        item.used = self.clock;
        Some(Rc::clone(&item.image))
    }

    /// Store an image of at most `SIXEL_CACHE_SIZE_LIMIT` bytes. `live` says if an image ID still
    /// has its image: the others are dropped before anything else.
    fn insert(
        &mut self,
        key: (u32, u32, u32),
        image: Rc<sixel_image>,
        size: usize,
        live: impl Fn(u32) -> bool,
    ) {
        let room = SIXEL_CACHE_SIZE_LIMIT.saturating_sub(size);
        if self.size > room {
            self.items.retain(|&(id, ..), item| {
                let keep = live(id);
                if !keep {
                    self.size -= item.size;
                }
                keep
            });
        }
        while self.size > room {
            let Some((&oldest, _)) = self.items.iter().min_by_key(|(_, item)| item.used) else {
                break;
            };
            if let Some(item) = self.items.remove(&oldest) {
                self.size -= item.size;
            }
        }
        self.clock += 1;
        let item = SixelItem {
            image,
            size,
            used: self.clock,
        };
        self.size += size;
        if let Some(old) = self.items.insert(key, item) {
            self.size -= old.size;
        }
    }
}

/// The whole image at the given cell size, from the cache.
fn sixel_get_image(limits: &Limits, im: &Image, cw: u32, ch: u32) -> Option<Rc<sixel_image>> {
    let key = (im.id, cw, ch);
    if let Some(si) = with_image_store_mut(|st| st.sixel_cache().0.get(key)) {
        return Some(si);
    }
    let si = sixel_make_image(limits, im, (0, 0, im.geom.sx, im.geom.sy), (cw, ch))?;
    let size = sixel_image_size(&si);
    if size > SIXEL_CACHE_SIZE_LIMIT {
        return None;
    }
    let si = Rc::new(si);
    with_image_store_mut(|st| {
        let (cache, live) = st.sixel_cache();
        cache.insert(key, Rc::clone(&si), size, live);
    });
    Some(si)
}

/// Copy a rectangle of cells from an indexed image.
fn sixel_crop(
    si: &sixel_image,
    (cx, cy, csx, csy): (u32, u32, u32, u32),
    (cw, ch): (u32, u32),
) -> Option<sixel_image> {
    let left = u64::from(cx) * u64::from(cw);
    let top = u64::from(cy) * u64::from(ch);
    let right = ((u64::from(cx) + u64::from(csx)) * u64::from(cw)).min(u64::from(si.ra_x));
    let bottom = ((u64::from(cy) + u64::from(csy)) * u64::from(ch)).min(u64::from(si.ra_y));
    if right <= left || bottom <= top {
        return None;
    }
    let (x, y) = (left as usize, top as usize);
    let (w, h) = ((right - left) as u32, (bottom - top) as u32);

    let lines = (0..h as usize)
        .map(|i| {
            let row = si
                .lines
                .get(y + i)
                .and_then(|src| src.data.get(x..))
                .unwrap_or_default();
            sixel_line {
                data: row[..row.len().min(w as usize)].to_vec(),
            }
        })
        .collect();
    Some(sixel_image {
        x: w,
        p2: si.p2,
        set_ra: true,
        ra_x: w,
        ra_y: h,
        used_colours: si.used_colours,
        colours: si.colours.clone(),
        lines,
        ..Default::default()
    })
}

/// Encode the cells `area` of an image as SIXEL, for cells of `cell` pixels.
pub(crate) fn sixel_from_image(
    limits: &Limits,
    im: &Image,
    area: (u32, u32, u32, u32),
    cell: (u32, u32),
) -> Option<Vec<u8>> {
    // Get a cached image, or convert just the requested cells.
    let si = match sixel_get_image(limits, im, cell.0, cell.1) {
        Some(cached) => sixel_crop(&cached, area, cell)?,
        None => sixel_make_image(limits, im, area, cell)?,
    };
    sixel_print(&si, None)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Print a grid of colour registers plus one (0 for none) with `n` defined
    /// registers and `used` registers in use.
    fn print_grid_used(grid: &[&[u32]], n: usize, used: u32, height: u32) -> Vec<u8> {
        let width = grid.first().map_or(0, |row| row.len()) as u32;
        let colours = vec![0x0200_0000; n];
        sixel_print_data(
            width,
            height,
            0,
            Some((width, height)),
            &colours,
            used,
            |x, y| {
                grid.get(y as usize)
                    .and_then(|row| row.get(x as usize))
                    .copied()
                    .unwrap_or(0)
            },
        )
    }

    fn print_grid(grid: &[&[u32]], n: usize, height: u32) -> Vec<u8> {
        print_grid_used(grid, n, n as u32, height)
    }

    fn repeat(count: u32, ch: u8) -> Vec<u8> {
        let mut out = Vec::new();
        sixel_print_repeat(&mut out, count, ch);
        out
    }

    /// What the parser made of an image.
    #[derive(Debug, PartialEq)]
    struct Parsed {
        size: (u32, u32),
        used_colours: u32,
        colours: Vec<u32>,
        raster: Option<(u32, u32)>,
    }

    /// Parse `src` (the data after the DCS parameters, from the q) and free the image.
    fn parsed(src: &[u8]) -> Option<Parsed> {
        let si = sixel_parse(src, 0, 1, 1)?;
        Some(Parsed {
            size: (si.x, si.y()),
            used_colours: si.used_colours,
            colours: si.colours.to_vec(),
            raster: si.set_ra.then_some((si.ra_x, si.ra_y)),
        })
    }

    /// The result of an image of one column that has one pixel row of 6, with the colour
    /// registers `used` and the definitions `colours`.
    fn one_column(used: u32, colours: &[u32], raster: Option<(u32, u32)>) -> Option<Parsed> {
        Some(Parsed {
            size: (1, 6),
            used_colours: used,
            colours: colours.to_vec(),
            raster,
        })
    }

    /// A colour as the parser stores it: the type (1 HLS, 2 RGB) and three values.
    fn colour(kind: u32, c1: u32, c2: u32, c3: u32) -> u32 {
        (kind << 25) | (c1 << 16) | (c2 << 8) | c3
    }

    #[test]
    fn colour_definitions_are_stored_by_register() {
        assert_eq!(
            parsed(b"q#0;2;100;0;0~"),
            one_column(1, &[colour(2, 100, 0, 0)], None)
        );
        // A register that is used and not defined makes no entry; the entries before
        // a defined register are 0.
        assert_eq!(parsed(b"q#0~"), one_column(1, &[], None));
        assert_eq!(
            parsed(b"q#1;2;1;2;3#1~"),
            one_column(2, &[0, colour(2, 1, 2, 3)], None)
        );
        // Two pixels with registers 0 and 5: the image is 2 columns wide, 6 registers are in use.
        assert_eq!(
            parsed(b"q#0~#5~"),
            Some(Parsed {
                size: (2, 6),
                used_colours: 6,
                colours: vec![],
                raster: None
            })
        );
    }

    #[test]
    fn colour_registers_are_limited_to_1024() {
        let ok = parsed(b"q#1024;2;1;2;3~").unwrap();
        assert_eq!(ok.used_colours, 1025);
        assert_eq!(ok.colours.len(), 1025);
        assert_eq!(ok.colours[1024], colour(2, 1, 2, 3));
        assert!(ok.colours[..1024].iter().all(|&c| c == 0));
        // Without a definition the register is only counted.
        assert_eq!(parsed(b"q#1024~"), one_column(1025, &[], None));
        assert_eq!(parsed(b"q#1025;2;1;2;3~"), None);
        assert_eq!(parsed(b"q#1025~"), None);
    }

    #[test]
    fn colour_values_are_limited_by_their_type() {
        // HLS (1): the hue is up to 360, the other two values up to 100.
        assert_eq!(
            parsed(b"q#0;1;360;100;100~"),
            one_column(1, &[colour(1, 360, 100, 100)], None)
        );
        for src in [
            &b"q#0;1;361;100;100~"[..],
            b"q#0;1;360;101;100~",
            b"q#0;1;360;100;101~",
        ] {
            assert_eq!(parsed(src), None, "{:?}", String::from_utf8_lossy(src));
        }
        // RGB (2): all three are up to 100.
        assert_eq!(
            parsed(b"q#0;2;100;100;100~"),
            one_column(1, &[colour(2, 100, 100, 100)], None)
        );
        for src in [
            &b"q#0;2;101;100;100~"[..],
            b"q#0;2;100;101;100~",
            b"q#0;2;100;100;101~",
            // No other type.
            b"q#0;3;1;1;1~",
            b"q#0;0;1;1;1~",
        ] {
            assert_eq!(parsed(src), None, "{:?}", String::from_utf8_lossy(src));
        }
    }

    #[test]
    fn colour_with_a_wrong_form_is_refused() {
        for src in [
            // A part is missing or there is one too many.
            &b"q#0;2;1;2~"[..],
            b"q#0;2;1~",
            b"q#0;2~",
            b"q#0;~",
            b"q#;~",
            b"q#0;2;1;2;3;4~",
            b"q#0;2;100;0;0;~",
            // A space or a sign is not a digit.
            b"q# 0;2;100;0;0~",
            b"q#0;2; 100;0;0~",
            b"q#0;+2;100;0;0~",
            b"q#0;2;+100;0;0~",
            b"q#+0;2;100;0;0~",
        ] {
            assert_eq!(parsed(src), None, "{:?}", String::from_utf8_lossy(src));
        }
        // A space ends the parameters, and the data ignores it and what follows the number.
        assert_eq!(parsed(b"q#0 ;2;100;0;0~"), one_column(1, &[], None));
        assert_eq!(
            parsed(b"q#0;2;100;0;0 ~"),
            one_column(1, &[colour(2, 100, 0, 0)], None)
        );
    }

    #[test]
    fn raster_attributes_set_the_size_and_the_limits() {
        let raster = |size: (u32, u32), ra: Option<(u32, u32)>| {
            Some(Parsed {
                size,
                used_colours: 0,
                colours: vec![],
                raster: ra,
            })
        };
        assert_eq!(parsed(b"q\"1;1;4;3~~~~"), raster((4, 6), Some((4, 3))));
        // The two numbers of the aspect alone, or one, make no raster size.
        assert_eq!(parsed(b"q\"1;1~~~~"), raster((4, 6), None));
        assert_eq!(parsed(b"q\"1~~~~"), raster((4, 6), None));
        assert_eq!(parsed(b"q\"~~~~"), raster((4, 6), None));
        // A height of 0 is kept as the raster height.
        assert_eq!(parsed(b"q\"1;1;4;0~~~~"), raster((4, 6), Some((4, 0))));
        // A line break after the attributes is a line break.
        assert_eq!(parsed(b"q\"1;1;4;3-~~~~"), raster((4, 12), Some((4, 3))));
        // The limit is 10000 for the width and for the height.
        assert_eq!(
            parsed(b"q\"1;1;10000;6~"),
            raster((10000, 6), Some((10000, 6)))
        );
        assert_eq!(
            parsed(b"q\"1;1;4;10000~"),
            raster((4, 10000), Some((4, 10000)))
        );
        assert_eq!(parsed(b"q\"1;1;10001;6~"), None);
        assert_eq!(parsed(b"q\"1;1;4;10001~"), None);
        // The attributes and a colour in one image.
        assert_eq!(
            parsed(b"q\"1;1;4;3#0;2;1;2;3~"),
            Some(Parsed {
                size: (4, 6),
                used_colours: 1,
                colours: vec![colour(2, 1, 2, 3)],
                raster: Some((4, 3)),
            })
        );
    }

    #[test]
    fn raster_attributes_with_a_wrong_form_are_refused() {
        for src in [
            // Three numbers: the width is not closed by a ";".
            &b"q\"1;1;4~~~~"[..],
            // Five numbers.
            b"q\"1;1;4;3;5~~~~",
            // A space or a sign is not a digit.
            b"q\" 1;1;4;3~~~~",
            b"q\"1;1; 4;3~~~~",
            b"q\"+1;1;4;3~~~~",
        ] {
            assert_eq!(parsed(src), None, "{:?}", String::from_utf8_lossy(src));
        }
        // A space after the four numbers is data that is ignored.
        assert_eq!(
            parsed(b"q\"1;1;4;3 ~~~~").map(|p| p.raster),
            Some(Some((4, 3)))
        );
    }

    #[test]
    fn repeat_makes_the_width() {
        let wide = |x: u32| {
            Some(Parsed {
                size: (x, 6),
                used_colours: 0,
                colours: vec![],
                raster: None,
            })
        };
        assert_eq!(parsed(b"q!3~"), wide(3));
        assert_eq!(parsed(b"q!1~"), wide(1));
        assert_eq!(parsed(b"q!003~"), wide(3));
        assert_eq!(parsed(b"q!3~!2@"), wide(5));
        // The data of the pixels is any byte of the sixel range.
        assert_eq!(parsed(b"q!3x"), wide(3));
        // The limit is a width of 10000.
        assert_eq!(parsed(b"q!10000~"), wide(10000));
        assert_eq!(parsed(b"q!10001~"), None);
        // The digits are 30 at most, with the leading zeros: 31 is "not terminated".
        assert_eq!(parsed(b"q!000000000000000000000000000003~"), wide(3));
        assert_eq!(parsed(b"q!0000000000000000000000000000003~"), None);
        assert_eq!(parsed(b"q!00000000000000000000000000000003~"), None);
    }

    #[test]
    fn repeat_with_a_wrong_form_is_refused() {
        for src in [
            // A count of 0, no count, a sign or a space in place of the count.
            &b"q!0~"[..],
            b"q!~",
            b"q!+3~",
            b"q! 3~",
            // The repeat is the last byte, or has no data byte.
            b"q!3",
            b"q!",
        ] {
            assert_eq!(parsed(src), None, "{:?}", String::from_utf8_lossy(src));
        }
        // A data byte that sets no pixel gives an image of 0 rows.
        assert_eq!(parsed(b"q!3\x7f"), None);
    }

    #[test]
    fn repeat_uses_introducer_above_three() {
        assert_eq!(repeat(0, b'~'), b"");
        assert_eq!(repeat(3, b'~'), b"~~~");
        assert_eq!(repeat(4, b'~'), b"!4~");
        assert_eq!(repeat(120, b'?'), b"!120?");
    }

    #[test]
    fn one_colour_row() {
        let out = print_grid(&[&[1, 1, 1], &[1, 1, 1], &[1, 1, 1]], 1, 3);
        assert!(out.starts_with(b"\x1bP9;0q\"1;1;3;3#0;1;0;0;0"));
        // Three rows set bits 0-2, so each column is 7 + 0x3f = 'F'.
        assert!(
            out.ends_with(b"#0FFF\x1b\\"),
            "{:?}",
            String::from_utf8_lossy(&out)
        );
    }

    #[test]
    fn gaps_and_second_colour() {
        // Row 0 has colour 1 at x 0, 3, 4 and row 1 has colour 2 at x 1, 2: the
        // empty columns inside a row are '?', those after the last pixel are dropped.
        let out = print_grid(&[&[1, 0, 0, 1, 1], &[0, 2, 2, 0, 0]], 2, 6);
        assert!(
            out.ends_with(b"#0@??@@$#1?AA\x1b\\"),
            "{:?}",
            String::from_utf8_lossy(&out)
        );
    }

    #[test]
    fn bands_are_separated_and_reset() {
        let row: &[u32] = &[1, 1, 1];
        let grid = vec![row; 12];
        let out = print_grid(&grid, 1, 12);
        assert!(
            out.ends_with(b"#0~~~-#0~~~\x1b\\"),
            "{:?}",
            String::from_utf8_lossy(&out)
        );
    }

    #[test]
    fn empty_band_keeps_its_line_break() {
        // The middle band has no pixels but is not collapsed into one "-".
        let row: &[u32] = &[1, 1, 1];
        let empty: &[u32] = &[0, 0, 0];
        let mut grid = vec![row; 6];
        grid.extend(vec![empty; 6]);
        grid.extend(vec![row; 6]);
        let out = print_grid(&grid, 1, 18);
        assert!(
            out.ends_with(b"#0~~~--#0~~~\x1b\\"),
            "{:?}",
            String::from_utf8_lossy(&out)
        );
    }

    #[test]
    fn p2_and_raster_attributes_are_optional() {
        let out = sixel_print_data(2, 6, 1, None, &[0x0200_0000], 1, |_, _| 1);
        assert!(
            out.starts_with(b"\x1bP9;1q#0;1;0;0;0"),
            "{:?}",
            String::from_utf8_lossy(&out)
        );
        let out = sixel_print_data(2, 6, 0, Some((2, 3)), &[0x0200_0000], 1, |_, _| 1);
        assert!(
            out.starts_with(b"\x1bP9;0q\"1;1;2;3#0"),
            "{:?}",
            String::from_utf8_lossy(&out)
        );
    }

    #[test]
    fn colour_without_register_is_ignored() {
        let out = print_grid(&[&[5, 5], &[0, 1]], 1, 6);
        assert!(
            out.ends_with(b"#0?A\x1b\\"),
            "{:?}",
            String::from_utf8_lossy(&out)
        );
    }

    #[test]
    fn undefined_register_in_use_is_printed() {
        // Register 2 has no definition but the pixels use it: it still gets a chunk.
        let out = print_grid_used(&[&[3, 3]], 1, 3, 1);
        assert!(
            out.ends_with(b"#0;1;0;0;0#2@@\x1b\\"),
            "{:?}",
            String::from_utf8_lossy(&out)
        );
    }

    #[test]
    fn parsed_image_counts_used_registers() {
        let src = b"q#0;2;100;0;0#3~~~";
        let si = sixel_parse(src, 0, 1, 1).unwrap();
        assert_eq!((si.colours.len(), si.used_colours), (1, 4));
        let printed = sixel_print(&si, None).unwrap();
        assert!(printed.ends_with(b"#3~~~\x1b\\"));
    }

    /// The byte after a repeat count is not checked: as C does it with `u_char` arithmetic, a byte
    /// below '?' (0x3f) wraps, and the six low bits of the result are the pixels.
    #[test]
    fn repeat_takes_a_byte_below_the_data_range_with_its_low_bits() {
        let print = |src: &[u8]| {
            let si = sixel_parse(src, 0, 1, 1).unwrap();
            sixel_print(&si, None).unwrap()
        };
        for byte in [b'-', b'#', b'$', b';', b' ', 0u8] {
            // The data byte with the same six low bits.
            let same = (byte.wrapping_sub(0x3f) & 0x3f) + 0x3f;
            let mut low = b"q#0;2;100;0;0!5".to_vec();
            low.push(byte);
            let mut data = b"q#0;2;100;0;0!5".to_vec();
            data.push(same);
            let printed = print(&low);
            assert_eq!(printed, print(&data), "byte {byte:#x}");
            assert!(printed.ends_with(b"\x1b\\"));
        }
        // '-' is 0x2d: 0x2d - 0x3f wraps to 0xee, and the low bits 0x2e are the data byte 'm'.
        assert!(print(b"q#0;2;100;0;0!5-").ends_with(b"#0!5m\x1b\\"));
    }

    #[test]
    fn scaled_height_is_not_a_multiple_of_six() {
        // 12 pixel rows of 4 pixel cells: one cell of 4 pixels, not (4 / 6) * 6 = 0.
        let src = b"q\"1;1;3;12#0;2;100;0;0~~~-~~~";
        let si = sixel_parse(src, 0, 1, 4).unwrap();
        let new = sixel_scale(&si, 1, 4, 0, 0, 3, 1, 1).unwrap();
        assert_eq!((new.x, new.y()), (3, 4));
    }

    #[test]
    fn scaled_raster_size_is_offset_then_clamped() {
        // 10 pixels wide, with a raster size of 10x12; a slice 4 wide from x 3.
        let src = b"q\"1;1;10;12#0;2;100;0;0~~~~~~~~~~";
        let si = sixel_parse(src, 0, 1, 1).unwrap();
        let new = sixel_scale(&si, 1, 1, 3, 0, 4, 1, 1).unwrap();
        // 10 - 3 = 7 left of the raster size, limited to the 4 of the slice.
        assert_eq!((new.ra_x, new.ra_y), (4, 1));
    }

    #[test]
    fn print_then_parse_round_trips() {
        let src = b"q\"1;1;5;12#0;2;100;0;0#1;2;0;100;0#0@??@@$#1?AA-#1~~~~~";
        let si = sixel_parse(src, 1, 1, 1).unwrap();
        let printed = sixel_print(&si, None).unwrap();
        assert!(printed.starts_with(b"\x1bP9;1q\"1;1;5;12") && printed.ends_with(b"\x1b\\"));
        // The parser takes the data after the DCS parameters, from the q.
        let body = &printed[printed.iter().position(|&b| b == b'q').unwrap()..printed.len() - 2];
        let si2 = sixel_parse(body, 1, 1, 1).unwrap();
        assert_eq!((si.x, si.y()), (si2.x, si2.y()));
        assert_eq!((si2.set_ra, si2.ra_x, si2.ra_y), (true, 5, 12));
        for y in 0..si.y() {
            for x in 0..si.x {
                assert_eq!(sixel_get_pixel(&si, x, y), sixel_get_pixel(&si2, x, y));
            }
        }
    }

    /// The value and the end index that glibc gives for `src` followed by a NUL.
    fn libc_strtoul(src: &[u8]) -> (u64, usize) {
        crate::libc::strtoul_decimal(src)
    }

    /// Every string of `len` bytes from `alphabet`, as the same call of both functions.
    fn same_as_glibc(alphabet: &[u8], len: usize) {
        let mut src = vec![alphabet[0]; len];
        let mut index = vec![0usize; len];
        loop {
            assert_eq!(
                sixel_strtoul(&src, 0),
                libc_strtoul(&src),
                "{:?}",
                String::from_utf8_lossy(&src)
            );
            // The next string (an odometer over the alphabet).
            let mut i = 0;
            loop {
                if i == len {
                    return;
                }
                index[i] += 1;
                if index[i] < alphabet.len() {
                    src[i] = alphabet[index[i]];
                    break;
                }
                index[i] = 0;
                src[i] = alphabet[0];
                i += 1;
            }
        }
    }

    #[test]
    fn strtoul_gives_the_value_and_the_end_of_glibc() {
        // Every white space byte of the C locale, both signs, digits, a bytes that stops the
        // number, a byte of a multi-byte character and the NUL that ends the C string. The parser
        // takes the white space of glibc; the C library of macOS also skips 0x85 and 0xa0 in a
        // UTF-8 locale, so those bytes are compared on glibc only.
        let alphabet: &[u8] = if cfg!(target_env = "gnu") {
            b" \t\n\x0b\x0c\r+-059a;\x85\xa0\0"
        } else {
            b" \t\n\x0b\x0c\r+-059a;\0"
        };
        for len in 0..=4 {
            same_as_glibc(alphabet, len);
        }
        same_as_glibc(b" +-0159x", 6);
        for src in [
            &b"4294967295"[..],
            b"4294967296",
            b"18446744073709551615",
            b"18446744073709551616",
            b"99999999999999999999",
            b"000000000000000000000000000000018446744073709551615",
            b"-1",
            b"-0",
            b"-18446744073709551615",
            b"-18446744073709551616",
            b"-99999999999999999999",
            b"  \t+7;8",
            b"+-1",
            b"- 1",
            b"0x10",
            b"1e5",
        ] {
            assert_eq!(
                sixel_strtoul(src, 0),
                libc_strtoul(src),
                "{:?}",
                String::from_utf8_lossy(src)
            );
        }
        // The parser starts in the middle of a string.
        let src = b"#0;2;-5;+7; 8";
        for start in 0..=src.len() {
            let (value, end) = libc_strtoul(&src[start..]);
            assert_eq!(sixel_strtoul(src, start), (value, end + start), "{start}");
        }
    }

    #[test]
    fn a_number_must_start_with_a_digit_and_fit_in_a_u_int() {
        for src in [
            // No number.
            &b"q#~"[..],
            b"q#"[..].as_ref(),
            b"q#;~",
            b"q#-1~",
            b"q#0;~",
            b"q#0;2;;0;0~",
            b"q#0;2;0;0;~",
            b"q\"1;1;;6~",
            b"q\"1;1;4;~",
            // 4294967296 does not fit: it is not cut to 0.
            b"q#4294967296;2;1;2;3~",
            b"q#0;4294967298;1;2;3~",
            b"q#0;2;4294967296;2;3~",
            b"q#0;2;1;2;99999999999999999999~",
            b"q\"1;1;4294967297;6~",
            b"q\"1;1;4;4294967297~",
        ] {
            assert_eq!(parsed(src), None, "{:?}", String::from_utf8_lossy(src));
        }
        // Leading zeros are digits.
        assert_eq!(
            parsed(b"q#000000000000000000000000000001~"),
            one_column(2, &[], None)
        );
        // The first two raster numbers are not used, so their value has no limit.
        assert_eq!(parsed(b"q\"4294967296;;4;3~").map(|p| p.size), Some((4, 6)));
    }

    #[test]
    fn repeats_and_bands_stop_at_the_limits() {
        let image = |body: &[u8]| {
            let mut src = b"q@".to_vec();
            src.extend_from_slice(body);
            parsed(&src).map(|p| p.size)
        };
        // The position is 1 after the "@": also a repeat that sets no pixel stops at 10000.
        assert_eq!(image(b"!9999?"), Some((1, 1)));
        assert_eq!(image(b"!10000?"), None);
        // The position is past the width before the repeat.
        assert_eq!(image(b"!9999??!1?"), None);
        // Painted at x = 9999, not at x = 10000.
        assert_eq!(image(b"!9998?@"), Some((10000, 1)));
        assert_eq!(image(b"!9999?@"), None);
        // The last band starts at y = 9996: a 1667th "-" is refused, painted or not.
        let last = b"-".repeat(1666);
        assert_eq!(image(&last), Some((1, 1)));
        assert_eq!(image(&[&last[..], b"-"].concat()), None);
        // Painted at y = 9999, not at y = 10000.
        assert_eq!(image(&[&last[..], b"G"].concat()), Some((1, 10000)));
        assert_eq!(image(&[&last[..], b"O"].concat()), None);
    }

    #[test]
    fn no_input_stops_the_parser() {
        const PIECES: [&[u8]; 20] = [
            b"\"",
            b"#",
            b"!",
            b"-",
            b"$",
            b";",
            b"0",
            b"1",
            b"6",
            b"9999",
            b"10000",
            b"4294967295",
            b"4294967296",
            b"?",
            b"~",
            b" ",
            b"\0",
            b"\x1b",
            b"\xff",
            b"1;1;",
        ];
        let mut seed: u64 = 0x9e37_79b9_7f4a_7c15;
        let mut next = || {
            seed ^= seed << 13;
            seed ^= seed >> 7;
            seed ^= seed << 17;
            seed
        };
        for _ in 0..3000 {
            let mut src = b"q".to_vec();
            for _ in 0..next() % 24 {
                src.extend_from_slice(PIECES[(next() % PIECES.len() as u64) as usize]);
            }
            // Cut anywhere.
            src.truncate((next() % (src.len() as u64 + 1)) as usize);
            if let Some(si) = sixel_parse(&src, 0, 1, 1) {
                assert!(si.x <= SIXEL_WIDTH_LIMIT && si.y() <= SIXEL_HEIGHT_LIMIT);
            }
        }
    }

    #[test]
    fn data_bytes_are_limited_in_width_and_height() {
        let image = |body: &[u8]| {
            let mut src = b"q".to_vec();
            src.extend_from_slice(body);
            parsed(&src).map(|p| p.size)
        };
        // 10000 pixels wide is the limit.
        assert_eq!(image(&b"~".repeat(10000)), Some((10000, 6)));
        assert_eq!(image(&b"~".repeat(10001)), None);
        // A pixel that is not set still moves the position, and "$" returns to the start.
        assert_eq!(image(b"???~"), Some((4, 6)));
        assert_eq!(image(b"~~~$@"), Some((3, 6)));
        // A byte outside "?" to "~" is ignored.
        assert_eq!(image(b"~\x01\x1f \x7f\x80\xff\0>~"), Some((2, 6)));
        // Each "-" is 6 rows; 10000 rows is the limit (1666 of them need 10002).
        let rows = |n: usize| image(&[b"-".repeat(n), b"~".to_vec()].concat());
        assert_eq!(rows(1665), Some((1, 9996)));
        assert_eq!(rows(1666), None);
    }

    const LIMITS: Limits = Limits {
        size: 1 << 20,
        count: 1000,
        total: 1 << 24,
    };

    fn image(src: &[u8], p2: u32) -> ImageRef {
        sixel_to_image(&sixel_parse(src, p2, 2, 4).unwrap(), &LIMITS).unwrap()
    }

    #[test]
    fn rgba_image_has_the_colours_and_the_background() {
        // Red at x 0, nothing at x 1, a register with no definition at x 2.
        let im = image(b"q#0;2;100;0;0#0~?#9~", 0);
        assert_eq!(
            (im.geom.src_w, im.geom.src_h, im.geom.sx, im.geom.sy),
            (3, 6, 2, 2)
        );
        assert_eq!((im.geom.canvas_width, im.geom.canvas_height), (4, 8));
        assert_eq!(
            &im.pixels()[..12],
            &[255, 0, 0, 255, 0, 0, 0, 255, 0, 0, 0, 255]
        );
        // P2 1 leaves a pixel with no colour transparent.
        assert_eq!(&image(b"q#0;2;100;0;0#0~?~", 1).pixels()[4..8], &[0; 4]);
    }

    #[test]
    fn hls_colours() {
        for (c, rgb) in [
            (colour(1, 0, 50, 100), [0, 0, 255]),
            (colour(1, 120, 50, 100), [255, 0, 0]),
            (colour(1, 240, 50, 100), [0, 255, 0]),
            (colour(1, 77, 40, 0), [102, 102, 102]),
            (colour(2, 0, 50, 100), [0, 128, 255]),
            (0, [0, 0, 0]),
        ] {
            assert_eq!(sixel_colour_to_rgb(c), rgb, "{c:#x}");
        }
    }

    #[test]
    fn output_image_is_converted_cropped_and_cached() {
        let im = image(b"q\"1;1;4;8#0;2;100;0;0!4~$-#1;2;0;0;100!4B", 1);
        let area = (0, 0, im.geom.sx, im.geom.sy);
        let whole = sixel_from_image(&LIMITS, &im, area, (2, 4)).unwrap();
        assert!(
            whole.starts_with(b"\x1bP9;1q\"1;1;4;8#0;2;"),
            "{:?}",
            String::from_utf8_lossy(&whole)
        );
        // One column of cells, the second row.
        let part = sixel_from_image(&LIMITS, &im, (1, 1, 1, 1), (2, 4)).unwrap();
        assert!(
            part.starts_with(b"\x1bP9;1q\"1;1;2;4#"),
            "{:?}",
            String::from_utf8_lossy(&part)
        );
        assert!(with_image_store_mut(|st| st.sixel_cache().0.get((im.id, 2, 4))).is_some());
        // Outside the image there is nothing.
        assert!(sixel_from_image(&LIMITS, &im, (2, 0, 1, 1), (2, 4)).is_none());
        // A transparent image has no palette.
        let empty = image(b"q\"1;1;4;6?", 1);
        assert!(sixel_from_image(&LIMITS, &empty, (0, 0, 2, 2), (2, 4)).is_none());
        // The limit counts the pixels of the output.
        let small = Limits { size: 64, ..LIMITS };
        assert!(sixel_make_image(&small, &im, area, (2, 4)).is_none());
    }

    #[test]
    fn cache_drops_dead_images_then_the_oldest() {
        let mut cache = SixelCache::new();
        let size = SIXEL_CACHE_SIZE_LIMIT / 3;
        let si = Rc::new(sixel_image::default());
        for id in 1..=3 {
            cache.insert((id, 1, 1), Rc::clone(&si), size, |_| true);
        }
        assert!(cache.get((1, 1, 1)).is_some());
        // 2 is the least recently used.
        cache.insert((4, 1, 1), Rc::clone(&si), size, |_| true);
        assert!(cache.get((2, 1, 1)).is_none() && cache.get((1, 1, 1)).is_some());
        // 3 has no image any more: it goes before an older one.
        cache.insert((5, 1, 1), Rc::clone(&si), size, |id| id != 3);
        assert!(cache.get((3, 1, 1)).is_none());
        assert_eq!(cache.items.len(), 3);
    }

    #[test]
    fn a_count_of_digits_only_is_taken_whole() {
        // Not a number with a sign or a space; more digits than a u32 holds are too wide.
        assert_eq!(parsed(b"q!4294967296~"), None);
        assert_eq!(parsed(b"q!99999999999999999999999~"), None);
        assert_eq!(parsed(b"q!10000~").map(|p| p.size), Some((10000, 6)));
    }
}
