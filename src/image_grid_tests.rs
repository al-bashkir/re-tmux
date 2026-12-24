#![forbid(unsafe_code)]

use super::*;
use crate::image_store::image_find;
use crate::image_store::tests::{LIMITS, geom, image, totals};
use crate::image_store::{ImageGeom, image_create};

/// The spans of the line `y` as (image ID, x, sx, source x, source y), in the drawing order.
fn spans(gd: &grid, y: u32) -> Vec<(u32, u32, u32, u32, u32)> {
    line_at(gd, y).map_or_else(Vec::new, |line| {
        line.borrow()
            .spans
            .iter()
            .map(|s| (s.placement.image.id, s.x, s.sx, s.source_x, s.source_y))
            .collect()
    })
}

/// The lines that have a span.
fn used(gd: &grid) -> Vec<u32> {
    (0..gd.hsize + gd.sy)
        .filter(|&y| !spans(gd, y).is_empty())
        .collect()
}

fn count(gd: &grid) -> usize {
    gd.images
        .as_ref()
        .map_or(0, |s| s.borrow().placements.len())
}

/// Every span is in one line of the grid and in its placement, no placement is empty, the spans
/// are in order and in the grid.
fn check(gd: &grid, width: u32) {
    let mut seen = BTreeMap::new();
    assert_eq!(gd.linedata.len(), (gd.hsize + gd.sy) as usize);
    for y in 0..gd.hsize + gd.sy {
        let Some(line) = line_at(gd, y) else {
            continue;
        };
        let l = line.borrow();
        assert!(!l.in_region);
        for (i, s) in l.spans.iter().enumerate() {
            let p = &s.placement;
            assert!(s.sx > 0 && s.end() <= width, "span {}+{}", s.x, s.sx);
            assert!(s.source_x + s.sx <= p.image.geom.sx && s.source_y < p.image.geom.sy);
            let back = p.spans.borrow().get(&s.id).and_then(Weak::upgrade);
            assert!(back.is_some_and(|b| Rc::ptr_eq(&b, line)), "wrong line");
            assert!(seen.insert((p.key, s.id), ()).is_none(), "span twice");
            if i != 0 {
                assert!(!image_span_before(s, &l.spans[i - 1]), "order");
            }
        }
    }
    let mut total = 0;
    if let Some(store) = &gd.images {
        for (key, p) in &store.borrow().placements {
            assert_eq!(*key, p.key);
            assert!(!p.spans.borrow().is_empty(), "empty placement");
            total += p.spans.borrow().len();
        }
    }
    assert_eq!(total, seen.len(), "a placement has a span that no line has");
}

fn fill(gd: &mut grid) {
    let mut gc = GRID_DEFAULT_CELL;
    utf8_set(&mut gc.data, b'a');
    for y in 0..gd.hsize + gd.sy {
        for x in 0..gd.sx {
            grid_set_cell(gd, x, y, &gc);
        }
    }
}

#[test]
fn add_clips_to_the_grid_and_the_image() {
    for type_ in [ImageType::Sixel, ImageType::Kitty] {
        let mut gd = grid_create(10, 4, 0);
        let im = image(type_, 4, 3);
        let id = im.id;
        image_grid_add(&mut gd, &im, 8, 3, 1, 0, 100, 100);
        assert_eq!(spans(&gd, 3), [(id, 8, 2, 1, 0)]);
        image_grid_add(&mut gd, &im, 0, 0, 3, 2, 100, 100);
        assert_eq!(spans(&gd, 0), [(id, 0, 1, 3, 2)]);
        assert_eq!(used(&gd), [0, 3]);
        // Nothing to add.
        for (x, y, src_x, src_y, sx, sy) in [
            (10, 0, 0, 0, 1, 1),
            (0, 4, 0, 0, 1, 1),
            (0, 0, 4, 0, 1, 1),
            (0, 0, 0, 3, 1, 1),
            (0, 0, 0, 0, 0, 1),
            (0, 0, 0, 0, 1, 0),
        ] {
            image_grid_add(&mut gd, &im, x, y, src_x, src_y, sx, sy);
        }
        assert_eq!(count(&gd), 2);
        check(&gd, 10);
        assert!(image_grid_has_images(&gd));
        assert!(image_grid_has_image(&gd, id));
        assert!(!image_grid_has_image(&gd, id + 1));
        assert_eq!(image_grid_clear(&gd, id + 1), 0);
        assert_eq!(image_grid_clear(&gd, id), 2);
        assert!(!image_grid_has_images(&gd));
        // The lines keep an empty list.
        let gl = &gd.linedata[0];
        assert!(gl.images.is_some() && !image_grid_line_has_images(gl));
        drop(im);
        assert_eq!(totals(), (0, 0));
    }
}

