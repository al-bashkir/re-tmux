// Copyright (c) 2007 Nicholas Marriott <nicholas.marriott@gmail.com>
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

//! Decoded images (C: image.c).
//!
//! An image has RGBA pixels and a geometry: which part of the source to use, its size in cells,
//! and the scaling and padding. A child image shares the pixels of its parent with another
//! geometry. Scaling is only recorded, so clients with different cell sizes draw the same image.

use std::cell::{Cell, RefCell};
use std::collections::BTreeMap;
use std::rc::{Rc, Weak};

use crate::image_grid::{GridImages, image_grid_remove_all};
use crate::image_kitty::{KittyRef, KittyState};
use crate::image_sixel::SixelCache;
use crate::options_::options_global_number;
use crate::server_state::{all_client_ids, with_image_store_mut};
use crate::*;

pub type ImageRef = Rc<Image>;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ImageType {
    Sixel,
    Kitty,
}

/// Source image and placement geometry.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ImageGeom {
    /// Position and size within the source RGBA pixels.
    pub src_x: u32,
    pub src_y: u32,
    pub src_w: u32,
    pub src_h: u32,
    /// Actual image size in pixels, including padding.
    pub canvas_width: u32,
    pub canvas_height: u32,
    /// Content offset within the canvas, in pixels.
    pub canvas_xoff: u32,
    pub canvas_yoff: u32,
    /// Scaled source size in pixels, excluding padding.
    pub scaled_width: f64,
    pub scaled_height: f64,
    /// Actual image size in cells, including padding.
    pub sx: u32,
    pub sy: u32,
}

/// Bounds within a source image, in pixels.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ImageBounds {
    pub left: f64,
    pub top: f64,
    pub right: f64,
    pub bottom: f64,
    pub area: f64,
}

/// A part of an image to draw.
pub struct ImageRect {
    pub image: ImageRef,
    /// The number of the grid placement, for the drawing order.
    pub index: u64,
    /// Size in cells.
    pub sx: u32,
    pub sy: u32,
    /// Source in the image in cells.
    pub src_x: u32,
    pub src_y: u32,
    /// Destination on the terminal in cells.
    pub dst_x: u32,
    pub dst_y: u32,
}

/// The sums of the live images. Each image has a reference, so that its drop needs no store.
#[derive(Default)]
struct Totals {
    count: Cell<u32>,
    bytes: Cell<u64>,
    /// The number of the last use; the live image with the smallest number is the oldest.
    clock: Cell<u64>,
}

pub struct Image {
    pub id: u32,
    pub type_: ImageType,
    pub geom: ImageGeom,
    pub parent: Option<ImageRef>,
    /// The drawing order. Kitty can change it later.
    pub order_id: Cell<u32>,
    /// The bytes from the start of one row to the next.
    pub stride: usize,
    /// The start of the pixels of this image in `pixels`.
    offset: usize,
    /// The bytes that hold all the pixels of this image.
    pub size: usize,
    pixels: Rc<[u8]>,
    last_used: Cell<u64>,
    totals: Rc<Totals>,
}

impl Drop for Image {
    fn drop(&mut self) {
        let totals = &self.totals;
        totals.count.set(totals.count.get().saturating_sub(1));
        // A child has the pixels of its parent: they are counted once.
        if self.parent.is_none() {
            totals
                .bytes
                .set(totals.bytes.get().saturating_sub(self.size as u64));
        }
    }
}

impl Image {
    /// The pixels from the first one of the source part.
    pub fn pixels(&self) -> &[u8] {
        let skip = (self.geom.src_y as usize)
            .saturating_mul(self.stride)
            .saturating_add((self.geom.src_x as usize).saturating_mul(4))
            .saturating_add(self.offset);
        self.pixels.get(skip..).unwrap_or(&[])
    }
}

/// The images of the server: a field of `ServerState`.
pub struct ImageStore {
    totals: Option<Rc<Totals>>,
    next_id: u32,
    next_index: u64,
    images: BTreeMap<u32, Weak<Image>>,
    /// The placements of all grids, for `image_grid_remove_all`.
    grids: Vec<Weak<RefCell<GridImages>>>,
    /// The Kitty states of all input parsers, for `kitty_remove_image`.
    kitty: Vec<Weak<RefCell<KittyState>>>,
    /// The images converted to SIXEL (`image_sixel.rs`).
    sixel_cache: SixelCache,
}

