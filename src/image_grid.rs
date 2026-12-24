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

//! Image placements in a grid (C: image-grid.c, without the drawing on a terminal).
//!
//! A grid has the placements of images. A placement is a number of spans, each a run of cells of
//! one image row on one grid line. A grid line has its spans in the drawing order. A line holds
//! its placements (`Rc`), a placement names its lines (`Weak`): a line that is dropped takes its
//! spans out of their placements, from wherever it is dropped.

use std::cell::{Cell, RefCell};
use std::collections::BTreeMap;
use std::rc::{Rc, Weak};

use crate::image_store::{
    Image, ImageRect, ImageRef, ImageStore, ImageType, image_get_pixel_area, image_touch,
};
use crate::screen_redraw::{redraw_damage_scroll, redraw_damage_window};
use crate::server_state::with_image_store_mut;
use crate::*;

/// A placement of an image, on one or more lines.
pub struct Placement {
    /// The key in `GridImages`: two copies of a placement can be in one grid with one index.
    key: u64,
    /// The creation order, for the drawing order. A copy keeps the number.
    index: u64,
    image: ImageRef,
    /// The line of each span, by span number: the order in which the spans were added.
    spans: RefCell<BTreeMap<u64, Weak<RefCell<ImageLine>>>>,
    next_span: Cell<u64>,
    x: Cell<u32>,
    recover_from: Cell<u32>,
    /// -1 not checked, 0 fixed, 1 moves with the scroll.
    scroll: Cell<i8>,
}

/// The placements of one grid (C: `struct image_store`).
#[derive(Default)]
pub struct GridImages {
    placements: BTreeMap<u64, Rc<Placement>>,
    next_key: u64,
}

/// A run of cells on one grid line.
struct Span {
    id: u64,
    placement: Rc<Placement>,
    x: u32,
    sx: u32,
    source_x: u32,
    source_y: u32,
}

impl Span {
    fn end(&self) -> u32 {
        self.x.saturating_add(self.sx)
    }

    fn is(&self, placement: &Rc<Placement>, id: u64) -> bool {
        self.id == id && Rc::ptr_eq(&self.placement, placement)
    }

    fn kitty(&self) -> bool {
        self.placement.image.type_ == ImageType::Kitty
    }
}

/// The spans of one grid line.
#[derive(Default)]
pub struct ImageLine {
    spans: Vec<Span>,
    /// Inside the current scroll region.
    in_region: bool,
}

impl Drop for ImageLine {
    fn drop(&mut self) {
        for span in &self.spans {
            span.placement.spans.borrow_mut().remove(&span.id);
        }
    }
}

type Line = Rc<RefCell<ImageLine>>;

/// Lines detached from a grid while the grid lines move.
pub struct ImageSaved {
    dy: u32,
    py: u32,
    ny: u32,
    hsize: u32,
    scroll: bool,
    lines: Vec<Option<Line>>,
}

/// The line of images at `y`, if it has one.
fn line_at(gd: &grid, y: u32) -> Option<&Line> {
    gd.linedata.get(y as usize)?.images.as_ref()
}

fn image_store_get(gd: &mut grid) -> Rc<RefCell<GridImages>> {
    Rc::clone(gd.images.get_or_insert_with(|| {
        let images = Rc::default();
        with_image_store_mut(|st| st.add_grid(&images));
        images
    }))
}

/// The line of images at `y`, made if there is none. None if the grid has no line `y`.
fn image_line_get(gd: &mut grid, y: u32) -> Option<Line> {
    let gl = gd.linedata.get_mut(y as usize)?;
    Some(Rc::clone(gl.images.get_or_insert_with(Default::default)))
}

fn image_placement_create(gd: &mut grid, im: &ImageRef) -> Rc<Placement> {
    let index = with_image_store_mut(ImageStore::next_index);
    image_placement_insert(gd, im, index, 0, 0)
}

fn image_placement_insert(
    gd: &mut grid,
    im: &ImageRef,
    index: u64,
    x: u32,
    recover_from: u32,
) -> Rc<Placement> {
    let store = image_store_get(gd);
    let mut store = store.borrow_mut();
    store.next_key += 1;
    let placement = Rc::new(Placement {
        key: store.next_key,
        index,
        image: Rc::clone(im),
        spans: RefCell::default(),
        next_span: Cell::new(0),
        x: Cell::new(x),
        recover_from: Cell::new(recover_from),
        scroll: Cell::new(0),
    });
    store
        .placements
        .insert(placement.key, Rc::clone(&placement));
    image_touch(im);
    placement
}