#[test]
fn spans_are_in_image_order_then_placement_order() {
    let mut gd = grid_create(10, 1, 0);
    let a = image(ImageType::Kitty, 2, 1);
    let b = image(ImageType::Kitty, 2, 1);
    image_grid_add(&mut gd, &b, 0, 0, 0, 0, 2, 1);
    image_grid_add(&mut gd, &a, 4, 0, 0, 0, 2, 1);
    image_grid_add(&mut gd, &a, 2, 0, 0, 0, 2, 1);
    let order = |gd: &grid| spans(gd, 0).iter().map(|s| (s.0, s.1)).collect::<Vec<_>>();
    assert_eq!(order(&gd), [(a.id, 4), (a.id, 2), (b.id, 0)]);
    // A new order ID does not sort the spans again.
    a.order_id.set(100);
    image_grid_add(&mut gd, &b, 6, 0, 0, 0, 2, 1);
    assert_eq!(order(&gd), [(b.id, 6), (a.id, 4), (a.id, 2), (b.id, 0)]);
}

#[test]
fn overwrite_cuts_sixel_and_keeps_kitty() {
    let mut gd = grid_create(10, 2, 0);
    let si = image(ImageType::Sixel, 6, 1);
    let ki = image(ImageType::Kitty, 6, 1);
    let (s, k) = (si.id, ki.id);
    image_grid_add(&mut gd, &si, 2, 0, 0, 0, 6, 1);
    image_grid_add(&mut gd, &ki, 2, 0, 0, 0, 6, 1);
    // The middle: two spans.
    image_grid_overwrite(&gd, 4, 0, 2, 1);
    assert_eq!(
        spans(&gd, 0),
        [(s, 2, 2, 0, 0), (s, 6, 2, 4, 0), (k, 2, 6, 0, 0)]
    );
    // The left end of one and the right end of another.
    image_grid_overwrite(&gd, 0, 0, 3, 1);
    image_grid_overwrite(&gd, 7, 0, u32::MAX, u32::MAX);
    assert_eq!(
        spans(&gd, 0),
        [(s, 3, 1, 1, 0), (s, 6, 1, 4, 0), (k, 2, 6, 0, 0)]
    );
    image_grid_overwrite(&gd, 0, 0, 0, 1);
    image_grid_overwrite(&gd, 0, 2, 10, 1);
    check(&gd, 10);
    image_grid_overwrite(&gd, 0, 0, 10, 1);
    assert_eq!(spans(&gd, 0), [(k, 2, 6, 0, 0)]);
    assert_eq!(count(&gd), 1);
    drop(si);
    assert_eq!(totals().0, 1);
    check(&gd, 10);
}

#[test]
fn a_clear_keeps_kitty_spans_and_cuts_sixel() {
    for (type_, left) in [(ImageType::Sixel, 0), (ImageType::Kitty, 1)] {
        let mut gd = grid_create(10, 3, 0);
        fill(&mut gd);
        let im = image(type_, 4, 1);
        image_grid_add(&mut gd, &im, 0, 1, 0, 0, 4, 1);
        grid_clear(&mut gd, 0, 0, 10, 3, 8);
        assert_eq!(spans(&gd, 1).len(), left);
        check(&gd, 10);
        // A part of a line.
        image_grid_add(&mut gd, &im, 0, 2, 0, 0, 4, 1);
        grid_clear(&mut gd, 0, 2, 2, 1, 8);
        let want = if type_ == ImageType::Sixel {
            [(im.id, 2, 2, 2, 0)]
        } else {
            [(im.id, 0, 4, 0, 0)]
        };
        assert_eq!(spans(&gd, 2), want);
        check(&gd, 10);
    }
}

