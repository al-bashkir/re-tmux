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

use crate::*;

/// The write context that `format_draw_to` draws to: it borrows a context that is started on the
/// screen of a window, a menu, a prompt, a status line and so on. The context can have a pane or a
/// callback: a write goes where it went before.
pub struct DrawCtx<'a, 'b> {
    ctx: &'a mut screen_write_ctx<'b>,
}

impl<'a, 'b> DrawCtx<'a, 'b> {
    /// Draw to a context.
    pub fn new(ctx: &'a mut screen_write_ctx<'b>) -> Self {
        Self { ctx }
    }

    /// The column and the line of the cursor of the screen.
    pub fn cursor(&self) -> (u32, u32) {
        let s = self.ctx.screen();
        (s.cx, s.cy)
    }

    /// The hyperlinks of the screen.
    pub fn hyperlinks(&self) -> Option<HyperlinksId> {
        self.ctx.screen().hyperlinks
    }

    /// Move the cursor (`screen_write_cursormove` with no origin mode).
    pub fn cursormove(&mut self, px: i32, py: i32) {
        self.ctx.cursormove(px, py, 0);
    }

    /// Copy `nx` by `ny` cells from `src` at (`px`, `py`) to the cursor. `src` is only read.
    pub fn fast_copy(&mut self, src: &screen, px: u32, py: u32, nx: u32, ny: u32) {
        self.ctx.fast_copy(src, px, py, nx, ny);
    }

    /// Write a cell at the cursor (`screen_write_cell`).
    pub fn cell(&mut self, gc: &grid_cell) {
        self.ctx.cell(gc);
    }

    /// Write the character `ch` with the cell `gc` (`screen_write_putc`).
    pub fn putc(&mut self, gc: &grid_cell, ch: u8) {
        self.ctx.putc(gc, ch);
    }

    /// Clear the screen with the background colour `bg` (`screen_write_clearscreen`).
    pub fn clearscreen(&mut self, bg: u32) {
        self.ctx.clearscreen(bg);
    }

    /// Draw a box of `nx` by `ny` cells at the cursor, with `gc` for its cells (`None` for the
    /// default cell) and a title in its top line (`screen_write_box`). The cursor stays where it
    /// was.
    pub fn box_(
        &mut self,
        nx: u32,
        ny: u32,
        lines: box_lines,
        gc: Option<&grid_cell>,
        title: Option<&[u8]>,
    ) {
        self.ctx.draw_box(nx, ny, lines, gc);
        if let Some(title) = title {
            self.box_title(nx, gc, title);
        }
    }

    /// Draw the title of a box of `nx` cells that `draw_box` drew at the cursor. It takes the
    /// title as bytes: the bytes of a title that are not UTF-8 are data. The cursor stays where
    /// it was.
    fn box_title(&mut self, nx: u32, gc: Option<&grid_cell>, title: &[u8]) {
        let mut gc = gc.copied().unwrap_or(GRID_DEFAULT_CELL);
        gc.attr &= !grid_attr::GRID_ATTR_CHARSET;
        gc.flags |= grid_flag::NOPALETTE;
        let (cx, cy) = self.cursor();
        self.cursormove(cx as i32 + 2, cy as i32);
        // The title has the width of the box less 4 (a border and a space on each side), and never
        // more than the box. C does this in `u_int`: for a box of less than 4 columns the width
        // wraps to 4294967295, the title is drawn past the box, and a title with a fill style
        // clears that many cells, so tmux 3.8 does not answer. Here the width stops at 0.
        format_draw_to(self, &gc, nx.saturating_sub(4), title, None, false);
        self.cursormove(cx as i32, cy as i32);
    }

    /// Draw a horizontal line of `nx` cells at the cursor (`screen_write_hline`).
    pub fn hline(
        &mut self,
        nx: u32,
        left: i32,
        right: i32,
        lines: box_lines,
        gc: Option<&grid_cell>,
    ) {
        self.ctx.hline(nx, left, right, lines, gc);
    }
}

/// Draw a format to a context: the text, with its styles, in `available` columns from the cursor.
/// The text ends at the first NUL, as a C string does. `ranges` gets the ranges of the styles.
pub fn format_draw(
    ctx: &mut screen_write_ctx<'_>,
    base: &grid_cell,
    available: u32,
    expanded: &[u8],
    ranges: Option<&mut Vec<style_range>>,
    default_colours: bool,
) {
    format_draw_to(
        &mut DrawCtx::new(ctx),
        base,
        available,
        expanded,
        ranges,
        default_colours,
    );
}

/// The screens that a format is drawn to, one for each part of it. The index of a part in the
/// array of screens is its number.
#[derive(Copy, Clone, Eq, PartialEq)]
#[repr(usize)]
enum Part {
    Left,
    Centre,
    Right,
    AbsoluteCentre,
    List,
    ListLeft,
    ListRight,
    After,
}
const PARTS: usize = Part::After as usize + 1;

static PART_NAMES: [&str; PARTS] = [
    "LEFT",
    "CENTRE",
    "RIGHT",
    "ABSOLUTE_CENTRE",
    "LIST",
    "LIST_LEFT",
    "LIST_RIGHT",
    "AFTER",
];

/// Format range: a range in the screen of one part, until the parts are drawn to the target.
struct FormatRange {
    part: Part,
    start: u32,
    end: u32,
    type_: style_range_type,
    argument: u32,
    string: [u8; 16],
}

/// Does this range match this style?
fn format_is_type(fr: &FormatRange, sy: &style) -> bool {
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
        style_range_type::STYLE_RANGE_USER => until_nul(&fr.string) == until_nul(&sy.range_string),
    }
}

/// Fix range positions.
fn format_update_ranges(
    frs: &mut Vec<FormatRange>,
    part: Part,
    offset: u32,
    start: u32,
    width: u32,
) {
    frs.retain_mut(|fr| {
        if fr.part != part {
            return true;
        }

        if fr.end <= start || fr.start >= start + width {
            return false;
        }

        if fr.start < start {
            fr.start = start;
        }
        if fr.end > start + width {
            fr.end = start + width;
        }
        if fr.start == fr.end {
            return false;
        }

        fr.start -= start;
        fr.end -= start;

        fr.start += offset;
        fr.end += offset;
        true
    });
}