/// Draw images in source order, then placement order, then from left to right.
fn image_span_before(span: &Span, at: &Span) -> bool {
    let key = |s: &Span| (s.placement.image.order_id.get(), s.placement.index);
    key(span) < key(at) || (Rc::ptr_eq(&span.placement, &at.placement) && span.x < at.x)
}

fn image_span_insert(line: &Line, span: Span) {
    let mut l = line.borrow_mut();
    let at = l
        .spans
        .iter()
        .position(|at| image_span_before(&span, at))
        .unwrap_or(l.spans.len());
    span.placement
        .spans
        .borrow_mut()
        .insert(span.id, Rc::downgrade(line));
    l.spans.insert(at, span);
}

fn image_span_add(line: &Line, placement: &Rc<Placement>, x: u32, sx: u32, src_x: u32, src_y: u32) {
    if sx == 0 {
        return;
    }
    let id = placement.next_span.get() + 1;
    placement.next_span.set(id);
    image_span_insert(
        line,
        Span {
            id,
            placement: Rc::clone(placement),
            x,
            sx,
            source_x: src_x,
            source_y: src_y,
        },
    );
}

/// Remove the placements with no spans.
fn image_store_prune(gd: &grid) {
    if let Some(store) = &gd.images {
        store
            .borrow_mut()
            .placements
            .retain(|_, p| !p.spans.borrow().is_empty());
    }
}

/// Add a source rectangle at absolute grid coordinates.
#[cfg_attr(not(test), expect(dead_code))] // C uses it only in its tests of the model.
#[expect(clippy::too_many_arguments)]
pub fn image_grid_add(
    gd: &mut grid,
    im: &ImageRef,
    x: u32,
    y: u32,
    src_x: u32,
    src_y: u32,
    sx: u32,
    sy: u32,
) {
    let rows = gd.hsize + gd.sy;
    if sx == 0 || sy == 0 || x >= gd.sx || y >= rows {
        return;
    }
    let ig = im.geom;
    if src_x >= ig.sx || src_y >= ig.sy {
        return;
    }
    let sx = sx.min(gd.sx - x).min(ig.sx - src_x);
    let sy = sy.min(rows - y).min(ig.sy - src_y);

    let placement = image_placement_create(gd, im);
    for row in 0..sy {
        if let Some(line) = image_line_get(gd, y + row) {
            image_span_add(&line, &placement, x, sx, src_x, src_y + row);
        }
    }
}

/// Remove the columns `x` to `end` from one span.
fn image_span_remove(line: &Line, placement: &Rc<Placement>, id: u64, x: u32, end: u32) {
    let mut l = line.borrow_mut();
    let Some(at) = l.spans.iter().position(|s| s.is(placement, id)) else {
        return;
    };
    let span = &mut l.spans[at];
    let span_end = span.end();
    if span_end <= x || span.x >= end {
        return;
    }
    if span.x < x {
        span.sx = x - span.x;
        if span_end > end {
            let (src_x, src_y) = (span.source_x + end - span.x, span.source_y);
            drop(l);
            image_span_add(line, placement, end, span_end - end, src_x, src_y);
        }
        return;
    }
    if span_end > end {
        span.source_x += end - span.x;
        span.sx = span_end - end;
        span.x = end;
        return;
    }
    l.spans.remove(at);
    placement.spans.borrow_mut().remove(&id);
}

/// Remove the columns of the SIXEL spans that are written over.
fn image_line_overwrite(line: &Line, x: u32, w: u32) {
    if w == 0 {
        return;
    }
    let end = x.saturating_add(w);
    let cut: Vec<(Rc<Placement>, u64)> = line
        .borrow()
        .spans
        .iter()
        .filter(|s| !s.kitty() && s.end() > x && s.x < end)
        .map(|s| (Rc::clone(&s.placement), s.id))
        .collect();
    for (placement, id) in cut {
        image_span_remove(line, &placement, id, x, end);
    }
}