impl ImageStore {
    pub const fn new() -> Self {
        Self {
            totals: None,
            next_id: 0,
            next_index: 0,
            images: BTreeMap::new(),
            grids: Vec::new(),
            kitty: Vec::new(),
            sixel_cache: SixelCache::new(),
        }
    }

    /// The SIXEL cache, and the test for an ID that still has its image.
    pub(crate) fn sixel_cache(&mut self) -> (&mut SixelCache, impl Fn(u32) -> bool + '_) {
        let images = &self.images;
        (&mut self.sixel_cache, move |id| {
            images.get(&id).is_some_and(|im| im.strong_count() != 0)
        })
    }

    fn totals(&mut self) -> Rc<Totals> {
        Rc::clone(self.totals.get_or_insert_with(Default::default))
    }

    fn live(&self) -> impl Iterator<Item = ImageRef> + '_ {
        self.images.values().filter_map(Weak::upgrade)
    }

    /// The number of the next placement.
    pub(crate) fn next_index(&mut self) -> u64 {
        self.next_index += 1;
        self.next_index
    }

    pub(crate) fn add_grid(&mut self, grid: &Rc<RefCell<GridImages>>) {
        self.grids.retain(|g| g.strong_count() != 0);
        self.grids.push(Rc::downgrade(grid));
    }

    pub(crate) fn grids(&self) -> Vec<Rc<RefCell<GridImages>>> {
        self.grids.iter().filter_map(Weak::upgrade).collect()
    }

    pub(crate) fn add_kitty(&mut self, state: &KittyRef) {
        self.kitty.retain(|s| s.strong_count() != 0);
        self.kitty.push(Rc::downgrade(state));
    }

    pub(crate) fn kitty_states(&self) -> Vec<KittyRef> {
        self.kitty.iter().filter_map(Weak::upgrade).collect()
    }
}

/// The values of the three limit options.
#[derive(Clone, Copy)]
pub struct Limits {
    /// image-size-limit
    pub size: u64,
    /// image-total-count-limit
    pub count: u64,
    /// image-total-size-limit
    pub total: u64,
}

impl Limits {
    pub fn from_options() -> Self {
        let get = |name| u64::try_from(options_global_number(name)).unwrap_or(0);
        Self {
            size: get("image-size-limit"),
            count: get("image-total-count-limit"),
            total: get("image-total-size-limit"),
        }
    }
}

/// Record the use of an image and of its parents.
pub fn image_touch(im: &Image) {
    let mut next = Some(im);
    while let Some(im) = next {
        let now = im.totals.clock.get() + 1;
        im.totals.clock.set(now);
        im.last_used.set(now);
        next = im.parent.as_deref();
    }
}

/// Find an image by its ID.
pub fn image_find(id: u32) -> Option<ImageRef> {
    with_image_store_mut(|st| st.images.get(&id).and_then(Weak::upgrade))
}

/// Is `im` the image `keep` or one of its parents?
fn image_is_kept(im: &ImageRef, mut keep: Option<&ImageRef>) -> bool {
    while let Some(k) = keep {
        if Rc::ptr_eq(k, im) {
            return true;
        }
        keep = k.parent.as_ref();
    }
    false
}

/// Is there room for `size` more bytes and one more image?
fn image_can_add(totals: &Totals, size: u64, limits: &Limits) -> bool {
    let bytes = totals.bytes.get();
    u64::from(totals.count.get()) < limits.count
        && bytes <= limits.total
        && size <= limits.total - bytes
}

/// The image that was not used for the longest time and that can go. A child has no bytes of its
/// own, so it does not help when bytes are what is missing.
fn image_find_oldest(
    keep: Option<&ImageRef>,
    size: u64,
    limits: &Limits,
    tried: &[u32],
) -> Option<ImageRef> {
    with_image_store_mut(|st| {
        let bytes = st.totals().bytes.get();
        let no_bytes = bytes > limits.total || size > limits.total - bytes;
        st.live()
            .filter(|im| !(im.parent.is_some() && no_bytes))
            .filter(|im| !image_is_kept(im, keep) && !tried.contains(&im.id))
            .min_by_key(|im| im.last_used.get())
    })
}