/// The parts of a format and the target that they are drawn to.
struct FormatLayout<'a, 'b, 'c> {
    out: &'a mut DrawCtx<'b, 'c>,
    /// The cursor of the target when the draw began.
    ocx: u32,
    ocy: u32,
    available: u32,
    s: &'a mut [screen; PARTS],
    frs: &'a mut Vec<FormatRange>,
}

impl FormatLayout<'_, '_, '_> {
    /// The width of a part: the column of the cursor of its screen.
    fn width_of(&self, part: Part) -> u32 {
        self.s[part as usize].cx
    }

    /// Draw a part of the format.
    fn put(&mut self, part: Part, offset: u32, start: u32, width: u32) {
        // The offset is how far from the cursor on the target screen; start
        // and width how much to copy from the source screen.
        // C `u_int`: an offset near the end of the range wraps (a title of a 3 column box).
        self.out
            .cursormove(self.ocx.wrapping_add(offset) as c_int, self.ocy as c_int);
        self.out
            .fast_copy(&self.s[part as usize], start, 0, width, 1);
        format_update_ranges(self.frs, part, offset, start, width);
    }

    /// Draw list part of format.
    fn put_list(&mut self, mut offset: u32, mut width: u32, focus_start: i32, focus_end: i32) {
        let list_cx = self.width_of(Part::List);

        // If there is enough space for the list, draw it entirely.
        if width >= list_cx {
            self.put(Part::List, offset, 0, width);
            return;
        }

        // The list needs to be trimmed. Try to keep the focus visible.
        let focus_centre: u32 = (focus_start + (focus_end - focus_start) / 2) as u32;
        let mut start: u32 = focus_centre.saturating_sub(width / 2);
        if start + width > list_cx {
            start = list_cx - width;
        }

        // Draw <> markers at either side if needed.
        let left_cx = self.width_of(Part::ListLeft);
        if start != 0 && width > left_cx {
            self.out
                .cursormove((self.ocx + offset) as c_int, self.ocy as c_int);
            self.out
                .fast_copy(&self.s[Part::ListLeft as usize], 0, 0, left_cx, 1);
            offset += left_cx;
            start += left_cx;
            width -= left_cx;
        }
        let right_cx = self.width_of(Part::ListRight);
        if start + width < list_cx && width > right_cx {
            self.out.cursormove(
                (self.ocx + offset + width - right_cx) as c_int,
                self.ocy as c_int,
            );
            self.out
                .fast_copy(&self.s[Part::ListRight as usize], 0, 0, right_cx, 1);
            width -= right_cx;
        }

        // Draw the list screen itself.
        self.put(Part::List, offset, start, width);
    }

    /// Draw format with no list.
    fn none(&mut self) {
        let available = self.available;
        let mut width_left = self.width_of(Part::Left);
        let mut width_centre = self.width_of(Part::Centre);
        let mut width_right = self.width_of(Part::Right);
        let mut width_abs_centre = self.width_of(Part::AbsoluteCentre);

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
        self.put(Part::Left, 0, 0, width_left);

        // Write right at available - width_right.
        self.put(
            Part::Right,
            available - width_right,
            self.width_of(Part::Right) - width_right,
            width_right,
        );

        // Write centre halfway between
        //     width_left
        // and
        //     available - width_right.
        self.put(
            Part::Centre,
            width_left + ((available - width_right) - width_left) / 2 - width_centre / 2,
            self.width_of(Part::Centre) / 2 - width_centre / 2,
            width_centre,
        );

        // Write abs_centre in the perfect centre of all horizontal space.
        if width_abs_centre > available {
            width_abs_centre = available;
        }
        self.put(
            Part::AbsoluteCentre,
            (available - width_abs_centre) / 2,
            0,
            width_abs_centre,
        );
    }

    /// Copy the part after the list to the end of another part, for a format with no list left.
    fn append_after(&mut self, to: Part, width: u32, width_after: u32) {
        // The empty list has no ranges any more; those of the two parts move with their cells.
        format_update_ranges(self.frs, Part::List, 0, 0, 0);
        format_update_ranges(self.frs, to, 0, 0, width);
        format_update_ranges(self.frs, Part::After, width, 0, width_after);
        for fr in self.frs.iter_mut().filter(|fr| fr.part == Part::After) {
            fr.part = to;
        }

        // `to` and `after` are two screens of the format, and no one else uses them now.
        let [to, after] = self
            .s
            .get_disjoint_mut([to as usize, Part::After as usize])
            .expect("two different parts");
        let mut writer = ScreenWriter::start(to);
        writer.cursormove(width as i32, 0);
        writer.fast_copy(after, 0, 0, width_after, 1);
        writer.cursormove((width + width_after) as i32, 0);
    }

    /// Draw format with list on the left.
    fn left(&mut self, mut focus_start: i32, mut focus_end: i32) {
        let available = self.available;
        let mut width_left = self.width_of(Part::Left);
        let mut width_centre = self.width_of(Part::Centre);
        let mut width_right = self.width_of(Part::Right);
        let mut width_abs_centre = self.width_of(Part::AbsoluteCentre);
        let mut width_list = self.width_of(Part::List);
        let mut width_after = self.width_of(Part::After);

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
            self.append_after(Part::Left, width_left, width_after);
            self.none();
            return;
        }

        // Write left at 0.
        self.put(Part::Left, 0, 0, width_left);

        // Write right at available - width_right.
        self.put(
            Part::Right,
            available - width_right,
            self.width_of(Part::Right) - width_right,
            width_right,
        );

        // Write after at width_left + width_list.
        self.put(Part::After, width_left + width_list, 0, width_after);

        // Write centre halfway between
        //     width_left + width_list + width_after
        // and
        //     available - width_right.
        self.put(
            Part::Centre,
            (width_left + width_list + width_after)
                + ((available - width_right) - (width_left + width_list + width_after)) / 2
                - width_centre / 2,
            self.width_of(Part::Centre) / 2 - width_centre / 2,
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
        self.put_list(width_left, width_list, focus_start, focus_end);

        // Write abs_centre in the perfect centre of all horizontal space.
        if width_abs_centre > available {
            width_abs_centre = available;
        }
        self.put(
            Part::AbsoluteCentre,
            (available - width_abs_centre) / 2,
            0,
            width_abs_centre,
        );
    }

    /// Draw format with list in the centre.
    fn centre(&mut self, mut focus_start: i32, mut focus_end: i32) {
        let available = self.available;
        let mut width_left = self.width_of(Part::Left);
        let mut width_centre = self.width_of(Part::Centre);
        let mut width_right = self.width_of(Part::Right);
        let mut width_list = self.width_of(Part::List);
        let mut width_after = self.width_of(Part::After);
        let mut width_abs_centre = self.width_of(Part::AbsoluteCentre);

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
            self.append_after(Part::Centre, width_centre, width_after);
            self.none();
            return;
        }

        // Write left at 0.
        self.put(Part::Left, 0, 0, width_left);

        // Write right at available - width_right.
        self.put(
            Part::Right,
            available - width_right,
            self.width_of(Part::Right) - width_right,
            width_right,
        );

        // All three centre sections are offset from the middle of the
        // available space.
        let middle = width_left + ((available - width_right) - width_left) / 2;

        // Write centre at
        //     middle - width_list / 2 - width_centre.
        self.put(
            Part::Centre,
            middle - width_list / 2 - width_centre,
            0,
            width_centre,
        );

        // Write after at
        //     middle - width_list / 2 + width_list
        self.put(
            Part::After,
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
            focus_start = self.width_of(Part::List) as i32 / 2;
            focus_end = self.width_of(Part::List) as i32 / 2;
        }
        self.put_list(middle - width_list / 2, width_list, focus_start, focus_end);

        // Write abs_centre in the perfect centre of all horizontal space.
        if width_abs_centre > available {
            width_abs_centre = available;
        }
        self.put(
            Part::AbsoluteCentre,
            (available - width_abs_centre) / 2,
            0,
            width_abs_centre,
        );
    }

    /// Draw format with list on the right.
    fn right(&mut self, mut focus_start: i32, mut focus_end: i32) {
        let available = self.available;
        let mut width_left = self.width_of(Part::Left);
        let mut width_centre = self.width_of(Part::Centre);
        let mut width_right = self.width_of(Part::Right);
        let mut width_list = self.width_of(Part::List);
        let mut width_after = self.width_of(Part::After);
        let mut width_abs_centre = self.width_of(Part::AbsoluteCentre);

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
            self.append_after(Part::Right, width_right, width_after);
            self.none();
            return;
        }

        // Write left at 0.
        self.put(Part::Left, 0, 0, width_left);

        // Write after at available - width_after.
        self.put(
            Part::After,
            available - width_after,
            self.width_of(Part::After) - width_after,
            width_after,
        );

        // Write right at
        //     available - width_right - width_list - width_after.
        self.put(
            Part::Right,
            available - width_right - width_list - width_after,
            0,
            width_right,
        );

        // Write centre halfway between
        //     width_left
        // and
        //     available - width_right - width_list - width_after.
        self.put(
            Part::Centre,
            width_left + ((available - width_right - width_list - width_after) - width_left) / 2
                - width_centre / 2,
            self.width_of(Part::Centre) / 2 - width_centre / 2,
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
        self.put_list(
            available - width_list - width_after,
            width_list,
            focus_start,
            focus_end,
        );

        // Write abs_centre in the perfect centre of all horizontal space.
        if width_abs_centre > available {
            width_abs_centre = available;
        }
        self.put(
            Part::AbsoluteCentre,
            (available - width_abs_centre) / 2,
            0,
            width_abs_centre,
        );
    }

    /// Draw format with the list in the absolute centre.
    fn absolute_centre(&mut self, mut focus_start: i32, mut focus_end: i32) {
        let available = self.available;
        let mut width_left = self.width_of(Part::Left);
        let mut width_centre = self.width_of(Part::Centre);
        let mut width_right = self.width_of(Part::Right);
        let mut width_abs_centre = self.width_of(Part::AbsoluteCentre);
        let mut width_list = self.width_of(Part::List);
        let mut width_after = self.width_of(Part::After);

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
        self.put(Part::Left, 0, 0, width_left);

        // Write right at available - width_right.
        self.put(
            Part::Right,
            available - width_right,
            self.width_of(Part::Right) - width_right,
            width_right,
        );

        // Keep writing centre at the relative centre. Only the list is written
        // in the absolute centre of the horizontal space.
        let middle = width_left + ((available - width_right) - width_left) / 2;

        // Write centre at
        //     middle - width_centre.
        self.put(Part::Centre, middle - width_centre, 0, width_centre);

        // If there is no focus given, keep the centre in focus.
        if focus_start == -1 || focus_end == -1 {
            focus_start = self.width_of(Part::List) as i32 / 2;
            focus_end = self.width_of(Part::List) as i32 / 2;
        }

        // We centre abs_centre and the list together, so their shared centre is
        // in the perfect centre of horizontal space.
        let mut abs_centre_offset = (available - width_list - width_abs_centre) / 2;

        // Write abs_centre before the list.
        self.put(Part::AbsoluteCentre, abs_centre_offset, 0, width_abs_centre);
        abs_centre_offset += width_abs_centre;

        // Draw the list in the absolute centre
        self.put_list(abs_centre_offset, width_list, focus_start, focus_end);
        abs_centre_offset += width_list;

        // Write after at the end of the centre
        self.put(Part::After, abs_centre_offset, 0, width_after);
    }
}