#[test]
fn free_line_and_dropped_lines_leave_no_placement() {
    let mut gd = grid_create(10, 4, 0);
    let im = image(ImageType::Kitty, 2, 4);
    image_grid_add(&mut gd, &im, 0, 0, 0, 0, 2, 4);
    drop(im);
    image_grid_free_line(&mut gd, 0);
    image_grid_free_line(&mut gd, 4);
    assert!(gd.linedata[0].images.is_none());
    assert_eq!(used(&gd), [1, 2, 3]);
    check(&gd, 10);
    // grid_empty_line, grid_adjust_lines.
    grid_empty_line(&mut gd, 1, 8);
    gd.sy = 2;
    grid_adjust_lines(&mut gd, 2);
    assert_eq!((used(&gd), count(&gd), totals().0), (vec![], 0, 0));
}

#[test]
fn a_dropped_grid_leaves_the_store_clean() {
    let mut gd = grid_create(10, 4, 0);
    let im = image(ImageType::Sixel, 2, 2);
    let id = im.id;
    image_grid_add(&mut gd, &im, 0, 0, 0, 0, 2, 2);
    drop(im);
    assert!(image_find(id).is_some());
    drop(gd);
    assert!(image_find(id).is_none());
    assert_eq!(totals(), (0, 0));
    assert!(with_image_store_mut(|st| st.grids()).is_empty());
}

#[test]
fn remove_all_takes_an_image_and_its_children_from_every_grid() {
    // Two images of 16 bytes and a child: no room for 16 bytes more.
    let limits = crate::image_store::Limits {
        total: 40,
        ..LIMITS
    };
    let mut one = grid_create(10, 4, 0);
    let mut two = grid_create(10, 4, 0);
    let im = image(ImageType::Kitty, 1, 1);
    let other = image(ImageType::Kitty, 1, 1);
    let child = crate::image_store::image_create_with_parent(
        &LIMITS,
        ImageType::Kitty,
        &im,
        geom(1, 1),
        8,
        0,
    )
    .unwrap();
    let id = im.id;
    image_grid_add(&mut one, &im, 0, 0, 0, 0, 1, 1);
    image_grid_add(&mut two, &child, 0, 0, 0, 0, 1, 1);
    image_grid_add(&mut two, &other, 1, 0, 0, 0, 1, 1);
    let other_id = other.id;
    drop((im, child, other));
    // A child has no bytes, so the oldest parent goes, with its child.
    crate::image_store::image_touch(&image_find(other_id).unwrap());
    let new = image_create(&limits, ImageType::Kitty, geom(1, 1), vec![0; 16].into()).unwrap();
    assert!(image_find(id).is_none());
    assert_eq!((count(&one), count(&two)), (0, 1));
    assert_eq!(totals().0, 2);
    check(&one, 10);
    check(&two, 10);
    drop(new);
}

#[test]
fn move_cells_moves_sixel_spans_only() {
    for type_ in [ImageType::Sixel, ImageType::Kitty] {
        let mut gd = grid_create(10, 1, 0);
        fill(&mut gd);
        let im = image(type_, 4, 1);
        let id = im.id;
        image_grid_add(&mut gd, &im, 2, 0, 0, 0, 4, 1);
        // Delete 3 cells at column 1: columns 4.. go to 1...
        grid_view_delete_cells(&mut gd, 1, 0, 3, 8);
        let want = if type_ == ImageType::Sixel {
            vec![(id, 1, 2, 2, 0)]
        } else {
            vec![(id, 2, 4, 0, 0)]
        };
        assert_eq!(spans(&gd, 0), want);
        check(&gd, 10);
        // Insert 8 cells: what goes past the edge is cut off.
        grid_view_insert_cells(&mut gd, 0, 0, 8, 8);
        let want = if type_ == ImageType::Sixel {
            vec![(id, 9, 1, 2, 0)]
        } else {
            vec![(id, 2, 4, 0, 0)]
        };
        assert_eq!(spans(&gd, 0), want);
        check(&gd, 10);
        // No move.
        image_grid_move_cells(&gd, 1, 1, 0, 5);
        image_grid_move_cells(&gd, 0, 1, 1, 5);
        image_grid_move_cells(&gd, 0, 1, 0, 0);
        assert_eq!(spans(&gd, 0), want);
    }
}

/// A grid of 10 by 6 lines with history, and an image of 2 by 3 cells on the lines `y` to `y + 2`
/// of the view.
fn scrolled(type_: ImageType, hlimit: u32, y: u32) -> (Box<grid>, ImageRef) {
    let mut gd = grid_create(10, 6, hlimit);
    fill(&mut gd);
    let im = image(type_, 2, 3);
    let y = gd.hsize + y;
    image_grid_add(&mut gd, &im, 0, y, 0, 0, 2, 3);
    (gd, im)
}

