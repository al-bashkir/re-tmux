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
#![deny(unsafe_code)]
#![deny(clippy::undocumented_unsafe_blocks)]

use crate::options_::*;
use crate::*;

/// Selected area in screen.
#[repr(C)]
pub struct screen_sel {
    pub hidden: i32,
    pub rectangle: i32,
    pub modekeys: modekey,

    pub sx: u32,
    pub sy: u32,

    pub ex: u32,
    pub ey: u32,

    pub clipx: u32,

    pub cell: grid_cell,
}

/// The most titles that the stack keeps.
const TITLES_MAX: usize = 10;

/// The grid of a screen (adapter for code that holds a raw pointer to a screen: the grid is
/// reached through this function, so that the way the screen holds it can change in one place).
/// The pointer is null for a screen that has no grid. The grid is in a Box, so it does not move
/// until the screen is freed or initialised again.
///
/// # Safety
/// `s` points to a screen that is valid.
#[expect(
    unsafe_code,
    reason = "callers hold a raw screen pointer, and the grid is read as a pointer, not as a reference"
)]
pub unsafe fn screen_grid(s: *const screen) -> *mut grid {
    // SAFETY: an `Option<Box<grid>>` is a pointer that is null for `None`. The value is read as a
    // pointer, so no reference to the grid is made (a write through the result is not a write
    // through a shared reference).
    unsafe { (&raw const (*s).grid).cast::<*mut grid>().read() }
}

impl screen {
    /// The grid of the screen. This panics if the screen has no grid (it is not initialised).
    pub fn grid(&self) -> &grid {
        self.grid.as_deref().expect("screen not initialised")
    }

    /// The grid of the screen, to change. This panics if the screen has no grid.
    pub fn grid_mut(&mut self) -> &mut grid {
        self.grid.as_deref_mut().expect("screen not initialised")
    }

    /// The width of the grid (`screen_size_x` in C). This panics if the screen has no grid.
    pub fn size_x(&self) -> u32 {
        self.grid().sx
    }

    /// The height of the grid, without the history (`screen_size_y` in C). This panics if the
    /// screen has no grid.
    pub fn size_y(&self) -> u32 {
        self.grid().sy
    }

    /// The number of lines of history (`screen_hsize` in C). This panics if the screen has no grid.
    pub fn hsize(&self) -> u32 {
        self.grid().hsize
    }

    /// The limit of the lines of history (`screen_hlimit` in C). This panics if the screen has no
    /// grid.
    pub fn hlimit(&self) -> u32 {
        self.grid().hlimit
    }

    /// The title, without the NUL (empty for a screen that is not initialised).
    pub fn title(&self) -> &[u8] {
        self.title.as_deref().map_or(&[], |t| t.to_bytes())
    }

    /// The path, without the NUL (none until a program sets it).
    pub fn path(&self) -> Option<&[u8]> {
        self.path.as_deref().map(|p| p.to_bytes())
    }

    /// The title as a C string. It is valid until the title changes or the screen is freed; it is
    /// "" for a screen that is not initialised. Only a test reads it: the code reads `title`.
    #[cfg(test)]
    pub fn title_ptr(&self) -> *const u8 {
        self.title
            .as_deref()
            .map_or(c"".as_ptr(), |t| t.as_ptr())
            .cast()
    }

    /// The path as a C string, null if there is none (adapter for code that reads a C string). It
    /// is valid until the path changes or the screen is freed.
    pub fn path_ptr(&self) -> *const u8 {
        self.path.as_deref().map_or(null(), |p| p.as_ptr().cast())
    }
}

/// Create a new screen.
pub fn screen_new(sx: u32, sy: u32, hlimit: u32) -> screen {
    let mut s = screen {
        title: Some(Box::default()),
        path: None,
        titles: None,

        grid: Some(grid_create(sx, sy, hlimit)),

        cx: 0,
        cy: 0,

        cstyle: screen_cursor_style::SCREEN_CURSOR_DEFAULT,
        default_cstyle: screen_cursor_style::SCREEN_CURSOR_DEFAULT,
        ccolour: -1,
        default_ccolour: -1,

        rupper: 0,
        rlower: 0,

        mode: mode_flag::MODE_CURSOR,
        default_mode: mode_flag::empty(),

        saved_cx: 0,
        saved_cy: 0,
        saved_grid: None,
        saved_cell: GRID_DEFAULT_CELL,
        saved_flags: 0,

        tabs: None,
        sel: None,

        #[cfg(feature = "sixel")]
        images: None,
        #[cfg(feature = "sixel")]
        saved_images: None,

        write_list: None,

        hyperlinks: None,
        progress_bar: progress_bar {
            state: progress_bar_state::PROGRESS_BAR_HIDDEN,
            progress: 0,
        },
    };

    screen_reinit(&mut s);
    s
}

/// A screen with no grid, no title and nothing set: the screen that all zero bytes make. It is the
/// place of a screen that is not initialised, or that was moved out with `std::mem::take`; make a
/// working screen with `screen_new`. Free a screen that has parts with `screen_free`: the drop does
/// not free the hyperlinks and the images of a screen.
impl Default for screen {
    fn default() -> Self {
        screen {
            title: None,
            path: None,
            titles: None,
            grid: None,
            cx: 0,
            cy: 0,
            cstyle: screen_cursor_style::SCREEN_CURSOR_DEFAULT,
            default_cstyle: screen_cursor_style::SCREEN_CURSOR_DEFAULT,
            ccolour: 0,
            default_ccolour: 0,
            rupper: 0,
            rlower: 0,
            mode: mode_flag::empty(),
            default_mode: mode_flag::empty(),
            saved_cx: 0,
            saved_cy: 0,
            saved_grid: None,
            saved_cell: grid_cell::ZERO,
            saved_flags: 0,
            tabs: None,
            sel: None,
            #[cfg(feature = "sixel")]
            images: None,
            #[cfg(feature = "sixel")]
            saved_images: None,
            write_list: None,
            hyperlinks: None,
            progress_bar: progress_bar {
                state: progress_bar_state::PROGRESS_BAR_HIDDEN,
                progress: 0,
            },
        }
    }
}

