// Copyright (c) 2007 Nicholas Marriott <nicholas.marriott@gmail.com>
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

use std::collections::BTreeMap;
use std::ffi::CString;
use std::fmt;

use crate::image_sixel::{sixel_image, sixel_scale, sixel_size_in_cells};
use crate::server_state::with_images_mut;
use crate::*;

/// The server keeps this many images less one: when an image is stored and the number is this,
/// the oldest image of any screen is freed.
const MAX_IMAGE_COUNT: usize = 20;

/// The ID of an image in the `ImageStore`. An ID is never used twice.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct ImageId(u64);

impl fmt::Display for ImageId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "#{}", self.0)
    }
}

/// An image on a screen, at a cell position, with the text that stands for it on a terminal
/// that has no sixel.
pub struct image {
    pub(crate) data: Box<sixel_image>,
    pub(crate) fallback: CString,
    pub(crate) px: u32,
    pub(crate) py: u32,
    pub(crate) sx: u32,
    pub(crate) sy: u32,
}

/// The images of all screens, in a field of `ServerState`. A screen keeps the IDs of its images
/// in its lists (`images` and `saved_images`). When the store frees the oldest image, the lists
/// of the other screens keep its ID: a walk over a list drops the IDs that the store does not
/// know. Nothing calls other code while the store is borrowed (see `with_images` and
/// `with_images_mut`).
pub struct ImageStore {
    /// The images by ID: the first one is the oldest.
    images: BTreeMap<ImageId, Box<image>>,
    next: u64,
}

impl ImageStore {
    pub const fn new() -> Self {
        Self {
            images: BTreeMap::new(),
            next: 1,
        }
    }

    pub fn get(&self, id: ImageId) -> Option<&image> {
        self.images.get(&id).map(|im| &**im)
    }

    fn get_mut(&mut self, id: ImageId) -> Option<&mut image> {
        self.images.get_mut(&id).map(|im| &mut **im)
    }

    /// Free an image. Nothing happens for an ID that the store does not know.
    fn remove(&mut self, id: ImageId) {
        if let Some(im) = self.images.remove(&id) {
            image_log(id, &im, "image_free", None);
        }
    }

    /// Store an image, and free the oldest image if this makes the number `MAX_IMAGE_COUNT`.
    fn insert(&mut self, im: image) -> ImageId {
        let id = ImageId(self.next);
        self.next += 1;
        image_log(id, &im, "image_store", None);
        self.images.insert(id, Box::new(im));
        if self.images.len() == MAX_IMAGE_COUNT
            && let Some((oldest, im)) = self.images.pop_first()
        {
            image_log(oldest, &im, "image_free", None);
        }
        id
    }
}

fn image_log(id: ImageId, im: &image, from: &str, msg: Option<fmt::Arguments>) {
    if log_get_level() == 0 {
        return;
    }

    match msg {
        None => log_debug!("{}: {} ({}x{} {},{})", from, id, im.sx, im.sy, im.px, im.py),
        Some(msg) => log_debug!(
            "{}: {} ({}x{} {},{}): {}",
            from,
            id,
            im.sx,
            im.sy,
            im.px,
            im.py,
            msg
        ),
    }
}

/// The images of a screen (`images` or `saved_images`): the IDs, the oldest first. A list with no
/// image is `None` or empty, and the functions below return before they touch the store. The
/// `Box` keeps a screen valid when it is made from zero bytes: only `None` of an `Option<Box<T>>`
/// is all zero.
pub type ImageList = Option<Box<Vec<ImageId>>>;

/// The IDs of the images of a list, if there are any.
fn image_list(list: &mut ImageList) -> Option<&mut Vec<ImageId>> {
    list.as_deref_mut().filter(|list| !list.is_empty())
}

/// Move the images of `src` to the end of `dst`.
pub fn image_concat(dst: &mut ImageList, src: &mut ImageList) {
    if let Some(src) = image_list(src) {
        dst.get_or_insert_with(Default::default).append(src);
    }
}

/// Free all the images of the list. Returns true if there was an image to free (the IDs that the
/// store does not know are not images).
pub fn image_free_all(list: &mut ImageList) -> bool {
    let Some(list) = image_list(list) else {
        return false;
    };
    let list = std::mem::take(list);

    with_images_mut(|st| {
        let redraw = list.iter().any(|&id| st.get(id).is_some());
        if redraw {
            log_debug!("image_free_all");
        }
        for id in list {
            st.remove(id);
        }
        redraw
    })
}