/// The image row of each line (None for a line with no span).
fn rows(gd: &grid) -> Vec<Option<u32>> {
    (0..gd.hsize + gd.sy)
        .map(|y| spans(gd, y).first().map(|s| s.4))
        .collect()
}

const N: Option<u32> = None;

#[test]
fn a_scroll_moves_an_image_into_the_history_and_off() {
    for type_ in [ImageType::Sixel, ImageType::Kitty] {
        let (mut gd, _im) = scrolled(type_, 0, 1);
        grid_view_scroll_region_up(&mut gd, 0, 5, 8);
        assert_eq!(rows(&gd), [Some(0), Some(1), Some(2), N, N, N]);
        check(&gd, 10);
        // Without history, the top line goes.
        grid_view_scroll_region_up(&mut gd, 0, 5, 8);
        assert_eq!(rows(&gd), [Some(1), Some(2), N, N, N, N]);
        check(&gd, 10);
        grid_view_scroll_region_down(&mut gd, 0, 5, 8);
        assert_eq!(rows(&gd), [N, Some(1), Some(2), N, N, N]);
        check(&gd, 10);

        let (mut gd, _im) = scrolled(type_, 100, 0);
        grid_view_scroll_region_up(&mut gd, 0, 5, 8);
        assert_eq!(gd.hsize, 1);
        assert_eq!(rows(&gd), [Some(0), Some(1), Some(2), N, N, N, N]);
        check(&gd, 10);
    }
}

#[test]
fn a_region_scroll_keeps_or_cuts_a_partial_image() {
    for type_ in [ImageType::Sixel, ImageType::Kitty] {
        // The image is inside the region 1 to 4: it moves; the top row goes.
        let (mut gd, _im) = scrolled(type_, 0, 1);
        grid_view_scroll_region_up(&mut gd, 1, 4, 8);
        assert_eq!(rows(&gd)[..5], [N, Some(1), Some(2), N, N]);
        check(&gd, 10);

        // The image is half in the region 2 to 5: a Kitty image stays, a SIXEL part moves.
        let (mut gd, _im) = scrolled(type_, 0, 1);
        grid_view_scroll_region_up(&mut gd, 2, 5, 8);
        let want = if type_ == ImageType::Sixel {
            [N, Some(0), Some(2), N, N, N]
        } else {
            [N, Some(0), Some(1), Some(2), N, N]
        };
        assert_eq!(rows(&gd), want);
        check(&gd, 10);

        // With history and a region that does not start at the top of the view.
        let (mut gd, _im) = scrolled(type_, 100, 2);
        grid_view_scroll_region_up(&mut gd, 2, 4, 8);
        assert_eq!(gd.hsize, 1);
        check(&gd, 10);
        // As C: the row 0 of a SIXEL image goes to the history; a Kitty span does not move
        // there and the next move frees it.
        let top = (type_ == ImageType::Sixel).then_some(0);
        assert_eq!(rows(&gd), [top, N, N, Some(1), Some(2), N, N]);
    }
}

#[test]
fn mark_scroll_needs_a_redraw_for_a_partial_kitty_image() {
    for type_ in [ImageType::Sixel, ImageType::Kitty] {
        let (gd, _im) = scrolled(type_, 0, 1);
        assert!(!image_grid_mark_scroll(&gd, 0, 5));
        assert!(!image_grid_mark_scroll(&gd, 1, 3));
        let partial = type_ == ImageType::Kitty;
        assert_eq!(image_grid_mark_scroll(&gd, 1, 2), partial);
        assert_eq!(image_grid_mark_scroll(&gd, 3, 3), partial);
        assert!(!image_grid_mark_scroll(&gd, 4, 5));
        check(&gd, 10);
    }
}

