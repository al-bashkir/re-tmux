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
use crate::*;

/// Format range.
struct format_range {
    index: u32,
    s: *mut screen,
    start: u32,
    end: u32,
    type_: style_range_type,
    argument: u32,
    string: [u8; 16],
    entry: tailq_entry<format_range>,
}
type format_ranges = tailq_head<format_range>;
impl_tailq_entry!(format_range, entry, tailq_entry<format_range>);

/// Does this range match this style?
fn format_is_type(fr: &format_range, sy: &style) -> bool {
    if fr.type_ != sy.range_type {
        return false;
    }

    match fr.type_ {
        style_range_type::STYLE_RANGE_NONE
        | style_range_type::STYLE_RANGE_LEFT
        | style_range_type::STYLE_RANGE_RIGHT
        | style_range_type::STYLE_RANGE_CONTROL => true,
        style_range_type::STYLE_RANGE_PANE
        | style_range_type::STYLE_RANGE_WINDOW
        | style_range_type::STYLE_RANGE_SESSION => fr.argument == sy.range_argument,
        style_range_type::STYLE_RANGE_USER => unsafe {
            libc::strcmp(
                (&raw const fr.string).cast(),
                (&raw const sy.range_string).cast(),
            ) == 0
        },
    }
}

/// Free a range.
unsafe fn format_free_range(frs: *mut format_ranges, fr: *mut format_range) {
    unsafe {
        tailq_remove(frs, fr);
        free(fr.cast());
    }
}

/// Fix range positions.
unsafe fn format_update_ranges(
    frs: *mut format_ranges,
    s: *mut screen,
    offset: u32,
    start: u32,
    width: u32,
) {
    unsafe {
        if frs.is_null() {
            return;
        }

        for fr in tailq_foreach(frs).map(NonNull::as_ptr) {
            if (*fr).s != s {
                continue;
            }

            if (*fr).end <= start || (*fr).start >= start + width {
                format_free_range(frs, fr);
                continue;
            }

            if (*fr).start < start {
                (*fr).start = start;
            }
            if (*fr).end > start + width {
                (*fr).end = start + width;
            }
            if (*fr).start == (*fr).end {
                format_free_range(frs, fr);
                continue;
            }

            (*fr).start -= start;
            (*fr).end -= start;

            (*fr).start += offset;
            (*fr).end += offset;
        }
    }
}

/// Draw a part of the format.
unsafe fn format_draw_put(
    octx: *mut screen_write_ctx,
    ocx: u32,
    ocy: u32,
    s: *mut screen,
    frs: *mut format_ranges,
    offset: u32,
    start: u32,
    width: u32,
) {
    unsafe {
        // The offset is how far from the cursor on the target screen; start
        // and width how much to copy from the source screen.
        // C `u_int`: an offset near the end of the range wraps (a title of a 3 column box).
        screen_write_cursormove(octx, ocx.wrapping_add(offset) as c_int, ocy as c_int, 0);
        screen_write_fast_copy(octx, s, start, 0, width, 1);
        format_update_ranges(frs, s, offset, start, width);
    }
}

/// Draw list part of format.
unsafe fn format_draw_put_list(
    octx: *mut screen_write_ctx,
    ocx: u32,
    ocy: u32,
    mut offset: u32,
    mut width: u32,
    list: *mut screen,
    list_left: *mut screen,
    list_right: *mut screen,
    focus_start: i32,
    focus_end: i32,
    frs: *mut format_ranges,
) {
    unsafe {
        // If there is enough space for the list, draw it entirely.
        if width >= (*list).cx {
            format_draw_put(octx, ocx, ocy, list, frs, offset, 0, width);
            return;
        }

        // The list needs to be trimmed. Try to keep the focus visible.
        let focus_centre: u32 = (focus_start + (focus_end - focus_start) / 2) as u32;
        let mut start: u32 = focus_centre.saturating_sub(width / 2);
        if start + width > (*list).cx {
            start = (*list).cx - width;
        }

        // Draw <> markers at either side if needed.
        if start != 0 && width > (*list_left).cx {
            screen_write_cursormove(octx, (ocx + offset) as c_int, ocy as c_int, 0);
            screen_write_fast_copy(octx, list_left, 0, 0, (*list_left).cx, 1);
            offset += (*list_left).cx;
            start += (*list_left).cx;
            width -= (*list_left).cx;
        }
        if start + width < (*list).cx && width > (*list_right).cx {
            screen_write_cursormove(
                octx,
                (ocx + offset + width - (*list_right).cx) as c_int,
                ocy as c_int,
                0,
            );
            screen_write_fast_copy(octx, list_right, 0, 0, (*list_right).cx, 1);
            width -= (*list_right).cx;
        }

        // Draw the list screen itself.
        format_draw_put(octx, ocx, ocy, list, frs, offset, start, width);
    }
}

/// Draw format with no list.
unsafe fn format_draw_none(
    octx: *mut screen_write_ctx,
    available: u32,
    ocx: u32,
    ocy: u32,
    left: *mut screen,
    centre: *mut screen,
    right: *mut screen,
    abs_centre: *mut screen,
    frs: *mut format_ranges,
) {
    unsafe {
        let mut width_left: u32 = (*left).cx;
        let mut width_centre: u32 = (*centre).cx;
        let mut width_right: u32 = (*right).cx;
        let mut width_abs_centre: u32 = (*abs_centre).cx;

        // Try to keep as much of the left and right as possible at the expense * of the centre.
        while width_left + width_centre + width_right > available {
            if width_centre > 0 {
                width_centre -= 1;
            } else if width_right > 0 {
                width_right -= 1;
            } else {
                width_left -= 1;
            }
        }

        // Write left.
        format_draw_put(octx, ocx, ocy, left, frs, 0, 0, width_left);

        // Write right at available - width_right.
        format_draw_put(
            octx,
            ocx,
            ocy,
            right,
            frs,
            available - width_right,
            (*right).cx - width_right,
            width_right,
        );

        // Write centre halfway between
        //     width_left
        // and
        //     available - width_right.
        format_draw_put(
            octx,
            ocx,
            ocy,
            centre,
            frs,
            width_left + ((available - width_right) - width_left) / 2 - width_centre / 2,
            (*centre).cx / 2 - width_centre / 2,
            width_centre,
        );

        // Write abs_centre in the perfect centre of all horizontal space.
        if width_abs_centre > available {
            width_abs_centre = available;
        }
        format_draw_put(
            octx,
            ocx,
            ocy,
            abs_centre,
            frs,
            (available - width_abs_centre) / 2,
            0,
            width_abs_centre,
        );
    }
}