/// Remove an image and its children from all grids.
fn image_remove_all(im: &ImageRef) {
    let children: Vec<ImageRef> = with_image_store_mut(|st| {
        st.live()
            .filter(|child| child.parent.as_ref().is_some_and(|p| Rc::ptr_eq(p, im)))
            .collect()
    });
    for child in &children {
        image_remove_all(child);
    }
    image_grid_remove_all(im);
}

/// Check the limits and remove old images if needed. False if there is no room.
fn image_check_limits(keep: Option<&ImageRef>, size: u64, limits: &Limits) -> bool {
    let totals = with_image_store_mut(ImageStore::totals);
    if size > limits.total {
        return false;
    }
    if image_can_add(&totals, size, limits) {
        return true;
    }

    for c in all_client_ids() {
        with_state(|st| {
            st.clients.with_mut_any(c, |c| {
                let fd = c.fd.as_deref().map(std::os::fd::AsFd::as_fd);
                crate::image_draw::image_tty_free(&mut c.tty, fd, true);
            })
        });
    }
    let mut tried = Vec::new();
    while !image_can_add(&totals, size, limits) {
        let Some(oldest) = image_find_oldest(keep, size, limits, &tried) else {
            break;
        };
        // An image that something else holds stays: do not take it again.
        tried.push(oldest.id);
        image_remove_all(&oldest);
    }
    for c in all_client_ids() {
        server_redraw_client_id(c);
    }
    image_can_add(&totals, size, limits)
}

/// The checks and the new image of C `image_create_with_parent`.
fn image_new(
    limits: &Limits,
    type_: ImageType,
    parent: Option<&ImageRef>,
    geom: ImageGeom,
    stride: usize,
    offset: usize,
    pixels: Rc<[u8]>,
) -> Option<ImageRef> {
    let g = &geom;
    if g.src_w == 0 || g.src_h == 0 || g.canvas_width == 0 || g.canvas_height == 0 {
        return None;
    }
    if g.sx == 0 || g.sy == 0 {
        return None;
    }
    if u64::from(g.src_w) * u64::from(g.src_h) > limits.size / 4 {
        return None;
    }
    if g.sx > u32::from(u16::MAX) || g.sy > u32::from(u16::MAX) {
        return None;
    }
    let row = (g.src_w as usize).checked_mul(4)?;
    if u64::from(g.sx) * u64::from(g.sy) > limits.size || stride < row {
        return None;
    }
    if g.scaled_width <= 0.0 || g.scaled_height <= 0.0 {
        return None;
    }
    let size = (g.src_h as usize - 1)
        .checked_mul(stride)?
        .checked_add(row)?;
    // C trusts its caller here.
    if offset.checked_add(size)? > pixels.len() {
        return None;
    }

    // A child takes no new bytes.
    let new_bytes = if parent.is_none() { size as u64 } else { 0 };
    if !image_check_limits(parent, new_bytes, limits) {
        return None;
    }

    let im = with_image_store_mut(|st| {
        st.images.retain(|_, im| im.strong_count() != 0);
        loop {
            st.next_id = st.next_id.wrapping_add(1).max(1);
            if !st.images.contains_key(&st.next_id) {
                break;
            }
        }
        let id = st.next_id;
        let totals = st.totals();
        totals.count.set(totals.count.get() + 1);
        totals.bytes.set(totals.bytes.get() + new_bytes);
        let im = Rc::new(Image {
            id,
            type_,
            geom,
            order_id: Cell::new(parent.map_or(id, |p| p.order_id.get())),
            parent: parent.map(Rc::clone),
            stride,
            offset,
            size,
            pixels,
            last_used: Cell::new(0),
            totals,
        });
        st.images.insert(id, Rc::downgrade(&im));
        im
    });
    image_touch(&im);
    Some(im)
}

/// Create an image with the pixels, `src_w` * 4 bytes for a row.
pub fn image_create(
    limits: &Limits,
    type_: ImageType,
    geom: ImageGeom,
    pixels: Rc<[u8]>,
) -> Option<ImageRef> {
    let stride = (geom.src_w as usize).checked_mul(4)?;
    image_new(limits, type_, None, geom, stride, 0, pixels)
}