/// Draw multiple characters.
fn format_draw_many(w: &mut ScreenWriter, sy: &mut style, ch: u8, n: u32) {
    utf8_set(&mut sy.gc.data, ch);
    for _ in 0..n {
        w.cell(&sy.gc);
    }
}

/// The style at a point in a format.
#[derive(Copy, Clone)]
struct FormatStyle {
    sy: style,
    cur_def: grid_cell,
    base_def: grid_cell,
    fill: i32,
}

impl FormatStyle {
    /// The style at the start of a format.
    fn new(base: &grid_cell) -> Self {
        let mut sy = style::ZERO;
        style_set(&mut sy, base);
        Self {
            sy,
            cur_def: *base,
            base_def: *base,
            fill: -1,
        }
    }
}

/// Update the defaults if a style pushed, popped or set them. `previous` is the cell in use
/// before the style.
fn format_update_defaults(
    sy: &mut style,
    previous: &grid_cell,
    cur_def: &mut grid_cell,
    base_def: &mut grid_cell,
) {
    match sy.default_type {
        style_default_type::STYLE_DEFAULT_BASE => return,
        style_default_type::STYLE_DEFAULT_PUSH => *cur_def = *previous,
        style_default_type::STYLE_DEFAULT_POP => *cur_def = *base_def,
        style_default_type::STYLE_DEFAULT_SET => {
            *base_def = *previous;
            *cur_def = *previous;
        }
    }
    sy.default_type = style_default_type::STYLE_DEFAULT_BASE;
}