/// Draw format with list on the left.
unsafe fn format_draw_left(
    octx: *mut screen_write_ctx,
    available: u32,
    ocx: u32,
    ocy: u32,
    left: *mut screen,
    centre: *mut screen,
    right: *mut screen,
    abs_centre: *mut screen,
    list: *mut screen,
    list_left: *mut screen,
    list_right: *mut screen,
    after: *mut screen,
    mut focus_start: i32,
    mut focus_end: i32,
    frs: *mut format_ranges,
) {
    unsafe {
        let mut width_left: u32 = (*left).cx;
        let mut width_centre: u32 = (*centre).cx;
        let mut width_right: u32 = (*right).cx;
        let mut width_abs_centre: u32 = (*abs_centre).cx;
        let mut width_list: u32 = (*list).cx;
        let mut width_after: u32 = (*after).cx;

        // Trim first the centre, then the list, then the right, then after the
        // list, then the left.
        while width_left + width_centre + width_right + width_list + width_after > available {
            if width_centre > 0 {
                width_centre -= 1;
            } else if width_list > 0 {
                width_list -= 1;
            } else if width_right > 0 {
                width_right -= 1;
            } else if width_after > 0 {
                width_after -= 1;
            } else {
                width_left -= 1;
            }
        }

        // If there is no list left, pass off to the no list function.
        if width_list == 0 {
            // `left` and `after` are two screens of `format_draw`, and no one else uses them now.
            ScreenWriter::start(&mut *left).fast_copy(&mut *after, 0, 0, width_after, 1);

            format_draw_none(
                octx, available, ocx, ocy, left, centre, right, abs_centre, frs,
            );
            return;
        }

        // Write left at 0.
        format_draw_put(octx, ocx, ocy, left, frs, 0, 0, width_left);

        // Write right at available - width_right.
        format_draw_put(
            octx,
            ocx,
            ocy,
            right,
            frs,
            available - width_right,
            (*right).cx - width_right,
            width_right,
        );

        // Write after at width_left + width_list.
        format_draw_put(
            octx,
            ocx,
            ocy,
            after,
            frs,
            width_left + width_list,
            0,
            width_after,
        );

        // Write centre halfway between
        //     width_left + width_list + width_after
        // and
        //     available - width_right.
        format_draw_put(
            octx,
            ocx,
            ocy,
            centre,
            frs,
            (width_left + width_list + width_after)
                + ((available - width_right) - (width_left + width_list + width_after)) / 2
                - width_centre / 2,
            (*centre).cx / 2 - width_centre / 2,
            width_centre,
        );

        // The list now goes from
        //     width_left
        // to
        //     width_left + width_list.
        // If there is no focus given, keep the left in focus.
        if focus_start == -1 || focus_end == -1 {
            focus_start = 0;
            focus_end = 0;
        }
        format_draw_put_list(
            octx,
            ocx,
            ocy,
            width_left,
            width_list,
            list,
            list_left,
            list_right,
            focus_start,
            focus_end,
            frs,
        );

        // Write abs_centre in the perfect centre of all horizontal space.
        if width_abs_centre > available {
            width_abs_centre = available;
        }
        format_draw_put(
            octx,
            ocx,
            ocy,
            abs_centre,
            frs,
            (available - width_abs_centre) / 2,
            0,
            width_abs_centre,
        );
    }
}

/// Draw format with list in the centre.
unsafe fn format_draw_centre(
    octx: *mut screen_write_ctx,
    available: u32,
    ocx: u32,
    ocy: u32,
    left: *mut screen,
    centre: *mut screen,
    right: *mut screen,
    abs_centre: *mut screen,
    list: *mut screen,
    list_left: *mut screen,
    list_right: *mut screen,
    after: *mut screen,
    mut focus_start: i32,
    mut focus_end: i32,
    frs: *mut format_ranges,
) {
    unsafe {
        let mut width_left: u32 = (*left).cx;
        let mut width_centre: u32 = (*centre).cx;
        let mut width_right: u32 = (*right).cx;
        let mut width_list: u32 = (*list).cx;
        let mut width_after: u32 = (*after).cx;
        let mut width_abs_centre: u32 = (*abs_centre).cx;

        // Trim first the list, then after the list, then the centre, then the
        // right, then the left.
        while width_left + width_centre + width_right + width_list + width_after > available {
            if width_list > 0 {
                width_list -= 1;
            } else if width_after > 0 {
                width_after -= 1;
            } else if width_centre > 0 {
                width_centre -= 1;
            } else if width_right > 0 {
                width_right -= 1;
            } else {
                width_left -= 1;
            }
        }

        // If there is no list left, pass off to the no list function.
        if width_list == 0 {
            // `centre` and `after` are two screens of `format_draw`, and no one else uses them now.
            ScreenWriter::start(&mut *centre).fast_copy(&mut *after, 0, 0, width_after, 1);

            format_draw_none(
                octx, available, ocx, ocy, left, centre, right, abs_centre, frs,
            );
            return;
        }

        // Write left at 0.
        format_draw_put(octx, ocx, ocy, left, frs, 0, 0, width_left);

        // Write right at available - width_right.
        format_draw_put(
            octx,
            ocx,
            ocy,
            right,
            frs,
            available - width_right,
            (*right).cx - width_right,
            width_right,
        );

        // All three centre sections are offset from the middle of the
        // available space.
        let middle = width_left + ((available - width_right) - width_left) / 2;

        // Write centre at
        //     middle - width_list / 2 - width_centre.
        format_draw_put(
            octx,
            ocx,
            ocy,
            centre,
            frs,
            middle - width_list / 2 - width_centre,
            0,
            width_centre,
        );

        // Write after at
        //     middle - width_list / 2 + width_list
        format_draw_put(
            octx,
            ocx,
            ocy,
            after,
            frs,
            middle - width_list / 2 + width_list,
            0,
            width_after,
        );

        // The list now goes from
        //     middle - width_list / 2
        // to
        //     middle + width_list / 2
        // If there is no focus given, keep the centre in focus.
        if focus_start == -1 || focus_end == -1 {
            focus_start = (*list).cx as i32 / 2;
            focus_end = (*list).cx as i32 / 2;
        }
        format_draw_put_list(
            octx,
            ocx,
            ocy,
            middle - width_list / 2,
            width_list,
            list,
            list_left,
            list_right,
            focus_start,
            focus_end,
            frs,
        );

        // Write abs_centre in the perfect centre of all horizontal space.
        if width_abs_centre > available {
            width_abs_centre = available;
        }
        format_draw_put(
            octx,
            ocx,
            ocy,
            abs_centre,
            frs,
            (available - width_abs_centre) / 2,
            0,
            width_abs_centre,
        );
    }
}

