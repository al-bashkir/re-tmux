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
use crate::{xmalloc::xrecallocarray__, *};

pub const SIXEL_COLOUR_REGISTERS: u32 = 1024;
const SIXEL_WIDTH_LIMIT: u32 = 10000;
const SIXEL_HEIGHT_LIMIT: u32 = 10000;

#[repr(C)]
struct sixel_line {
    x: u32,
    data: *mut u16,
}

#[repr(C)]
pub struct sixel_image {
    x: u32,
    y: u32,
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

    lines: *mut sixel_line,
}

unsafe fn sixel_parse_expand_lines(si: *mut sixel_image, y: u32) -> bool {
    unsafe {
        if y <= (*si).y {
            return false;
        }
        if y > SIXEL_HEIGHT_LIMIT {
            return true;
        }
        (*si).lines = xrecallocarray__((*si).lines, (*si).y as usize, y as usize).as_ptr();
        (*si).y = y;
        false
    }
}

unsafe fn sixel_parse_expand_line(si: *mut sixel_image, sl: *mut sixel_line, x: u32) -> bool {
    unsafe {
        if x <= (*sl).x {
            return false;
        }
        if x > SIXEL_WIDTH_LIMIT {
            return true;
        }
        if x > (*si).x {
            (*si).x = x;
        }
        (*sl).data = xrecallocarray__((*sl).data, (*sl).x as usize, (*si).x as usize).as_ptr();
        (*sl).x = (*si).x;
        false
    }
}

unsafe fn sixel_get_pixel(si: *mut sixel_image, x: u32, y: u32) -> u32 {
    unsafe {
        if y >= (*si).y {
            return 0;
        }
        let sl = (*si).lines.add(y as usize);
        if x >= (*sl).x {
            return 0;
        }
        *(*sl).data.add(x as usize) as u32
    }
}

unsafe fn sixel_set_pixel(si: *mut sixel_image, x: u32, y: u32, c: u32) -> bool {
    unsafe {
        if sixel_parse_expand_lines(si, y + 1) {
            return true;
        }
        let sl = (*si).lines.add(y as usize);
        if sixel_parse_expand_line(si, sl, x + 1) {
            return true;
        }
        *(*sl).data.add(x as usize) = c as u16;

        false
    }
}

unsafe fn sixel_parse_write(si: *mut sixel_image, ch: u32) -> bool {
    unsafe {
        for i in 0..6 {
            if ch & (1 << i) != 0 && sixel_set_pixel(si, (*si).dx, (*si).dy + i, (*si).dc) {
                return true;
            }
        }
        false
    }
}

unsafe fn sixel_parse_attributes(si: *mut sixel_image, cp: *const u8, end: *const u8) -> *const u8 {
    unsafe {
        let mut endptr: *mut u8 = null_mut();

        let mut last = cp;
        while last != end {
            if *last != b';' && (*last < b'0' || *last > b'9') {
                break;
            }
            last = last.add(1);
        }
        libc::strtoul(cp, &raw mut endptr, 10);
        if endptr.cast_const() == last || *endptr != b';' {
            return last;
        }
        libc::strtoul(endptr.add(1), &raw mut endptr, 10);
        if endptr.cast_const() == last {
            return last;
        }
        if *endptr != b';' {
            // log_debug("%s: missing ;", __func__);
            return null_mut();
        }

        let x = libc::strtoul(endptr.add(1), &raw mut endptr, 10) as u32;
        if endptr.cast_const() == last || *endptr != b';' {
            // log_debug("%s: missing ;", __func__);
            return null_mut();
        }
        if x > SIXEL_WIDTH_LIMIT {
            // log_debug("%s: image is too wide", __func__);
            return null_mut();
        }
        let y = libc::strtoul(endptr.add(1), &raw mut endptr, 10) as u32;
        if endptr.cast_const() != last {
            // log_debug("%s: extra ;", __func__);
            return null_mut();
        }
        if y > SIXEL_HEIGHT_LIMIT {
            // log_debug("%s: image is too tall", __func__);
            return null_mut();
        }

        (*si).x = x;
        sixel_parse_expand_lines(si, y);

        (*si).set_ra = true;
        (*si).ra_x = x;
        (*si).ra_y = y;

        last
    }
}

