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

//! The Kitty graphics commands of programs, and the images of terminals with Kitty graphics
//! (C: image-kitty.c).
//!
//! Each input parser of a pane keeps one unfinished transfer, and maps the image and placement
//! IDs of the program to images. A finished upload is an RGBA image; each placement is a child of
//! it. The store knows every state, to take an image that it removes out of the maps.
//!
//! A call that creates an image can remove other images, also from the maps of the running
//! command: no borrow of a state is held over such a call.

use std::cell::RefCell;
use std::collections::{BTreeMap, VecDeque};
use std::rc::Rc;

use miniz_oxide::deflate::compress_to_vec_zlib;

use crate::compat::b64::b64_ntop;
use crate::compat::strtonum_;
use crate::image_decode::{image_base64_decode, image_png_decode, image_raw_decode};
use crate::image_grid::{
    image_clear, image_grid_clear, image_grid_clear_visible, image_grid_has_image,
    image_redraw_pane, image_write,
};
use crate::image_store::{
    ImageGeom, ImageRect, ImageRef, ImageType, Limits, image_create, image_create_with_parent,
    image_find, image_get_pixel, image_size_in_cells,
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

// The output side. A terminal has uploads (scaled pixels) and, for each image that it shows, the
// rectangles of the uploaded pixels. A redraw marks the rectangles under it, keeps the pieces
// outside of it, and adds new ones; the end of the redraw sends the difference. The terminal draws
// its images in the order of their IDs, so an image that overlaps one with a smaller ID is
// uploaded again.

/// The raw bytes of one chunk of an upload.
const KITTY_CHUNK_SIZE: usize = 3072;

/// Kitty and Ghostty limit uploaded images to this number of pixels per side.
const KITTY_MAX_DIMENSION: u32 = 10000;

/// Where the output side sends.
pub trait KittyTerm {
    fn puts(&mut self, s: &[u8]);
    /// The base64 data of an upload.
    fn putn(&mut self, s: &[u8]);
    fn cursor(&mut self, x: u32, y: u32);
    /// A command that must reach the terminal also when it is stopped.
    fn delete(&mut self, s: &[u8]);
}

/// Source pixels and the scale of one upload.
#[derive(Clone, Copy)]
struct UploadGeom {
    /// The image that the pixels are sampled from.
    image_id: u32,
    /// The size of the full output.
    width: u32,
    height: u32,
    /// The part of the output that is uploaded.
    x: u32,
    y: u32,
    w: u32,
    h: u32,
    /// Source and output sizes of a shared source; `src_w` 0 uses the geometry of the image.
    src_w: u32,
    src_h: u32,
    dst_w: u32,
    dst_h: u32,
}

struct Upload {
    geom: UploadGeom,
    /// The bytes of the pixels that the terminal has.
    size: u64,
    /// The ID in the terminal, 0 until uploaded.
    kitty_id: u32,
    /// The number of entries with this upload.
    references: u32,
    next_placement: u32,
}

/// One rectangle on the terminal; the source is in pixels, the rest in cells.
struct Placed {
    id: u32,
    x: u32,
    y: u32,
    w: u32,
    h: u32,
    src_x: u32,
    src_y: u32,
    pending_delete: bool,
}

/// An image and its rectangles on the terminal.
struct Entry {
    image_id: u32,
    source_id: u32,
    geom: ImageGeom,
    order_id: u32,
    /// The number of the grid placement.
    index: u64,
    /// The upload must get a new ID, for the drawing order.
    replace: bool,
    /// The size of a cell when the entry was made.
    xpixel: u32,
    ypixel: u32,
    /// The part of the image that the upload is for, in cells.
    x: u32,
    y: u32,
    sx: u32,
    sy: u32,
    /// The origin of that part in the upload, in pixels.
    src_x: u32,
    src_y: u32,
    /// The key in `KittyOutput::uploads`.
    upload: u64,
    placements: VecDeque<Placed>,
}

/// The image uploads and placements of one terminal.
#[derive(Default)]
pub struct KittyOutput {
    /// In the drawing order.
    images: Vec<Entry>,
    /// In the order of creation.
    uploads: BTreeMap<u64, Upload>,
    next_upload: u64,
    /// The bytes of the uploaded pixels.
    size: u64,
    next_id: u32,
    changed: bool,
}

/// The image that owns the source pixels.
fn kitty_source(mut im: &ImageRef) -> &ImageRef {
    while let Some(parent) = &im.parent {
        im = parent;
    }
    im
}

/// Delete an upload of the terminal and its placements.
fn kitty_delete(out: &mut impl KittyTerm, id: u32) {
    out.delete(format!("\x1b_Ga=d,d=I,i={id},q=2\x1b\\").as_bytes());
}

/// Delete one placement of the terminal; the uploaded pixels stay.
fn kitty_delete_placement(out: &mut impl KittyTerm, upload: Option<&Upload>, placed: &mut Placed) {
    if let Some(upload) = upload
        && upload.kitty_id != 0
        && placed.id != 0
    {
        let s = format!(
            "\x1b_Ga=d,d=i,i={},p={},q=2\x1b\\",
            upload.kitty_id, placed.id
        );
        out.puts(s.as_bytes());
    }
    placed.id = 0;
}

/// Send a rectangle of the uploaded pixels.
fn kitty_send_placement(
    out: &mut impl KittyTerm,
    upload: &mut Upload,
    (xpixel, ypixel): (u32, u32),
    placed: &mut Placed,
) {
    upload.next_placement = upload.next_placement.wrapping_add(1).max(1);
    placed.id = upload.next_placement;
    let s = format!(
        "\x1b_Ga=p,i={},p={},x={},y={},w={},h={},c={},r={},C=1,q=2\x1b\\",
        upload.kitty_id,
        placed.id,
        placed.src_x,
        placed.src_y,
        placed.w.wrapping_mul(xpixel),
        placed.h.wrapping_mul(ypixel),
        placed.w,
        placed.h,
    );
    out.cursor(placed.x, placed.y);
    out.puts(s.as_bytes());
}

/// The pieces of the rectangle of `placed` that are outside the area `x`,`y`,`w`,`h`.
fn kitty_keep(
    placed: &Placed,
    (xpixel, ypixel): (u32, u32),
    (x, y, w, h): (u32, u32, u32, u32),
    pieces: &mut Vec<Placed>,
) {
    let (px0, px1) = (placed.x, placed.x.wrapping_add(placed.w));
    let (py0, py1) = (placed.y, placed.y.wrapping_add(placed.h));
    let (ix0, ix1) = (x.max(px0), x.wrapping_add(w).min(px1));
    let (iy0, iy1) = (y.max(py0), y.wrapping_add(h).min(py1));
    if ix0 == px0 && ix1 == px1 && iy0 == py0 && iy1 == py1 {
        return;
    }
    let mut piece = |x: u32, y: u32, w: u32, h: u32| {
        if w != 0 && h != 0 {
            pieces.push(Placed {
                id: 0,
                x,
                y,
                w,
                h,
                src_x: placed
                    .src_x
                    .wrapping_add((x - placed.x).wrapping_mul(xpixel)),
                src_y: placed
                    .src_y
                    .wrapping_add((y - placed.y).wrapping_mul(ypixel)),
                pending_delete: false,
            });
        }
    };
    // The area overlaps the rectangle, so no difference is negative.
    piece(px0, py0, px1 - px0, iy0 - py0);
    piece(px0, iy1, px1 - px0, py1 - iy1);
    piece(px0, iy0, ix0 - px0, iy1 - iy0);
    piece(ix1, iy0, px1 - ix1, iy1 - iy0);
}

/// Do any rectangles of two images overlap?
fn kitty_overlap(a: &Entry, b: &Entry) -> bool {
    a.placements.iter().any(|a| {
        b.placements.iter().any(|b| {
            a.x < b.x.wrapping_add(b.w)
                && b.x < a.x.wrapping_add(a.w)
                && a.y < b.y.wrapping_add(b.h)
                && b.y < a.y.wrapping_add(a.h)
        })
    })
}

impl KittyOutput {
    /// Find or make the upload for an entry, and take a reference to it. None if the image is too
    /// large.
    fn get_upload(&mut self, entry: &mut Entry, im: &ImageRef, limits: &Limits) -> Option<u64> {
        let src = kitty_source(im);
        let (ig, sg) = (&im.geom, &src.geom);
        let mut id = im.id;
        let (mut src_w, mut src_h) = (0, 0);

        let mut width = u64::from(ig.sx) * u64::from(entry.xpixel);
        let mut height = u64::from(ig.sy) * u64::from(entry.ypixel);
        let dst_w = u32::try_from(width).ok()?;
        let dst_h = u32::try_from(height).ok()?;
        if width * height > limits.size / 4 {
            return None;
        }
        let mut ox = entry.x.wrapping_mul(entry.xpixel);
        let mut oy = entry.y.wrapping_mul(entry.ypixel);
        let mut w = entry.sx.wrapping_mul(entry.xpixel);
        let mut h = entry.sy.wrapping_mul(entry.ypixel);

        // Share the source only when the crop starts and ends on output pixels.
        if !Rc::ptr_eq(src, im)
            && ig.canvas_xoff == 0
            && ig.canvas_yoff == 0
            && ig.scaled_width == f64::from(ig.canvas_width)
            && ig.scaled_height == f64::from(ig.canvas_height)
        {
            let x = u64::from(ig.src_x) * u64::from(dst_w);
            let y = u64::from(ig.src_y) * u64::from(dst_h);
            // An image has a source of at least one pixel.
            let (iw, ih) = (u64::from(ig.src_w).max(1), u64::from(ig.src_h).max(1));
            width = (u64::from(sg.src_w) * u64::from(dst_w)).div_ceil(iw);
            height = (u64::from(sg.src_h) * u64::from(dst_h)).div_ceil(ih);
            let mut reuse = false;
            if x % iw == 0
                && y % ih == 0
                && width <= u64::from(KITTY_MAX_DIMENSION)
                && height <= u64::from(KITTY_MAX_DIMENSION)
                && width * height <= limits.size / 4
            {
                // Share the source at the same scale.
                reuse = (ig.src_w == sg.src_w && ig.src_h == sg.src_h)
                    || self.images.iter().any(|before| {
                        let bg = &before.geom;
                        if before.source_id != entry.source_id
                            || bg.canvas_xoff != 0
                            || bg.canvas_yoff != 0
                            || bg.scaled_width != f64::from(bg.canvas_width)
                            || bg.scaled_height != f64::from(bg.canvas_height)
                        {
                            return false;
                        }
                        let bw = u64::from(bg.sx) * u64::from(before.xpixel);
                        let bh = u64::from(bg.sy) * u64::from(before.ypixel);
                        (u64::from(bg.src_x) * bw).checked_rem(u64::from(bg.src_w)) == Some(0)
                            && (u64::from(bg.src_y) * bh).checked_rem(u64::from(bg.src_h))
                                == Some(0)
                            && u64::from(bg.src_w) * u64::from(dst_w) == iw * bw
                            && u64::from(bg.src_h) * u64::from(dst_h) == ih * bh
                    });
            }
            if reuse {
                id = entry.source_id;
                (src_w, src_h) = (ig.src_w, ig.src_h);
                entry.src_x = (x / iw) as u32;
                entry.src_y = (y / ih) as u32;
                (ox, oy) = (0, 0);
                (w, h) = (width as u32, height as u32);
            } else {
                (width, height) = (u64::from(dst_w), u64::from(dst_h));
            }
        }

        let same = |upload: &Upload| {
            let ug = &upload.geom;
            ug.image_id == id
                && (ug.x, ug.y, ug.w, ug.h) == (ox, oy, w, h)
                && (src_w == 0
                    || (u64::from(ug.src_w) * u64::from(dst_w)
                        == u64::from(src_w) * u64::from(ug.dst_w)
                        && u64::from(ug.src_h) * u64::from(dst_h)
                            == u64::from(src_h) * u64::from(ug.dst_h)))
        };
        if let Some((&key, upload)) = self.uploads.iter_mut().find(|(_, u)| same(u)) {
            upload.references += 1;
            return Some(key);
        }
        Some(self.add_upload(UploadGeom {
            image_id: id,
            width: width as u32,
            height: height as u32,
            x: ox,
            y: oy,
            w,
            h,
            src_w,
            src_h,
            dst_w,
            dst_h,
        }))
    }

    fn add_upload(&mut self, geom: UploadGeom) -> u64 {
        self.next_upload += 1;
        self.uploads.insert(
            self.next_upload,
            Upload {
                geom,
                size: 0,
                kitty_id: 0,
                references: 1,
                next_placement: 0,
            },
        );
        self.next_upload
    }

    /// The entry for the part of an image that starts at the cell `src_x`,`src_y` of the grid
    /// placement `index`, at its place in the drawing order.
    fn get_image(
        &mut self,
        im: &ImageRef,
        index: u64,
        (src_x, src_y): (u32, u32),
        (xpixel, ypixel): (u32, u32),
        limits: &Limits,
    ) -> Option<usize> {
        let ig = &im.geom;
        // Each upload rectangle is within the terminal dimension limit.
        let xpixel = if xpixel == 0 { 8 } else { xpixel };
        let ypixel = if ypixel == 0 { 16 } else { ypixel };
        let sx = KITTY_MAX_DIMENSION / xpixel;
        let sy = KITTY_MAX_DIMENSION / ypixel;
        if sx == 0 || sy == 0 {
            return None;
        }
        let x = src_x / sx * sx;
        let y = src_y / sy * sy;

        if let Some(at) = self
            .images
            .iter()
            .position(|e| (e.image_id, e.index, e.x, e.y) == (im.id, index, x, y))
        {
            return Some(at);
        }

        // Keep the uploaded pixels when only the position of the image changes.
        let source_id = kitty_source(im).id;
        let moved = self.images.iter().position(|e| {
            e.source_id == source_id
                && (e.x, e.y) == (x, y)
                && e.geom == *ig
                && image_find(e.image_id).is_none()
        });
        let entry = if let Some(at) = moved {
            let mut entry = self.images.remove(at);
            for placed in &mut entry.placements {
                placed.pending_delete = true;
            }
            entry.image_id = im.id;
            if let Some(upload) = self.uploads.get_mut(&entry.upload)
                && upload.geom.src_w == 0
            {
                upload.geom.image_id = im.id;
            }
            entry.order_id = im.order_id.get();
            entry.index = index;
            entry
        } else {
            let mut entry = Entry {
                image_id: im.id,
                source_id,
                geom: *ig,
                order_id: im.order_id.get(),
                index,
                replace: false,
                xpixel,
                ypixel,
                x,
                y,
                sx: sx.min(ig.sx.saturating_sub(x)),
                sy: sy.min(ig.sy.saturating_sub(y)),
                src_x: 0,
                src_y: 0,
                upload: 0,
                placements: VecDeque::new(),
            };
            entry.upload = self.get_upload(&mut entry, im, limits)?;
            entry
        };

        let at = self
            .images
            .iter()
            .position(|b| (entry.order_id, entry.index) < (b.order_id, b.index))
            .unwrap_or(self.images.len());
        self.images.insert(at, entry);
        Some(at)
    }

    /// Record a part of an image to show, for a terminal with cells of `cell` pixels. It is cut at
    /// the upload rectangle boundaries.
    pub fn draw_rect(&mut self, rect: &ImageRect, cell: (u32, u32), limits: &Limits) {
        let (mut x, mut y, mut h) = (0, 0, 0);
        while y < rect.sy {
            while x < rect.sx {
                let (src_x, src_y) = (rect.src_x.wrapping_add(x), rect.src_y.wrapping_add(y));
                let Some(at) =
                    self.get_image(&rect.image, rect.index, (src_x, src_y), cell, limits)
                else {
                    return;
                };
                let Some(entry) = self.images.get_mut(at) else {
                    return;
                };
                let w = entry
                    .x
                    .wrapping_add(entry.sx)
                    .saturating_sub(src_x)
                    .min(rect.sx - x);
                h = entry
                    .y
                    .wrapping_add(entry.sy)
                    .saturating_sub(src_y)
                    .min(rect.sy - y);
                if w == 0 || h == 0 {
                    return;
                }
                entry.placements.push_front(Placed {
                    id: 0,
                    x: rect.dst_x.wrapping_add(x),
                    y: rect.dst_y.wrapping_add(y),
                    w,
                    h,
                    src_x: entry
                        .src_x
                        .wrapping_add((src_x - entry.x).wrapping_mul(entry.xpixel)),
                    src_y: entry
                        .src_y
                        .wrapping_add((src_y - entry.y).wrapping_mul(entry.ypixel)),
                    pending_delete: false,
                });
                self.changed = true;
                x += w;
            }
            x = 0;
            y += h;
        }
    }

    /// Mark the rectangles under an area that is drawn again, and keep their parts outside of it.
    pub fn redraw_start(&mut self, x: u32, y: u32, w: u32, h: u32) {
        let mut pieces = Vec::new();
        for entry in &mut self.images {
            let cell = (entry.xpixel, entry.ypixel);
            for placed in &mut entry.placements {
                if placed.pending_delete
                    || placed.x >= x.wrapping_add(w)
                    || placed.x.wrapping_add(placed.w) <= x
                    || placed.y >= y.wrapping_add(h)
                    || placed.y.wrapping_add(placed.h) <= y
                {
                    continue;
                }
                placed.pending_delete = true;
                self.changed = true;
                kitty_keep(placed, cell, (x, y, w, h), &mut pieces);
            }
            for piece in pieces.drain(..) {
                entry.placements.push_front(piece);
            }
        }
    }

    /// Move the rectangles with the rows of a scroll region that the terminal scrolls by `n`
    /// lines (negative: down).
    pub fn scroll(&mut self, out: &mut impl KittyTerm, (x, y, w, h): (u32, u32, u32, u32), n: i32) {
        let bottom = i64::from(y) + i64::from(h);
        for entry in &mut self.images {
            let upload = self.uploads.get(&entry.upload);
            entry.placements.retain_mut(|placed| {
                if placed.x < x
                    || placed.x.wrapping_add(placed.w) > x.wrapping_add(w)
                    || placed.y < y
                    || i64::from(placed.y) >= bottom
                {
                    return true;
                }
                let py = i64::from(placed.y) - i64::from(n);
                if py < i64::from(y) || py >= bottom {
                    kitty_delete_placement(out, upload, placed);
                    self.changed = true;
                    return false;
                }
                placed.y = py as u32;
                true
            });
        }
    }

    /// Drop an entry that is out of `images`. With `send`, delete it from the terminal.
    fn free_entry(&mut self, out: &mut impl KittyTerm, mut entry: Entry, send: bool) {
        let Some(upload) = self.uploads.get_mut(&entry.upload) else {
            return;
        };
        if send && upload.references > 1 {
            for placed in &mut entry.placements {
                kitty_delete_placement(out, Some(upload), placed);
            }
        }
        upload.references -= 1;
        if upload.references == 0 {
            if send && upload.kitty_id != 0 {
                kitty_delete(out, upload.kitty_id);
            }
            self.size = self.size.saturating_sub(upload.size);
            self.uploads.remove(&entry.upload);
        }
    }

    /// Delete the terminal state of a terminal that stops to use it. With `send`, the uploads are
    /// deleted from the terminal.
    pub fn free(self, out: &mut impl KittyTerm, send: bool) {
        if !send {
            return;
        }
        for upload in self.uploads.values().filter(|u| u.kitty_id != 0) {
            kitty_delete(out, upload.kitty_id);
        }
    }

    /// Remove the images that the server does not hold any more.
    fn free_stale(&mut self, out: &mut impl KittyTerm) {
        let mut at = 0;
        while let Some(entry) = self.images.get_mut(at) {
            if image_find(entry.source_id).is_none() {
                let entry = self.images.remove(at);
                self.free_entry(out, entry, true);
                self.changed = true;
                continue;
            }
            if image_find(entry.image_id).is_none() && !entry.placements.is_empty() {
                let upload = self.uploads.get(&entry.upload);
                for mut placed in entry.placements.drain(..) {
                    kitty_delete_placement(out, upload, &mut placed);
                }
                self.changed = true;
            }
            at += 1;
        }
    }

    /// Delete the oldest uploads that show nowhere, down to the image count and size limits.
    fn trim(&mut self, out: &mut impl KittyTerm, limits: &Limits) {
        let mut at = 0;
        while let Some(entry) = self.images.get(at) {
            if self.images.len() as u64 <= limits.count && self.size <= limits.total {
                break;
            }
            if !entry.placements.is_empty() {
                at += 1;
                continue;
            }
            let entry = self.images.remove(at);
            self.free_entry(out, entry, true);
        }
    }

    /// Send the pixels of an upload. False if they cannot be sent.
    fn upload(&mut self, out: &mut impl KittyTerm, key: u64) -> bool {
        let Some(upload) = self.uploads.get_mut(&key) else {
            return false;
        };
        let ug = upload.geom;
        if ug.w > KITTY_MAX_DIMENSION || ug.h > KITTY_MAX_DIMENSION {
            return false;
        }
        let Some(im) = image_find(ug.image_id) else {
            return false;
        };

        // Scale the output pixels.
        let (w, h) = (ug.w as usize, ug.h as usize);
        let mut pixels = Vec::with_capacity(w * h * 4);
        let source = im.pixels();
        for y in 0..ug.h {
            // The row of a shared source.
            let row =
                (u64::from(y) + u64::from(ug.y)) * u64::from(ug.src_h) / u64::from(ug.dst_h).max(1);
            let row = row as usize * im.stride;
            for x in 0..ug.w {
                let pixel = if ug.src_w == 0 {
                    image_get_pixel(
                        &im,
                        ug.x.wrapping_add(x),
                        ug.y.wrapping_add(y),
                        ug.width,
                        ug.height,
                    )
                } else {
                    // A shared source is sampled with integers only.
                    let sx = (u64::from(x) + u64::from(ug.x)) * u64::from(ug.src_w)
                        / u64::from(ug.dst_w).max(1);
                    source
                        .get(row + sx as usize * 4..)
                        .and_then(|p| p.first_chunk())
                        .copied()
                        .unwrap_or_default()
                };
                pixels.extend_from_slice(&pixel);
            }
        }

        upload.size = pixels.len() as u64;
        self.size += upload.size;

        // Send the compressed pixels if they are smaller.
        let compressed = compress_to_vec_zlib(&pixels, 1);
        let (data, compression) = if compressed.len() < pixels.len() {
            (compressed, "o=z,")
        } else {
            (pixels, "")
        };

        self.next_id = self.next_id.wrapping_add(1).max(1);
        upload.kitty_id = self.next_id;

        let chunks = data.len().div_ceil(KITTY_CHUNK_SIZE);
        for (i, chunk) in data.chunks(KITTY_CHUNK_SIZE).enumerate() {
            let more = u8::from(i + 1 < chunks);
            let s = if i == 0 {
                format!(
                    "\x1b_Ga=t,f=32,{compression}s={w},v={h},i={},q=2,m={more};",
                    upload.kitty_id
                )
            } else {
                format!("\x1b_Gm={more};")
            };
            out.puts(s.as_bytes());
            out.putn(&b64_ntop(chunk));
            out.puts(b"\x1b\\");
        }
        true
    }

    /// The end of a redraw: delete the old rectangles, upload what is missing and send the new
    /// rectangles.
    pub fn redraw_finish(&mut self, out: &mut impl KittyTerm, limits: &Limits) {
        self.free_stale(out);
        if !self.changed {
            self.trim(out, limits);
            return;
        }
        self.changed = false;

        for entry in &mut self.images {
            let upload = self.uploads.get(&entry.upload);
            entry.placements.retain_mut(|placed| {
                if placed.pending_delete {
                    kitty_delete_placement(out, upload, placed);
                }
                !placed.pending_delete
            });
            entry.replace = false;
        }

        // An upload that must be replaced takes its whole overlap group with it.
        let id_of = |uploads: &BTreeMap<u64, Upload>, key| {
            uploads.get(&key).map_or(0, |u: &Upload| u.kitty_id)
        };
        let mut changed = true;
        while changed {
            changed = false;
            for i in 0..self.images.len() {
                let Some((head, tail)) = self.images.split_at_mut_checked(i + 1) else {
                    break;
                };
                let Some(entry) = head.last_mut() else {
                    break;
                };
                if entry.placements.is_empty() {
                    continue;
                }
                let id = id_of(&self.uploads, entry.upload);
                for other in tail {
                    if other.placements.is_empty()
                        || (entry.replace && other.replace)
                        || !kitty_overlap(entry, other)
                        || (!entry.replace
                            && !other.replace
                            && id != 0
                            && id < id_of(&self.uploads, other.upload))
                    {
                        continue;
                    }
                    entry.replace = true;
                    other.replace = true;
                    changed = true;
                }
            }
        }

        // Overlapping images get uploads of their own, to keep their order.
        for at in 0..self.images.len() {
            let Some(entry) = self.images.get_mut(at) else {
                break;
            };
            if !entry.replace {
                continue;
            }
            let key = entry.upload;
            let Some(upload) = self.uploads.get_mut(&key) else {
                continue;
            };
            for placed in &mut entry.placements {
                kitty_delete_placement(out, Some(upload), placed);
            }
            if upload.references == 1 {
                if upload.kitty_id != 0 {
                    kitty_delete(out, upload.kitty_id);
                }
                self.size = self.size.saturating_sub(upload.size);
                upload.size = 0;
                upload.kitty_id = 0;
                continue;
            }
            upload.references -= 1;
            let geom = upload.geom;
            let new = self.add_upload(geom);
            if let Some(entry) = self.images.get_mut(at) {
                entry.upload = new;
            }
        }

        // Upload in the drawing order, and send the new rectangles.
        for at in 0..self.images.len() {
            let Some(entry) = self.images.get(at) else {
                break;
            };
            if entry.placements.is_empty() {
                continue;
            }
            let key = entry.upload;
            if id_of(&self.uploads, key) == 0 && !self.upload(out, key) {
                continue;
            }
            let (Some(entry), Some(upload)) = (self.images.get_mut(at), self.uploads.get_mut(&key))
            else {
                continue;
            };
            let cell = (entry.xpixel, entry.ypixel);
            for placed in entry.placements.iter_mut().filter(|p| p.id == 0) {
                kitty_send_placement(out, upload, cell, placed);
            }
        }
        self.trim(out, limits);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::image_store::tests::{LIMITS, geom, image};

    /// What the terminal gets, one line for each command; upload data is left out.
    #[derive(Default)]
    struct Sent {
        lines: Vec<String>,
        at: (u32, u32),
    }

    impl KittyTerm for Sent {
        fn puts(&mut self, s: &[u8]) {
            let s = String::from_utf8_lossy(s);
            let s = s.trim_start_matches("\x1b_G").trim_end_matches("\x1b\\");
            if let Some(command) = s.strip_prefix("a=p,") {
                self.lines
                    .push(format!("p {},{} {command}", self.at.0, self.at.1));
            } else if let Some(command) = s.strip_prefix("a=d,") {
                self.lines.push(format!("d {command}"));
            } else if s.starts_with("a=t") {
                self.lines.push(s.trim_end_matches(';').to_string());
            }
        }

        fn putn(&mut self, _: &[u8]) {}

        fn cursor(&mut self, x: u32, y: u32) {
            self.at = (x, y);
        }

        fn delete(&mut self, s: &[u8]) {
            self.puts(s);
        }
    }

    /// The whole image at `x`,`y`, with cells of 2 by 2 pixels.
    fn draw(out: &mut KittyOutput, im: &ImageRef, index: u64, x: u32, y: u32) {
        for row in 0..im.geom.sy {
            out.draw_rect(
                &ImageRect {
                    image: Rc::clone(im),
                    index,
                    sx: im.geom.sx,
                    sy: 1,
                    src_x: 0,
                    src_y: row,
                    dst_x: x,
                    dst_y: y + row,
                },
                (2, 2),
                &LIMITS,
            );
        }
    }

    fn finish(out: &mut KittyOutput) -> Vec<String> {
        let mut sent = Sent::default();
        out.redraw_finish(&mut sent, &LIMITS);
        sent.lines
    }

    #[test]
    fn a_redraw_keeps_the_pieces_outside_of_it() {
        let im = image(ImageType::Kitty, 3, 1);
        let mut out = KittyOutput::default();
        draw(&mut out, &im, 1, 0, 0);
        assert_eq!(
            finish(&mut out),
            [
                "a=t,f=32,o=z,s=6,v=2,i=1,q=2,m=0",
                "p 0,0 i=1,p=1,x=0,y=0,w=6,h=2,c=3,r=1,C=1,q=2",
            ]
        );
        // The middle cell is drawn again, with no image: the two sides stay, the upload too.
        out.redraw_start(1, 0, 1, 1);
        assert_eq!(
            finish(&mut out),
            [
                "d d=i,i=1,p=1,q=2",
                "p 2,0 i=1,p=2,x=4,y=0,w=2,h=2,c=1,r=1,C=1,q=2",
                "p 0,0 i=1,p=3,x=0,y=0,w=2,h=2,c=1,r=1,C=1,q=2",
            ]
        );
        // Nothing changed: nothing is sent.
        assert!(finish(&mut out).is_empty());
    }

    #[test]
    fn an_image_above_a_newer_one_is_uploaded_again() {
        let old = image(ImageType::Kitty, 1, 1);
        let new = image(ImageType::Kitty, 1, 1);
        let mut out = KittyOutput::default();
        draw(&mut out, &new, 2, 0, 0);
        assert_eq!(finish(&mut out).len(), 2);
        // The older image is under the newer one: the newer one needs a higher ID.
        draw(&mut out, &old, 1, 0, 0);
        let sent = finish(&mut out);
        assert_eq!(sent[0], "d d=i,i=1,p=1,q=2");
        assert_eq!(sent[1], "d d=I,i=1,q=2");
        assert!(sent[2].contains("i=2,"), "{sent:?}");
        assert!(sent[4].contains("i=3,"), "{sent:?}");
        assert_eq!(sent.len(), 6);
    }

    #[test]
    fn placements_share_an_upload_and_the_last_one_deletes_it() {
        let source = image(ImageType::Kitty, 2, 1);
        let place = || {
            image_create_with_parent(&LIMITS, ImageType::Kitty, &source, geom(2, 1), 16, 0).unwrap()
        };
        let (a, b) = (place(), place());
        let mut out = KittyOutput::default();
        draw(&mut out, &a, 1, 0, 0);
        draw(&mut out, &b, 2, 0, 1);
        let sent = finish(&mut out);
        assert_eq!(sent.len(), 3, "{sent:?}");
        assert_eq!((out.images.len(), out.uploads.len(), out.size), (2, 1, 32));

        drop(a);
        assert_eq!(finish(&mut out), ["d d=i,i=1,p=1,q=2"]);
        drop(b);
        drop(source);
        assert_eq!(finish(&mut out), ["d d=I,i=1,q=2"]);
        assert_eq!((out.images.len(), out.uploads.len(), out.size), (0, 0, 0));
    }

    #[test]
    fn scroll_moves_rectangles_and_drops_the_ones_that_leave() {
        let im = image(ImageType::Kitty, 1, 2);
        let mut out = KittyOutput::default();
        draw(&mut out, &im, 1, 0, 0);
        finish(&mut out);
        let mut sent = Sent::default();
        out.scroll(&mut sent, (0, 0, 80, 10), 1);
        assert_eq!(sent.lines, ["d d=i,i=1,p=2,q=2"]);
        out.scroll(&mut sent, (0, 0, 80, 10), -9);
        assert_eq!(sent.lines.len(), 1);
        assert_eq!(out.images[0].placements[0].y, 9);
        out.scroll(&mut sent, (0, 0, 80, 10), -1);
        assert_eq!(sent.lines.len(), 2);
    }

    #[test]
    fn trim_keeps_images_that_show() {
        let limits = Limits { count: 1, ..LIMITS };
        let (a, b) = (image(ImageType::Kitty, 1, 1), image(ImageType::Kitty, 1, 1));
        let mut out = KittyOutput::default();
        draw(&mut out, &a, 1, 0, 0);
        draw(&mut out, &b, 2, 1, 0);
        let mut sent = Sent::default();
        out.redraw_finish(&mut sent, &limits);
        assert_eq!(out.images.len(), 2);
        out.redraw_start(0, 0, 1, 1);
        sent.lines.clear();
        out.redraw_finish(&mut sent, &limits);
        assert_eq!(sent.lines, ["d d=i,i=1,p=1,q=2", "d d=I,i=1,q=2"]);
        assert_eq!(out.images.len(), 1);

        sent.lines.clear();
        out.free(&mut sent, true);
        assert_eq!(sent.lines, ["d d=I,i=2,q=2"]);
    }
}