/// Draw format with list on the right.
unsafe fn format_draw_right(
    octx: *mut screen_write_ctx,
    available: u32,
    ocx: u32,
    ocy: u32,
    left: *mut screen,
    centre: *mut screen,
    right: *mut screen,
    abs_centre: *mut screen,
    list: *mut screen,
    list_left: *mut screen,
    list_right: *mut screen,
    after: *mut screen,
    mut focus_start: i32,
    mut focus_end: i32,
    frs: *mut format_ranges,
) {
    unsafe {
        let mut width_left: u32 = (*left).cx;
        let mut width_centre: u32 = (*centre).cx;
        let mut width_right: u32 = (*right).cx;
        let mut width_list: u32 = (*list).cx;
        let mut width_after: u32 = (*after).cx;
        let mut width_abs_centre: u32 = (*abs_centre).cx;

        // Trim first the centre, then the list, then the right, then
        // after the list, then the left.
        while width_left + width_centre + width_right + width_list + width_after > available {
            if width_centre > 0 {
                width_centre -= 1;
            } else if width_list > 0 {
                width_list -= 1;
            } else if width_right > 0 {
                width_right -= 1;
            } else if width_after > 0 {
                width_after -= 1;
            } else {
                width_left -= 1;
            }
        }

        // If there is no list left, pass off to the no list function.
        if width_list == 0 {
            // `right` and `after` are two screens of `format_draw`, and no one else uses them now.
            ScreenWriter::start(&mut *right).fast_copy(&mut *after, 0, 0, width_after, 1);

            format_draw_none(
                octx, available, ocx, ocy, left, centre, right, abs_centre, frs,
            );
            return;
        }

        // Write left at 0.
        format_draw_put(octx, ocx, ocy, left, frs, 0, 0, width_left);

        // Write after at available - width_after.
        format_draw_put(
            octx,
            ocx,
            ocy,
            after,
            frs,
            available - width_after,
            (*after).cx - width_after,
            width_after,
        );

        // Write right at
        //     available - width_right - width_list - width_after.
        format_draw_put(
            octx,
            ocx,
            ocy,
            right,
            frs,
            available - width_right - width_list - width_after,
            0,
            width_right,
        );

        // Write centre halfway between
        //     width_left
        // and
        //     available - width_right - width_list - width_after.
        format_draw_put(
            octx,
            ocx,
            ocy,
            centre,
            frs,
            width_left + ((available - width_right - width_list - width_after) - width_left) / 2
                - width_centre / 2,
            (*centre).cx / 2 - width_centre / 2,
            width_centre,
        );

        // The list now goes from
        //     available - width_list - width_after
        // to
        //     available - width_after
        // If there is no focus given, keep the right in focus.
        if focus_start == -1 || focus_end == -1 {
            focus_start = 0;
            focus_end = 0;
        }
        format_draw_put_list(
            octx,
            ocx,
            ocy,
            available - width_list - width_after,
            width_list,
            list,
            list_left,
            list_right,
            focus_start,
            focus_end,
            frs,
        );

        // Write abs_centre in the perfect centre of all horizontal space.
        if width_abs_centre > available {
            width_abs_centre = available;
        }
        format_draw_put(
            octx,
            ocx,
            ocy,
            abs_centre,
            frs,
            (available - width_abs_centre) / 2,
            0,
            width_abs_centre,
        );
    }
}

unsafe fn format_draw_absolute_centre(
    octx: *mut screen_write_ctx,
    available: u32,
    ocx: u32,
    ocy: u32,
    left: *mut screen,
    centre: *mut screen,
    right: *mut screen,
    abs_centre: *mut screen,
    list: *mut screen,
    list_left: *mut screen,
    list_right: *mut screen,
    after: *mut screen,
    mut focus_start: i32,
    mut focus_end: i32,
    frs: *mut format_ranges,
) {
    unsafe {
        let mut width_left: u32 = (*left).cx;
        let mut width_centre: u32 = (*centre).cx;
        let mut width_right: u32 = (*right).cx;
        let mut width_abs_centre: u32 = (*abs_centre).cx;
        let mut width_list: u32 = (*list).cx;
        let mut width_after: u32 = (*after).cx;

        // Trim first centre, then the right, then the left.
        while width_left + width_centre + width_right > available {
            if width_centre > 0 {
                width_centre -= 1;
            } else if width_right > 0 {
                width_right -= 1;
            } else {
                width_left -= 1;
            }
        }

        // We trim list after and abs_centre independently, as we are drawing
        // them over the rest. Trim first the list, then after the list, then
        // abs_centre.
        while width_list + width_after + width_abs_centre > available {
            if width_list > 0 {
                width_list -= 1;
            } else if width_after > 0 {
                width_after -= 1;
            } else {
                width_abs_centre -= 1;
            }
        }

        // Write left at 0.
        format_draw_put(octx, ocx, ocy, left, frs, 0, 0, width_left);

        // Write right at available - width_right.
        format_draw_put(
            octx,
            ocx,
            ocy,
            right,
            frs,
            available - width_right,
            (*right).cx - width_right,
            width_right,
        );

        // Keep writing centre at the relative centre. Only the list is written
        // in the absolute centre of the horizontal space.
        let middle = width_left + ((available - width_right) - width_left) / 2;

        // Write centre at
        //     middle - width_centre.
        format_draw_put(
            octx,
            ocx,
            ocy,
            centre,
            frs,
            middle - width_centre,
            0,
            width_centre,
        );

        // If there is no focus given, keep the centre in focus.
        if focus_start == -1 || focus_end == -1 {
            focus_start = (*list).cx as i32 / 2;
            focus_end = (*list).cx as i32 / 2;
        }

        // We centre abs_centre and the list together, so their shared centre is
        // in the perfect centre of horizontal space.
        let mut abs_centre_offset = (available - width_list - width_abs_centre) / 2;

        // Write abs_centre before the list.
        format_draw_put(
            octx,
            ocx,
            ocy,
            abs_centre,
            frs,
            abs_centre_offset,
            0,
            width_abs_centre,
        );
        abs_centre_offset += width_abs_centre;

        // Draw the list in the absolute centre
        format_draw_put_list(
            octx,
            ocx,
            ocy,
            abs_centre_offset,
            width_list,
            list,
            list_left,
            list_right,
            focus_start,
            focus_end,
            frs,
        );
        abs_centre_offset += width_list;

        // Write after at the end of the centre
        format_draw_put(
            octx,
            ocx,
            ocy,
            after,
            frs,
            abs_centre_offset,
            0,
            width_after,
        );
    }
}

/// Draw multiple characters.
unsafe fn format_draw_many(w: &mut ScreenWriter, sy: *mut style, ch: u8, n: u32) {
    unsafe {
        utf8_set(&mut (*sy).gc.data, ch);
        for _ in 0..n {
            w.cell(&(*sy).gc);
        }
    }
}

/// The bytes of a text up to the first NUL (all of them if it has none), with a NUL after them: a
/// C string. The code that walks a text with a pointer reads the NUL to know the end.
fn format_c_bytes(bytes: &[u8]) -> Vec<u8> {
    let end = memchr::memchr(0, bytes).unwrap_or(bytes.len());
    let mut c = Vec::with_capacity(end + 1);
    c.extend_from_slice(&bytes[..end]);
    c.push(0);
    c
}