/// Create text placeholder for an image.
pub fn image_fallback(sx: u32, sy: u32) -> CString {
    if sy == 0 {
        return CString::default();
    }
    let sx = sx as usize;
    let sy = sy as usize;

    let label = CString::new(format!("SIXEL IMAGE ({sx}x{sy})\r\n")).unwrap();

    // Allocate first line.
    let lsize = label.to_bytes_with_nul().len();
    let size = if sx < lsize - 3 { lsize - 1 } else { sx + 2 };
    // Remaining lines. Every placeholder line has \r\n at the end.
    let size = size + (sx + 2) * (sy - 1) + 1;

    let mut buf: Vec<u8> = Vec::with_capacity(size);

    // Render first line.
    if sx < lsize - 3 {
        buf.extend_from_slice(label.as_bytes());
    } else {
        buf.extend_from_slice(&label.as_bytes()[..(lsize - 3)]);
        buf.extend(std::iter::repeat_n(b'+', sx - lsize + 3));
        buf.extend_from_slice("\r\n".as_bytes());
    }

    // Remaining lines.
    for _ in 1..sy {
        buf.extend(std::iter::repeat_n(b'+', sx));
        buf.extend_from_slice("\r\n".as_bytes());
    }

    CString::new(buf).unwrap()
}

/// Store an image at the cell `px`,`py` (the cursor) and add it to the list of the screen.
pub fn image_store(list: &mut ImageList, px: u32, py: u32, si: Box<sixel_image>) -> ImageId {
    let (sx, sy) = sixel_size_in_cells(&si);
    let im = image {
        data: si,
        fallback: image_fallback(sx, sy),
        px,
        py,
        sx,
        sy,
    };

    let id = with_images_mut(|st| st.insert(im));
    list.get_or_insert_with(Default::default).push(id);
    id
}

/// Free the images that are on the lines `py` to `py + ny` of the screen. Returns true if there
/// was one.
pub fn image_check_line(list: &mut ImageList, py: u32, ny: u32) -> bool {
    let Some(list) = image_list(list) else {
        return false;
    };

    with_images_mut(|st| {
        let mut redraw = false;
        list.retain(|&id| {
            let Some(im) = st.get(id) else {
                return false;
            };
            let in_ = py + ny > im.py && py < im.py + im.sy;
            image_log(
                id,
                im,
                "image_check_line",
                Some(format_args!("py={py}, ny={ny}, in={}", in_ as i32)),
            );
            if in_ {
                st.remove(id);
                redraw = true;
            }
            !in_
        });
        redraw
    })
}

/// Free the images that touch the area of the screen. Returns true if there was one.
pub fn image_check_area(list: &mut ImageList, px: u32, py: u32, nx: u32, ny: u32) -> bool {
    let Some(list) = image_list(list) else {
        return false;
    };

    with_images_mut(|st| {
        let mut redraw = false;
        list.retain(|&id| {
            let Some(im) = st.get(id) else {
                return false;
            };
            let in_ =
                py < im.py + im.sy && py + ny > im.py && px < im.px + im.sx && px + nx > im.px;
            image_log(
                id,
                im,
                "image_check_area",
                Some(format_args!("py={py}, ny={ny}, in={}", in_ as i32)),
            );
            if in_ {
                st.remove(id);
                redraw = true;
            }
            !in_
        });
        redraw
    })
}