#[test]
fn inserted_and_deleted_lines() {
    for type_ in [ImageType::Sixel, ImageType::Kitty] {
        let kitty = type_ == ImageType::Kitty;
        // A move that is no scroll keeps Kitty spans where they are.
        let (mut gd, _im) = scrolled(type_, 0, 1);
        grid_view_insert_lines_region(&mut gd, 5, 0, 1, 8);
        let want = if kitty {
            [N, Some(0), Some(1), Some(2), N, N]
        } else {
            [N, N, Some(0), Some(1), Some(2), N]
        };
        assert_eq!(rows(&gd), want);
        check(&gd, 10);

        let (mut gd, _im) = scrolled(type_, 0, 1);
        grid_view_delete_lines(&mut gd, 0, 2, 8);
        let want = if kitty {
            [N, Some(0), Some(1), Some(2), N, N]
        } else {
            [Some(1), Some(2), N, N, N, N]
        };
        assert_eq!(rows(&gd), want);
        check(&gd, 10);

        let (mut gd, _im) = scrolled(type_, 0, 1);
        grid_view_delete_lines_region(&mut gd, 2, 0, 1, 8);
        check(&gd, 10);
        assert_eq!(rows(&gd)[3], Some(2));

        // A region of one line is cleared with all its images.
        let (mut gd, _im) = scrolled(type_, 0, 1);
        grid_view_scroll_region_up(&mut gd, 1, 1, 8);
        grid_view_scroll_region_down(&mut gd, 2, 2, 8);
        assert_eq!(rows(&gd), [N, N, N, Some(2), N, N]);
        check(&gd, 10);
    }
}

#[test]
fn save_and_restore_put_the_lines_back() {
    let (mut gd, _im) = scrolled(ImageType::Sixel, 0, 1);
    // No images in the range, and ranges that are not valid.
    assert!(image_grid_save_lines(&mut gd, 5, 4, 1, false).is_none());
    assert!(image_grid_save_lines(&mut gd, 1, 1, 1, false).is_none());
    assert!(image_grid_save_lines(&mut gd, 0, 1, 6, false).is_none());
    assert!(image_grid_save_lines(&mut gd, 6, 1, 1, false).is_none());
    assert!(image_grid_save_lines(&mut gd, 0, 1, 0, false).is_none());
    let saved = image_grid_save_lines(&mut gd, 0, 1, 3, false);
    assert!(used(&gd).is_empty());
    image_grid_restore_lines(&mut gd, saved);
    assert_eq!(rows(&gd), [Some(0), Some(1), Some(2), N, N, N]);
    check(&gd, 10);
    image_grid_restore_lines(&mut gd, None);
}

#[test]
fn history_trim_and_clear_free_the_images() {
    let (mut gd, im) = scrolled(ImageType::Sixel, 10, 0);
    drop(im);
    for _ in 0..10 {
        grid_scroll_history(&mut gd, 8);
    }
    assert_eq!(used(&gd), [0, 1, 2]);
    grid_collect_history(&mut gd, false);
    assert_eq!(rows(&gd)[..3], [Some(1), Some(2), N]);
    check(&gd, 10);
    grid_clear_history(&mut gd);
    assert_eq!((count(&gd), totals().0), (0, 0));

    let (mut gd, _im) = scrolled(ImageType::Kitty, 10, 0);
    for _ in 0..4 {
        grid_scroll_history(&mut gd, 8);
    }
    // As C: this removes the last lines of the grid, and the history gets the lines above.
    grid_remove_history(&mut gd, 4);
    assert_eq!((gd.hsize, used(&gd)), (0, vec![0, 1, 2]));
    check(&gd, 10);
    // The lines with images go to the history, also without text.
    grid_view_clear(&mut gd, 0, 0, 10, 6, 8);
    grid_view_clear_history(&mut gd, 8);
    assert_eq!((gd.hsize, used(&gd)), (3, vec![0, 1, 2]));
    check(&gd, 10);
}

#[test]
fn reflow_moves_lines_with_images_whole() {
    let mut gd = grid_create(10, 4, 100);
    fill(&mut gd);
    for y in 0..3 {
        grid_get_line(&mut gd, y).flags |= grid_line_flag::WRAPPED;
    }
    let im = image(ImageType::Sixel, 8, 1);
    image_grid_add(&mut gd, &im, 2, 1, 0, 0, 8, 1);
    gd.sx = 4;
    grid_reflow(&mut gd, 4);
    // The line with the image is not split, and the line above does not join it.
    assert_eq!(used(&gd).len(), 1);
    let y = used(&gd)[0];
    assert_eq!(spans(&gd, y), [(im.id, 2, 8, 0, 0)]);
    assert_eq!(grid_get_line(&mut gd, y).cellsize, 10);
    check(&gd, 10);
    gd.sx = 20;
    grid_reflow(&mut gd, 20);
    assert_eq!(used(&gd).len(), 1);
    check(&gd, 10);
}