/// Reinitialise screen.
pub fn screen_reinit(s: &mut screen) {
    s.cx = 0;
    s.cy = 0;

    s.rupper = 0;
    s.rlower = s.grid().sy.wrapping_sub(1); // 0 rows for a control client prompt

    s.mode = mode_flag::MODE_CURSOR | mode_flag::MODE_WRAP | (s.mode & mode_flag::MODE_CRLF);

    if options_global_number("extended-keys") == 2 {
        s.mode = (s.mode & !EXTENDED_KEY_MODES) | mode_flag::MODE_KEYS_EXTENDED;
    }

    if s.saved_grid.is_some() {
        screen_alternate_off(s, None, false);
    }
    s.saved_cx = u32::MAX;
    s.saved_cy = u32::MAX;

    screen_reset_tabs(s);

    let (hsize, sy) = (s.grid().hsize, s.grid().sy);
    grid_clear_lines(s.grid_mut(), hsize, sy, 8);

    screen_clear_selection(s);
    s.titles = None;
    screen_set_progress_bar(s, progress_bar_state::PROGRESS_BAR_HIDDEN, 0);

    #[cfg(feature = "sixel")]
    crate::image_::image_free_all(&mut s.images);

    screen_reset_hyperlinks(s);
}

/// Reset hyperlinks of a screen.
pub fn screen_reset_hyperlinks(s: &mut screen) {
    match s.hyperlinks {
        None => s.hyperlinks = Some(hyperlinks_init()),
        Some(hl) => hyperlinks_reset(hl),
    }
}

/// Destroy a screen. Each owned part is taken, so a second free, or a drop after the free, has
/// nothing to free.
pub fn screen_free(s: &mut screen) {
    s.sel = None;
    s.tabs = None;
    s.path = None;
    s.title = None;

    s.write_list = None;

    if let Some(saved) = s.saved_grid.take() {
        grid_destroy(saved);
    }
    if let Some(gd) = s.grid.take() {
        grid_destroy(gd);
    }

    if let Some(hl) = s.hyperlinks.take() {
        hyperlinks_free(hl);
    }
    s.titles = None;

    // Images saved when entering the alternate screen stay in the store: move them back so
    // they are freed here.
    #[cfg(feature = "sixel")]
    {
        crate::image_::image_concat(&mut s.images, &mut s.saved_images);
        crate::image_::image_free_all(&mut s.images);
    }
}

/// Reset tabs to default, eight spaces apart.
pub fn screen_reset_tabs(s: &mut screen) {
    let sx = s.grid().sx;
    let mut tabs = Box::new(BitStr::new(sx));

    let mut i = 8;
    while i < sx {
        tabs.bit_set(i);
        i += 8;
    }
    s.tabs = Some(tabs);
}

/// The default cursor colour and style that the options of an owner give: the colour (the
/// foreground of the style `cursor-colour`) and the number of `cursor-style`.
#[derive(Clone, Copy)]
pub struct DefaultCursor {
    colour: i32,
    style: i32,
}

/// The default cursor of the options of an owner, or none if the owner is gone. The options are
/// read first, and the colour is expanded after: no format expands while the options are read.
pub fn screen_default_cursor(owner: OptionsOwner) -> Option<DefaultCursor> {
    // A format in the colour expands with an empty tree, as `style_add` does with no tree.
    let ft = FormatTree::new(None, None, 0, format_flags::FORMAT_NOJOBS);
    let sy = options_style(owner, "cursor-colour", Some(ft.tree()))?;
    let mut gc = GRID_DEFAULT_CELL;
    style_add_style(&mut gc, &sy.unwrap_or(STYLE_DEFAULT));
    let style = options_read(&[owner], |sets| {
        options_get_number___::<i32>(sets[0], "cursor-style")
    })?;
    Some(DefaultCursor {
        colour: gc.fg,
        style,
    })
}

/// Set the default cursor colour and style of a screen.
pub fn screen_apply_default_cursor(s: &mut screen, cursor: DefaultCursor) {
    s.default_ccolour = cursor.colour;

    s.default_mode = mode_flag::empty();
    screen_set_cursor_style(
        cursor.style as u32,
        &mut s.default_cstyle,
        &mut s.default_mode,
    );
}

/// Set the default cursor colour and style of a screen from the options of an owner (nothing if
/// the owner is gone). The screen is not an object of a table: it is not borrowed while the options
/// are read.
pub fn screen_set_default_cursor(s: &mut screen, owner: OptionsOwner) {
    if let Some(cursor) = screen_default_cursor(owner) {
        screen_apply_default_cursor(s, cursor);
    }
}

/// Set screen cursor style and mode.
pub fn screen_set_cursor_style(style: u32, cstyle: &mut screen_cursor_style, mode: &mut mode_flag) {
    match style {
        0 => *cstyle = screen_cursor_style::SCREEN_CURSOR_DEFAULT,
        1 => {
            *cstyle = screen_cursor_style::SCREEN_CURSOR_BLOCK;
            *mode |= mode_flag::MODE_CURSOR_BLINKING;
        }
        2 => {
            *cstyle = screen_cursor_style::SCREEN_CURSOR_BLOCK;
            *mode &= !mode_flag::MODE_CURSOR_BLINKING;
        }
        3 => {
            *cstyle = screen_cursor_style::SCREEN_CURSOR_UNDERLINE;
            *mode |= mode_flag::MODE_CURSOR_BLINKING;
        }
        4 => {
            *cstyle = screen_cursor_style::SCREEN_CURSOR_UNDERLINE;
            *mode &= !mode_flag::MODE_CURSOR_BLINKING;
        }
        5 => {
            *cstyle = screen_cursor_style::SCREEN_CURSOR_BAR;
            *mode |= mode_flag::MODE_CURSOR_BLINKING;
        }
        6 => {
            *cstyle = screen_cursor_style::SCREEN_CURSOR_BAR;
            *mode &= !mode_flag::MODE_CURSOR_BLINKING;
        }
        _ => (),
    }
}