/// The hyperlink of a style in the set of a screen, 0 for none. The URI doubles as the internal
/// ID so repeated links share one entry and the ID stays stable across redraws.
fn format_put_link(sy: &style, hyperlinks: Option<HyperlinksId>) -> u32 {
    match (style_link(sy), hyperlinks) {
        (Some(link), Some(hl)) => {
            hyperlinks_put(hl, link.uri.to_bytes(), Some(link.uri.to_bytes()))
        }
        _ => 0,
    }
}

impl FormatRange {
    /// A range that starts at column `start` of a part, for the range of a style.
    fn new(part: Part, start: u32, sy: &style) -> Self {
        // The string of the range is a C string of 15 bytes at most, and the rest is zero.
        let mut string = [0u8; 16];
        let text = until_nul(&sy.range_string);
        let text = &text[..text.len().min(15)];
        string[..text.len()].copy_from_slice(text);
        Self {
            part,
            start,
            end: 0,
            type_: sy.range_type,
            argument: sy.range_argument,
            string,
        }
    }
}

/// Draw a format to a screen: the text, with its styles, in `available` columns from the cursor of
/// `out`. `ranges` gets the ranges of the styles, in the order of the text. The text ends at the
/// first NUL, as a C string does.
pub fn format_draw_to(
    out: &mut DrawCtx<'_, '_>,
    base: &grid_cell,
    available: u32,
    expanded: &[u8],
    ranges: Option<&mut Vec<style_range>>,
    default_colours: bool,
) {
    let start = FormatStyle::new(base);
    format_draw_from(
        out,
        &start,
        available,
        expanded,
        ranges,
        default_colours,
        false,
    );
}