/// Draw a format to a screen. The text ends at the first NUL, as a C string does.
pub unsafe fn format_draw(
    octx: *mut screen_write_ctx,
    base: *const grid_cell,
    available: c_uint,
    expanded: &[u8],
    srs: *mut Vec<style_range>,
    default_colours: c_int,
) {
    // The text ends at the first NUL, as a C string does.
    // TODO the copy is only for the NUL that the pointer walk below needs.
    let expanded = format_c_bytes(expanded);
    let size = (expanded.len() - 1) as u32;
    let func = "format_draw";
    let mut __func__ = c!("format_draw");
    unsafe {
        #[derive(Copy, Clone, Eq, PartialEq)]
        #[repr(u32)]
        enum Current {
            Left,
            Centre,
            Right,
            AbsoluteCentre,
            List,
            ListLeft,
            ListRight,
            After,
        }
        const TOTAL: usize = Current::After as usize + 1;

        let mut current = Current::Left;
        let mut last = Current::Left;

        static NAMES: [&str; TOTAL] = [
            "LEFT",
            "CENTRE",
            "RIGHT",
            "ABSOLUTE_CENTRE",
            "LIST",
            "LIST_LEFT",
            "LIST_RIGHT",
            "AFTER",
        ];

        let os: *mut screen = (*octx).s;
        let mut s: [screen; TOTAL] = zeroed();

        let ocx: u32 = (*os).cx;
        let ocy: u32 = (*os).cy;
        let mut width: [u32; TOTAL] = [0; TOTAL];

        let mut map: [Current; 5] = [
            Current::Left,
            Current::Left,
            Current::Centre,
            Current::Right,
            Current::AbsoluteCentre,
        ];

        let mut focus_start: i32 = -1;
        let mut focus_end: i32 = -1;
        let mut list_state: i32 = -1;
        let mut fill = -1;
        let mut list_align = style_align::STYLE_ALIGN_DEFAULT;

        let mut gc: grid_cell = zeroed();
        let mut base_default: grid_cell = zeroed();
        let mut current_default: grid_cell = zeroed();
        let mut sy: style = zeroed();
        let mut saved_sy: style = zeroed();

        let ud: *mut utf8_data = &raw mut sy.gc.data;

        let mut fr = null_mut();
        let mut frs: format_ranges = zeroed();

        memcpy__(&raw mut base_default, base);
        memcpy__(&raw mut current_default, base);
        // From here the default is the copy, which set-default can change.
        let base: *const grid_cell = &raw const base_default;
        style_set(&mut sy, &current_default);
        tailq_init(&raw mut frs);
        // log_debug("%s: %s", __func__, expanded);

        // We build three screens for left, right, centre alignment, one for
        // the list, one for anything after the list and two for the list left
        // and right markers.
        for i in 0..TOTAL {
            screen_init(&raw mut s[i], size, 1, 0);
            width[i] = 0;
        }

        'out: {
            // The writers have no pane and no callback: they write to these screens only, and
            // they keep them borrowed until the stop below (or the end of this block).
            let mut w: [ScreenWriter; TOTAL] = s.each_mut().map(ScreenWriter::start);
            for wi in &mut w {
                wi.clearendofline(current_default.bg as u32);
            }

            // Walk the string and add to the corresponding screens,
            // parsing styles as we go.
            let mut cp: *const u8 = expanded.as_ptr().cast();
            while *cp != b'\0' {
                // Handle sequences of #.
                if *cp == b'#' && *cp.add(1) != b'[' && *cp.add(1) != b'\0' {
                    let mut n: u32 = 1;
                    while *cp.add(n as usize) == b'#' {
                        n += 1;
                    }
                    let even = n.is_multiple_of(2);
                    if *cp.add(n as usize) != b'[' {
                        cp = cp.add(n as usize);
                        n = n.div_ceil(2);
                        width[current as usize] += n;
                        format_draw_many(&mut w[current as usize], &raw mut sy, b'#', n);
                        continue;
                    }
                    cp = cp.add(if even { n as usize + 1 } else { n as usize - 1 });
                    if sy.ignore != 0 {
                        continue;
                    }
                    format_draw_many(&mut w[current as usize], &raw mut sy, b'#', n / 2);
                    width[current as usize] += n / 2;
                    if even {
                        utf8_set(&mut *ud, b'[');
                        w[current as usize].cell(&sy.gc);
                        width[current as usize] += 1;
                    }
                    continue;
                }

                // Is this not a style?
                if *cp != b'#' || *cp.add(1) != b'[' || sy.ignore != 0 {
                    // See if this is a UTF-8 character.
                    let mut more = utf8_open(&mut *ud, *cp);
                    if more == utf8_state::UTF8_MORE {
                        while ({
                            cp = cp.add(1);
                            *cp != b'\0'
                        }) && more == utf8_state::UTF8_MORE
                        {
                            more = utf8_append(&mut *ud, *cp);
                        }
                        if more != utf8_state::UTF8_DONE {
                            cp = cp.wrapping_sub((*ud).have as usize);
                        }
                    }

                    // Not a UTF-8 character - ASCII or not valid.
                    if more != utf8_state::UTF8_DONE {
                        if *cp < 0x20 || *cp > 0x7e {
                            // Ignore nonprintable characters.
                            cp = cp.add(1);
                            continue;
                        }
                        utf8_set(&mut *ud, *cp);
                        cp = cp.add(1);
                    }

                    // Draw the cell to the current screen.
                    w[current as usize].cell(&sy.gc);
                    width[current as usize] += (*ud).width as u32;
                    continue;
                }

                // This is a style. Work out where the end is and parse it.
                let end = format_skip(cp.add(2), c!("]"));
                if end.is_null() {
                    // log_debug("%s: no terminating ] at '%s'", __func__, cp + 2);
                    for fr_ in tailq_foreach(&raw mut frs).map(NonNull::as_ptr) {
                        fr = fr_;
                        // TODO warning this seems to break the aliasing rules
                        format_free_range(&raw mut frs, fr);
                    }
                    break 'out;
                }
                let tmp: *mut u8 = xstrndup(cp.add(2), end.offset_from(cp.add(2)) as usize)
                    .as_ptr()
                    .cast();
                style_copy(&mut saved_sy, &sy);
                if style_parse(
                    &mut sy,
                    &current_default,
                    cstr_bytes(tmp).unwrap_or_default(),
                )
                .is_err()
                {
                    log_debug!("{}: invalid style '{}'", func, _s(tmp));
                    free_(tmp);
                    cp = end.add(1);
                    continue;
                }
                // The string of the style is made only for the log.
                if log_get_level() != 0 {
                    log_debug!(
                        "{}: style '{}' -> '{}'",
                        func,
                        _s(tmp),
                        _b(&style_tostring(&sy))
                    );
                }
                free_(tmp);
                if default_colours != 0 {
                    sy.gc.bg = (*base).bg;
                    sy.gc.fg = (*base).fg;
                }

                // Resolve any hyperlink and store it in the cell. The URI doubles as the internal
                // ID so repeated links share one entry and the ID stays stable across redraws.
                let link = style_link(&sy);
                sy.gc.link = match (link, (*os).hyperlinks) {
                    (Some(link), Some(hl)) => {
                        hyperlinks_put(hl, link.uri.to_bytes(), Some(link.uri.to_bytes()))
                    }
                    _ => 0,
                };

                // If this style has a fill colour, store it for later.
                if sy.fill != 8 {
                    fill = sy.fill;
                }

                // If this style pushed or popped the default, update it.
                if sy.default_type == style_default_type::STYLE_DEFAULT_PUSH {
                    memcpy__(&raw mut current_default, &raw const saved_sy.gc);
                    sy.default_type = style_default_type::STYLE_DEFAULT_BASE;
                } else if sy.default_type == style_default_type::STYLE_DEFAULT_POP {
                    memcpy__(&raw mut current_default, base);
                    sy.default_type = style_default_type::STYLE_DEFAULT_BASE;
                } else if sy.default_type == style_default_type::STYLE_DEFAULT_SET {
                    memcpy__(&raw mut base_default, &raw const saved_sy.gc);
                    memcpy__(&raw mut current_default, &raw const saved_sy.gc);
                    sy.default_type = style_default_type::STYLE_DEFAULT_BASE;
                }

                // Check the list state.
                match sy.list {
                    style_list::STYLE_LIST_ON => {
                        // Entering the list, exiting a marker, or exiting the
                        // focus.
                        if list_state != 0 {
                            if !fr.is_null() {
                                // abort any region
                                free_(fr);
                                fr = null_mut();
                            }
                            list_state = 0;
                            list_align = sy.align;
                        }

                        // End the focus if started.
                        if focus_start != -1 && focus_end == -1 {
                            focus_end = w[Current::List as usize].screen().cx as i32;
                        }

                        current = Current::List;
                    }
                    style_list::STYLE_LIST_FOCUS => {
                        // Entering the focus.
                        if list_state != 0 {
                            break;
                        } // not inside the list
                        if focus_start == -1 {
                            focus_start = w[Current::List as usize].screen().cx as i32;
                        } /* focus already started */
                    }
                    style_list::STYLE_LIST_OFF => {
                        // Exiting or outside the list.
                        if list_state == 0 {
                            if !fr.is_null() {
                                // abort any region
                                free_(fr);
                                fr = null_mut();
                            }
                            if focus_start != -1 && focus_end == -1 {
                                focus_end = w[Current::List as usize].screen().cx as i32;
                            }

                            map[list_align as usize] = Current::After;
                            if list_align == style_align::STYLE_ALIGN_LEFT {
                                map[style_align::STYLE_ALIGN_DEFAULT as usize] = Current::After;
                            }
                            list_state = 1;
                        }
                        current = map[sy.align as usize];
                    }
                    style_list::STYLE_LIST_LEFT_MARKER => {
                        // Entering left marker.
                        if list_state != 0 {
                            break;
                        } // not inside the list
                        if w[Current::ListLeft as usize].screen().cx != 0 {
                            break;
                        } // already have marker
                        if !fr.is_null() {
                            // abort any region
                            free_(fr);
                            fr = null_mut();
                        }
                        if focus_start != -1 && focus_end == -1 {
                            focus_start = -1;
                            focus_end = -1;
                        }
                        current = Current::ListLeft;
                    }
                    style_list::STYLE_LIST_RIGHT_MARKER => {
                        // note conditions are flipped from original c source because of break

                        if list_state == 0 && w[Current::ListRight as usize].screen().cx == 0 {
                            if !fr.is_null() {
                                // abort any region
                                free_(fr);
                                fr = null_mut();
                            }
                            if focus_start != -1 && focus_end == -1 {
                                focus_start = -1;
                                focus_end = -1;
                            }
                            current = Current::ListRight;
                        }
                    }
                }

                if current != last {
                    log_debug!(
                        "{}: change {} -> {}",
                        func,
                        NAMES[last as usize],
                        NAMES[current as usize]
                    );
                    last = current;
                }

                // Check if the range style has changed and if so end the
                // current range and start a new one if needed.
                if !srs.is_null() {
                    if !fr.is_null() && !format_is_type(&*fr, &sy) {
                        if w[current as usize].screen().cx != (*fr).start {
                            (*fr).end = w[current as usize].screen().cx;
                            tailq_insert_tail(&raw mut frs, fr);
                        } else {
                            free_(fr);
                        }
                        fr = null_mut();
                    }
                    if fr.is_null() && sy.range_type != style_range_type::STYLE_RANGE_NONE {
                        fr = xcalloc_(1).as_ptr();
                        (*fr).index = current as u32;

                        // The address only tells the screens apart (`format_update_ranges`).
                        (*fr).s = std::ptr::from_ref(w[current as usize].screen()).cast_mut();
                        (*fr).start = w[current as usize].screen().cx;

                        (*fr).type_ = sy.range_type;
                        (*fr).argument = sy.range_argument;
                        strlcpy(
                            (*fr).string.as_mut_ptr(),
                            sy.range_string.as_ptr(),
                            size_of::<[u8; 16]>(),
                        );
                    }
                }

                cp = end.add(1);
            }
            free_(fr);

            // The stop of each writer is its drop.
            for (i, wi) in w.into_iter().enumerate() {
                drop(wi);
                log_debug!("{}: width {} is {}", func, NAMES[i], width[i]);
            }
            if focus_start != -1 && focus_end != -1 {
                log_debug!("{}: focus {}-{}", func, focus_start, focus_end);
            }
            for fr in tailq_foreach(&raw mut frs).map(NonNull::as_ptr) {
                log_debug!(
                    "{}: range {}|{} is {} {}-{}",
                    func,
                    (*fr).type_ as u32,
                    (*fr).argument,
                    NAMES[(*fr).index as usize],
                    (*fr).start,
                    (*fr).end
                );
            }

            // Clear the available area.
            if fill != -1 {
                memcpy__(&raw mut gc, &raw const GRID_DEFAULT_CELL);
                gc.bg = fill;
                for _ in 0..available {
                    screen_write_putc(octx, &raw mut gc, b' ');
                }
            }

            // Draw the screens. How they are arranged depends on where the list appears.
            match list_align {
                // No list.
                style_align::STYLE_ALIGN_DEFAULT => format_draw_none(
                    octx,
                    available,
                    ocx,
                    ocy,
                    &raw mut s[Current::Left as usize],
                    &raw mut s[Current::Centre as usize],
                    &raw mut s[Current::Right as usize],
                    &raw mut s[Current::AbsoluteCentre as usize],
                    &raw mut frs,
                ),
                // List is part of the left.
                style_align::STYLE_ALIGN_LEFT => format_draw_left(
                    octx,
                    available,
                    ocx,
                    ocy,
                    &raw mut s[Current::Left as usize],
                    &raw mut s[Current::Centre as usize],
                    &raw mut s[Current::Right as usize],
                    &raw mut s[Current::AbsoluteCentre as usize],
                    &raw mut s[Current::List as usize],
                    &raw mut s[Current::ListLeft as usize],
                    &raw mut s[Current::ListRight as usize],
                    &raw mut s[Current::After as usize],
                    focus_start,
                    focus_end,
                    &raw mut frs,
                ),
                // List is part of the centre.
                style_align::STYLE_ALIGN_CENTRE => format_draw_centre(
                    octx,
                    available,
                    ocx,
                    ocy,
                    &raw mut s[Current::Left as usize],
                    &raw mut s[Current::Centre as usize],
                    &raw mut s[Current::Right as usize],
                    &raw mut s[Current::AbsoluteCentre as usize],
                    &raw mut s[Current::List as usize],
                    &raw mut s[Current::ListLeft as usize],
                    &raw mut s[Current::ListRight as usize],
                    &raw mut s[Current::After as usize],
                    focus_start,
                    focus_end,
                    &raw mut frs,
                ),
                // List is part of the right.
                style_align::STYLE_ALIGN_RIGHT => format_draw_right(
                    octx,
                    available,
                    ocx,
                    ocy,
                    &raw mut s[Current::Left as usize],
                    &raw mut s[Current::Centre as usize],
                    &raw mut s[Current::Right as usize],
                    &raw mut s[Current::AbsoluteCentre as usize],
                    &raw mut s[Current::List as usize],
                    &raw mut s[Current::ListLeft as usize],
                    &raw mut s[Current::ListRight as usize],
                    &raw mut s[Current::After as usize],
                    focus_start,
                    focus_end,
                    &raw mut frs,
                ),
                // List is in the centre of the entire horizontal space.
                style_align::STYLE_ALIGN_ABSOLUTE_CENTRE => format_draw_absolute_centre(
                    octx,
                    available,
                    ocx,
                    ocy,
                    &raw mut s[Current::Left as usize],
                    &raw mut s[Current::Centre as usize],
                    &raw mut s[Current::Right as usize],
                    &raw mut s[Current::AbsoluteCentre as usize],
                    &raw mut s[Current::List as usize],
                    &raw mut s[Current::ListLeft as usize],
                    &raw mut s[Current::ListRight as usize],
                    &raw mut s[Current::After as usize],
                    focus_start,
                    focus_end,
                    &raw mut frs,
                ),
            }

            // Create ranges to return.
            for fr in tailq_foreach(&mut frs).map(NonNull::as_ptr) {
                // The string of the range is a C string of 15 bytes at most, and the rest is zero.
                let mut string = [0u8; 16];
                strlcpy(
                    string.as_mut_ptr(),
                    (*fr).string.as_ptr(),
                    size_of::<[u8; 16]>(),
                );
                let sr = style_range {
                    type_: (*fr).type_,
                    argument: (*fr).argument,
                    string,
                    start: (*fr).start,
                    end: (*fr).end,
                };
                (*srs).push(sr);

                match sr.type_ {
                    style_range_type::STYLE_RANGE_NONE => (),
                    style_range_type::STYLE_RANGE_LEFT => {
                        log_debug!("{}: range left at {}-{}", func, sr.start, sr.end);
                    }
                    style_range_type::STYLE_RANGE_RIGHT => {
                        log_debug!("{}: range right at {}-{}", func, sr.start, sr.end);
                    }
                    style_range_type::STYLE_RANGE_PANE => {
                        log_debug!(
                            "{}: range pane|%%{} at {}-{}",
                            func,
                            sr.argument,
                            sr.start,
                            sr.end
                        );
                    }
                    style_range_type::STYLE_RANGE_WINDOW => {
                        log_debug!(
                            "{}: range window|{} at {}-{}",
                            func,
                            sr.argument,
                            sr.start,
                            sr.end
                        );
                    }
                    style_range_type::STYLE_RANGE_SESSION => {
                        log_debug!(
                            "{}: range session|${} at {}-{}",
                            func,
                            sr.argument,
                            sr.start,
                            sr.end
                        );
                    }
                    style_range_type::STYLE_RANGE_USER => {
                        log_debug!(
                            "{}: range user|{} at {}-{}",
                            func,
                            sr.argument,
                            sr.start,
                            sr.end
                        );
                    }
                    style_range_type::STYLE_RANGE_CONTROL => {
                        log_debug!(
                            "{}: range control|{} at {}-{}",
                            func,
                            sr.argument,
                            sr.start,
                            sr.end
                        );
                    }
                }
                format_free_range(&raw mut frs, fr);
            }
        } // out:

        // Free the screens.
        for s_i in &mut s {
            screen_free(s_i);
        }

        // Restore the original cursor position.
        screen_write_cursormove(octx, ocx as i32, ocy as i32, 0);
    }
}

