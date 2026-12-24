// Copyright (c) 2026 Nicholas Marriott <nicholas.marriott@gmail.com>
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

//! The Kitty graphics commands of programs (C: the input side of image-kitty.c).
//!
//! Each input parser of a pane keeps one unfinished transfer, and maps the image and placement
//! IDs of the program to images. A finished upload is an RGBA image; each placement is a child of
//! it. The store knows every state, to take an image that it removes out of the maps.
//!
//! A call that creates an image can remove other images, also from the maps of the running
//! command: no borrow of a state is held over such a call.

use std::cell::RefCell;
use std::collections::BTreeMap;
use std::rc::Rc;

use crate::compat::strtonum_;
use crate::image_decode::{image_base64_decode, image_png_decode, image_raw_decode};
use crate::image_grid::{
    image_clear, image_grid_clear, image_grid_clear_visible, image_grid_has_image,
    image_redraw_pane, image_write,
};
use crate::image_store::{
    ImageGeom, ImageRef, ImageType, Limits, image_create, image_create_with_parent, image_find,
    image_size_in_cells,
};
use crate::server_state::with_image_store_mut;
use crate::*;

pub type KittyRef = Rc<RefCell<KittyState>>;

/// The keys of the control data.
#[derive(Clone, Copy)]
struct Command {
    action: u8,
    format: u32,
    medium: u8,
    compression: u8,
    delete: u8,
    width: u32,
    height: u32,
    source_x: u32,
    source_y: u32,
    source_width: u32,
    source_height: u32,
    x_offset: u32,
    y_offset: u32,
    columns: u32,
    rows: u32,
    image_id: u32,
    image_number: u32,
    placement_id: u32,
    quiet: u32,
    data_size: u32,
    no_cursor: bool,
    more: bool,
}

/// An image ID of the program.
struct ImageMap {
    image: ImageRef,
    /// The placements in the order of creation: the ID of the program and of the image. A
    /// placement holds no image: that lives by the cells that show it.
    placements: Vec<(u32, u32)>,
}

/// The state of one input parser.
pub struct KittyState {
    /// The command of the transfer: a chunk after the first one only changes what it names.
    command: Command,
    /// The decoded chunks, at most image-size-limit bytes.
    data: Vec<u8>,
    images: BTreeMap<u32, ImageMap>,
}

/// The state of a new input parser, known to the image store.
pub fn kitty_state_new() -> KittyRef {
    let state = Rc::new(RefCell::new(KittyState {
        command: Command::new(),
        data: Vec::new(),
        images: BTreeMap::new(),
    }));
    with_image_store_mut(|st| st.add_kitty(&state));
    state
}

/// Take an image that the store removes out of the maps of all parsers.
pub fn kitty_remove_image(id: u32) {
    for state in with_image_store_mut(|st| st.kitty_states()) {
        state.borrow_mut().images.retain(|_, map| {
            let own = map.image.id == id;
            map.placements.retain(|&(_, image)| !own && image != id);
            !own
        });
    }
}

/// A number of the control data, as C `strtonum` reads it.
fn number(value: &[u8], min: i64, max: i64) -> Option<i64> {
    strtonum_(std::str::from_utf8(value).ok()?, min, max).ok()
}

impl Command {
    const fn new() -> Self {
        Self {
            action: b't',
            format: 32,
            medium: b'd',
            compression: b'o',
            delete: b'a',
            width: 0,
            height: 0,
            source_x: 0,
            source_y: 0,
            source_width: 0,
            source_height: 0,
            x_offset: 0,
            y_offset: 0,
            columns: 0,
            rows: 0,
            image_id: 0,
            image_number: 0,
            placement_id: 0,
            quiet: 0,
            data_size: 0,
            no_cursor: false,
            more: false,
        }
    }