/// `format_draw_to` with the style that the text starts with. With `no_list` the list styles
/// are not used: a row of a format over several rows.
fn format_draw_from(
    out: &mut DrawCtx<'_, '_>,
    start: &FormatStyle,
    available: u32,
    expanded: &[u8],
    mut ranges: Option<&mut Vec<style_range>>,
    default_colours: bool,
    no_list: bool,
) {
    let text = format_cut_nul(expanded);
    // The byte at a position, and a NUL after the end, as the end of a C string.
    let at = |i: usize| text.get(i).copied().unwrap_or(0);
    let size = text.len() as u32;
    let func = "format_draw";
    {
        let (ocx, ocy) = out.cursor();
        let mut s: [screen; PARTS] = std::array::from_fn(|_| screen_new(size, 1, 0));
        let mut width: [u32; PARTS] = [0; PARTS];

        let mut map: [Part; 5] = [
            Part::Left,
            Part::Left,
            Part::Centre,
            Part::Right,
            Part::AbsoluteCentre,
        ];

        let mut focus_start: i32 = -1;
        let mut focus_end: i32 = -1;
        let mut list_state: i32 = -1;
        let mut list_align = style_align::STYLE_ALIGN_DEFAULT;

        let mut gc: grid_cell;
        let FormatStyle {
            mut sy,
            mut cur_def,
            mut base_def,
            mut fill,
        } = *start;
        let mut saved_sy: style = style::ZERO;

        let mut fr: Option<FormatRange> = None;
        let mut frs: Vec<FormatRange> = Vec::new();

        // The starting style is treated like a parsed style: the flags apply and it gives the
        // alignment, the hyperlink and the range. It is only different from the base for a row
        // of a format over several rows.
        if default_colours {
            sy.gc.bg = base_def.bg;
            sy.gc.fg = base_def.fg;
        }
        if no_list {
            sy.list = style_list::STYLE_LIST_OFF;
        }
        let mut current = map[sy.align as usize];
        let mut last = current;
        sy.gc.link = format_put_link(&sy, out.hyperlinks());
        // log_debug("%s: %s", __func__, expanded);

        // We build three screens for left, right, centre alignment, one for
        // the list, one for anything after the list and two for the list left
        // and right markers.
        'out: {
            // The writers have no pane and no callback: they write to these screens only, and
            // they keep them borrowed until the stop below (or the end of this block).
            let mut w: [ScreenWriter; PARTS] = s.each_mut().map(ScreenWriter::start);
            for wi in &mut w {
                wi.clearendofline(cur_def.bg as u32);
            }
            if ranges.is_some() && sy.range_type != style_range_type::STYLE_RANGE_NONE {
                fr = Some(FormatRange::new(
                    current,
                    w[current as usize].screen().cx,
                    &sy,
                ));
            }

            // Walk the string and add to the corresponding screens,
            // parsing styles as we go.
            let mut i: usize = 0;
            while i < text.len() {
                // Handle sequences of #.
                if at(i) == b'#' && at(i + 1) != b'[' && at(i + 1) != b'\0' {
                    let mut n: u32 = 1;
                    while at(i + n as usize) == b'#' {
                        n += 1;
                    }
                    let even = n.is_multiple_of(2);
                    if at(i + n as usize) != b'[' {
                        i += n as usize;
                        n = n.div_ceil(2);
                        width[current as usize] += n;
                        format_draw_many(&mut w[current as usize], &mut sy, b'#', n);
                        continue;
                    }
                    i += if even { n as usize + 1 } else { n as usize - 1 };
                    if sy.ignore != 0 {
                        continue;
                    }
                    format_draw_many(&mut w[current as usize], &mut sy, b'#', n / 2);
                    width[current as usize] += n / 2;
                    if even {
                        utf8_set(&mut sy.gc.data, b'[');
                        w[current as usize].cell(&sy.gc);
                        width[current as usize] += 1;
                    }
                    continue;
                }

                // Is this not a style?
                if at(i) != b'#' || at(i + 1) != b'[' || sy.ignore != 0 {
                    // See if this is a UTF-8 character.
                    let mut more = utf8_open(&mut sy.gc.data, at(i));
                    if more == utf8_state::UTF8_MORE {
                        while ({
                            i += 1;
                            at(i) != b'\0'
                        }) && more == utf8_state::UTF8_MORE
                        {
                            more = utf8_append(&mut sy.gc.data, at(i));
                        }
                        if more != utf8_state::UTF8_DONE {
                            i = i.wrapping_sub(sy.gc.data.have as usize);
                        }
                    }

                    // Not a UTF-8 character - ASCII or not valid.
                    if more == utf8_state::UTF8_DONE {
                        i += utf8_join_cluster(&mut sy.gc.data, text.get(i..).unwrap_or_default());
                    } else {
                        if at(i) < 0x20 || at(i) > 0x7e {
                            // Ignore nonprintable characters.
                            i += 1;
                            continue;
                        }
                        utf8_set(&mut sy.gc.data, at(i));
                        i += 1;
                    }

                    // Draw the cell to the current screen.
                    w[current as usize].cell(&sy.gc);
                    width[current as usize] += sy.gc.data.width as u32;
                    continue;
                }

                // This is a style. Work out where the end is and parse it.
                let Some(end) = format_style_end(text, i) else {
                    // log_debug("%s: no terminating ] at '%s'", __func__, cp + 2);
                    frs.clear();
                    break 'out;
                };
                let tmp = &text[i + 2..end];
                style_copy(&mut saved_sy, &sy);
                if style_parse(&mut sy, &cur_def, tmp).is_err() {
                    log_debug!("{}: invalid style '{}'", func, _b(tmp));
                    i = end + 1;
                    continue;
                }
                // The string of the style is made only for the log.
                if log_get_level() != 0 {
                    log_debug!(
                        "{}: style '{}' -> '{}'",
                        func,
                        _b(tmp),
                        _b(&style_tostring(&sy))
                    );
                }
                if default_colours {
                    sy.gc.bg = base_def.bg;
                    sy.gc.fg = base_def.fg;
                }
                if no_list {
                    sy.list = style_list::STYLE_LIST_OFF;
                }

                // Resolve any hyperlink and store it in the cell.
                sy.gc.link = format_put_link(&sy, out.hyperlinks());

                // If this style has a fill colour, store it for later.
                if sy.fill != 8 {
                    fill = sy.fill;
                }

                // If this style pushed or popped the default, update it.
                format_update_defaults(&mut sy, &saved_sy.gc, &mut cur_def, &mut base_def);

                // Check the list state.
                // A C break in the switch leaves the switch only: the code after it runs.
                'list: {
                    match sy.list {
                        style_list::STYLE_LIST_ON => {
                            // Entering the list, exiting a marker, or exiting the
                            // focus.
                            if list_state != 0 {
                                fr = None; // abort any region
                                list_state = 0;
                                list_align = sy.align;
                            }

                            // End the focus if started.
                            if focus_start != -1 && focus_end == -1 {
                                focus_end = w[Part::List as usize].screen().cx as i32;
                            }

                            current = Part::List;
                        }
                        style_list::STYLE_LIST_FOCUS => {
                            // Entering the focus.
                            if list_state != 0 {
                                break 'list;
                            } // not inside the list
                            if focus_start == -1 {
                                focus_start = w[Part::List as usize].screen().cx as i32;
                            } /* focus already started */
                        }
                        style_list::STYLE_LIST_OFF => {
                            // Exiting or outside the list.
                            if list_state == 0 {
                                fr = None; // abort any region
                                if focus_start != -1 && focus_end == -1 {
                                    focus_end = w[Part::List as usize].screen().cx as i32;
                                }

                                map[list_align as usize] = Part::After;
                                if list_align == style_align::STYLE_ALIGN_LEFT {
                                    map[style_align::STYLE_ALIGN_DEFAULT as usize] = Part::After;
                                }
                                list_state = 1;
                            }
                            current = map[sy.align as usize];
                        }
                        style_list::STYLE_LIST_LEFT_MARKER => {
                            // Entering left marker.
                            if list_state != 0 {
                                break 'list;
                            } // not inside the list
                            if w[Part::ListLeft as usize].screen().cx != 0 {
                                break 'list;
                            } // already have marker
                            fr = None; // abort any region
                            if focus_start != -1 && focus_end == -1 {
                                focus_start = -1;
                                focus_end = -1;
                            }
                            current = Part::ListLeft;
                        }
                        style_list::STYLE_LIST_RIGHT_MARKER => {
                            // note conditions are flipped from original c source because of break

                            if list_state == 0 && w[Part::ListRight as usize].screen().cx == 0 {
                                fr = None; // abort any region
                                if focus_start != -1 && focus_end == -1 {
                                    focus_start = -1;
                                    focus_end = -1;
                                }
                                current = Part::ListRight;
                            }
                        }
                    }
                }

                if current != last {
                    log_debug!(
                        "{}: change {} -> {}",
                        func,
                        PART_NAMES[last as usize],
                        PART_NAMES[current as usize]
                    );
                    last = current;
                }

                // Check if the range style has changed and if so end the
                // current range and start a new one if needed.
                if ranges.is_some() {
                    if let Some(mut done) = fr.take_if(|fr| !format_is_type(fr, &sy)) {
                        let cx = w[current as usize].screen().cx;
                        if cx != done.start {
                            done.end = cx;
                            frs.push(done);
                        }
                    }
                    if fr.is_none() && sy.range_type != style_range_type::STYLE_RANGE_NONE {
                        let cx = w[current as usize].screen().cx;
                        fr = Some(FormatRange::new(current, cx, &sy));
                    }
                }

                i = end + 1;
            }

            // The stop of each writer is its drop.
            for (i, wi) in w.into_iter().enumerate() {
                drop(wi);
                log_debug!("{}: width {} is {}", func, PART_NAMES[i], width[i]);
            }
            if focus_start != -1 && focus_end != -1 {
                log_debug!("{}: focus {}-{}", func, focus_start, focus_end);
            }
            for fr in &frs {
                log_debug!(
                    "{}: range {}|{} is {} {}-{}",
                    func,
                    fr.type_ as u32,
                    fr.argument,
                    PART_NAMES[fr.part as usize],
                    fr.start,
                    fr.end
                );
            }

            // Clear the available area.
            if fill != -1 {
                gc = GRID_DEFAULT_CELL;
                gc.bg = fill;
                for _ in 0..available {
                    out.putc(&gc, b' ');
                }
            }

            // Draw the screens. How they are arranged depends on where the list appears.
            let mut layout = FormatLayout {
                out: &mut *out,
                ocx,
                ocy,
                available,
                s: &mut s,
                frs: &mut frs,
            };
            match list_align {
                // No list, or a list with no alignment, which is part of the left.
                style_align::STYLE_ALIGN_DEFAULT => {
                    if layout.width_of(Part::List) != 0 || layout.width_of(Part::After) != 0 {
                        layout.left(focus_start, focus_end);
                    } else {
                        layout.none();
                    }
                }
                // List is part of the left.
                style_align::STYLE_ALIGN_LEFT => layout.left(focus_start, focus_end),
                // List is part of the centre.
                style_align::STYLE_ALIGN_CENTRE => layout.centre(focus_start, focus_end),
                // List is part of the right.
                style_align::STYLE_ALIGN_RIGHT => layout.right(focus_start, focus_end),
                // List is in the centre of the entire horizontal space.
                style_align::STYLE_ALIGN_ABSOLUTE_CENTRE => {
                    layout.absolute_centre(focus_start, focus_end);
                }
            }

            // Create ranges to return.
            for fr in frs.drain(..) {
                let sr = style_range {
                    type_: fr.type_,
                    argument: fr.argument,
                    string: fr.string,
                    start: fr.start,
                    end: fr.end,
                };
                if let Some(ranges) = ranges.as_deref_mut() {
                    ranges.push(sr);
                }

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
            }
        } // out:

        // Free the screens.
        for s_i in &mut s {
            screen_free(s_i);
        }

        // Restore the original cursor position.
        out.cursormove(ocx as i32, ocy as i32);
    }
}