/// Set screen cursor colour.
pub fn screen_set_cursor_colour(s: &mut screen, colour: c_int) {
    s.ccolour = colour;
}

/// Set screen title. A title that comes from an escape sequence (`untrusted`) cannot have a # (it
/// could start a format); one set by a command can.
pub fn screen_set_title(s: &mut screen, title: &[u8], untrusted: bool) -> bool {
    let Some(new_title) = clean_name_bytes(title, untrusted) else {
        return false;
    };
    // The cleaned title has no NUL: the name ended at the first one.
    s.title = Some(Box::new(CString::new(new_title).unwrap_or_default()));
    true
}

/// Set screen path. Returns false if the path is not valid.
pub fn screen_set_path(s: &mut screen, path: &[u8], untrusted: bool) -> bool {
    let Some(new_path) = clean_name_bytes(path, untrusted) else {
        return false;
    };
    // The cleaned path has no NUL: the name ended at the first one.
    s.path = Some(Box::new(CString::new(new_path).unwrap_or_default()));
    true
}

/// Push the current title onto the stack.
pub fn screen_push_title(s: &mut screen) {
    log_debug!(
        "screen_push_title: {}",
        s.titles.as_ref().map_or(0, |t| t.len())
    );

    let title = s.title.as_deref().cloned().unwrap_or_default();
    let titles = s.titles.get_or_insert_with(Default::default);

    // Keep at most 10 titles: drop the oldest ones (the first).
    while titles.len() >= TITLES_MAX {
        titles.remove(0);
    }
    titles.push(title);
}

/// Pop a title from the stack and set it as the screen title. If the stack is empty, do nothing.
pub fn screen_pop_title(s: &mut screen) {
    let Some(titles) = s.titles.as_mut() else {
        return;
    };

    log_debug!("screen_pop_title: {}", titles.len());

    if let Some(title) = titles.pop() {
        // The title was cleaned when it was set: do not clean it again.
        s.title = Some(Box::new(title));
    }
}

/// Set the progress bar state and progress. The progress is not updated if p is negative.
pub fn screen_set_progress_bar(s: &mut screen, pbs: progress_bar_state, p: i32) {
    s.progress_bar.state = pbs;
    if p >= 0 && pbs != progress_bar_state::PROGRESS_BAR_INDETERMINATE {
        s.progress_bar.progress = p;
    }
}

/// Resize screen with options.
pub fn screen_resize_cursor(
    s: &mut screen,
    sx: u32,
    sy: u32,
    mut reflow: bool,
    eat_empty: bool,
    cursor: bool,
) {
    let __func__ = "screen_resize_cursor";
    let mut cx = s.cx;
    let mut cy = s.grid().hsize + s.cy;

    // The list is made again below for the new size.
    let had_write_list = s.write_list.take().is_some();

    log_debug!(
        "{}: new size {}{}, now {}x{} (cursor {},{} = {},{})",
        __func__,
        sx,
        sy,
        s.grid().sx,
        s.grid().sy,
        s.cx,
        s.cy,
        cx,
        cy,
    );

    let sx = if sx < 1 { 1 } else { sx };
    let sy = if sy < 1 { 1 } else { sy };

    if sx != s.grid().sx {
        s.grid_mut().sx = sx;
        screen_reset_tabs(s);
    } else {
        reflow = false;
    }

    if sy != s.grid().sy {
        screen_resize_y(s, sy, eat_empty, &mut cy);
    }

    #[cfg(feature = "sixel")]
    crate::image_::image_free_all(&mut s.images);

    if reflow {
        screen_reflow(s, sx, &mut cx, &mut cy, cursor);
    }

    if cy >= s.grid().hsize {
        s.cx = cx;
        s.cy = cy - s.grid().hsize;
    } else {
        s.cx = 0;
        s.cy = 0;
    }

    log_debug!(
        "{}: cursor finished at {},{} = {},{}",
        __func__,
        s.cx,
        s.cy,
        cx,
        cy,
    );

    if had_write_list {
        screen_write_make_list(s);
    }
}

/// Resize screen.
pub fn screen_resize(s: &mut screen, sx: u32, sy: u32, reflow: bool) {
    screen_resize_cursor(s, sx, sy, reflow, true, true);
}