/// Remove the SIXEL spans that text writes or erases overwrite.
pub fn image_grid_overwrite(gd: &grid, x: u32, y: u32, sx: u32, sy: u32) {
    let rows = gd.hsize + gd.sy;
    if gd.images.is_none() || sx == 0 || sy == 0 || y >= rows {
        return;
    }
    for row in y..y + sy.min(rows - y) {
        if let Some(line) = line_at(gd, row) {
            image_line_overwrite(line, x, sx);
        }
    }
    image_store_prune(gd);
}

/// Does a placement have a span in the visible cells?
fn image_placement_visible(gd: &grid, placement: &Rc<Placement>) -> bool {
    (gd.hsize..gd.hsize + gd.sy).any(|row| {
        line_at(gd, row).is_some_and(|line| {
            line.borrow()
                .spans
                .iter()
                .any(|s| Rc::ptr_eq(&s.placement, placement) && s.x < gd.sx)
        })
    })
}

/// Remove a placement and all of its spans.
fn image_remove_placement(store: &RefCell<GridImages>, placement: &Rc<Placement>) {
    let spans = std::mem::take(&mut *placement.spans.borrow_mut());
    for line in spans.values().filter_map(Weak::upgrade) {
        line.borrow_mut()
            .spans
            .retain(|s| !Rc::ptr_eq(&s.placement, placement));
    }
    store.borrow_mut().placements.remove(&placement.key);
}

/// Remove the placements of `store` that `test` selects, and count them.
fn image_remove_if(store: &RefCell<GridImages>, test: impl Fn(&Rc<Placement>) -> bool) -> u32 {
    let found: Vec<Rc<Placement>> = store
        .borrow()
        .placements
        .values()
        .filter(|p| test(p))
        .cloned()
        .collect();
    for placement in &found {
        image_remove_placement(store, placement);
    }
    found.len() as u32
}

/// Does the grid have a placement of the image?
pub fn image_grid_has_image(gd: &grid, id: u32) -> bool {
    gd.images
        .as_ref()
        .is_some_and(|s| s.borrow().placements.values().any(|p| p.image.id == id))
}

/// Remove all placements of an image from a grid.
pub fn image_grid_clear(gd: &grid, id: u32) -> u32 {
    gd.images
        .as_ref()
        .map_or(0, |store| image_remove_if(store, |p| p.image.id == id))
}

/// Remove the placements of a type that have a visible span.
pub fn image_grid_clear_visible(gd: &grid, type_: ImageType) -> u32 {
    gd.images.as_ref().map_or(0, |store| {
        image_remove_if(store, |p| {
            p.image.type_ == type_ && image_placement_visible(gd, p)
        })
    })
}

/// Remove every placement of an image, in all grids.
pub fn image_grid_remove_all(im: &ImageRef) {
    for store in with_image_store_mut(|st| st.grids()) {
        image_remove_if(&store, |p| Rc::ptr_eq(&p.image, im));
    }
    crate::image_kitty::kitty_remove_image(im.id);
}

/// Draw the pane of the context again.
pub fn image_redraw_pane(ctx: &screen_write_ctx) {
    if let Some(id) = ctx.pane {
        with_state(|st| {
            st.panes
                .with_mut_any(id, |wp| wp.flags |= window_pane_flags::PANE_REDRAW)
        });
    }
}

/// Remove the placements of an image from the screen of the context, also from the saved grid.
pub fn image_clear(ctx: &screen_write_ctx, id: u32) {
    let s = ctx.screen();
    image_grid_clear(s.grid(), id);
    if let Some(saved) = &s.saved_grid {
        image_grid_clear(saved, id);
    }
    image_redraw_pane(ctx);
}

/// Free all spans on the line `py`.
pub fn image_grid_free_line(gd: &mut grid, py: u32) {
    let Some(gl) = gd.linedata.get_mut(py as usize) else {
        return;
    };
    if gl.images.take().is_some() {
        image_store_prune(gd);
    }
}

/// Move the spans of a range of cells with the cells.
pub fn image_grid_move_cells(gd: &grid, dx: u32, px: u32, py: u32, nx: u32) {
    if gd.images.is_none() || nx == 0 || px == dx || py >= gd.hsize + gd.sy {
        return;
    }
    let Some(line) = line_at(gd, py) else {
        return;
    };

    let end = px.saturating_add(nx);
    let mut moves = Vec::new();
    for span in &line.borrow().spans {
        let start = span.x.max(px);
        if start >= end || span.end() <= px || span.kitty() {
            continue;
        }
        let x = dx.saturating_add(start - px);
        let source_x = span.source_x + start - span.x;
        moves.push((
            Rc::clone(&span.placement),
            x,
            span.end().min(end) - start,
            source_x,
            span.source_y,
        ));
        span.placement.recover_from.set(0);
    }
    image_line_overwrite(line, px, nx);
    image_line_overwrite(line, dx, nx);
    for (placement, x, sx, source_x, source_y) in moves {
        image_span_add(line, &placement, x, sx, source_x, source_y);
    }
    image_store_prune(gd);
}