/// Create an image that shares the pixels of `parent`, from `offset` bytes after the start of the
/// pixels of the parent.
pub fn image_create_with_parent(
    limits: &Limits,
    type_: ImageType,
    parent: &ImageRef,
    geom: ImageGeom,
    stride: usize,
    offset: usize,
) -> Option<ImageRef> {
    let offset = parent.offset.checked_add(offset)?;
    let pixels = Rc::clone(&parent.pixels);
    image_new(limits, type_, Some(parent), geom, stride, offset, pixels)
}

/// Convert an output X position to a source image position in pixels.
fn image_map_x(ig: &ImageGeom, x: u32, w: u32) -> f64 {
    let mut p = f64::from(x) * f64::from(ig.canvas_width);
    p -= f64::from(ig.canvas_xoff) * f64::from(w);
    p *= f64::from(ig.src_w);
    p / (f64::from(w) * ig.scaled_width)
}

/// Convert an output Y position to a source image position in pixels.
fn image_map_y(ig: &ImageGeom, y: u32, h: u32) -> f64 {
    let p =
        (f64::from(y) * f64::from(ig.canvas_height)) - (f64::from(ig.canvas_yoff) * f64::from(h));
    (p * f64::from(ig.src_h)) / (f64::from(h) * ig.scaled_height)
}

/// Find the source image bounds for the part `x`,`y`,`w`,`h` of an output of `sx` by `sy`.
pub fn image_get_bounds(
    ig: &ImageGeom,
    x: u32,
    y: u32,
    w: u32,
    h: u32,
    sx: u32,
    sy: u32,
) -> Option<ImageBounds> {
    if x >= sx || y >= sy || w == 0 || h == 0 {
        return None;
    }
    let w = w.min(sx - x);
    let h = h.min(sy - y);

    let mut left = image_map_x(ig, x, sx);
    let mut top = image_map_y(ig, y, sy);
    let mut right = image_map_x(ig, x + w, sx);
    let mut bottom = image_map_y(ig, y + h, sy);
    let (src_w, src_h) = (f64::from(ig.src_w), f64::from(ig.src_h));
    if left >= src_w || top >= src_h || right <= 0.0 || bottom <= 0.0 {
        return None;
    }
    let area = (right - left) * (bottom - top);

    if left < 0.0 {
        left = 0.0;
    }
    if top < 0.0 {
        top = 0.0;
    }
    if right > src_w {
        right = src_w;
    }
    if bottom > src_h {
        bottom = src_h;
    }
    Some(ImageBounds {
        left,
        top,
        right,
        bottom,
        area,
    })
}

/// The pixel of the source image for a pixel of the full output canvas of `w` by `h`.
pub fn image_get_pixel(im: &Image, x: u32, y: u32, w: u32, h: u32) -> [u8; 4] {
    let ig = &im.geom;
    let px = image_map_x(ig, x, w);
    let py = image_map_y(ig, y, h);
    if px < 0.0 || py < 0.0 || px >= f64::from(ig.src_w) || py >= f64::from(ig.src_h) {
        return [0; 4];
    }
    let at = (py as usize) * im.stride + (px as usize) * 4;
    im.pixels()
        .get(at..)
        .and_then(|p| p.first_chunk())
        .copied()
        .unwrap_or_default()
}

/// The size in cells of an image of `w` by `h` pixels.
pub fn image_size_in_cells(w: u32, h: u32, xpixel: u32, ypixel: u32) -> (u32, u32) {
    let xpixel = if xpixel == 0 { 8 } else { xpixel };
    let ypixel = if ypixel == 0 { 16 } else { ypixel };
    (w.div_ceil(xpixel), h.div_ceil(ypixel))
}