/// Resize screen vertically.
fn screen_resize_y(s: &mut screen, sy: u32, eat_empty: bool, cy: &mut u32) {
    if sy == 0 {
        fatalx("zero size");
    }
    let scy = s.cy;
    let gd = s.grid_mut();
    let oldy = gd.sy;

    // When resizing:
    //
    // If the height is decreasing, delete lines from the bottom until
    // hitting the cursor, then push lines from the top into the history.
    //
    // When increasing, pull as many lines as possible from scrolled
    // history (not explicitly cleared from view) to the top, then fill the
    // remaining with blanks at the bottom.

    // Size decreasing
    if sy < oldy {
        let mut needed = oldy - sy;

        // Delete as many lines as possible from the bottom
        if eat_empty {
            let mut available = oldy - 1 - scy;
            if available > 0 {
                if available > needed {
                    available = needed;
                }
                grid_view_delete_lines(gd, oldy - available, available, 8);
            }
            needed -= available;
        }

        // Now just increase the history size, if possible, to take
        // over the lines which are left. If history is off, delete
        // lines from the top.
        let mut available = scy;
        if gd.flags & GRID_HISTORY != 0 {
            gd.hscrolled += needed;
            gd.hsize += needed;
        } else if needed > 0 && available > 0 {
            if available > needed {
                available = needed;
            }
            grid_view_delete_lines(gd, 0, available, 8);
            *cy -= available;
        }
    }

    // Resize line array
    let hsize = gd.hsize;
    grid_adjust_lines(gd, hsize + sy);

    // Size increasing
    if sy > oldy {
        let mut needed = sy - oldy;

        // Try to pull as much as possible out of scrolled history, if
        // it is enabled.
        let mut available = gd.hscrolled;
        if gd.flags & GRID_HISTORY != 0 && available > 0 {
            if available > needed {
                available = needed;
            }
            gd.hscrolled -= available;
            gd.hsize -= available;
            // The lines of the history that the screen takes back are not new lines.
            let hsize = gd.hsize;
            grid_adjust_lines(gd, hsize + sy);
        } else {
            available = 0;
        }
        needed -= available;

        // Then fill the rest in with blanks
        for i in (gd.hsize + sy - needed)..(gd.hsize + sy) {
            grid_empty_line(gd, i, 8);
        }
    }

    // Set the new size, and reset the scroll region
    gd.sy = sy;
    s.rupper = 0;
    s.rlower = s.grid().sy - 1;
}

/// Set selection.
pub fn screen_set_selection(
    s: &mut screen,
    sx: u32,
    sy: u32,
    ex: u32,
    ey: u32,
    rectangle: u32,
    clipx: u32,
    modekeys: modekey,
    gc: &grid_cell,
) {
    let new = screen_sel {
        hidden: 0,
        rectangle: rectangle as i32,
        modekeys,
        sx,
        sy,
        ex,
        ey,
        clipx,
        cell: *gc,
    };
    match s.sel.as_deref_mut() {
        Some(sel) => *sel = new,
        None => s.sel = Some(Box::new(new)),
    }
}

/// Clear selection.
pub fn screen_clear_selection(s: &mut screen) {
    s.sel = None;
}

/// Hide selection.
pub fn screen_hide_selection(s: &mut screen) {
    if let Some(sel) = s.sel.as_deref_mut() {
        sel.hidden = 1;
    }
}

/// Check if cell in selection.
pub fn screen_check_selection(s: &screen, px: u32, py: u32) -> bool {
    let xx: u32;

    let Some(sel) = s.sel.as_deref() else {
        return false;
    };
    if sel.hidden != 0 {
        return false;
    }
    if px < sel.clipx {
        return false;
    }

    if sel.rectangle != 0 {
        match sel.sy.cmp(&sel.ey) {
            cmp::Ordering::Less => {
                // start line < end line -- downward selection.
                if py < sel.sy || py > sel.ey {
                    return false;
                }
            }
            cmp::Ordering::Greater => {
                // start line > end line -- upward selection.
                if py > sel.sy || py < sel.ey {
                    return false;
                }
            }
            cmp::Ordering::Equal => {
                // starting line == ending line.
                if py != sel.sy {
                    return false;
                }
            }
        }

        // Need to include the selection start row, but not the cursor
        // row, which means the selection changes depending on which
        // one is on the left.
        if sel.ex < sel.sx {
            // Cursor (ex) is on the left.
            if px < sel.ex {
                return false;
            }

            if px > sel.sx {
                return false;
            }
        } else {
            // Selection start (sx) is on the left.
            if px < sel.sx {
                return false;
            }

            if px > sel.ex {
                return false;
            }
        }
    } else {
        // Like emacs, keep the top-left-most character, and drop the
        // bottom-right-most, regardless of copy direction.
        match sel.sy.cmp(&(sel.ey)) {
            cmp::Ordering::Less => {
                // starting line < ending line -- downward selection.
                if py < sel.sy || py > sel.ey {
                    return false;
                }

                if py == sel.sy && px < sel.sx {
                    return false;
                }

                if sel.modekeys == modekey::MODEKEY_EMACS {
                    xx = if sel.ex == 0 { 0 } else { sel.ex - 1 };
                } else {
                    xx = sel.ex;
                }
                if py == sel.ey && px > xx {
                    return false;
                }
            }
            cmp::Ordering::Greater => {
                // starting line > ending line -- upward selection.
                if py > sel.sy || py < sel.ey {
                    return false;
                }

                if py == sel.ey && px < sel.ex {
                    return false;
                }

                if sel.modekeys == modekey::MODEKEY_EMACS {
                    // C u_int: wraps when sx is 0 (the test below then returns).
                    xx = sel.sx.wrapping_sub(1);
                } else {
                    xx = sel.sx;
                }
                if py == sel.sy && (sel.sx == 0 || px > xx) {
                    return false;
                }
            }
            cmp::Ordering::Equal => {
                // starting line == ending line.
                if py != sel.sy {
                    return false;
                }

                if sel.ex < sel.sx {
                    // cursor (ex) is on the left
                    if sel.modekeys == modekey::MODEKEY_EMACS {
                        xx = sel.sx - 1;
                    } else {
                        xx = sel.sx;
                    }
                    if px > xx || px < sel.ex {
                        return false;
                    }
                } else {
                    // selection start (sx) is on the left
                    if sel.modekeys == modekey::MODEKEY_EMACS {
                        xx = if sel.ex == 0 { 0 } else { sel.ex - 1 };
                    } else {
                        xx = sel.ex;
                    }
                    if px < sel.sx || px > xx {
                        return false;
                    }
                }
            }
        }
    }

    true
}