#[test]
fn duplicated_lines_get_their_own_placements() {
    let (mut gd, im) = scrolled(ImageType::Sixel, 0, 1);
    image_grid_add(&mut gd, &im, 4, 1, 0, 0, 2, 3);
    let mut other = grid_create(10, 6, 0);
    grid_duplicate_lines(&mut other, 1, &gd, 2, 2);
    assert_eq!(spans(&other, 1), spans(&gd, 2));
    assert_eq!(spans(&other, 2), spans(&gd, 3));
    assert_eq!((count(&gd), count(&other)), (2, 2));
    check(&gd, 10);
    check(&other, 10);
    let index = |gd: &grid| {
        gd.images.as_ref().map_or_else(Vec::new, |s| {
            s.borrow().placements.values().map(|p| p.index).collect()
        })
    };
    assert_eq!(index(&gd), index(&other));
    // The old images of the destination go.
    grid_duplicate_lines(&mut other, 0, &gd, 4, 2);
    assert_eq!(used(&other), [2]);
    check(&other, 10);
    // A cloned line has no images.
    assert!(gd.linedata[1].clone().images.is_none());
}

#[test]
fn copy_area_cuts_the_spans() {
    let (mut gd, im) = scrolled(ImageType::Sixel, 0, 1);
    let id = im.id;
    image_grid_add(&mut gd, &im, 4, 1, 0, 0, 2, 3);
    let mut other = grid_create(10, 6, 0);
    image_grid_copy_area(&mut other, 7, 4, &gd, 1, 1, 4, 3);
    assert_eq!(spans(&other, 4), [(id, 7, 1, 1, 0), (id, 10, 1, 0, 0)]);
    assert_eq!(used(&other), [4, 5]);
    // As C: an area that does not fit the destination keeps its columns.
    image_grid_copy_area(&mut other, 0, 0, &gd, 5, 3, u32::MAX, u32::MAX);
    assert_eq!(spans(&other, 0), [(id, 0, 1, 1, 2)]);
    assert_eq!(count(&other), 3);
    image_grid_copy_area(&mut other, 0, 0, &gd, 0, 0, 0, 1);
    image_grid_copy_area(&mut other, 0, 6, &gd, 0, 0, 1, 1);
    image_grid_copy_area(&mut other, 0, 0, &gd, 0, 6, 1, 1);
    assert_eq!(count(&other), 3);
}

#[test]
fn area_and_cell_queries() {
    let (gd, im) = scrolled(ImageType::Sixel, 0, 1);
    assert!(image_grid_area_has_images(&gd, 1, 3, 1, 1));
    assert!(image_grid_area_has_images(&gd, 0, 0, u32::MAX, u32::MAX));
    assert!(!image_grid_area_has_images(&gd, 2, 0, 8, 6));
    assert!(!image_grid_area_has_images(&gd, 0, 4, 10, 2));
    assert!(!image_grid_area_has_images(&gd, 0, 6, 10, 1));
    assert!(!image_grid_area_has_images(&gd, 0, 1, 0, 1));
    assert!(matches!(image_grid_get_at(&gd, 0, 0), ImageAt::NoLine));
    assert!(matches!(image_grid_get_at(&gd, 0, 6), ImageAt::NoLine));
    assert!(matches!(image_grid_get_at(&gd, 2, 1), ImageAt::Nothing));
    match image_grid_get_at(&gd, 1, 3) {
        ImageAt::Image(found, x, y) => assert_eq!((found.id, x, y), (im.id, 1, 2)),
        _ => panic!("no image"),
    }
}

/// An image of `sx` by 1 cells whose cell `x` has pixels of `alpha(x)`.
fn alpha_image(sx: u32, alpha: impl Fn(u32) -> u8) -> ImageRef {
    let pixels: Vec<u8> = (0..2)
        .flat_map(|_| 0..sx * 2)
        .flat_map(|x| [0, 0, 0, alpha(x / 2)])
        .collect();
    image_create(&LIMITS, ImageType::Sixel, geom(sx, 1), pixels.into()).unwrap()
}