/// Mark the placements on the lines `upper` to `lower` that move with a scroll of these lines.
/// True if a Kitty placement is only partly inside: it needs a redraw.
fn image_grid_mark_scroll(gd: &grid, upper: u32, lower: u32) -> bool {
    let lines: Vec<&Line> = (upper..=lower).filter_map(|y| line_at(gd, y)).collect();
    let full = upper == gd.hsize && lower == gd.hsize + gd.sy - 1;
    let mut redraw = false;

    for line in &lines {
        let mut line = line.borrow_mut();
        line.in_region = true;
        for span in &line.spans {
            span.placement.scroll.set(-1);
        }
    }
    for line in &lines {
        for span in &line.borrow().spans {
            let placement = &span.placement;
            if placement.scroll.get() != -1 {
                continue;
            }
            placement.scroll.set(1);
            if full {
                continue;
            }
            let outside = placement
                .spans
                .borrow()
                .values()
                .filter_map(Weak::upgrade)
                .any(|at| !at.borrow().in_region);
            if outside {
                placement.scroll.set(0);
                if span.kitty() {
                    redraw = true;
                }
            }
        }
    }
    for line in &lines {
        line.borrow_mut().in_region = false;
    }
    redraw
}

/// Move the spans of the line `src` to the line `dst`; with no `dst` they are freed. A Kitty
/// span moves only in a scroll, with its placement.
fn image_line_move(gd: &mut grid, dst: Option<u32>, src: u32, scroll: bool) {
    let Some(line) = line_at(gd, src).cloned() else {
        return;
    };
    let moved: Vec<Span> = line
        .borrow_mut()
        .spans
        .extract_if(.., |s| {
            !(s.kitty() && (!scroll || s.placement.scroll.get() == 0))
        })
        .collect();
    if moved.is_empty() {
        return;
    }
    let to = dst.and_then(|y| image_line_get(gd, y));
    for span in moved {
        match &to {
            Some(to) => image_span_insert(to, span),
            None => {
                span.placement.spans.borrow_mut().remove(&span.id);
            }
        }
    }
}

/// Are both ranges of `ny` lines in the grid, and not the same?
fn image_grid_can_move(gd: &grid, dy: u32, py: u32, ny: u32) -> bool {
    let rows = gd.hsize + gd.sy;
    gd.images.is_some()
        && ny != 0
        && dy != py
        && dy < rows
        && py < rows
        && ny <= rows - dy
        && ny <= rows - py
}

fn image_grid_move_lines(gd: &mut grid, dy: u32, py: u32, ny: u32, scroll: bool) {
    if !image_grid_can_move(gd, dy, py, ny) {
        return;
    }
    if scroll {
        image_grid_mark_scroll(gd, dy.min(py), dy.max(py) + ny - 1);
    }

    for y in dy..dy + ny {
        if y < py || y >= py + ny {
            image_line_move(gd, None, y, scroll);
        }
    }
    for i in 0..ny {
        let i = if dy < py { i } else { ny - 1 - i };
        image_line_move(gd, Some(dy + i), py + i, scroll);
    }
    image_store_prune(gd);
}

/// Detach the images before the grid moves the `ny` lines from `py` to `dy`.
pub fn image_grid_save_lines(
    gd: &mut grid,
    dy: u32,
    py: u32,
    ny: u32,
    scroll: bool,
) -> Option<ImageSaved> {
    if !image_grid_can_move(gd, dy, py, ny) {
        return None;
    }
    let upper = dy.min(py);
    let lower = dy.max(py) + ny - 1;
    (upper..=lower).find(|&y| line_at(gd, y).is_some())?;

    let lines = (upper..=lower)
        .map(|y| gd.linedata.get_mut(y as usize)?.images.take())
        .collect();
    Some(ImageSaved {
        dy,
        py,
        ny,
        hsize: gd.hsize,
        scroll,
        lines,
    })
}