/// Move the images of the screen up by `lines`. An image that goes off the top is cut or freed.
/// Returns true if there was an image.
pub fn image_scroll_up(list: &mut ImageList, lines: u32) -> bool {
    let Some(list) = image_list(list) else {
        return false;
    };

    with_images_mut(|st| {
        let mut redraw = false;
        list.retain(|&id| {
            let Some(im) = st.get_mut(id) else {
                return false;
            };
            if im.py >= lines {
                image_log(
                    id,
                    im,
                    "image_scroll_up",
                    Some(format_args!("1, lines={lines}")),
                );
                im.py -= lines;
                redraw = true;
                return true;
            }
            if im.py + im.sy <= lines {
                image_log(
                    id,
                    im,
                    "image_scroll_up",
                    Some(format_args!("2, lines={lines}")),
                );
                st.remove(id);
                redraw = true;
                return false;
            }
            let sx = im.sx;
            let sy = (im.py + im.sy) - lines;
            image_log(
                id,
                im,
                "image_scroll_up",
                Some(format_args!("3, lines={lines}, sy={sy}")),
            );

            // The part starts at the row lines - py, inside the image: scale gives an image.
            let Some(new) = sixel_scale(&im.data, 0, 0, 0, im.sy - sy, sx, sy, 1) else {
                st.remove(id);
                redraw = true;
                return false;
            };
            im.data = new;

            im.py = 0;
            (im.sx, im.sy) = sixel_size_in_cells(&im.data);

            im.fallback = image_fallback(im.sx, im.sy);
            redraw = true;
            true
        });
        redraw
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::server_state::with_images;

    /// The size of an image in cells, if the store has it.
    fn image_size(id: ImageId) -> Option<(u32, u32)> {
        with_images(|st| st.get(id).map(|im| (im.sx, im.sy)))
    }

    fn tiny() -> Box<sixel_image> {
        crate::image_sixel::sixel_parse(b"q#0;2;100;0;0~~~", 0, 1, 6).unwrap()
    }

    /// What a screen has of images: its two lists and the cursor.
    #[derive(Default)]
    struct Lists {
        images: ImageList,
        saved_images: ImageList,
        cx: u32,
        cy: u32,
    }

    impl Lists {
        fn at(cx: u32, cy: u32) -> Self {
            Self {
                cx,
                cy,
                ..Default::default()
            }
        }

        /// Store a 3 by 1 cells image at the cursor.
        fn store(&mut self) -> ImageId {
            image_store(&mut self.images, self.cx, self.cy, tiny())
        }

        fn len(&self) -> Option<usize> {
            self.images.as_deref().map(Vec::len)
        }

        fn live(&self) -> usize {
            self.images.as_deref().map_or(0, |list| {
                list.iter().filter(|&&id| image_size(id).is_some()).count()
            })
        }
    }

    #[test]
    fn fallback_of_zero_height_is_empty() {
        assert_eq!(image_fallback(10, 0).to_bytes(), b"");
        assert_eq!(image_fallback(0, 0).to_bytes(), b"");
    }

    #[test]
    fn fallback_has_one_line_per_row() {
        let text = image_fallback(30, 3);
        let lines: Vec<&[u8]> = text.to_bytes().split(|&b| b == b'\n').collect();
        // Three rows end in "\r\n", so the split leaves an empty last piece.
        assert_eq!(lines.len(), 4);
        assert!(lines[0].starts_with(b"SIXEL IMAGE (30x3)"));
        assert_eq!(lines[1], format!("{}\r", "+".repeat(30)).as_bytes());
    }

    #[test]
    fn the_store_keeps_19_images_and_frees_the_oldest() {
        let mut s = Lists::at(0, 0);
        let ids: Vec<ImageId> = (0..25).map(|_| s.store()).collect();
        // The image that makes 20 frees the oldest one: 19 stay.
        assert_eq!(with_images(|st| st.images.len()), 19);
        assert!(ids[..6].iter().all(|&id| image_size(id).is_none()));
        assert!(ids[6..].iter().all(|&id| image_size(id) == Some((3, 1))));
        // The screen has the 25 IDs until it is walked.
        assert_eq!(s.len(), Some(25));
        assert_eq!(s.live(), 19);
        assert!(image_free_all(&mut s.images));
        assert_eq!(with_images(|st| st.images.len()), 0);
    }

    #[test]
    fn a_walk_drops_the_ids_that_the_store_freed_and_they_are_not_a_redraw() {
        let mut a = Lists::at(0, 0);
        let mut b = Lists::at(0, 0);
        for _ in 0..3 {
            a.store();
        }
        // 19 images of the other screen free the 3 of the first one.
        for _ in 0..19 {
            b.store();
        }
        assert_eq!(a.live(), 0);
        assert_eq!(a.len(), Some(3));
        // Nothing is on a's lines now: the walk drops the IDs, and says there is no redraw.
        assert!(!image_check_line(&mut a.images, 0, 10));
        assert_eq!(a.len(), Some(0));
        assert!(!image_scroll_up(&mut a.images, 1));
        assert!(!image_check_area(&mut a.images, 0, 0, 10, 10));
        assert!(!image_free_all(&mut a.images));

        // The same for the scroll and the free of all: a stale ID is not an image.
        let mut c = Lists::at(0, 0);
        c.store();
        for _ in 0..19 {
            b.store();
        }
        assert_eq!(c.live(), 0);
        assert!(!image_scroll_up(&mut c.images, 1));
        assert!(!image_free_all(&mut c.images));
        assert!(image_free_all(&mut b.images));
    }

    #[test]
    fn images_move_up_and_are_freed_at_the_top() {
        let mut s = Lists::at(2, 3);
        let id = s.store();
        // The image is 3 cells wide and 1 cell high (6 pixel rows of 6).
        assert_eq!(image_size(id), Some((3, 1)));
        assert!(image_scroll_up(&mut s.images, 2));
        assert_eq!(with_images(|st| st.get(id).map(|im| im.py)), Some(1));
        // It is not on rows 2 to 5, nor in columns 5 to 9; it is on row 1, column 3.
        assert!(!image_check_line(&mut s.images, 2, 4));
        assert!(!image_check_area(&mut s.images, 5, 0, 5, 10));
        assert!(image_check_area(&mut s.images, 3, 1, 1, 1));
        assert!(image_size(id).is_none());
        // Nothing is left to walk.
        assert!(!image_check_line(&mut s.images, 0, 10));
        assert_eq!(s.len(), Some(0));

        let id = s.store();
        assert!(image_scroll_up(&mut s.images, 4));
        assert!(image_size(id).is_none());
    }

    #[test]
    fn the_lists_move_between_the_screen_and_its_saved_images() {
        let mut s = Lists::at(0, 0);
        let first = s.store();
        image_concat(&mut s.saved_images, &mut s.images);
        assert_eq!(s.len(), Some(0));
        let second = s.store();
        // The images of the alternate screen go, the saved ones come back.
        assert!(image_free_all(&mut s.images));
        image_concat(&mut s.images, &mut s.saved_images);
        assert_eq!(s.images.as_deref(), Some(&vec![first]));
        assert!(image_size(first).is_some());
        assert!(image_size(second).is_none());
        assert!(image_free_all(&mut s.images));
    }
}