/// Get selected grid cell.
pub fn screen_select_cell(s: &screen, dst: &mut grid_cell, src: &grid_cell) -> bool {
    let Some(sel) = s.sel.as_deref() else {
        return false;
    };
    if sel.hidden != 0 {
        return false;
    }

    *dst = sel.cell;
    if COLOUR_DEFAULT(dst.fg) {
        dst.fg = src.fg;
    }
    if COLOUR_DEFAULT(dst.bg) {
        dst.bg = src.bg;
    }
    utf8_copy(&mut dst.data, &src.data);
    dst.flags = src.flags;

    if dst.attr.intersects(grid_attr::GRID_ATTR_NOATTR) {
        dst.attr |= src.attr & grid_attr::GRID_ATTR_CHARSET;
    } else {
        dst.attr |= src.attr;
    }
    true
}

/// Reflow wrapped lines.
fn screen_reflow(s: &mut screen, new_x: u32, cx: &mut u32, cy: &mut u32, cursor: bool) {
    let mut wx: u32 = 0;
    let mut wy: u32 = 0;

    if cursor {
        (wx, wy) = grid_wrap_position(s.grid(), *cx, *cy);
        log_debug!(
            "{}: cursor {},{} is {},{}",
            "screen_reflow",
            *cx,
            *cy,
            wx,
            wy,
        );
    }

    grid_reflow(s.grid_mut(), new_x);

    if cursor {
        (*cx, *cy) = grid_unwrap_position(s.grid(), wx, wy);
        log_debug!("{}: new cursor is {},{}", "screen_reflow", *cx, *cy);
    } else {
        *cx = 0;
        *cy = s.grid().hsize;
    }
}

/// Enter alternative screen mode. A copy of the visible screen is saved and the
/// history is not updated.
pub fn screen_alternate_on(s: &mut screen, gc: &grid_cell, cursor: bool) -> bool {
    if s.saved_grid.is_some() {
        return false;
    }
    let sx = s.grid().sx;
    let sy = s.grid().sy;

    let mut saved = grid_create(sx, sy, 0);
    let hsize = s.grid().hsize;
    grid_duplicate_lines(&mut saved, 0, s.grid(), hsize, sy);
    s.saved_grid = Some(saved);
    if cursor {
        s.saved_cx = s.cx;
        s.saved_cy = s.cy;
    }
    s.saved_cell = *gc;

    #[cfg(feature = "sixel")]
    crate::image_::image_concat(&mut s.saved_images, &mut s.images);

    grid_view_clear(s.grid_mut(), 0, 0, sx, sy, 8);

    s.saved_flags = s.grid().flags;
    s.grid_mut().flags &= !GRID_HISTORY;

    true
}

/// Exit alternate screen mode and restore the copied grid. The saved cell goes to `gc` if there
/// is one.
pub fn screen_alternate_off(s: &mut screen, gc: Option<&mut grid_cell>, cursor: bool) -> bool {
    let sx = s.grid().sx;
    let sy = s.grid().sy;

    // If the current size is different, temporarily resize to the old size
    // before copying back.
    if let Some(saved) = s.saved_grid.as_deref() {
        let (saved_sx, saved_sy) = (saved.sx, saved.sy);
        screen_resize(s, saved_sx, saved_sy, false);
    }

    // Restore the cursor position and cell. This happens even if not
    // currently in the alternate screen.
    if cursor && s.saved_cx != u32::MAX && s.saved_cy != u32::MAX {
        s.cx = s.saved_cx;
        s.cy = s.saved_cy;
        if let Some(gc) = gc {
            *gc = s.saved_cell;
        }
    }

    // If not in the alternate screen, do nothing more.
    if s.saved_grid.is_none() {
        if s.cx > s.grid().sx - 1 {
            s.cx = s.grid().sx - 1;
        }
        if s.cy > s.grid().sy - 1 {
            s.cy = s.grid().sy - 1;
        }
        return false;
    }

    // Restore the saved grid.
    let hsize = s.grid().hsize;
    // The screen is in the alternate screen here, so it has a saved grid.
    let (Some(gd), Some(saved)) = (s.grid.as_deref_mut(), s.saved_grid.as_deref()) else {
        return false;
    };
    grid_duplicate_lines(gd, hsize, saved, 0, saved.sy);

    // Turn history back on (so resize can use it) and then resize back to
    // the current size.
    if s.saved_flags & GRID_HISTORY != 0 {
        gd.flags |= GRID_HISTORY;
    }
    screen_resize(s, sx, sy, true);

    if let Some(saved) = s.saved_grid.take() {
        grid_destroy(saved);
    }

    #[cfg(feature = "sixel")]
    {
        crate::image_::image_free_all(&mut s.images);
        crate::image_::image_concat(&mut s.images, &mut s.saved_images);
    }

    if s.cx > s.grid().sx - 1 {
        s.cx = s.grid().sx - 1;
    }
    if s.cy > s.grid().sy - 1 {
        s.cy = s.grid().sy - 1;
    }

    true
}