    /// Change the keys that the control data names. All of them are read; the error is that of
    /// the first wrong one.
    fn parse(&mut self, data: &[u8]) -> Option<&'static str> {
        let mut error = None;
        let mut items = until_nul(data).split(|&b| b == b',').peekable();
        while let Some(item) = items.next() {
            // A comma may end the list.
            if item.is_empty() && items.peek().is_none() {
                break;
            }
            let found = match *item {
                [key, b'=', ref value @ ..] if !value.is_empty() => self.set(key, value),
                _ => Some("EINVAL"),
            };
            error = error.or(found);
        }
        error
    }

    /// Set one key. An unknown key does nothing.
    fn set(&mut self, key: u8, value: &[u8]) -> Option<&'static str> {
        const INT_MIN: i64 = i32::MIN as i64;
        const UINT_MAX: i64 = u32::MAX as i64;

        match key {
            b'a' | b't' | b'o' | b'd' => {
                let &[c] = value else {
                    return Some("EINVAL");
                };
                match key {
                    b'a' => self.action = c,
                    b't' => self.medium = c,
                    b'o' => self.compression = c,
                    _ => self.delete = c,
                }
            }
            b'z' => match number(value, INT_MIN, i64::from(i32::MAX)) {
                None => return Some("EINVAL"),
                Some(0) => (),
                Some(_) => return Some("ENOTSUP"),
            },
            b'U' | b'P' | b'Q' | b'H' | b'V' => {
                if number(value, INT_MIN, UINT_MAX) != Some(0) {
                    return Some("ENOTSUP");
                }
            }
            b'f' | b's' | b'v' | b'i' | b'I' | b'p' | b'q' | b'm' | b'S' | b'x' | b'y' | b'w'
            | b'h' | b'X' | b'Y' | b'c' | b'r' | b'C' => {
                let Some(Ok(n)) = number(value, 0, UINT_MAX).map(u32::try_from) else {
                    return Some("EINVAL");
                };
                match key {
                    b'f' => self.format = n,
                    b's' => self.width = n,
                    b'v' => self.height = n,
                    b'i' => self.image_id = n,
                    b'I' => self.image_number = n,
                    b'p' => self.placement_id = n,
                    b'q' => self.quiet = n,
                    b'm' => self.more = n != 0,
                    b'S' => self.data_size = n,
                    b'x' => self.source_x = n,
                    b'y' => self.source_y = n,
                    b'w' => self.source_width = n,
                    b'h' => self.source_height = n,
                    b'X' => self.x_offset = n,
                    b'Y' => self.y_offset = n,
                    b'c' => self.columns = n,
                    b'r' => self.rows = n,
                    _ => self.no_cursor = n != 0,
                }
            }
            _ => (),
        }
        None
    }

    /// The reply to the program, if the command wants one.
    fn reply(&self, message: &str) -> Option<Vec<u8>> {
        let ok = message == "OK";
        if self.quiet >= 2 || ok && (self.action == b'd' || self.quiet == 1) {
            return None;
        }
        if self.image_id == 0 && self.image_number == 0 && self.action != b'q' {
            return None;
        }

        let mut keys = Vec::new();
        if self.image_id != 0 || self.image_number == 0 {
            keys.push(format!("i={}", self.image_id));
        }
        if self.image_number != 0 {
            keys.push(format!("I={}", self.image_number));
        }
        if self.placement_id != 0 {
            keys.push(format!("p={}", self.placement_id));
        }
        Some(format!("\x1b_G{};{message}\x1b\\", keys.join(",")).into_bytes())
    }
}

/// One command of a program.
struct Kitty<'a, 'b> {
    state: &'a KittyRef,
    ctx: &'a mut screen_write_ctx<'b>,
    /// The size of a cell of the window in pixels.
    xpixel: u32,
    ypixel: u32,
    bg: u32,
}

/// Run the command of an APC string (without its `G`), and return the reply.
pub fn kitty_parse_input(
    state: &KittyRef,
    ctx: &mut screen_write_ctx<'_>,
    (xpixel, ypixel): (u32, u32),
    bg: u32,
    data: &[u8],
) -> Option<Vec<u8>> {
    let (control, payload) = match memchr::memchr(b';', data) {
        Some(at) => (&data[..at], &data[at + 1..]),
        None => (data, &[][..]),
    };

    let (mut command, error) = {
        let mut st = state.borrow_mut();
        if st.command.more {
            // A delete throws the transfer away.
            let mut next = Command::new();
            next.parse(control);
            if next.action == b'd' {
                st.data = Vec::new();
                st.command.more = false;
            }
        }
        if !st.command.more {
            st.command = Command::new();
        }
        st.command.more = false;
        let error = st.command.parse(control);
        // A placement ID needs an image ID. It is forgotten also for the chunks that follow.
        if error.is_none() && st.command.image_id == 0 && st.command.image_number == 0 {
            st.command.placement_id = 0;
        }
        (st.command, error)
    };

    let mut kitty = Kitty {
        state,
        ctx,
        xpixel,
        ypixel,
        bg,
    };
    // No message: more chunks follow.
    let message = match error {
        Some(error) => error,
        None => kitty.run(&mut command, payload)?,
    };

    let mut st = state.borrow_mut();
    st.data = Vec::new();
    st.command.more = false;
    command.reply(message)
}

impl Kitty<'_, '_> {
    /// Run a command whose control data is right. None if the transfer goes on.
    fn run(&mut self, command: &mut Command, payload: &[u8]) -> Option<&'static str> {
        if command.image_number != 0 {
            return Some(if command.image_id != 0 {
                "EINVAL"
            } else {
                "ENOTSUP"
            });
        }
        if command.medium != b'd' || !matches!(command.action, b't' | b'T' | b'q' | b'p' | b'd') {
            return Some("ENOTSUP");
        }
        if command.action == b'd' {
            if !matches!(command.delete, b'a' | b'A' | b'i' | b'I') {
                return Some("ENOTSUP");
            }
            self.delete(command);
            return Some("OK");
        }