/// Attach the images again, and move them as the grid lines moved. The history size can have
/// changed in between.
pub fn image_grid_restore_lines(gd: &mut grid, saved: Option<ImageSaved>) {
    let Some(saved) = saved else {
        return;
    };
    let offset = gd.hsize.wrapping_sub(saved.hsize);
    let dy = saved.dy.wrapping_add(offset);
    let py = saved.py.wrapping_add(offset);
    for (y, line) in (dy.min(py)..).zip(saved.lines) {
        if let Some(gl) = gd.linedata.get_mut(y as usize) {
            gl.images = line;
        }
    }

    if offset != 0 {
        image_grid_move_lines(gd, saved.hsize, dy, 1, false);
    }
    image_grid_move_lines(gd, dy, py, saved.ny, saved.scroll);
}

/// The placement in `dst` for `src`, a new one the first time.
fn image_copy_placement(
    dst: &mut grid,
    src: &Rc<Placement>,
    maps: &mut BTreeMap<u64, Rc<Placement>>,
) -> Rc<Placement> {
    Rc::clone(maps.entry(src.key).or_insert_with(|| {
        // C uses up an index here too.
        with_image_store_mut(ImageStore::next_index);
        image_placement_insert(
            dst,
            &src.image,
            src.index,
            src.x.get(),
            src.recover_from.get(),
        )
    }))
}

/// Copy the spans of `ny` lines and their placements to the lines of another grid.
pub fn image_grid_duplicate_lines(dst: &mut grid, dy: u32, src: &grid, sy: u32, ny: u32) {
    let mut maps = BTreeMap::new();
    for row in 0..ny {
        let Some(src_line) = line_at(src, sy + row) else {
            continue;
        };
        let Some(dst_line) = image_line_get(dst, dy + row) else {
            continue;
        };
        for span in &src_line.borrow().spans {
            let placement = image_copy_placement(dst, &span.placement, &mut maps);
            image_span_add(
                &dst_line,
                &placement,
                span.x,
                span.sx,
                span.source_x,
                span.source_y,
            );
        }
    }
}

/// Copy the spans of an area, cut to the area, to another grid.
#[expect(clippy::too_many_arguments)]
pub fn image_grid_copy_area(
    dst: &mut grid,
    dx: u32,
    dy: u32,
    src: &grid,
    px: u32,
    py: u32,
    sx: u32,
    sy: u32,
) {
    let (dst_rows, src_rows) = (dst.hsize + dst.sy, src.hsize + src.sy);
    if sx == 0 || sy == 0 || dy >= dst_rows || py >= src_rows {
        return;
    }
    let sy = sy.min(dst_rows - dy).min(src_rows - py);
    let end = px.saturating_add(sx);

    let mut maps = BTreeMap::new();
    for row in 0..sy {
        let Some(src_line) = line_at(src, py + row) else {
            continue;
        };
        for span in &src_line.borrow().spans {
            let start = span.x.max(px);
            if start >= end || span.end() <= px {
                continue;
            }
            let Some(dst_line) = image_line_get(dst, dy + row) else {
                continue;
            };
            let placement = image_copy_placement(dst, &span.placement, &mut maps);
            placement.recover_from.set(0);
            image_span_add(
                &dst_line,
                &placement,
                dx.saturating_add(start - px),
                span.end().min(end) - start,
                span.source_x + start - span.x,
                span.source_y,
            );
        }
    }
}

/// Does the line have a span? (A line can have an `ImageLine` with no span.)
pub fn image_grid_line_has_images(gl: &grid_line) -> bool {
    gl.images
        .as_ref()
        .is_some_and(|line| !line.borrow().spans.is_empty())
}

/// Does the grid have a placement?
pub fn image_grid_has_images(gd: &grid) -> bool {
    gd.images
        .as_ref()
        .is_some_and(|s| !s.borrow().placements.is_empty())
}

/// Does the area have a span?
pub fn image_grid_area_has_images(gd: &grid, x: u32, y: u32, sx: u32, sy: u32) -> bool {
    let rows = gd.hsize + gd.sy;
    if gd.images.is_none() || sx == 0 || sy == 0 || y >= rows {
        return false;
    }
    let end = x.saturating_add(sx);
    (y..y + sy.min(rows - y)).any(|row| {
        line_at(gd, row)
            .is_some_and(|line| line.borrow().spans.iter().any(|s| s.x < end && s.end() > x))
    })
}