/// Get mode as a string.
pub fn screen_mode_to_string(mode: mode_flag) -> String {
    if mode == mode_flag::empty() {
        return "NONE".to_string();
    }
    if mode.is_all() {
        return "ALL".to_string();
    }

    // The names of the flags, in the order of the C table. (Each name has its comma in C, and the
    // last comma goes: the names are joined. The names are far under the 1024 bytes of C.)
    const NAMES: [(mode_flag, &str); 21] = [
        (mode_flag::MODE_CURSOR, "CURSOR"),
        (mode_flag::MODE_INSERT, "INSERT"),
        (mode_flag::MODE_KCURSOR, "KCURSOR"),
        (mode_flag::MODE_KKEYPAD, "KKEYPAD"),
        (mode_flag::MODE_WRAP, "WRAP"),
        (mode_flag::MODE_MOUSE_STANDARD, "MOUSE_STANDARD"),
        (mode_flag::MODE_MOUSE_BUTTON, "MOUSE_BUTTON"),
        (mode_flag::MODE_CURSOR_BLINKING, "CURSOR_BLINKING"),
        (mode_flag::MODE_CURSOR_VERY_VISIBLE, "CURSOR_VERY_VISIBLE"),
        (mode_flag::MODE_CURSOR_BLINKING_SET, "CURSOR_BLINKING_SET"),
        (mode_flag::MODE_MOUSE_UTF8, "MOUSE_UTF8"),
        (mode_flag::MODE_MOUSE_SGR, "MOUSE_SGR"),
        (mode_flag::MODE_BRACKETPASTE, "BRACKETPASTE"),
        (mode_flag::MODE_FOCUSON, "FOCUSON"),
        (mode_flag::MODE_MOUSE_ALL, "MOUSE_ALL"),
        (mode_flag::MODE_ORIGIN, "ORIGIN"),
        (mode_flag::MODE_CRLF, "CRLF"),
        (mode_flag::MODE_KEYS_EXTENDED, "KEYS_EXTENDED"),
        (mode_flag::MODE_KEYS_EXTENDED_2, "KEYS_EXTENDED_2"),
        (mode_flag::MODE_THEME_UPDATES, "THEME_UPDATES"),
        (mode_flag::MODE_SYNC, "SYNC"),
    ];

    NAMES
        .iter()
        .filter(|(flag, _)| mode.intersects(*flag))
        .map(|&(_, name)| name)
        .collect::<Vec<_>>()
        .join(",")
}

#[cfg(test)]
#[expect(
    unsafe_code,
    reason = "the tests make zeroed screens and read the C strings of a screen"
)]
mod tests {
    use super::*;

    // After `std::mem::take` only the result holds the grids. A copy of the grid would cost time
    // and the grid that the new screen then overwrites would never be freed.
    #[test]
    fn a_screen_taken_out_owns_the_same_grid() {
        let mut s = screen {
            grid: Some(grid_create(5, 2, 0)),
            saved_grid: Some(grid_create(5, 2, 0)),
            ..Default::default()
        };
        let grid: *const grid = s.grid.as_deref().unwrap();
        let saved: *const grid = s.saved_grid.as_deref().unwrap();

        let old = std::mem::take(&mut s);
        assert!(s.grid.is_none() && s.saved_grid.is_none());
        assert!(std::ptr::eq(old.grid.as_deref().unwrap(), grid));
        assert!(std::ptr::eq(old.saved_grid.as_deref().unwrap(), saved));
    }

    // The colour of the cursor is a style that can have a format: it is expanded with an empty
    // tree, and the cursor style is the number of the option.
    #[test]
    fn the_default_cursor_of_an_owner_expands_the_format_of_its_colour() {
        set_global_w_options(options::new_root());
        // SAFETY: the global set is valid, and no scope is open: nothing else uses it.
        unsafe {
            options_default(global_w_options(), options_search("cursor-colour").unwrap());
            options_default(global_w_options(), options_search("cursor-style").unwrap());
        }
        let owner = OptionsOwner::GlobalWindow;
        options_write(owner, |set| {
            set.set_string("cursor-colour", false, b"#{?#{==:1,1},red,blue}");
            set.set_number("cursor-style", 3);
        })
        .unwrap();
        let cursor = screen_default_cursor(owner).unwrap();
        assert_eq!((cursor.colour, cursor.style), (1, 3));
        // An owner that is gone gives no cursor.
        assert!(screen_default_cursor(OptionsOwner::Pane(PaneId(u32::MAX))).is_none());
        free_global_options();
    }

    // After `std::mem::take` only the copy holds the tab stops and the selection.
    #[test]
    fn a_screen_taken_out_owns_the_tab_stops() {
        let mut s = screen {
            tabs: Some(Box::new(BitStr::new(80))),
            ..Default::default()
        };
        let tabs: *const BitStr = s.tabs.as_deref().unwrap();

        let old = std::mem::take(&mut s);
        assert!(s.tabs.is_none());
        assert!(std::ptr::eq(old.tabs.as_deref().unwrap(), tabs));
    }

    // A screen of zero bytes is a screen that has nothing to free. A free of a screen that has
    // parts, a second free, and the drop after them each release a part once.
    #[test]
    fn a_screen_is_freed_once() {
        // SAFETY: all zero bytes are a screen (see `screen`).
        let mut zero: screen = unsafe { std::mem::zeroed() };
        screen_free(&mut zero);
        screen_free(&mut zero);

        // (`screen_new` reads the global options, so a test cannot make a screen with it.)
        let mut s = zero;
        s.grid = Some(grid_create(10, 4, 0));
        s.saved_grid = Some(grid_create(10, 4, 0));
        s.tabs = Some(Box::new(BitStr::new(10)));
        s.title = Some(Box::default());
        assert!(screen_set_title(&mut s, b"t", false));
        assert!(screen_set_path(&mut s, b"/p", false));
        screen_push_title(&mut s);
        let gc = GRID_DEFAULT_CELL;
        screen_set_selection(&mut s, 1, 2, 3, 4, 1, 0, modekey::MODEKEY_VI, &gc);
        assert!(s.sel.is_some());
        screen_hide_selection(&mut s);
        assert_eq!(s.sel.as_ref().map(|sel| sel.hidden), Some(1));
        // A new selection shows the selection again.
        screen_set_selection(&mut s, 5, 6, 7, 8, 0, 0, modekey::MODEKEY_VI, &gc);
        let sel = s.sel.as_ref().unwrap();
        assert_eq!(
            (sel.hidden, sel.rectangle, sel.sx, sel.sy, sel.ex, sel.ey),
            (0, 0, 5, 6, 7, 8)
        );

        screen_free(&mut s);
        assert!(s.grid.is_none() && s.saved_grid.is_none() && s.tabs.is_none());
        assert!(s.sel.is_none() && s.titles.is_none() && s.path().is_none());
        assert_eq!(s.title(), b"");
        screen_free(&mut s);
        drop(s);
    }