        // Collect the image data until the last chunk arrives.
        let limits = Limits::from_options();
        if !payload.is_empty() && !self.append(payload, limits.size) {
            return Some("EINVAL");
        }
        if command.more {
            return None;
        }

        let (source, placed) = if command.action == b'p' {
            // Place an image that was uploaded before.
            let source = self
                .state
                .borrow()
                .images
                .get(&command.image_id)
                .map(|map| Rc::clone(&map.image));
            let Some(source) = source else {
                return Some("ENOENT");
            };
            let Some(placed) = self.place(&source, command, &limits) else {
                return Some("EINVAL");
            };
            (source, Some(placed))
        } else {
            let Some(source) = self.upload(command, &limits) else {
                return Some("EINVAL");
            };
            let placed = if command.action == b'T' {
                let Some(placed) = self.place(&source, command, &limits) else {
                    return Some("EINVAL");
                };
                Some(placed)
            } else {
                None
            };
            if command.action != b'q' {
                self.set_image(command.image_id, &source);
            }
            (source, placed)
        };

        if let Some(placed) = placed {
            placed.order_id.set(source.order_id.get());
            self.set_placement(command.image_id, command.placement_id, placed.id);
            image_write(self.ctx, &placed, self.bg, command.no_cursor);
        }
        Some("OK")
    }

    /// Decode one base64 chunk and add it to the data. False if it is wrong or too much.
    fn append(&self, payload: &[u8], limit: u64) -> bool {
        let mut st = self.state.borrow_mut();
        let have = st.data.len() as u64;
        if payload.len() as u64 > limit || have > limit {
            return false;
        }
        match image_base64_decode(payload, limit) {
            Some(chunk) if chunk.len() as u64 <= limit - have => {
                st.data.extend_from_slice(&chunk);
                true
            }
            _ => false,
        }
    }

    /// Decode the finished transfer and make an image of it.
    fn upload(&self, command: &mut Command, limits: &Limits) -> Option<ImageRef> {
        let z = match command.compression {
            b'o' => false,
            b'z' => true,
            _ => return None,
        };
        let data = std::mem::take(&mut self.state.borrow_mut().data);
        let pixels = match command.format {
            24 | 32 => image_raw_decode(
                &data,
                limits.size,
                command.format,
                command.width,
                command.height,
                z,
            )?,
            100 => {
                let (pixels, width, height) =
                    image_png_decode(&data, limits.size, z, u64::from(command.data_size))?;
                command.width = width;
                command.height = height;
                pixels
            }
            _ => return None,
        };
        drop(data);

        let xpixel = if self.xpixel == 0 { 8 } else { self.xpixel };
        let ypixel = if self.ypixel == 0 { 16 } else { self.ypixel };
        let (sx, sy) = image_size_in_cells(command.width, command.height, xpixel, ypixel);
        let geom = ImageGeom {
            src_x: 0,
            src_y: 0,
            src_w: command.width,
            src_h: command.height,
            canvas_width: xpixel.checked_mul(sx)?,
            canvas_height: ypixel.checked_mul(sy)?,
            canvas_xoff: 0,
            canvas_yoff: 0,
            scaled_width: f64::from(command.width),
            scaled_height: f64::from(command.height),
            sx,
            sy,
        };
        image_create(limits, ImageType::Kitty, geom, pixels.into())
    }

    /// A placement of `source`: a child image with the geometry in the pixels of the window.
    fn place(&self, source: &ImageRef, command: &Command, limits: &Limits) -> Option<ImageRef> {
        let geom = kitty_placement_geom(&source.geom, command, self.xpixel, self.ypixel)?;
        // An uploaded image has no crop, so its pixels start at its first byte.
        image_create_with_parent(limits, ImageType::Kitty, source, geom, source.stride, 0)
    }

    /// Set the image of an image ID. A replaced image loses its placements and gives its place in
    /// the drawing order to the new one.
    fn set_image(&self, id: u32, image: &ImageRef) {
        if id == 0 {
            return;
        }
        let old = self.state.borrow_mut().images.remove(&id);
        if let Some(old) = old {
            image.order_id.set(old.image.order_id.get());
            for (_, placed) in old.placements {
                image_clear(self.ctx, placed);
            }
        }
        self.state.borrow_mut().images.insert(
            id,
            ImageMap {
                image: Rc::clone(image),
                placements: Vec::new(),
            },
        );
    }

    /// Replace a placement that has an ID, or add one. The placements that are gone and come
    /// before it are dropped.
    fn set_placement(&self, image_id: u32, id: u32, placed: u32) {
        let replaced = {
            let mut st = self.state.borrow_mut();
            let Some(map) = st.images.get_mut(&image_id) else {
                return;
            };
            let mut at = 0;
            loop {
                let Some(entry) = map.placements.get_mut(at) else {
                    map.placements.push((id, placed));
                    break None;
                };
                if image_find(entry.1).is_none() {
                    map.placements.remove(at);
                } else if id != 0 && entry.0 == id {
                    break Some(std::mem::replace(&mut entry.1, placed));
                } else {
                    at += 1;
                }
            }
        };
        if let Some(image) = replaced {
            image_clear(self.ctx, image);
        }
    }

    /// Delete placements, and with an upper case selector also the images that lose the last one.
    fn delete(&self, command: &Command) {
        let release = command.delete.is_ascii_uppercase();
        let how = command.delete.to_ascii_lowercase();
        let screen = self.ctx.screen();
        let grid = screen.grid();

        // Drop the placements that are on neither grid of the screen.
        let prune = |map: &mut ImageMap| {
            let before = map.placements.len();
            map.placements.retain(|&(_, image)| {
                image_grid_has_image(grid, image)
                    || screen
                        .saved_grid
                        .as_deref()
                        .is_some_and(|saved| image_grid_has_image(saved, image))
            });
            before - map.placements.len()
        };

        let mut st = self.state.borrow_mut();
        for map in st.images.values_mut() {
            prune(map);
        }
        if how == b'a' {
            image_grid_clear_visible(grid, ImageType::Kitty);
        }
        st.images.retain(|&id, map| {
            let mut removed = 0;
            if how == b'i' {
                if id != command.image_id {
                    return true;
                }
                for &(placement, image) in &map.placements {
                    if command.placement_id == 0 || placement == command.placement_id {
                        removed += image_grid_clear(grid, image) as usize;
                    }
                }
                if command.placement_id == 0 {
                    removed += 1;
                }
            }
            removed += prune(map);
            !release || removed == 0 || !map.placements.is_empty()
        });
        drop(st);
        image_redraw_pane(self.ctx);
    }
}