/// The bytes of a text up to the first NUL (all of them if it has none): the text of a C string.
fn format_cut_nul(bytes: &[u8]) -> &[u8] {
    &bytes[..memchr::memchr(0, bytes).unwrap_or(bytes.len())]
}

/// The leading #s of a text at a position: how many, the width that they take once they are
/// escaped, and where the walk goes on.
struct FormatHashes {
    n: usize,
    width: u32,
    /// The position after the #s that are not a style. If an odd number of #s comes before a `[`,
    /// the last # starts a style, so `end` is the position of that #. If an even number comes
    /// before a `[`, all of them are escaped, so it is not a style, and `end` is the `[`.
    end: usize,
}

/// Get the width and the count of the leading #s of `text[i..]` (`format_leading_hashes`).
fn format_hashes_at(text: &[u8], i: usize) -> FormatHashes {
    let n = text[i..].iter().take_while(|&&b| b == b'#').count();
    if n == 0 {
        return FormatHashes {
            n,
            width: 0,
            end: i,
        };
    }
    let after = i + n;
    if text.get(after) != Some(&b'[') {
        return FormatHashes {
            n,
            width: n.div_ceil(2) as u32,
            end: after,
        };
    }
    FormatHashes {
        n,
        width: (n / 2) as u32,
        end: if n.is_multiple_of(2) {
            after
        } else {
            after - 1
        },
    }
}