/// The source pixels (x, y, width, height) under a rectangle of placement cells; all zero if
/// there are none.
pub fn image_get_pixel_area(im: &Image, x: u32, y: u32, w: u32, h: u32) -> (u32, u32, u32, u32) {
    let ig = &im.geom;
    let Some(ib) = image_get_bounds(ig, x, y, w, h, ig.sx, ig.sy) else {
        return (0, 0, 0, 0);
    };
    let px = ib.left.floor() as u32;
    let py = ib.top.floor() as u32;
    let pw = (ib.right.ceil() - f64::from(px)) as u32;
    let ph = (ib.bottom.ceil() - f64::from(py)) as u32;
    (px, py, pw, ph)
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    pub(crate) const LIMITS: Limits = Limits {
        size: 1 << 20,
        count: 1000,
        total: 1 << 24,
    };

    /// An image of `sx` by `sy` cells of 2 by 2 pixels, each pixel with the alpha of `alpha`.
    pub(crate) fn geom(sx: u32, sy: u32) -> ImageGeom {
        ImageGeom {
            src_x: 0,
            src_y: 0,
            src_w: sx * 2,
            src_h: sy * 2,
            canvas_width: sx * 2,
            canvas_height: sy * 2,
            canvas_xoff: 0,
            canvas_yoff: 0,
            scaled_width: f64::from(sx * 2),
            scaled_height: f64::from(sy * 2),
            sx,
            sy,
        }
    }

    pub(crate) fn image(type_: ImageType, sx: u32, sy: u32) -> ImageRef {
        let pixels = vec![255; (sx * sy * 16) as usize];
        image_create(&LIMITS, type_, geom(sx, sy), pixels.into()).unwrap()
    }

    pub(crate) fn totals() -> (u32, u64) {
        with_image_store_mut(|st| {
            let t = st.totals();
            (t.count.get(), t.bytes.get())
        })
    }

    #[test]
    fn create_refuses_what_c_refuses() {
        let bad = |f: &dyn Fn(&mut ImageGeom)| {
            let mut g = geom(2, 2);
            f(&mut g);
            image_create(&LIMITS, ImageType::Sixel, g, vec![0; 64].into()).is_none()
        };
        assert!(!bad(&|_| ()));
        assert!(bad(&|g| g.src_w = 0));
        assert!(bad(&|g| g.src_h = 0));
        assert!(bad(&|g| g.canvas_width = 0));
        assert!(bad(&|g| g.canvas_height = 0));
        assert!(bad(&|g| g.sx = 0));
        assert!(bad(&|g| g.sy = 0));
        assert!(bad(&|g| g.sx = 65536));
        assert!(bad(&|g| g.sy = 65536));
        assert!(bad(&|g| (g.sx, g.sy) = (65535, 65535)));
        assert!(bad(&|g| g.scaled_width = 0.0));
        assert!(bad(&|g| g.scaled_height = -1.0));
        assert!(bad(&|g| (g.src_w, g.src_h) = (u32::MAX, u32::MAX)));
        // More pixels than the buffer has.
        assert!(bad(&|g| g.src_h = 5));
        assert_eq!(totals(), (0, 0));

        // The size limit counts 4 bytes for a pixel.
        let limits = Limits { size: 64, ..LIMITS };
        let make = |g| image_create(&limits, ImageType::Sixel, g, vec![0; 80].into());
        assert!(make(geom(2, 2)).is_some());
        assert!(
            make(ImageGeom {
                src_h: 5,
                ..geom(2, 2)
            })
            .is_none()
        );
    }

    #[test]
    fn ids_totals_and_drop() {
        let a = image(ImageType::Sixel, 2, 2);
        let b = image(ImageType::Kitty, 1, 1);
        assert_eq!((a.id, b.id, a.order_id.get()), (1, 2, 1));
        assert_eq!(totals(), (2, 64 + 16));
        assert!(Rc::ptr_eq(&image_find(1).unwrap(), &a));

        let child =
            image_create_with_parent(&LIMITS, ImageType::Kitty, &a, geom(1, 1), 16, 8).unwrap();
        assert_eq!(child.order_id.get(), 1);
        assert_eq!(totals(), (3, 80));
        assert_eq!(child.pixels().len(), 56);
        drop(a);
        // The child holds the parent.
        assert_eq!(totals(), (3, 80));
        drop(child);
        assert_eq!(totals(), (1, 16));
        assert!(image_find(1).is_none());
    }

    #[test]
    fn ids_skip_zero_and_live_images() {
        with_image_store_mut(|st| st.next_id = u32::MAX - 1);
        let a = image(ImageType::Sixel, 1, 1);
        let b = image(ImageType::Sixel, 1, 1);
        with_image_store_mut(|st| st.next_id = u32::MAX - 1);
        let c = image(ImageType::Sixel, 1, 1);
        assert_eq!((a.id, b.id, c.id), (u32::MAX, 1, 2));
    }

    #[test]
    fn limits_remove_the_oldest_placed_image() {
        let mut gd = grid_create(10, 4, 0);
        let limits = Limits { count: 2, ..LIMITS };
        let make = || image_create(&limits, ImageType::Sixel, geom(1, 1), vec![255; 16].into());
        let a = make().unwrap();
        let b = make().unwrap();
        crate::image_grid::image_grid_add(&mut gd, &a, 0, 0, 0, 0, 1, 1);
        crate::image_grid::image_grid_add(&mut gd, &b, 1, 0, 0, 0, 1, 1);
        let (a_id, b_id) = (a.id, b.id);
        image_touch(&a);
        drop((a, b));
        // b was used before a: it goes.
        let c = make().unwrap();
        assert!(image_find(b_id).is_none());
        assert!(image_find(a_id).is_some());
        // Images that something else holds cannot go: no room, and no endless loop.
        let a = image_find(a_id).unwrap();
        assert!(make().is_none());
        drop((a, c));

        // The total size: too large for the limit at all, and room after eviction.
        let limits = Limits {
            total: 16,
            ..LIMITS
        };
        let make = |sx: u32| {
            let pixels = vec![255; (sx * 16) as usize];
            image_create(&limits, ImageType::Sixel, geom(sx, 1), pixels.into())
        };
        assert!(make(2).is_none());
        assert!(make(1).is_some());
        assert_eq!(totals(), (0, 0));
    }

    #[test]
    fn a_parent_of_the_new_child_is_kept() {
        let limits = Limits { count: 2, ..LIMITS };
        let parent = image(ImageType::Kitty, 1, 1);
        let other = image(ImageType::Kitty, 1, 1);
        let id = other.id;
        let mut gd = grid_create(10, 4, 0);
        crate::image_grid::image_grid_add(&mut gd, &other, 0, 0, 0, 0, 1, 1);
        drop(other);
        let child =
            image_create_with_parent(&limits, ImageType::Kitty, &parent, geom(1, 1), 8, 0).unwrap();
        assert!(image_find(id).is_none());
        assert_eq!(totals().0, 2);
        drop(child);
    }

    #[test]
    fn bounds_and_pixel_sums() {
        let im = image(ImageType::Sixel, 3, 2);
        assert_eq!(image_get_pixel_area(&im, 0, 0, 1, 1), (0, 0, 2, 2));
        assert_eq!(image_get_pixel_area(&im, 2, 1, 5, 5), (4, 2, 2, 2));
        assert_eq!(image_get_pixel_area(&im, 3, 0, 1, 1), (0, 0, 0, 0));
        assert_eq!(image_get_pixel_area(&im, 0, 2, 1, 1), (0, 0, 0, 0));
        assert_eq!(image_get_pixel_area(&im, 0, 0, 0, 1), (0, 0, 0, 0));

        // Padding: the content starts 3 pixels into a canvas of 2 cells of 4 pixels.
        let g = ImageGeom {
            canvas_width: 8,
            canvas_xoff: 3,
            scaled_width: 4.0,
            ..geom(2, 1)
        };
        let ib = image_get_bounds(&g, 0, 0, 1, 1, 2, 1).unwrap();
        assert_eq!((ib.left, ib.right, ib.area), (0.0, 1.0, 8.0));
        let ib = image_get_bounds(&g, 1, 0, 1, 1, 2, 1).unwrap();
        assert_eq!((ib.left, ib.right), (1.0, 4.0));

        assert_eq!(image_get_pixel(&im, 0, 0, 6, 4), [255; 4]);
        assert_eq!(image_get_pixel(&im, 6, 0, 6, 4), [0; 4]);
        assert_eq!(image_size_in_cells(17, 16, 8, 16), (3, 1));
        assert_eq!(image_size_in_cells(9, 17, 0, 0), (2, 2));
        assert_eq!(image_size_in_cells(0, u32::MAX, 1, 1), (0, u32::MAX));
    }
}