unsafe fn sixel_parse_colour(si: *mut sixel_image, cp: *const u8, end: *const u8) -> *const u8 {
    unsafe {
        let mut endptr: *mut u8 = null_mut();

        let mut last = cp;
        while last != end {
            if *last != b';' && (*last < b'0' || *last > b'9') {
                break;
            }
            last = last.add(1);
        }

        let c = libc::strtoul(cp, &raw mut endptr, 10) as u32;
        if c > SIXEL_COLOUR_REGISTERS {
            log_debug!("sixel_parse_colour: too many colours");
            return null_mut();
        }
        if (*si).used_colours <= c {
            (*si).used_colours = c + 1;
        }
        (*si).dc = c + 1;
        if endptr.cast_const() == last || *endptr != b';' {
            return last;
        }

        let type_ = libc::strtoul(endptr.add(1), &raw mut endptr, 10) as u32;
        if endptr.cast_const() == last || *endptr != b';' {
            log_debug!("sixel_parse_colour: missing ;");
            return null_mut();
        }
        let c1 = libc::strtoul(endptr.add(1), &raw mut endptr, 10) as u32;
        if endptr.cast_const() == last || *endptr != b';' {
            log_debug!("sixel_parse_colour: missing ;");
            return null_mut();
        }
        let c2 = libc::strtoul(endptr.add(1), &raw mut endptr, 10) as u32;
        if endptr.cast_const() == last || *endptr != b';' {
            log_debug!("sixel_parse_colour: missing ;");
            return null_mut();
        }
        let c3 = libc::strtoul(endptr.add(1), &raw mut endptr, 10) as u32;
        if endptr.cast_const() != last {
            log_debug!("sixel_parse_colour: missing ;");
            return null_mut();
        }

        // The first component of the HLS space (type 1) is a hue up to 360.
        if (type_ != 1 && type_ != 2)
            || (type_ == 1 && (c1 > 360 || c2 > 100 || c3 > 100))
            || (type_ == 2 && (c1 > 100 || c2 > 100 || c3 > 100))
        {
            log_debug!("sixel_parse_colour: invalid color {type_};{c1};{c2};{c3}");
            return null_mut();
        }

        if c as usize + 1 > (*si).colours.len() {
            (*si).colours.resize(c as usize + 1, 0);
        }
        (&mut *(*si).colours)[c as usize] = (type_ << 25) | (c1 << 16) | (c2 << 8) | c3;
        last
    }
}

unsafe fn sixel_parse_repeat(si: *mut sixel_image, cp: *const u8, end: *const u8) -> *const u8 {
    unsafe {
        const SIZE_OF_TMP: usize = 32;
        let mut tmp: [u8; SIZE_OF_TMP] = [0; SIZE_OF_TMP];

        let mut n: u32 = 0;

        let mut last = cp;
        while last != end {
            if *last < b'0' || *last > b'9' {
                break;
            }
            tmp[n as usize] = *last;
            n += 1;
            last = last.add(1);
            if n == (SIZE_OF_TMP as u32) - 1 {
                log_debug!("sixel_parse_repeat: repeat not terminated");
                return null_mut();
            }
        }
        if n == 0 || last == end {
            log_debug!("sixel_parse_repeat: repeat not terminated");
            return null_mut();
        }
        tmp[n as usize] = b'\0';

        let Ok(n) = strtonum((&raw const tmp) as *const u8, 1, SIXEL_WIDTH_LIMIT) else {
            log_debug!("sixel_parse_repeat: repeat too wide");
            return null_mut();
        };

        // As C: `u_char` arithmetic wraps for a byte below '?', and sixel_parse_write reads only
        // the six low bits.
        let ch = (*last).wrapping_sub(0x3f);
        last = last.add(1);
        for _ in 0..n {
            if sixel_parse_write(si, ch as u32) {
                log_debug!("sixel_parse_repeat: width limit reached");
                return null_mut();
            }
            (*si).dx += 1;
        }

        last
    }
}