/// A row of a format over several rows.
#[derive(Clone)]
struct FormatLine {
    chunk: Vec<u8>,
    /// The style at the start of the row.
    fs: FormatStyle,
    in_list: bool,
    has_focus: bool,
    marker: Option<FormatMarker>,
}

#[derive(Copy, Clone, Eq, PartialEq)]
enum FormatMarker {
    Up,
    Down,
}

impl FormatLine {
    fn new(fs: &FormatStyle) -> Self {
        Self {
            chunk: Vec::new(),
            fs: *fs,
            in_list: false,
            has_focus: false,
            marker: None,
        }
    }

    /// A row is classified by the list state that its text was drawn under.
    fn text(&mut self, list: style_list) {
        match list {
            style_list::STYLE_LIST_ON => self.in_list = true,
            style_list::STYLE_LIST_FOCUS => {
                self.in_list = true;
                self.has_focus = true;
            }
            style_list::STYLE_LIST_LEFT_MARKER => {
                self.marker.get_or_insert(FormatMarker::Up);
            }
            style_list::STYLE_LIST_RIGHT_MARKER => {
                self.marker.get_or_insert(FormatMarker::Down);
            }
            style_list::STYLE_LIST_OFF => (),
        }
    }
}

/// End the current row with `chunk` and carry the style over to the start of the next one. A
/// marker is one row, so the marker state does not carry.
fn format_draw_lines_break(
    lines: &mut Vec<FormatLine>,
    current: &mut FormatLine,
    fs: &mut FormatStyle,
    nomarker: style_list,
    chunk: &[u8],
) {
    let mut chunk = chunk.to_vec();
    // Close an open range at the break; the carried style opens it again.
    if fs.sy.range_type != style_range_type::STYLE_RANGE_NONE {
        chunk.extend_from_slice(b"#[norange]");
    }
    if matches!(
        fs.sy.list,
        style_list::STYLE_LIST_LEFT_MARKER | style_list::STYLE_LIST_RIGHT_MARKER
    ) {
        fs.sy.list = nomarker;
    }
    let mut line = std::mem::replace(current, FormatLine::new(fs));
    line.chunk = chunk;
    lines.push(line);
}