/// Does the cell of the image have a pixel that is not transparent?
fn image_cell_has_visible_pixels(im: &Image, x: u32, y: u32) -> bool {
    let (px, py, sx, sy) = image_get_pixel_area(im, x, y, 1, 1);
    if sx == 0 || sy == 0 {
        return false;
    }
    let pixels = im.pixels();
    (py..py + sy).any(|yy| {
        (px..px + sx).any(|xx| {
            let at = yy as usize * im.stride + xx as usize * 4 + 3;
            pixels.get(at).is_some_and(|&alpha| alpha != 0)
        })
    })
}

/// Do the pixels of the new cell cover the old cell completely?
fn image_cell_covers(new: &Image, nx: u32, ny: u32, old: &Image, ox: u32, oy: u32) -> bool {
    let (ng, og) = (&new.geom, &old.geom);
    // An image has at least one cell in each direction.
    if ng.canvas_width / ng.sx != og.canvas_width / og.sx
        || ng.canvas_height / ng.sy != og.canvas_height / og.sy
    {
        return false;
    }
    let (npx, npy, nsx, nsy) = image_get_pixel_area(new, nx, ny, 1, 1);
    let (opx, opy, osx, osy) = image_get_pixel_area(old, ox, oy, 1, 1);
    let alpha = |im: &Image, x: u32, y: u32| {
        let at = y as usize * im.stride + x as usize * 4 + 3;
        im.pixels().get(at).copied().unwrap_or(0)
    };
    (0..osy).all(|yy| {
        (0..osx).all(|xx| {
            alpha(old, opx + xx, opy + yy) == 0
                || (yy < nsy && xx < nsx && alpha(new, npx + xx, npy + yy) == 255)
        })
    })
}

/// Remove the older SIXEL cells that a new SIXEL cell covers completely.
fn image_line_cover(line: &Line, placement: &Rc<Placement>, x: u32, src_x: u32, src_y: u32) {
    let hit: Vec<(Rc<Placement>, u64)> = line
        .borrow()
        .spans
        .iter()
        .filter(|s| !Rc::ptr_eq(&s.placement, placement) && !s.kitty())
        .filter(|s| x >= s.x && x < s.end())
        .filter(|s| {
            image_cell_covers(
                &placement.image,
                src_x,
                src_y,
                &s.placement.image,
                s.source_x + x - s.x,
                s.source_y,
            )
        })
        .map(|s| (Rc::clone(&s.placement), s.id))
        .collect();
    for (old, id) in hit {
        image_span_remove(line, &old, id, x, x + 1);
    }
}

/// Add the visible runs of the columns `from` to `to` of the image row `src_y`. With `cover`, the
/// new cells replace the older SIXEL cells below them.
fn image_add_runs(
    line: &Line,
    placement: &Rc<Placement>,
    cx: u32,
    src_y: u32,
    from: u32,
    to: u32,
    cover: bool,
) {
    let im = &placement.image;
    if im.type_ == ImageType::Kitty {
        image_span_add(line, placement, cx + from, to - from, from, src_y);
        return;
    }
    let mut x = from;
    while x < to {
        if !image_cell_has_visible_pixels(im, x, src_y) {
            x += 1;
            continue;
        }
        let mut run = 1;
        while x + run < to && image_cell_has_visible_pixels(im, x + run, src_y) {
            run += 1;
        }
        if cover {
            for i in x..x + run {
                image_line_cover(line, placement, cx + i, i, src_y);
            }
        }
        image_span_add(line, placement, cx + x, run, x, src_y);
        x += run;
    }
}

/// Attach one image row of a new placement.
fn image_add_row(line: &Line, placement: &Rc<Placement>, cx: u32, src_y: u32, sx: u32) {
    image_add_runs(line, placement, cx, src_y, 0, sx, true);
}