pub unsafe fn sixel_parse(
    buf: *const u8,
    len: usize,
    p2: u32,
    xpixel: u32,
    ypixel: u32,
) -> *mut sixel_image {
    unsafe {
        let si: *mut sixel_image;
        let mut cp = buf;
        let end = buf.add(len);

        'bad: {
            if len == 0 || len == 1 || *cp != b'q' {
                log_debug!("sixel_parse: empty image");
                return null_mut();
            }
            cp = cp.add(1);

            si = xcalloc1::<sixel_image>() as *mut sixel_image;
            std::ptr::write(&raw mut (*si).colours, Vec::new()); // xcalloc leaves a null Vec
            (*si).xpixel = xpixel;
            (*si).ypixel = ypixel;
            (*si).p2 = p2;

            while cp != end {
                let ch = *cp;
                cp = cp.add(1);
                match ch {
                    b'"' => {
                        cp = sixel_parse_attributes(si, cp, end);
                        if cp.is_null() {
                            break 'bad;
                        }
                    }
                    b'#' => {
                        cp = sixel_parse_colour(si, cp, end);
                        if cp.is_null() {
                            break 'bad;
                        }
                    }
                    b'!' => {
                        cp = sixel_parse_repeat(si, cp, end);
                        if cp.is_null() {
                            break 'bad;
                        }
                    }
                    b'-' => {
                        (*si).dx = 0;
                        (*si).dy += 6;
                    }
                    b'$' => (*si).dx = 0,
                    _ => {
                        if ch >= 0x20 {
                            if !(0x3f..=0x7e).contains(&ch) {
                                break 'bad;
                            }
                            if sixel_parse_write(si, (ch - 0x3f) as u32) {
                                // log_debug("%s: width limit reached", __func__);
                                break 'bad;
                            }
                            (*si).dx += 1;
                        }
                    }
                }
            }

            if (*si).x == 0 || (*si).y == 0 {
                break 'bad;
            }
            return si;
        } // 'bad:
        sixel_free(si);

        null_mut()
    }
}

pub unsafe fn sixel_free(si: *mut sixel_image) {
    unsafe {
        for y in 0..(*si).y {
            free_((*(*si).lines.add(y as usize)).data);
        }
        free_((*si).lines);

        (*si).colours = Vec::new();
        free_(si);
    }
}

#[expect(dead_code)]
unsafe fn sixel_log(si: *mut sixel_image) {
    unsafe {
        let mut s: [u8; SIXEL_WIDTH_LIMIT as usize + 1] = [0; SIXEL_WIDTH_LIMIT as usize + 1];

        let (cx, cy) = sixel_size_in_cells(&*si);
        log_debug!("sixel_log: image {}x{} ({cx}x{cy})", (*si).x, (*si).y);
        for (i, c) in (*si).colours.iter().copied().enumerate() {
            log_debug!("sixel_log: colour {i} is {c:07x}");
        }

        let mut xx: u32 = 0;
        for y in 0..(*si).y {
            let sl = (*si).lines.add(y as usize);
            for x in 0..(*si).x {
                s[x as usize] = if x >= (*sl).x {
                    b'_'
                } else if *(*sl).data.add(x as usize) != 0 {
                    b'0' + ((*(*sl).data.add(x as usize) - 1) % 10) as u8
                } else {
                    b'.'
                };
                xx = x;
            }
            s[xx as usize] = b'\0';
            // log_debug!("sixel_log: {y:04}: {}", s);
        }
    }
}

pub fn sixel_size_in_cells(si: &sixel_image) -> (u32, u32) {
    (si.x.div_ceil(si.xpixel), si.y.div_ceil(si.ypixel))
}