    /// The columns of row `py` (0 to 9) that are in the selection of `s`, as a string.
    fn selected_columns(s: &screen, py: u32) -> String {
        (0..10)
            .map(|px| {
                if screen_check_selection(s, px, py) {
                    'x'
                } else {
                    '.'
                }
            })
            .collect()
    }

    fn selection_screen(
        sx: u32,
        sy: u32,
        ex: u32,
        ey: u32,
        rectangle: u32,
        clipx: u32,
        modekeys: modekey,
    ) -> screen {
        // SAFETY: all zero bytes are a screen (see `screen`).
        let mut s: screen = unsafe { std::mem::zeroed() };
        screen_set_selection(
            &mut s,
            sx,
            sy,
            ex,
            ey,
            rectangle,
            clipx,
            modekeys,
            &GRID_DEFAULT_CELL,
        );
        s
    }

    // Which cells are in a selection: the top left cell is in and the bottom right is out for emacs
    // (the end is the cursor), both are in for vi, a rectangle has both columns, a hidden selection
    // and the cells before clipx are out.
    #[test]
    fn the_cells_of_a_selection() {
        use modekey::{MODEKEY_EMACS as EMACS, MODEKEY_VI as VI};

        // No selection.
        // SAFETY: all zero bytes are a screen (see `screen`).
        let none: screen = unsafe { std::mem::zeroed() };
        assert_eq!(selected_columns(&none, 1), "..........");

        // Downward, from (2,1) to (3,3).
        let s = selection_screen(2, 1, 3, 3, 0, 0, VI);
        assert_eq!(selected_columns(&s, 0), "..........");
        assert_eq!(selected_columns(&s, 1), "..xxxxxxxx");
        assert_eq!(selected_columns(&s, 2), "xxxxxxxxxx");
        assert_eq!(selected_columns(&s, 3), "xxxx......");
        assert_eq!(selected_columns(&s, 4), "..........");
        let s = selection_screen(2, 1, 3, 3, 0, 0, EMACS);
        assert_eq!(selected_columns(&s, 3), "xxx.......");
        // The end at column 0 is a cell too.
        let s = selection_screen(2, 1, 0, 3, 0, 0, EMACS);
        assert_eq!(selected_columns(&s, 3), "x.........");

        // Upward, from (2,3) to (4,1).
        let s = selection_screen(2, 3, 4, 1, 0, 0, VI);
        assert_eq!(selected_columns(&s, 1), "....xxxxxx");
        assert_eq!(selected_columns(&s, 2), "xxxxxxxxxx");
        assert_eq!(selected_columns(&s, 3), "xxx.......");
        let s = selection_screen(2, 3, 4, 1, 0, 0, EMACS);
        assert_eq!(selected_columns(&s, 3), "xx........");
        // The start at column 0 is not a cell for emacs.
        let s = selection_screen(0, 3, 4, 1, 0, 0, EMACS);
        assert_eq!(selected_columns(&s, 3), "..........");

        // One line, the end on the right or on the left.
        for (sx, ex) in [(2, 5), (5, 2)] {
            let s = selection_screen(sx, 1, ex, 1, 0, 0, VI);
            assert_eq!(selected_columns(&s, 0), "..........");
            assert_eq!(selected_columns(&s, 1), "..xxxx....");
            let s = selection_screen(sx, 1, ex, 1, 0, 0, EMACS);
            assert_eq!(selected_columns(&s, 1), "..xxx.....");
        }

        // A rectangle takes the same columns on each line, from either corner.
        for (sx, ex) in [(2, 5), (5, 2)] {
            for (sy, ey) in [(1, 3), (3, 1), (2, 2)] {
                let s = selection_screen(sx, sy, ex, ey, 1, 0, EMACS);
                assert_eq!(selected_columns(&s, 0), "..........");
                assert_eq!(selected_columns(&s, 2), "..xxxx....");
                assert_eq!(selected_columns(&s, 4), "..........");
            }
        }

        // The cells before clipx are out, and a hidden selection has no cell.
        let mut s = selection_screen(0, 1, 9, 1, 0, 4, VI);
        assert_eq!(selected_columns(&s, 1), "....xxxxxx");
        screen_hide_selection(&mut s);
        assert_eq!(selected_columns(&s, 1), "..........");
        screen_clear_selection(&mut s);
        assert!(s.sel.is_none());
    }

    // The cell that a selection gives has the colours of the selection, but a default colour is
    // the colour of the source cell. The text and the flags are the source's.
    #[test]
    fn the_cell_of_a_selection_takes_the_source_text() {
        let mut s = selection_screen(0, 0, 1, 1, 0, 0, modekey::MODEKEY_VI);
        let mut src = GRID_DEFAULT_CELL;
        src.fg = 3;
        src.bg = 4;
        src.attr = grid_attr::GRID_ATTR_BRIGHT;
        let mut dst = GRID_DEFAULT_CELL;

        // The selection has the default colours (8): the source colours stay.
        assert!(screen_select_cell(&s, &mut dst, &src));
        assert_eq!((dst.fg, dst.bg), (3, 4));
        assert!(dst.attr == grid_attr::GRID_ATTR_BRIGHT);

        screen_hide_selection(&mut s);
        assert!(!screen_select_cell(&s, &mut dst, &src));
    }

    // Some code makes a `screen` from zeroed memory, so all zero bytes must be a screen with no
    // hyperlinks.
    #[test]
    fn a_zeroed_screen_has_no_hyperlinks() {
        assert_eq!(size_of::<Option<HyperlinksId>>(), size_of::<u64>());
        // SAFETY: the only type in screen with a rule on its bytes is Option<HyperlinksId>,
        // for which all zero bytes are None; the test reads that field only.
        let s: screen = unsafe { std::mem::zeroed() };
        assert!(s.hyperlinks.is_none());
        std::mem::forget(s);
    }