/// The position of the `]` that ends the style that starts with the `#` at `text[i]` (the `[` is
/// at `i + 1`), or none if the style has no end.
fn format_style_end(text: &[u8], i: usize) -> Option<usize> {
    let rest = text.get(i + 2..)?;
    format_skip_bytes(rest, b"]").map(|rel| i + 2 + rel)
}

/// What a walk over a text reads at a position that is not a `#`.
enum FormatGlyph {
    /// A printable ASCII byte: a character of width 1.
    Ascii(u8),
    /// A character of UTF-8.
    Utf8(utf8_data),
    /// A byte that starts no character (or a control byte): no width, and it is not copied.
    Skipped,
}

impl FormatGlyph {
    fn width(&self) -> u32 {
        match self {
            Self::Ascii(_) => 1,
            Self::Utf8(ud) => u32::from(ud.width),
            Self::Skipped => 0,
        }
    }

    /// Add the bytes of the character to `out`.
    fn copy_to(&self, out: &mut Vec<u8>) {
        match self {
            Self::Ascii(b) => out.push(*b),
            Self::Utf8(ud) => {
                out.extend_from_slice(ud.data.get(..ud.size as usize).unwrap_or_default());
            }
            Self::Skipped => {}
        }
    }
}

/// Read the character at `text[i]` and give the position after it. A character that is cut off
/// by the end of the text, or has a byte that is not a continuation byte, is no character. Then
/// the walk of the trims goes on at the byte after its first byte (`rewind`), so that it reads the
/// other bytes again; the walk of the width goes on after the bytes that it read (as tmux 3.8
/// does: the two walks differ).
fn format_glyph_at(text: &[u8], i: usize, rewind: bool) -> (FormatGlyph, usize) {
    let b = text[i];
    if b > 0x1f && b < 0x7f {
        return (FormatGlyph::Ascii(b), i + 1);
    }
    let mut ud = utf8_data::default();
    if utf8_open(&mut ud, b) != utf8_state::UTF8_MORE {
        return (FormatGlyph::Skipped, i + 1);
    }
    let mut more = utf8_state::UTF8_MORE;
    let mut next = i + 1;
    while more == utf8_state::UTF8_MORE && next < text.len() {
        more = utf8_append(&mut ud, text[next]);
        next += 1;
    }
    if more == utf8_state::UTF8_DONE {
        (FormatGlyph::Utf8(ud), next)
    } else {
        (FormatGlyph::Skipped, if rewind { i + 1 } else { next })
    }
}