/// As `image_write` of C places a new image.
fn place(gd: &mut grid, im: &ImageRef, x: u32, y: u32) {
    let sx = im.geom.sx.min(gd.sx - x);
    let placement = image_placement_create(gd, im);
    if sx < im.geom.sx {
        placement.x.set(x);
        placement.recover_from.set(sx);
    }
    for row in 0..im.geom.sy.min(gd.hsize + gd.sy - y) {
        if let Some(line) = image_line_get(gd, y + row) {
            image_add_row(&line, &placement, x, row, sx);
        }
    }
    image_store_prune(gd);
}

#[test]
fn a_new_sixel_image_takes_only_visible_runs_and_covers_old_cells() {
    let mut gd = grid_create(10, 1, 0);
    let old = alpha_image(8, |_| 255);
    place(&mut gd, &old, 0, 0);
    // Cells 1 and 3, 4 are visible, cell 3 is half transparent: it covers nothing.
    let new = alpha_image(5, |x| [0, 255, 0, 128, 255][x as usize]);
    place(&mut gd, &new, 0, 0);
    let (o, n) = (old.id, new.id);
    assert_eq!(
        spans(&gd, 0),
        [
            (o, 0, 1, 0, 0),
            (o, 2, 2, 2, 0),
            (o, 5, 3, 5, 0),
            (n, 1, 1, 1, 0),
            (n, 3, 2, 3, 0)
        ]
    );
    check(&gd, 10);
    // An image with no visible pixel leaves no placement.
    let empty = alpha_image(2, |_| 0);
    place(&mut gd, &empty, 0, 0);
    assert_eq!(count(&gd), 2);
    // Another cell size in pixels does not cover.
    let wide = ImageGeom {
        canvas_width: 8,
        scaled_width: 8.0,
        src_w: 8,
        ..geom(2, 1)
    };
    let wide = image_create(&LIMITS, ImageType::Sixel, wide, vec![255; 64].into()).unwrap();
    place(&mut gd, &wide, 6, 0);
    assert_eq!(spans(&gd, 0)[2], (o, 5, 3, 5, 0));
}

#[test]
fn a_wider_grid_shows_more_of_a_cut_image() {
    for type_ in [ImageType::Sixel, ImageType::Kitty] {
        let mut gd = grid_create(10, 3, 0);
        let im = image(type_, 8, 2);
        let id = im.id;
        place(&mut gd, &im, 6, 0);
        assert_eq!(spans(&gd, 1), [(id, 6, 4, 0, 1)]);
        image_grid_resize_width(&gd, 6);
        gd.sx = 12;
        image_grid_resize_width(&gd, 12);
        assert_eq!(spans(&gd, 1), [(id, 6, 4, 0, 1), (id, 10, 2, 4, 1)]);
        gd.sx = 20;
        image_grid_resize_width(&gd, 20);
        assert_eq!(spans(&gd, 0)[2], (id, 12, 2, 6, 0));
        check(&gd, 20);
        // All is shown: nothing more happens.
        image_grid_resize_width(&gd, 30);
        assert_eq!(spans(&gd, 0).len(), 3);
    }
}

#[test]
fn clear_visible_removes_whole_placements_of_one_type() {
    let (mut gd, si) = scrolled(ImageType::Sixel, 10, 0);
    let ki = image(ImageType::Kitty, 2, 3);
    for _ in 0..2 {
        grid_scroll_history(&mut gd, 8);
    }
    // In the history only.
    image_grid_add(&mut gd, &ki, 0, 0, 0, 0, 2, 2);
    assert_eq!(image_grid_clear_visible(&gd, ImageType::Kitty), 0);
    // One line of the SIXEL image is still visible: the whole placement goes.
    assert_eq!(image_grid_clear_visible(&gd, ImageType::Sixel), 1);
    assert_eq!(count(&gd), 1);
    assert!(!image_grid_has_image(&gd, si.id));
    check(&gd, 10);
}

/// A linear congruential generator with a fixed seed.
struct Random(u64);

impl Random {
    fn below(&mut self, n: u32) -> u32 {
        self.0 = self
            .0
            .wrapping_mul(6_364_136_223_846_793_005)
            .wrapping_add(1_442_695_040_888_963_407);
        (self.0 >> 33) as u32 % n.max(1)
    }
}

#[test]
fn random_operations_keep_the_invariants() {
    for seed in 0..40 {
        random_run(seed);
        assert_eq!(totals(), (0, 0), "seed {seed}");
    }
}