    // The title and the path stop at the first NUL, a name that is not valid UTF-8 is refused (the
    // old one stays), and a program cannot start a command with #(.
    #[test]
    fn a_title_and_a_path_are_cleaned_when_they_are_set() {
        // SAFETY: all zero bytes are a screen (see `screen`); a zeroed screen has no title or path.
        let mut s: screen = unsafe { std::mem::zeroed() };
        assert_eq!(s.title(), b"");
        assert_eq!(s.path(), None);
        assert!(s.path_ptr().is_null());
        // SAFETY: the pointer is a C string that `title_ptr` gives.
        let title = unsafe { CStr::from_ptr(s.title_ptr().cast()) }.to_bytes();
        assert_eq!(title, b"");

        assert!(screen_set_title(&mut s, b"a#(b)\0c", true));
        assert_eq!(s.title(), b"a_(b)");
        assert!(screen_set_title(&mut s, b"a#(b)", false));
        assert_eq!(s.title(), b"a#(b)");
        assert!(!screen_set_title(&mut s, b"a\xffb", false));
        assert_eq!(s.title(), b"a#(b)");

        assert!(screen_set_path(&mut s, b"/tmp/a\\b\0c", false));
        assert_eq!(s.path(), Some(&b"/tmp/a\\\\b"[..]));
        assert!(!screen_set_path(&mut s, b"\xff", false));
        assert_eq!(s.path(), Some(&b"/tmp/a\\\\b"[..]));
        // SAFETY: the pointer is a C string that `path_ptr` gives.
        let path = unsafe { CStr::from_ptr(s.path_ptr().cast()) }.to_bytes();
        assert_eq!(path, b"/tmp/a\\\\b");
    }

    // The stack gives the titles back newest first, keeps ten, and a pop on an empty stack does
    // nothing.
    #[test]
    fn the_title_stack_keeps_ten_and_pops_the_newest_first() {
        // SAFETY: all zero bytes are a screen (see `screen`).
        let mut s: screen = unsafe { std::mem::zeroed() };
        screen_pop_title(&mut s);
        assert_eq!(s.title(), b"");

        for i in 0..12 {
            assert!(screen_set_title(&mut s, format!("t{i}").as_bytes(), false));
            screen_push_title(&mut s);
        }
        assert_eq!(s.titles.as_ref().map(|t| t.len()), Some(10));
        assert!(screen_set_title(&mut s, b"now", false));
        for i in (2..12).rev() {
            screen_pop_title(&mut s);
            assert_eq!(s.title(), format!("t{i}").as_bytes());
        }
        screen_pop_title(&mut s);
        assert_eq!(s.title(), b"t2");
    }

    fn mode_text(mode: mode_flag) -> String {
        screen_mode_to_string(mode)
    }

    #[test]
    fn mode_text_names_the_flags_in_a_fixed_order() {
        assert_eq!(mode_text(mode_flag::empty()), "NONE");
        assert_eq!(mode_text(mode_flag::all()), "ALL");

        // Each flag alone gives its name; the names are in the order of the table,
        // not of the bit values.
        let names = [
            (mode_flag::MODE_CURSOR, "CURSOR"),
            (mode_flag::MODE_INSERT, "INSERT"),
            (mode_flag::MODE_KCURSOR, "KCURSOR"),
            (mode_flag::MODE_KKEYPAD, "KKEYPAD"),
            (mode_flag::MODE_WRAP, "WRAP"),
            (mode_flag::MODE_MOUSE_STANDARD, "MOUSE_STANDARD"),
            (mode_flag::MODE_MOUSE_BUTTON, "MOUSE_BUTTON"),
            (mode_flag::MODE_CURSOR_BLINKING, "CURSOR_BLINKING"),
            (mode_flag::MODE_CURSOR_VERY_VISIBLE, "CURSOR_VERY_VISIBLE"),
            (mode_flag::MODE_CURSOR_BLINKING_SET, "CURSOR_BLINKING_SET"),
            (mode_flag::MODE_MOUSE_UTF8, "MOUSE_UTF8"),
            (mode_flag::MODE_MOUSE_SGR, "MOUSE_SGR"),
            (mode_flag::MODE_BRACKETPASTE, "BRACKETPASTE"),
            (mode_flag::MODE_FOCUSON, "FOCUSON"),
            (mode_flag::MODE_MOUSE_ALL, "MOUSE_ALL"),
            (mode_flag::MODE_ORIGIN, "ORIGIN"),
            (mode_flag::MODE_CRLF, "CRLF"),
            (mode_flag::MODE_KEYS_EXTENDED, "KEYS_EXTENDED"),
            (mode_flag::MODE_KEYS_EXTENDED_2, "KEYS_EXTENDED_2"),
            (mode_flag::MODE_THEME_UPDATES, "THEME_UPDATES"),
            (mode_flag::MODE_SYNC, "SYNC"),
        ];
        for (flag, name) in names {
            assert_eq!(mode_text(flag), name);
        }

        // All flags but one give the other names, in the same order.
        let all: Vec<&str> = names.iter().map(|&(_, name)| name).collect();
        assert_eq!(
            mode_text(mode_flag::all() - mode_flag::MODE_CURSOR),
            all[1..].join(",")
        );
        assert_eq!(
            mode_text(mode_flag::all() - mode_flag::MODE_SYNC),
            all[..all.len() - 1].join(",")
        );

        assert_eq!(
            mode_text(
                mode_flag::MODE_SYNC
                    | mode_flag::MODE_MOUSE_ALL
                    | mode_flag::MODE_CURSOR_VERY_VISIBLE
                    | mode_flag::MODE_CURSOR
            ),
            "CURSOR,CURSOR_VERY_VISIBLE,MOUSE_ALL,SYNC"
        );
    }
}