/// The geometry of a placement: the source rectangle and the size in cells that the command asks
/// for, with cells of `xpixel` by `ypixel`. The order of the `f64` operations is that of C.
fn kitty_placement_geom(
    source: &ImageGeom,
    command: &Command,
    xpixel: u32,
    ypixel: u32,
) -> Option<ImageGeom> {
    let (src_x, src_y) = (command.source_x, command.source_y);
    if src_x >= source.src_w || src_y >= source.src_h {
        return None;
    }
    let mut src_w = source.src_w - src_x;
    if command.source_width != 0 {
        src_w = src_w.min(command.source_width);
    }
    let mut src_h = source.src_h - src_y;
    if command.source_height != 0 {
        src_h = src_h.min(command.source_height);
    }

    // The offsets stay in the first cell.
    let xpixel = if xpixel == 0 { 8 } else { xpixel };
    let ypixel = if ypixel == 0 { 16 } else { ypixel };
    let xoff = command.x_offset.min(xpixel - 1);
    let yoff = command.y_offset.min(ypixel - 1);

    let cells = |size: f64| (size <= f64::from(u16::MAX)).then_some(size as u32);
    let (mut sx, mut sy) = (command.columns, command.rows);
    let (mut width, mut height) = (f64::from(src_w), f64::from(src_h));
    if sx == 0 && sy == 0 {
        (sx, sy) = image_size_in_cells(
            src_w.checked_add(xoff)?,
            src_h.checked_add(yoff)?,
            xpixel,
            ypixel,
        );
    } else if sy == 0 {
        width = f64::from(sx) * f64::from(xpixel) - f64::from(xoff);
        height = f64::from(src_h) * width / f64::from(src_w);
        sy = cells(((height + f64::from(yoff)) / f64::from(ypixel)).ceil())?;
    } else if sx == 0 {
        height = f64::from(sy) * f64::from(ypixel) - f64::from(yoff);
        width = f64::from(src_w) * height / f64::from(src_h);
        sx = cells(((width + f64::from(xoff)) / f64::from(xpixel)).ceil())?;
    } else {
        width = f64::from(sx) * f64::from(xpixel) - f64::from(xoff);
        height = f64::from(sy) * f64::from(ypixel) - f64::from(yoff);
    }
    // The store checks the number of cells against the limit.
    if sx > u32::from(u16::MAX) || sy > u32::from(u16::MAX) {
        return None;
    }

    Some(ImageGeom {
        src_x,
        src_y,
        src_w,
        src_h,
        canvas_width: sx.checked_mul(xpixel)?,
        canvas_height: sy.checked_mul(ypixel)?,
        canvas_xoff: xoff,
        canvas_yoff: yoff,
        scaled_width: width,
        scaled_height: height,
        sx,
        sy,
    })
}