/// Split a text into rows at `nl` styles and newlines, walking it and parsing the styles as
/// `format_draw` does.
fn format_draw_lines_split(text: &[u8], base: &grid_cell) -> Vec<FormatLine> {
    let at = |i: usize| text.get(i).copied().unwrap_or(0);
    let mut fs = FormatStyle::new(base);
    let mut current = FormatLine::new(&fs);
    let mut lines = Vec::new();
    let mut nomarker = style_list::STYLE_LIST_OFF;
    let mut saved_sy = style::ZERO;
    let mut start = 0;
    let mut i = 0;

    while i < text.len() {
        // Handle sequences of # in the same way as format_draw.
        if at(i) == b'#' && at(i + 1) != b'[' && at(i + 1) != b'\0' {
            current.text(fs.sy.list);
            let n = text[i..].iter().take_while(|&&b| b == b'#').count();
            i += if at(i + n) != b'[' {
                n
            } else if n.is_multiple_of(2) {
                n + 1
            } else {
                n - 1
            };
            continue;
        }

        // Is this not a style?
        if at(i) != b'#' || at(i + 1) != b'[' || fs.sy.ignore != 0 {
            if at(i) == b'\n' {
                format_draw_lines_break(
                    &mut lines,
                    &mut current,
                    &mut fs,
                    nomarker,
                    &text[start..i],
                );
                start = i + 1;
            } else {
                current.text(fs.sy.list);
            }
            i += 1;
            continue;
        }

        // This is a style. Work out where the end is and parse it.
        let Some(end) = format_style_end(text, i) else {
            break;
        };
        style_copy(&mut saved_sy, &fs.sy);
        if style_parse(&mut fs.sy, &fs.cur_def, &text[i + 2..end]).is_err() {
            i = end + 1;
            continue;
        }

        // If this style has a fill colour, store it for later.
        if fs.sy.fill != 8 {
            fs.fill = fs.sy.fill;
        }
        format_update_defaults(&mut fs.sy, &saved_sy.gc, &mut fs.cur_def, &mut fs.base_def);

        // Track the last list state that was not a marker.
        if !matches!(
            fs.sy.list,
            style_list::STYLE_LIST_LEFT_MARKER | style_list::STYLE_LIST_RIGHT_MARKER
        ) {
            nomarker = fs.sy.list;
        }

        // End the row after the style if it has a line break, so that the rest of the style
        // (such as norange) applies to the row.
        i = end + 1;
        if fs.sy.nl {
            fs.sy.nl = false;
            format_draw_lines_break(&mut lines, &mut current, &mut fs, nomarker, &text[start..i]);
            start = i;
        }
    }
    if i != start || lines.is_empty() {
        current.chunk = text.get(start..i).unwrap_or_default().to_vec();
        lines.push(current);
    }
    lines
}