/// Get width, taking #[] into account.
/// The text ends at the first NUL, as a C string does.
pub fn format_width(expanded: &[u8]) -> u32 {
    let text = format_cut_nul(expanded);
    let mut i = 0;
    let mut width: u32 = 0;
    while i < text.len() {
        if text[i] == b'#' {
            let hashes = format_hashes_at(text, i);
            width += hashes.width;
            i = hashes.end;
            if text.get(i) == Some(&b'#') {
                let Some(end) = format_style_end(text, i) else {
                    return 0;
                };
                i = end + 1;
            }
        } else {
            let (glyph, next) = format_glyph_at(text, i, false);
            width += glyph.width();
            i = next;
        }
    }
    width
}

/// Trim on the left, taking #[] into account.
///
/// Note, we copy the whole set of unescaped #s, but only add their escaped size to width.
/// This is because the `format_draw` function will actually do the escaping when it runs
///
/// The text ends at the first NUL, as a C string does.
pub fn format_trim_left(expanded: &[u8], limit: u32) -> Vec<u8> {
    let text = format_cut_nul(expanded);
    let mut out: Vec<u8> = Vec::with_capacity(text.len());
    let mut i = 0;
    let mut width: u32 = 0;
    while i < text.len() && width < limit {
        if text[i] == b'#' {
            let hashes = format_hashes_at(text, i);
            let leading_width = hashes.width.min(limit - width);
            if leading_width != 0 {
                if hashes.n == 1 {
                    out.push(b'#');
                } else {
                    out.resize(out.len() + 2 * leading_width as usize, b'#');
                }
                width += leading_width;
            }
            i = hashes.end;
            if text.get(i) == Some(&b'#') {
                let Some(end) = format_style_end(text, i) else {
                    break;
                };
                out.extend_from_slice(&text[i..=end]);
                i = end + 1;
            }
        } else {
            let (glyph, next) = format_glyph_at(text, i, true);
            if width + glyph.width() <= limit {
                glyph.copy_to(&mut out);
            }
            width += glyph.width();
            i = next;
        }
    }
    out
}