/// Show more columns of the images that were cut at the right edge, after the grid grew.
pub fn image_grid_resize_width(gd: &grid, new_sx: u32) {
    let Some(store) = &gd.images else {
        return;
    };
    let placements: Vec<Rc<Placement>> = store.borrow().placements.values().cloned().collect();
    for placement in placements {
        let from = placement.recover_from.get();
        let x = placement.x.get();
        if from == 0 || x >= new_sx {
            continue;
        }
        let width = placement.image.geom.sx;
        let to = (new_sx - x).min(width);
        if to <= from {
            continue;
        }

        // One row for each line, in the order of the spans.
        let mut rows: Vec<(Line, u32)> = Vec::new();
        for (&id, line) in placement.spans.borrow().iter() {
            let Some(line) = line.upgrade() else {
                continue;
            };
            if rows.iter().any(|(l, _)| Rc::ptr_eq(l, &line)) {
                continue;
            }
            // A line can have spans of two rows after a move: the first added one counts.
            let source_y = line
                .borrow()
                .spans
                .iter()
                .find(|s| s.is(&placement, id))
                .map(|s| s.source_y);
            if let Some(source_y) = source_y {
                rows.push((line, source_y));
            }
        }
        for (line, source_y) in rows {
            image_add_runs(&line, &placement, x, source_y, from, to, false);
        }
        placement.recover_from.set(if to == width { 0 } else { to });
    }
}

/// What `image_grid_get_at` finds.
pub enum ImageAt {
    /// The line has no images.
    NoLine,
    /// No image has a visible pixel in the cell.
    Nothing,
    /// The top image in the cell, and the cell of the image.
    Image(ImageRef, u32, u32),
}

/// Find the image cell at a grid position.
pub fn image_grid_get_at(gd: &grid, x: u32, y: u32) -> ImageAt {
    if y >= gd.hsize + gd.sy {
        return ImageAt::NoLine;
    }
    let Some(line) = line_at(gd, y) else {
        return ImageAt::NoLine;
    };
    let line = line.borrow();
    let found = line.spans.iter().rev().find(|s| {
        x >= s.x
            && x < s.end()
            && image_cell_has_visible_pixels(&s.placement.image, s.source_x + x - s.x, s.source_y)
    });
    let Some(span) = found else {
        return ImageAt::Nothing;
    };
    let im = Rc::clone(&span.placement.image);
    image_touch(&im);
    ImageAt::Image(im, span.source_x + x - span.x, span.source_y)
}

/// The parts of the images on line `y` of the grid that show in the columns `px` to `px + nx`, in
/// the drawing order, for a draw at `atx`,`aty` of the terminal.
pub fn image_grid_line_rects(
    gd: &grid,
    y: u32,
    px: u32,
    nx: u32,
    atx: u32,
    aty: u32,
) -> Vec<ImageRect> {
    let Some(line) = line_at(gd, y) else {
        return Vec::new();
    };
    let end = px.saturating_add(nx);
    line.borrow()
        .spans
        .iter()
        .filter_map(|span| {
            let start = span.x.max(px);
            if start >= end || span.end() <= px {
                return None;
            }
            Some(ImageRect {
                image: Rc::clone(&span.placement.image),
                index: span.placement.index,
                sx: span.end().min(end) - start,
                sy: 1,
                src_x: span.source_x + start - span.x,
                src_y: span.source_y,
                dst_x: atx + start - px,
                dst_y: aty,
            })
        })
        .collect()
}

/// Record damage of the window of a pane for an area of its screen that has images.
pub fn image_redraw_area(ctx: &screen_write_ctx, x: u32, y: u32, sx: u32, sy: u32) {
    let Some(id) = ctx.pane else {
        return;
    };
    let gd = ctx.screen().grid();
    if !image_grid_area_has_images(gd, x, gd.hsize + y, sx, sy) {
        return;
    }
    let Some((Some(w), xoff, yoff)) =
        with_state(|st| st.panes.with_any(id, |p| (p.window_id, p.xoff, p.yoff)))
    else {
        return;
    };
    // C adds in u_int: a rectangle that starts left of or above the window records no damage.
    redraw_damage_window(
        w,
        (xoff as u32).wrapping_add(x),
        (yoff as u32).wrapping_add(y),
        sx,
        sy,
    );
}

/// Record damage for all visible images of the screen.
pub fn image_redraw_all(ctx: &screen_write_ctx) {
    let gd = ctx.screen().grid();
    if gd.images.is_none() {
        return;
    }
    image_redraw_area(ctx, 0, 0, gd.sx, gd.sy);
}