pub unsafe fn sixel_scale(
    si: *mut sixel_image,
    mut xpixel: u32,
    mut ypixel: u32,
    ox: u32,
    oy: u32,
    mut sx: u32,
    mut sy: u32,
    colours: i32,
) -> *mut sixel_image {
    log_debug!("sixel_scale");
    unsafe {
        // We want to get the section of the image at ox,oy in image cells and
        // map it onto the same size in terminal cells.

        let (cx, cy) = sixel_size_in_cells(&*si);
        if ox >= cx {
            return null_mut();
        }
        if oy >= cy {
            return null_mut();
        }
        if ox + sx >= cx {
            sx = cx - ox;
        }
        if oy + sy >= cy {
            sy = cy - oy;
        }

        if xpixel == 0 {
            xpixel = (*si).xpixel;
        }
        if ypixel == 0 {
            ypixel = (*si).ypixel;
        }

        let pox = ox * (*si).xpixel;
        let poy = oy * (*si).ypixel;
        let psx = sx * (*si).xpixel;
        let psy = sy * (*si).ypixel;

        let tsx = sx * xpixel;
        let tsy = sy * ypixel;

        let new = xcalloc1::<sixel_image>() as *mut sixel_image;
        std::ptr::write(&raw mut (*new).colours, Vec::new()); // xcalloc leaves a null Vec
        (*new).xpixel = xpixel;
        (*new).ypixel = ypixel;
        (*new).p2 = (*si).p2;
        (*new).used_colours = (*si).used_colours;

        (*new).set_ra = (*si).set_ra;
        // Subtract the slice origin, clamp to the slice size and resize.
        let ra_x = (*si).ra_x.saturating_sub(pox).min(psx);
        let ra_y = (*si).ra_y.saturating_sub(poy).min(psy);
        (*new).ra_x = (ra_x as u64 * xpixel as u64 / (*si).xpixel as u64) as u32;
        (*new).ra_y = (ra_y as u64 * ypixel as u64 / (*si).ypixel as u64) as u32;

        for y in 0..tsy {
            let py: u32 = poy + ((y as f64) * psy as f64 / tsy as f64) as u32;
            for x in 0..tsx {
                let px: u32 = pox + (x as f64 * psx as f64 / tsx as f64) as u32;
                sixel_set_pixel(new, x, y, sixel_get_pixel(si, px, py));
            }
        }

        if colours != 0 {
            (*new).colours.clone_from(&(*si).colours);
        }
        new
    }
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

pub(crate) unsafe fn sixel_print(
    si: *mut sixel_image,
    map: *mut sixel_image,
    size: *mut usize,
) -> *mut u8 {
    unsafe {
        let colours = if !map.is_null() {
            &(*map).colours
        } else {
            &(*si).colours
        };

        let used_colours = (*si).used_colours;
        if used_colours == 0 {
            return null_mut();
        }

        // SAFETY: pixel only reads inside the image, sixel_get_pixel checks the bounds.
        let ra = (*si).set_ra.then_some(((*si).ra_x, (*si).ra_y));
        let out = sixel_print_data(
            (*si).x,
            (*si).y,
            (*si).p2,
            ra,
            colours,
            used_colours,
            |x, y| sixel_get_pixel(si, x, y),
        );

        let buf: *mut u8 = xmalloc(out.len() + 1).as_ptr().cast();
        std::ptr::copy_nonoverlapping(out.as_ptr(), buf, out.len());
        *buf.add(out.len()) = b'\0';
        if !size.is_null() {
            *size = out.len();
        }
        buf
    }
}

#[expect(dead_code)]
unsafe fn sixel_to_screen(si: *mut sixel_image) -> *mut screen {
    unsafe {
        let mut ctx: screen_write_ctx = zeroed();
        let mut gc: grid_cell = zeroed();

        let (sx, sy) = sixel_size_in_cells(&*si);

        let s = Box::leak(Box::new(zeroed())) as *mut screen;
        screen_init(s, sx, sy, 0);

        memcpy__(&raw mut gc, &raw const GRID_DEFAULT_CELL);
        gc.attr |= grid_attr::GRID_ATTR_CHARSET | grid_attr::GRID_ATTR_DIM;
        utf8_set(&mut gc.data, b'~');

        screen_write_start(&raw mut ctx, s);
        if sx == 1 || sy == 1 {
            for y in 0..sy {
                for x in 0..sx {
                    grid_view_set_cell(&mut *screen_grid(s), x, y, &gc);
                }
            }
        } else {
            screen_write_box(
                &raw mut ctx,
                sx,
                sy,
                box_lines::BOX_LINES_DEFAULT,
                null(),
                None,
            );
            for y in 1..(sy - 1) {
                for x in 1..(sx - 1) {
                    grid_view_set_cell(&mut *screen_grid(s), x, y, &gc);
                }
            }
        }
        screen_write_stop(&raw mut ctx);
        s
    }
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
        // SAFETY: src is valid for its length, and the image is freed once.
        unsafe {
            let si = sixel_parse(src.as_ptr(), src.len(), 0, 1, 1);
            if si.is_null() {
                return None;
            }
            let out = Parsed {
                size: ((*si).x, (*si).y),
                used_colours: (*si).used_colours,
                colours: (*si).colours.to_vec(),
                raster: (*si).set_ra.then_some(((*si).ra_x, (*si).ra_y)),
            };
            sixel_free(si);
            Some(out)
        }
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
        assert_eq!(parsed(b"q#~"), one_column(1, &[], None));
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
            // A space or a sign is not a digit: the number would stop at the end of
            // the digits that the parser has found.
            b"q#0 ;2;100;0;0~",
            b"q# 0;2;100;0;0~",
            b"q#0;2; 100;0;0~",
            b"q#0;+2;100;0;0~",
            b"q#0;2;+100;0;0~",
            b"q#+0;2;100;0;0~",
            b"q#0;2;100;0;0 ~",
        ] {
            assert_eq!(parsed(src), None, "{:?}", String::from_utf8_lossy(src));
        }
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
            b"q\"1;1;4;3 ~~~~",
        ] {
            assert_eq!(parsed(src), None, "{:?}", String::from_utf8_lossy(src));
        }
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
        // SAFETY: src is valid for its length and the image and buffer are freed once.
        unsafe {
            let si = sixel_parse(src.as_ptr(), src.len(), 0, 1, 1);
            assert!(!si.is_null());
            assert_eq!(((*si).colours.len(), (*si).used_colours), (1, 4));
            let mut size = 0;
            let buf = sixel_print(si, null_mut(), &raw mut size);
            assert!(!buf.is_null());
            let printed = std::slice::from_raw_parts(buf, size);
            assert!(printed.ends_with(b"#3~~~\x1b\\"));
            free_(buf);
            sixel_free(si);
        }
    }

    /// The byte after a repeat count is not checked: as C does it with `u_char` arithmetic, a byte
    /// below '?' (0x3f) wraps, and the six low bits of the result are the pixels.
    #[test]
    fn repeat_takes_a_byte_below_the_data_range_with_its_low_bits() {
        let print = |src: &[u8]| {
            // SAFETY: src is valid for its length and the image and buffer are freed once.
            unsafe {
                let si = sixel_parse(src.as_ptr(), src.len(), 0, 1, 1);
                assert!(!si.is_null());
                let mut size = 0;
                let buf = sixel_print(si, null_mut(), &raw mut size);
                assert!(!buf.is_null());
                let printed = std::slice::from_raw_parts(buf, size).to_vec();
                free_(buf);
                sixel_free(si);
                printed
            }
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
        // SAFETY: src is valid for its length and both images are freed once.
        unsafe {
            let si = sixel_parse(src.as_ptr(), src.len(), 0, 1, 4);
            assert!(!si.is_null());
            let new = sixel_scale(si, 1, 4, 0, 0, 3, 1, 1);
            assert!(!new.is_null());
            assert_eq!(((*new).x, (*new).y), (3, 4));
            sixel_free(new);
            sixel_free(si);
        }
    }

    #[test]
    fn scaled_raster_size_is_offset_then_clamped() {
        // 10 pixels wide, with a raster size of 10x12; a slice 4 wide from x 3.
        let src = b"q\"1;1;10;12#0;2;100;0;0~~~~~~~~~~";
        // SAFETY: src is valid for its length and both images are freed once.
        unsafe {
            let si = sixel_parse(src.as_ptr(), src.len(), 0, 1, 1);
            assert!(!si.is_null());
            let new = sixel_scale(si, 1, 1, 3, 0, 4, 1, 1);
            assert!(!new.is_null());
            // 10 - 3 = 7 left of the raster size, limited to the 4 of the slice.
            assert_eq!(((*new).ra_x, (*new).ra_y), (4, 1));
            sixel_free(new);
            sixel_free(si);
        }
    }

    #[test]
    fn print_then_parse_round_trips() {
        let src = b"q\"1;1;5;12#0;2;100;0;0#1;2;0;100;0#0@??@@$#1?AA-#1~~~~~";
        // SAFETY: src and the printed buffer are valid for the lengths passed, and
        // each image and buffer is freed once.
        unsafe {
            let si = sixel_parse(src.as_ptr(), src.len(), 1, 1, 1);
            assert!(!si.is_null());
            let mut size = 0;
            let buf = sixel_print(si, null_mut(), &raw mut size);
            let printed = std::slice::from_raw_parts(buf, size);
            assert!(printed.starts_with(b"\x1bP9;1q\"1;1;5;12") && printed.ends_with(b"\x1b\\"));
            // The parser takes the data after the DCS parameters, from the q.
            let body =
                &printed[printed.iter().position(|&b| b == b'q').unwrap()..printed.len() - 2];
            let si2 = sixel_parse(body.as_ptr(), body.len(), 1, 1, 1);
            assert!(!si2.is_null());
            assert_eq!(((*si).x, (*si).y), ((*si2).x, (*si2).y));
            assert_eq!(((*si2).set_ra, (*si2).ra_x, (*si2).ra_y), (true, 5, 12));
            for y in 0..(*si).y {
                for x in 0..(*si).x {
                    assert_eq!(sixel_get_pixel(si, x, y), sixel_get_pixel(si2, x, y));
                }
            }
            free_(buf);
            sixel_free(si);
            sixel_free(si2);
        }
    }
}