/// Trim on the right, taking #[] into account.
///
/// The text ends at the first NUL, as a C string does.
pub fn format_trim_right(expanded: &[u8], limit: u32) -> Vec<u8> {
    let text = format_cut_nul(expanded);
    // The width counts a byte that is not a character as the replacement character (as the
    // text did when it was made a `str`), but the walk below does not copy such a byte.
    let total_width: u32 = format_width(String::from_utf8_lossy(text).as_bytes());
    if total_width <= limit {
        return text.to_vec();
    }
    let skip: u32 = total_width - limit;

    let mut out: Vec<u8> = Vec::with_capacity(text.len());
    let mut i = 0;
    let mut width: u32 = 0;
    while i < text.len() {
        if text[i] == b'#' {
            let hashes = format_hashes_at(text, i);
            let mut copy_width = hashes.width;
            if width <= skip {
                copy_width = copy_width.saturating_sub(skip - width);
            }
            if copy_width != 0 {
                if hashes.n == 1 {
                    out.push(b'#');
                } else {
                    out.resize(out.len() + 2 * copy_width as usize, b'#');
                }
            }
            width += hashes.width;
            i = hashes.end;
            if text.get(i) == Some(&b'#') {
                let Some(end) = format_style_end(text, i) else {
                    break;
                };
                out.extend_from_slice(&text[i..=end]);
                i = end + 1;
            }
        } else {
            let (glyph, next) = format_glyph_at(text, i, true);
            if width >= skip {
                glyph.copy_to(&mut out);
            }
            width += glyph.width();
            i = next;
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::options_::{options_create, options_default};

    fn width(text: &[u8]) -> u32 {
        format_width(text)
    }
    fn left(text: &[u8], limit: u32) -> Vec<u8> {
        format_trim_left(text, limit)
    }
    fn right(text: &[u8], limit: u32) -> Vec<u8> {
        format_trim_right(text, limit)
    }

    /// What `format_draw` draws on a line of `sx` cells: the first byte of each cell.
    fn drawn(text: &[u8], sx: u32, available: u32) -> Vec<u8> {
        // `format_draw` makes screens, and a new screen reads the global server options.
        static OPTIONS: std::sync::Once = std::sync::Once::new();
        OPTIONS.call_once(|| {
            // SAFETY: nothing else sets the global options in the tests; `options_default` gets
            // entries of the table, which lives as long as the process.
            unsafe {
                GLOBAL_OPTIONS = options_create(null_mut());
                for oe in &OPTIONS_TABLE {
                    if oe.scope & OPTIONS_TABLE_SERVER != 0 {
                        options_default(GLOBAL_OPTIONS, oe);
                    }
                }
            }
        });
        // SAFETY: all zero bytes are a valid screen (as in screen_write.rs), and its grid is set
        // before it is read; the context has no pane, so nothing is written to a terminal.
        unsafe {
            let mut s: screen = zeroed();
            s.grid = Some(grid_create(sx, 1, 0));
            let mut ctx: screen_write_ctx = zeroed();
            ctx.s = &raw mut s;
            format_draw(
                &raw mut ctx,
                &GRID_DEFAULT_CELL,
                available,
                text,
                null_mut(),
                0,
            );
            (0..sx)
                .map(|x| grid_get_cell(&*screen_grid(&raw const s), x, 0).data.data[0])
                .collect()
        }
    }

    #[test]
    fn a_text_is_drawn_to_the_width_that_is_given() {
        assert_eq!(drawn(b"abc", 6, 6), b"abc   ");
        assert_eq!(drawn(b"abc", 6, 2), b"ab    ");
        assert_eq!(drawn(b"#[fg=red]ab#[default]c", 6, 6), b"abc   ");
        assert_eq!(drawn(b"a##b", 6, 6), b"a#b   ");
    }

    #[test]
    fn a_text_is_drawn_to_the_first_nul() {
        assert_eq!(drawn(b"ab\0cd", 6, 6), b"ab    ");
        assert_eq!(drawn(b"\0ab", 6, 6), b"      ");
    }

    #[test]
    fn a_text_ends_at_the_first_nul() {
        assert_eq!(width(b"ab\0cd"), 2);
        assert_eq!(width(b"\0ab"), 0);
        assert_eq!(left(b"ab\0cd", 5), b"ab");
        assert_eq!(left(b"ab\0cd", 1), b"a");
        assert_eq!(right(b"ab\0cd", 5), b"ab");
        assert_eq!(right(b"ab\0cd", 1), b"b");
        assert_eq!(right(b"\0ab", 1), b"");
        assert_eq!(format_c_bytes(b"ab\0cd"), b"ab\0");
        assert_eq!(format_c_bytes(b""), b"\0");
    }

    /// (text, width): the values that the C-shaped code gave.
    const WIDTHS: &[(&[u8], u32)] = &[
        (b"", 0),
        (b"abc", 3),
        (b"#[fg=red]ab#[default]cd", 4),
        (b"##", 1),
        (b"###", 2),
        (b"####", 2),
        (b"##[x]", 4),
        (b"###[x]ab", 3),
        // A style with no end: the width is 0.
        (b"#[unterminated", 0),
        (b"a#[fg=red", 0),
        // A control character has no width. (The width of a character that is not ASCII comes
        // from the locale, so it is not here.)
        (b"a\x01b\tc", 3),
        (b"#", 1),
        (b"a#", 2),
        (b"#x", 2),
        (b"##x###y", 5),
        (b"a#[b]#[c]d", 2),
    ];

    /// A text, a limit, and the text after a trim on the left and after a trim on the right.
    type Trim = (&'static [u8], u32, &'static [u8], &'static [u8]);

    /// The values that the C-shaped code gave, also for the texts that are not UTF-8 and for the
    /// styles with no end.
    const TRIMS: &[Trim] = &[
        (b"", 1, b"", b""),
        (b"abc", 1, b"a", b"c"),
        (b"abc", 2, b"ab", b"bc"),
        (b"abc", 5, b"abc", b"abc"),
        (
            b"#[fg=red]ab#[default]cd",
            1,
            b"#[fg=red]a",
            b"#[fg=red]#[default]d",
        ),
        (
            b"#[fg=red]ab#[default]cd",
            2,
            b"#[fg=red]ab",
            b"#[fg=red]#[default]cd",
        ),
        (
            b"#[fg=red]ab#[default]cd",
            5,
            b"#[fg=red]ab#[default]cd",
            b"#[fg=red]ab#[default]cd",
        ),
        (b"##", 1, b"##", b"##"),
        (b"##", 2, b"##", b"##"),
        (b"###", 1, b"##", b"##"),
        (b"###", 2, b"####", b"###"),
        (b"###", 5, b"####", b"###"),
        (b"####", 1, b"##", b"##"),
        (b"####", 2, b"####", b"####"),
        (b"##[x]", 1, b"##", b"]"),
        (b"##[x]", 2, b"##[", b"x]"),
        (b"##[x]", 5, b"##[x]", b"##[x]"),
        (b"###[x]ab", 1, b"###[x]", b"#[x]b"),
        (b"###[x]ab", 2, b"###[x]a", b"#[x]ab"),
        (b"###[x]ab", 5, b"###[x]ab", b"###[x]ab"),
        (b"#[unterminated", 1, b"", b"#[unterminated"),
        (b"#[unterminated", 5, b"", b"#[unterminated"),
        (b"a#[fg=red", 1, b"a", b"a#[fg=red"),
        (b"a#[fg=red", 5, b"a", b"a#[fg=red"),
        (b"a\x01b\tc", 1, b"a", b"c"),
        (b"a\x01b\tc", 2, b"ab", b"bc"),
        (b"a\x01b\tc", 5, b"abc", b"a\x01b\tc"),
        (b"#", 1, b"#", b"#"),
        (b"a#", 1, b"a", b"#"),
        (b"a#", 2, b"a#", b"a#"),
        (b"#x", 1, b"#", b"x"),
        (b"#x", 5, b"#x", b"#x"),
        (b"##x###y", 1, b"##", b"y"),
        (b"##x###y", 2, b"##x", b"##y"),
        (b"##x###y", 5, b"##x####y", b"##x###y"),
        (b"a#[b]#[c]d", 1, b"a", b"#[b]#[c]d"),
        (b"a#[b]#[c]d", 2, b"a#[b]#[c]d", b"a#[b]#[c]d"),
        // Not UTF-8: a byte that is not a character is skipped, and a character that is cut
        // off is dropped.
        (b"\xc3(\xe6\xbc", 1, b"(", b"\xc3(\xe6\xbc"),
        (b"\xc3(\xe6\xbc", 5, b"(", b"\xc3(\xe6\xbc"),
        (b"ab\xc3", 1, b"a", b"b"),
        (b"ab\xc3", 2, b"ab", b"ab\xc3"),
        (b"\xff\xfeab", 1, b"a", b"b"),
        (b"\xff\xfeab", 2, b"ab", b"\xff\xfeab"),
    ];

    /// A character that has a byte that is not a continuation byte is no character. The trims go
    /// on at the byte after the lead byte, so they read the bytes after it again. The width goes
    /// on after the bytes that it read (as tmux 3.8 does).
    #[test]
    fn a_broken_character_is_skipped() {
        assert_eq!(left(b"a\xe6\xbcb", 5), b"ab");
        assert_eq!(left(b"a\xe6\xbc", 5), b"a");
        // The third byte is a letter: the trim reads it again, as a letter.
        assert_eq!(left(b"\xe6b#", 5), b"b#");
        assert_eq!(width(b"a\xe6\xbcb"), 1);
        assert_eq!(width(b"a\xe6\xbc"), 1);
        assert_eq!(width(b"\xe6b#"), 0);
        assert!(matches!(
            format_glyph_at(b"\xe6\xbc", 0, true),
            (FormatGlyph::Skipped, 1)
        ));
        assert!(matches!(
            format_glyph_at(b"\xe6\xbc", 0, false),
            (FormatGlyph::Skipped, 2)
        ));
        assert!(matches!(
            format_glyph_at(b"x\x01", 1, true),
            (FormatGlyph::Skipped, 2)
        ));
        assert!(matches!(
            format_glyph_at(b"x~", 1, true),
            (FormatGlyph::Ascii(b'~'), 2)
        ));
    }

    #[test]
    fn the_leading_hashes_of_a_text() {
        let hashes = |text: &[u8], i| {
            let h = format_hashes_at(text, i);
            (h.n, h.width, h.end)
        };
        assert_eq!(hashes(b"abc", 0), (0, 0, 0));
        assert_eq!(hashes(b"a#b", 1), (1, 1, 2));
        assert_eq!(hashes(b"###b", 0), (3, 2, 3));
        assert_eq!(hashes(b"##", 0), (2, 1, 2));
        // A style: an odd number of #s and then `[`: the last # is the start of the style.
        assert_eq!(hashes(b"#[x]", 0), (1, 0, 0));
        assert_eq!(hashes(b"###[x]", 0), (3, 1, 2));
        // An even number: all escaped, so it is no style, and the walk goes on at the `[`.
        assert_eq!(hashes(b"##[x]", 0), (2, 1, 2));
        assert_eq!(format_style_end(b"#[x]y", 0), Some(3));
        assert_eq!(format_style_end(b"#[x", 0), None);
        assert_eq!(format_style_end(b"#[", 0), None);
    }

    #[test]
    fn the_width_of_a_text_is_what_the_c_code_gave() {
        for &(text, want) in WIDTHS {
            assert_eq!(width(text), want, "{}", text.escape_ascii());
        }
    }

    #[test]
    fn a_text_is_trimmed_as_the_c_code_did() {
        for &(text, limit, want_left, want_right) in TRIMS {
            assert_eq!(
                left(text, limit),
                want_left,
                "left {} {limit}",
                text.escape_ascii()
            );
            assert_eq!(
                right(text, limit),
                want_right,
                "right {} {limit}",
                text.escape_ascii()
            );
        }
    }
}