/// Record damage for the images in the scroll region, before it scrolls.
pub fn image_redraw_scroll(ctx: &screen_write_ctx) {
    let Some(id) = ctx.pane else {
        return;
    };
    let s = ctx.screen();
    let gd = s.grid();
    if gd.images.is_none() {
        return;
    }
    let (rupper, rlower, hsize) = (s.rupper, s.rlower, gd.hsize);
    let (sx, sy) = (gd.sx, rlower - rupper + 1);
    if !image_grid_area_has_images(gd, 0, hsize + rupper, sx, sy) {
        return;
    }
    if image_grid_mark_scroll(gd, hsize + rupper, hsize + rlower) {
        image_redraw_area(ctx, 0, rupper, sx, sy);
        return;
    }
    let Some((Some(w), xoff, yoff)) =
        with_state(|st| st.panes.with_any(id, |p| (p.window_id, p.xoff, p.yoff)))
    else {
        return;
    };
    // As in `image_redraw_area`, C adds in u_int.
    redraw_damage_scroll(w, xoff as u32, (yoff as u32).wrapping_add(rupper), sx, sy);
}

/// Redraw the images under changed cells, and for output of the program remove the SIXEL images
/// that the cells overwrite.
pub fn image_damage_screen(ctx: &mut screen_write_ctx, x: u32, y: u32, sx: u32, sy: u32) {
    if ctx.screen().grid().images.is_none() {
        return;
    }
    image_redraw_area(ctx, x, y, sx, sy);
    if ctx.flags & SCREEN_WRITE_INPUT != 0 {
        let gd = ctx.screen().grid();
        image_grid_overwrite(gd, x, gd.hsize + y, sx, sy);
    }
}

/// Place an image at the cursor, and move the cursor past it. With `no_cursor` the cursor stays,
/// nothing scrolls, and the image is cut at the last line.
pub fn image_write(ctx: &mut screen_write_ctx, im: &ImageRef, bg: u32, no_cursor: bool) {
    ctx.flush();
    let s = ctx.screen();
    let (cx, mut cy) = (s.cx, s.cy);
    let (screen_sx, screen_sy) = (s.grid().sx, s.grid().sy);
    let (rupper, rlower) = (s.rupper, s.rlower);

    let ig = im.geom;
    let sx = ig.sx.min(screen_sx.saturating_sub(cx));
    let mut sy = ig.sy;
    if sx == 0 {
        return;
    }

    // Kitty moves to the last image row; SIXEL advances past it.
    let mut cursor_rows = sy;
    if im.type_ == ImageType::Kitty {
        cursor_rows -= 1;
    }

    // Scroll for an image that moves the cursor past the end of the screen.
    let mut origin_y = 0;
    if no_cursor {
        sy = sy.min(screen_sy.saturating_sub(cy));
    } else if screen_sy.saturating_sub(cy) <= cursor_rows {
        let lines = cursor_rows - screen_sy.saturating_sub(cy) + 1;
        let region_height = rlower - rupper + 1;

        let mut remaining = lines;
        while remaining > 0 {
            let n = remaining.min(region_height);
            ctx.scrollup(n, bg);
            remaining -= n;
        }

        if lines > cy {
            origin_y = lines - cy;
            ctx.cursormove(-1, 0, 0);
        } else {
            ctx.cursormove(-1, (cy - lines) as i32, 0);
        }
        cy = ctx.screen().cy;
        sy = sy.saturating_sub(origin_y);
        cursor_rows = cursor_rows.saturating_sub(origin_y);
    }

    let gd = ctx.screen_mut().grid_mut();
    let placement = image_placement_create(gd, im);
    if sx < ig.sx {
        placement.x.set(cx);
        placement.recover_from.set(sx);
    }

    // Attach the rows that scrolled into the available history, then the visible rows.
    let history = origin_y.min(gd.hsize);
    for y in 0..history {
        if let Some(line) = image_line_get(gd, gd.hsize - history + y) {
            image_add_row(&line, &placement, cx, origin_y - history + y, sx);
        }
    }
    for y in 0..sy {
        if let Some(line) = image_line_get(gd, gd.hsize + cy + y) {
            image_add_row(&line, &placement, cx, origin_y + y, sx);
        }
    }

    // Schedule a redraw and move the cursor.
    image_store_prune(gd);
    image_redraw_area(ctx, cx, cy, sx, sy);
    if no_cursor {
        return;
    }
    let cursor_x = if im.type_ == ImageType::Kitty {
        cx + sx
    } else {
        0
    };
    ctx.cursormove(cursor_x as i32, (cy + cursor_rows) as i32, 0);
}

#[cfg(test)]
#[path = "image_grid_tests.rs"]
mod tests;