fn random_run(seed: u64) {
    const MAX_WIDTH: u32 = 30;
    let mut r = Random(seed);
    let hlimit = [0, 20][r.below(2) as usize];
    let mut gd = grid_create(16, 8, hlimit);
    let mut other = grid_create(16, 8, 0);
    let images: Vec<ImageRef> = [
        (ImageType::Sixel, 3, 2),
        (ImageType::Sixel, 9, 5),
        (ImageType::Kitty, 2, 2),
        (ImageType::Kitty, 20, 4),
    ]
    .map(|(t, x, y)| image(t, x, y))
    .into();
    let partly: ImageRef = alpha_image(12, |x| if x % 3 == 0 { 0 } else { 255 });

    for step in 0..600 {
        let (sx, sy) = (gd.sx, gd.sy);
        let (x, y) = (r.below(sx), r.below(sy));
        let lower = y + r.below(sy - y);
        let rows = gd.hsize + gd.sy;
        let op = r.below(20);
        match op {
            0 | 1 => {
                let im = &images[r.below(4) as usize];
                image_grid_add(&mut gd, im, x, r.below(rows), 0, 0, MAX_WIDTH, 8);
            }
            2 => {
                let y = gd.hsize + y;
                place(&mut gd, &partly, x, y);
            }
            3 => {
                let im = &images[r.below(2) as usize];
                let y = gd.hsize + y;
                place(&mut gd, im, x, y);
            }
            4 => grid_view_insert_cells(&mut gd, x, y, 1 + r.below(sx - x), 8),
            5 => grid_view_delete_cells(&mut gd, x, y, 1 + r.below(sx - x), 8),
            6 => grid_view_scroll_region_up(&mut gd, y, lower, 8),
            7 => grid_view_scroll_region_up(&mut gd, 0, sy - 1, 8),
            8 => grid_view_scroll_region_down(&mut gd, y, lower, 8),
            9 | 10 => {
                // As the screen writer: at most the lines to the end of the region.
                let n = 1 + r.below(lower - y + 1);
                let ny2 = lower + 1 - y - n;
                if ny2 != 0 && op == 9 {
                    grid_view_insert_lines_region(&mut gd, lower, y, n, 8);
                } else if ny2 != 0 {
                    grid_view_delete_lines_region(&mut gd, lower, y, n, 8);
                }
            }
            11 => {
                if y + 1 < sy {
                    grid_view_delete_lines(&mut gd, y, 1, 8);
                }
            }
            12 => grid_view_clear(&mut gd, x, y, 1 + r.below(sx - x), 1 + r.below(sy - y), 8),
            13 => match r.below(8) {
                0 => grid_clear_history(&mut gd),
                1 => {
                    let n = r.below(gd.hsize + 1);
                    grid_remove_history(&mut gd, n);
                }
                2 => grid_view_clear_history(&mut gd, 8),
                _ => grid_collect_history(&mut gd, r.below(2) == 0),
            },
            14 => {
                let new = 4 + r.below(MAX_WIDTH - 3);
                let grew = new > gd.sx;
                gd.sx = new;
                grid_reflow(&mut gd, new);
                if grew {
                    image_grid_resize_width(&gd, new);
                }
            }
            15 => {
                other = grid_create(MAX_WIDTH, sy, 0);
                let at = gd.hsize;
                grid_duplicate_lines(&mut other, 0, &gd, at, sy);
                check(&other, MAX_WIDTH);
            }
            16 => {
                let at = gd.hsize;
                grid_duplicate_lines(&mut gd, at, &other, 0, other.sy.min(sy));
            }
            17 => {
                if other.sx >= gd.sx {
                    let (dy, py) = (r.below(rows), r.below(other.hsize + other.sy));
                    let w = gd.sx - x;
                    image_grid_copy_area(&mut gd, 0, dy, &other, x, py, w, 3);
                }
            }
            18 => {
                image_grid_clear_visible(
                    &gd,
                    [ImageType::Sixel, ImageType::Kitty][r.below(2) as usize],
                );
            }
            _ => {
                grid_view_clear(&mut gd, 0, y, sx, 1, 8);
            }
        }
        // Lines keep their spans when the width gets smaller: the bound is the widest grid.
        let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            check(&gd, MAX_WIDTH);
        }));
        assert!(result.is_ok(), "seed {seed}, step {step}, operation {op}");
    }
    drop((gd, other, images, partly));
}