/// Draw a text over several rows, from the cursor's row, in `width` columns from column `ox` and
/// at most `height` rows. `rows` gets the ranges of each drawn row.
pub(crate) fn format_draw_lines(
    out: &mut DrawCtx<'_, '_>,
    base: &grid_cell,
    ox: u32,
    width: u32,
    height: u32,
    expanded: &[u8],
    rows: &mut Vec<style_ranges>,
) {
    rows.clear();
    if height == 0 {
        return;
    }
    let lines = format_draw_lines_split(format_cut_nul(expanded), base);
    let ocy = out.cursor().1;

    // The list section and the marker rows.
    let marker = |m| lines.iter().position(|l| l.marker == Some(m));
    let (up, down) = (marker(FormatMarker::Up), marker(FormatMarker::Down));
    let in_list = |l: &FormatLine| l.marker.is_none() && l.in_list;
    let first_list = lines.iter().position(in_list);
    let last_list = lines.iter().rposition(in_list);

    // The rows above, inside and below the list.
    let (mut top, mut list, mut bottom) = (Vec::new(), Vec::new(), Vec::new());
    for (i, line) in lines.iter().enumerate() {
        if line.marker.is_some() {
            continue;
        }
        if first_list.is_none_or(|first| i < first) {
            top.push(i);
        } else if last_list.is_some_and(|last| i <= last) {
            list.push(i);
        } else {
            bottom.push(i);
        }
    }

    // Trim the list first, then the bottom, then the top.
    let height = height as usize;
    let vis_top = top.len().min(height);
    let vis_bottom = bottom.len().min(height - vis_top);
    let vis_list = list.len().min(height - vis_top - vis_bottom);

    // Scroll the list to keep the focus row visible.
    let f = list.iter().position(|&i| lines[i].has_focus).unwrap_or(0);
    let mut lstart = if vis_list == 0 || f < vis_list / 2 {
        0
    } else {
        f - vis_list / 2
    };
    lstart = lstart.min(list.len() - vis_list);

    // Markers replace the first and last list rows but never the focus.
    let shown_list = (0..vis_list).map(|i| {
        let n = lstart + i;
        if n != f {
            if i == 0
                && lstart > 0
                && let Some(up) = up
            {
                return up;
            }
            if i + 1 == vis_list
                && lstart + vis_list < list.len()
                && let Some(down) = down
            {
                return down;
            }
        }
        list[n]
    });
    let shown = top[..vis_top]
        .iter()
        .copied()
        .chain(shown_list)
        .chain(bottom[..vis_bottom].iter().copied());

    for (y, line) in shown.map(|i| &lines[i]).enumerate() {
        out.cursormove(ox as i32, ocy as i32 + y as i32);
        let mut ranges = Vec::new();
        // The list styles have already been used to choose the rows.
        format_draw_from(
            out,
            &line.fs,
            width,
            &line.chunk,
            Some(&mut ranges),
            false,
            true,
        );
        let mut row = None;
        style_ranges_set(&mut row, ranges);
        rows.push(row);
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
    Ascii,
    /// A character of UTF-8.
    Utf8(utf8_data),
    /// A byte that starts no character (or a control byte): no width, and it is not copied.
    Skipped,
}

impl FormatGlyph {
    fn width(&self) -> u32 {
        match self {
            Self::Ascii => 1,
            Self::Utf8(ud) => u32::from(ud.width),
            Self::Skipped => 0,
        }
    }
}

/// Apply the style `text` (the bytes between `#[` and `]`) to `sy`. True if it moves drawing to a
/// different list, marker or alignment. Only clusters need it.
fn format_apply_style(sy: &mut style, text: &[u8]) -> bool {
    if utf8_get_cluster_width() == unicode_cluster_width::UNICODE_CLUSTER_SEPARATE {
        return false;
    }
    let mut nsy = *sy;
    nsy.nl = false;
    if style_parse(&mut nsy, &GRID_DEFAULT_CELL, text).is_err() {
        return false;
    }

    // Outside the list, ignore focus and markers.
    if !nsy.nl && sy.list == style_list::STYLE_LIST_OFF && nsy.list != style_list::STYLE_LIST_ON {
        nsy.list = style_list::STYLE_LIST_OFF;
    }

    // The focus is part of the list.
    let part = |list| {
        if list == style_list::STYLE_LIST_FOCUS {
            style_list::STYLE_LIST_ON
        } else {
            list
        }
    };
    // No alignment is the same as left.
    let align = |align| {
        if align == style_align::STYLE_ALIGN_DEFAULT {
            style_align::STYLE_ALIGN_LEFT
        } else {
            align
        }
    };
    let (before, after) = (part(sy.list), part(nsy.list));
    let changed = nsy.nl
        || before != after
        || (after == style_list::STYLE_LIST_OFF && align(sy.align) != align(nsy.align));
    *sy = nsy;
    changed
}

/// Join the characters that follow `ud` (which ends at `text[i]`) to its cell, also across styles
/// that keep drawing in the same place. Gives the position after the cluster.
fn format_join_cluster(ud: &mut utf8_data, text: &[u8], i: usize, sy: &mut style) -> usize {
    let rest = |i: usize| text.get(i..).unwrap_or_default();
    if !utf8_starts_cluster(ud) {
        return i;
    }
    let mut i = i + utf8_join_cluster(ud, rest(i));
    while rest(i).starts_with(b"#[") {
        let mut tmp = *sy;
        let mut next = i;
        while rest(next).starts_with(b"#[") {
            let Some(end) = format_style_end(text, next) else {
                return i;
            };
            if format_apply_style(&mut tmp, &text[next + 2..end]) {
                return i;
            }
            next = end + 1;
        }
        let used = utf8_join_cluster(ud, rest(next));
        if used == 0 {
            return i;
        }
        *sy = tmp;
        i = next + used;
    }
    i
}

/// Copy the styles of a cluster that a trim drops.
fn format_copy_style(out: &mut Vec<u8>, span: &[u8]) {
    let mut i = 0;
    while i < span.len() {
        if span[i..].starts_with(b"#[")
            && let Some(end) = format_style_end(span, i)
        {
            out.extend_from_slice(&span[i..=end]);
            i = end;
        }
        i += 1;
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
        return (FormatGlyph::Ascii, i + 1);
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
    let mut sy = style::ZERO;
    style_set(&mut sy, &GRID_DEFAULT_CELL);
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
                format_apply_style(&mut sy, text.get(i + 2..end).unwrap_or_default());
                i = end + 1;
            }
        } else {
            let (mut glyph, mut next) = format_glyph_at(text, i, false);
            if let FormatGlyph::Utf8(ud) = &mut glyph {
                next = format_join_cluster(ud, text, next, &mut sy);
            }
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
    let mut sy = style::ZERO;
    style_set(&mut sy, &GRID_DEFAULT_CELL);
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
                format_apply_style(&mut sy, text.get(i + 2..end).unwrap_or_default());
                out.extend_from_slice(&text[i..=end]);
                i = end + 1;
            }
        } else {
            let (mut glyph, mut next) = format_glyph_at(text, i, true);
            if let FormatGlyph::Utf8(ud) = &mut glyph {
                next = format_join_cluster(ud, text, next, &mut sy);
            }
            if !matches!(glyph, FormatGlyph::Skipped) {
                if width + glyph.width() <= limit {
                    out.extend_from_slice(&text[i..next]);
                } else {
                    format_copy_style(&mut out, &text[i..next]);
                }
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
    let total_width: u32 = format_width(text);
    if total_width <= limit {
        return text.to_vec();
    }
    let skip: u32 = total_width - limit;
    let mut sy = style::ZERO;
    style_set(&mut sy, &GRID_DEFAULT_CELL);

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
                format_apply_style(&mut sy, text.get(i + 2..end).unwrap_or_default());
                out.extend_from_slice(&text[i..=end]);
                i = end + 1;
            }
        } else {
            let (mut glyph, mut next) = format_glyph_at(text, i, true);
            if let FormatGlyph::Utf8(ud) = &mut glyph {
                next = format_join_cluster(ud, text, next, &mut sy);
            }
            if !matches!(glyph, FormatGlyph::Skipped) {
                if width >= skip {
                    out.extend_from_slice(&text[i..next]);
                } else {
                    format_copy_style(&mut out, &text[i..next]);
                }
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

    fn width(text: &[u8]) -> u32 {
        format_width(text)
    }
    fn left(text: &[u8], limit: u32) -> Vec<u8> {
        format_trim_left(text, limit)
    }
    fn right(text: &[u8], limit: u32) -> Vec<u8> {
        format_trim_right(text, limit)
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
        assert_eq!(format_cut_nul(b"ab\0cd"), b"ab");
        assert_eq!(format_cut_nul(b""), b"");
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
            (FormatGlyph::Ascii, 2)
        ));
    }

    /// `nl` ends a row, so it ends a cluster; it counts only in the style that has it.
    #[test]
    fn a_style_with_nl_is_a_change() {
        utf8_update_width_cache(&[], false, unicode_cluster_width::UNICODE_CLUSTER_WIDE);
        let mut sy = style::ZERO;
        style_set(&mut sy, &GRID_DEFAULT_CELL);
        assert!(format_apply_style(&mut sy, b"nl"));
        assert!(!format_apply_style(&mut sy, b"fg=red"));
        // Outside the list a focus or a marker is no change, but with nl it stays in the style.
        assert!(!format_apply_style(&mut sy, b"list=focus"));
        assert!(format_apply_style(&mut sy, b"nl,list=focus"));
        assert!(sy.list == style_list::STYLE_LIST_FOCUS);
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
