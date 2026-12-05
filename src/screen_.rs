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
pub unsafe fn screen_grid(s: *const screen) -> *mut grid {
    // SAFETY: an `Option<Box<grid>>` is a pointer that is null for `None`. The value is read as a
    // pointer, so no reference to the grid is made (a write through the result is not a write
    // through a shared reference).
    unsafe { (&raw const (*s).grid).cast::<*mut grid>().read() }
}

impl screen {
    /// The grid of the screen. This panics if the screen has no grid (it is not initialised).
    ///
    /// # Safety
    /// The screen is not freed, and no other pointer writes to the grid while the reference lives.
    pub unsafe fn grid(&self) -> &grid {
        self.grid.as_deref().expect("screen not initialised")
    }

    /// The title, without the NUL (empty for a screen that is not initialised).
    pub fn title(&self) -> &[u8] {
        self.title.as_deref().map_or(&[], |t| t.to_bytes())
    }

    /// The path, without the NUL (none until a program sets it).
    pub fn path(&self) -> Option<&[u8]> {
        self.path.as_deref().map(|p| p.to_bytes())
    }

    /// The title as a C string (adapter for code that reads a C string). It is valid until the
    /// title changes or the screen is freed; it is "" for a screen that is not initialised.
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

        write_list: null_mut(),

        hyperlinks: None,
        progress_bar: progress_bar {
            state: progress_bar_state::PROGRESS_BAR_HIDDEN,
            progress: 0,
        },
    };

    // SAFETY: `s` is a screen with a grid, and no other pointer reaches it.
    unsafe { screen_reinit(&raw mut s) };
    s
}

/// Create a new screen in `s` (adapter for code that holds a pointer to the place of the screen).
/// The place may be uninitialised (`popup_draw_cb`) or hold a screen that was moved out: it is
/// written, and its old value is not dropped.
///
/// # Safety
/// `s` is valid for writes.
pub unsafe fn screen_init(s: *mut screen, sx: u32, sy: u32, hlimit: u32) {
    // SAFETY: as the caller says.
    unsafe { std::ptr::write(s, screen_new(sx, sy, hlimit)) }
}

/// Move the value of a screen out, to compare it with the screen after `screen_init` (C: a
/// struct copy). The result owns the grids and the tab stops, and `s` is a screen of zero bytes
/// (a screen with no grid): `screen_init` writes `s` with no drop, so an owner that `s` kept would
/// never be released. Free the result with `screen_free`.
///
/// # Safety
/// `s` is a valid pointer to an initialised screen.
pub unsafe fn screen_take(s: *mut screen) -> screen {
    // SAFETY: as the caller says; all zero bytes are a valid screen (see `screen`). The read moves
    // the owners out and the write puts a screen with none in their place, so nothing is owned
    // twice. (`mem::replace` with a zero value is denied by clippy.)
    unsafe {
        let old = std::ptr::read(s);
        std::ptr::write(s, zeroed());
        old
    }
}

/// Reinitialise screen.
pub unsafe fn screen_reinit(s: *mut screen) {
    unsafe {
        (*s).cx = 0;
        (*s).cy = 0;

        (*s).rupper = 0;
        (*s).rlower = screen_size_y(s).wrapping_sub(1); // 0 rows for a control client prompt

        (*s).mode =
            mode_flag::MODE_CURSOR | mode_flag::MODE_WRAP | ((*s).mode & mode_flag::MODE_CRLF);

        if options_get_number_(GLOBAL_OPTIONS, "extended-keys") == 2 {
            (*s).mode = ((*s).mode & !EXTENDED_KEY_MODES) | mode_flag::MODE_KEYS_EXTENDED;
        }

        if SCREEN_IS_ALTERNATE(s) {
            screen_alternate_off(s, null_mut(), 0);
        }
        (*s).saved_cx = u32::MAX;
        (*s).saved_cy = u32::MAX;

        screen_reset_tabs(s);

        let (hsize, sy) = ((*screen_grid(s)).hsize, (*screen_grid(s)).sy);
        grid_clear_lines(&mut *screen_grid(s), hsize, sy, 8);

        screen_clear_selection(s);
        (*s).titles = None;
        screen_set_progress_bar(s, progress_bar_state::PROGRESS_BAR_HIDDEN, 0);

        #[cfg(feature = "sixel")]
        crate::image_::image_free_all(&mut (*s).images);

        screen_reset_hyperlinks(s);
    }
}

/// Reset hyperlinks of a screen.
pub unsafe fn screen_reset_hyperlinks(s: *mut screen) {
    unsafe {
        match (*s).hyperlinks {
            None => (*s).hyperlinks = Some(hyperlinks_init()),
            Some(hl) => hyperlinks_reset(hl),
        }
    }
}

/// Destroy a screen. Each owned part is taken, so a second free, or a drop after the free, has
/// nothing to free.
pub fn screen_free(s: &mut screen) {
    s.sel = None;
    s.tabs = None;
    s.path = None;
    s.title = None;

    if !s.write_list.is_null() {
        // SAFETY: `write_list` is null or the list that `screen_write_make_list` made for this
        // screen (nothing else sets it). The list is freed once: the field is null after it.
        unsafe { screen_write_free_list(s) };
        s.write_list = null_mut();
    }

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
pub unsafe fn screen_reset_tabs(s: *mut screen) {
    unsafe {
        let sx = screen_size_x(s);
        let mut tabs = Box::new(BitStr::new(sx));

        let mut i = 8;
        while i < sx {
            tabs.bit_set(i);
            i += 8;
        }
        (*s).tabs = Some(tabs);
    }
}

/// Set the default cursor colour and style of a screen from options.
pub unsafe fn screen_set_default_cursor(s: *mut screen, oo: *mut options) {
    unsafe {
        let mut gc: grid_cell = zeroed();
        style_apply(&raw mut gc, oo, c!("cursor-colour"), null_mut());
        (*s).default_ccolour = gc.fg;

        let c: i32 = options_get_number___::<i32>(&*oo, "cursor-style");
        (*s).default_mode = mode_flag::empty();
        screen_set_cursor_style(
            c as u32,
            &raw mut (*s).default_cstyle,
            &raw mut (*s).default_mode,
        );
    }
}

/// Set screen cursor style and mode.
pub unsafe fn screen_set_cursor_style(
    style: u32,
    cstyle: *mut screen_cursor_style,
    mode: *mut mode_flag,
) {
    unsafe {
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
}

/// Set screen cursor colour.
pub unsafe fn screen_set_cursor_colour(s: *mut screen, colour: c_int) {
    unsafe {
        (*s).ccolour = colour;
    }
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
pub unsafe fn screen_set_progress_bar(s: *mut screen, pbs: progress_bar_state, p: i32) {
    unsafe {
        (*s).progress_bar.state = pbs;
        if p >= 0 && pbs != progress_bar_state::PROGRESS_BAR_INDETERMINATE {
            (*s).progress_bar.progress = p;
        }
    }
}

/// Resize screen with options.
pub unsafe fn screen_resize_cursor(
    s: *mut screen,
    sx: u32,
    sy: u32,
    mut reflow: i32,
    eat_empty: i32,
    cursor: i32,
) {
    let __func__ = "screen_resize_cursor";
    unsafe {
        let mut cx = (*s).cx;
        let mut cy = (*screen_grid(s)).hsize + (*s).cy;

        if !(*s).write_list.is_null() {
            screen_write_free_list(s);
        }

        log_debug!(
            "{}: new size {}{}, now {}x{} (cursor {},{} = {},{})",
            __func__,
            sx,
            sy,
            screen_size_x(s),
            screen_size_y(s),
            (*s).cx,
            (*s).cy,
            cx,
            cy,
        );

        let sx = if sx < 1 { 1 } else { sx };
        let sy = if sy < 1 { 1 } else { sy };

        if sx != screen_size_x(s) {
            (*screen_grid(s)).sx = sx;
            screen_reset_tabs(s);
        } else {
            reflow = 0;
        }

        if sy != screen_size_y(s) {
            screen_resize_y(s, sy, eat_empty, &mut cy);
        }

        #[cfg(feature = "sixel")]
        crate::image_::image_free_all(&mut (*s).images);

        if reflow != 0 {
            screen_reflow(s, sx, &mut cx, &mut cy, cursor);
        }

        if cy >= (*screen_grid(s)).hsize {
            (*s).cx = cx;
            (*s).cy = cy - (*screen_grid(s)).hsize;
        } else {
            (*s).cx = 0;
            (*s).cy = 0;
        }

        log_debug!(
            "{}: cursor finished at {},{} = {},{}",
            __func__,
            (*s).cx,
            (*s).cy,
            cx,
            cy,
        );

        if !(*s).write_list.is_null() {
            screen_write_make_list(s);
        }
    }
}

/// Resize screen.
pub unsafe fn screen_resize(s: *mut screen, sx: u32, sy: u32, reflow: i32) {
    unsafe {
        screen_resize_cursor(s, sx, sy, reflow, 1, 1);
    }
}

/// Resize screen vertically.
unsafe fn screen_resize_y(s: *mut screen, sy: u32, eat_empty: i32, cy: *mut u32) {
    unsafe {
        let gd = screen_grid(s);

        if sy == 0 {
            fatalx("zero size");
        }
        let oldy = screen_size_y(s);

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
            if eat_empty != 0 {
                let mut available = oldy - 1 - (*s).cy;
                if available > 0 {
                    if available > needed {
                        available = needed;
                    }
                    grid_view_delete_lines(&mut *gd, oldy - available, available, 8);
                }
                needed -= available;
            }

            // Now just increase the history size, if possible, to take
            // over the lines which are left. If history is off, delete
            // lines from the top.
            let mut available = (*s).cy;
            if (*gd).flags & GRID_HISTORY != 0 {
                (*gd).hscrolled += needed;
                (*gd).hsize += needed;
            } else if needed > 0 && available > 0 {
                if available > needed {
                    available = needed;
                }
                grid_view_delete_lines(&mut *gd, 0, available, 8);
                *cy -= available;
            }
        }

        // Resize line array
        let hsize = (*gd).hsize;
        grid_adjust_lines(&mut *gd, hsize + sy);

        // Size increasing
        if sy > oldy {
            let mut needed = sy - oldy;

            // Try to pull as much as possible out of scrolled history, if
            // it is enabled.
            let mut available = (*gd).hscrolled;
            if (*gd).flags & GRID_HISTORY != 0 && available > 0 {
                if available > needed {
                    available = needed;
                }
                (*gd).hscrolled -= available;
                (*gd).hsize -= available;
                // The lines of the history that the screen takes back are not new lines.
                let hsize = (*gd).hsize;
                grid_adjust_lines(&mut *gd, hsize + sy);
            } else {
                available = 0;
            }
            needed -= available;

            // Then fill the rest in with blanks
            for i in ((*gd).hsize + sy - needed)..((*gd).hsize + sy) {
                grid_empty_line(&mut *gd, i, 8);
            }
        }

        // Set the new size, and reset the scroll region
        (*gd).sy = sy;
        (*s).rupper = 0;
        (*s).rlower = screen_size_y(s) - 1;
    }
}

/// Set selection.
pub unsafe fn screen_set_selection(
    s: *mut screen,
    sx: u32,
    sy: u32,
    ex: u32,
    ey: u32,
    rectangle: u32,
    clipx: u32,
    modekeys: modekey,
    gc: *mut grid_cell,
) {
    unsafe {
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
        match (*s).sel.as_deref_mut() {
            Some(sel) => *sel = new,
            None => (*s).sel = Some(Box::new(new)),
        }
    }
}

/// Clear selection.
pub unsafe fn screen_clear_selection(s: *mut screen) {
    unsafe {
        (*s).sel = None;
    }
}

/// Hide selection.
pub unsafe fn screen_hide_selection(s: *mut screen) {
    unsafe {
        if let Some(sel) = (*s).sel.as_deref_mut() {
            sel.hidden = 1;
        }
    }
}

/// Check if cell in selection.
pub unsafe fn screen_check_selection(s: *mut screen, px: u32, py: u32) -> c_int {
    unsafe {
        let sel: *const screen_sel = (*s).sel.as_deref().map_or(null(), |sel| sel);
        let xx: u32;

        if sel.is_null() || (*sel).hidden != 0 {
            return 0;
        }
        if px < (*sel).clipx {
            return 0;
        }

        if (*sel).rectangle != 0 {
            match (*sel).sy.cmp(&(*sel).ey) {
                cmp::Ordering::Less => {
                    // start line < end line -- downward selection.
                    if py < (*sel).sy || py > (*sel).ey {
                        return 0;
                    }
                }
                cmp::Ordering::Greater => {
                    // start line > end line -- upward selection.
                    if py > (*sel).sy || py < (*sel).ey {
                        return 0;
                    }
                }
                cmp::Ordering::Equal => {
                    // starting line == ending line.
                    if py != (*sel).sy {
                        return 0;
                    }
                }
            }

            // Need to include the selection start row, but not the cursor
            // row, which means the selection changes depending on which
            // one is on the left.
            if (*sel).ex < (*sel).sx {
                // Cursor (ex) is on the left.
                if px < (*sel).ex {
                    return 0;
                }

                if px > (*sel).sx {
                    return 0;
                }
            } else {
                // Selection start (sx) is on the left.
                if px < (*sel).sx {
                    return 0;
                }

                if px > (*sel).ex {
                    return 0;
                }
            }
        } else {
            // Like emacs, keep the top-left-most character, and drop the
            // bottom-right-most, regardless of copy direction.
            match (*sel).sy.cmp(&((*sel).ey)) {
                cmp::Ordering::Less => {
                    // starting line < ending line -- downward selection.
                    if py < (*sel).sy || py > (*sel).ey {
                        return 0;
                    }

                    if py == (*sel).sy && px < (*sel).sx {
                        return 0;
                    }

                    if (*sel).modekeys == modekey::MODEKEY_EMACS {
                        xx = if (*sel).ex == 0 { 0 } else { (*sel).ex - 1 };
                    } else {
                        xx = (*sel).ex;
                    }
                    if py == (*sel).ey && px > xx {
                        return 0;
                    }
                }
                cmp::Ordering::Greater => {
                    // starting line > ending line -- upward selection.
                    if py > (*sel).sy || py < (*sel).ey {
                        return 0;
                    }

                    if py == (*sel).ey && px < (*sel).ex {
                        return 0;
                    }

                    if (*sel).modekeys == modekey::MODEKEY_EMACS {
                        // C u_int: wraps when sx is 0 (the test below then returns).
                        xx = (*sel).sx.wrapping_sub(1);
                    } else {
                        xx = (*sel).sx;
                    }
                    if py == (*sel).sy && ((*sel).sx == 0 || px > xx) {
                        return 0;
                    }
                }
                cmp::Ordering::Equal => {
                    // starting line == ending line.
                    if py != (*sel).sy {
                        return 0;
                    }

                    if (*sel).ex < (*sel).sx {
                        // cursor (ex) is on the left
                        if (*sel).modekeys == modekey::MODEKEY_EMACS {
                            xx = (*sel).sx - 1;
                        } else {
                            xx = (*sel).sx;
                        }
                        if px > xx || px < (*sel).ex {
                            return 0;
                        }
                    } else {
                        // selection start (sx) is on the left
                        if (*sel).modekeys == modekey::MODEKEY_EMACS {
                            xx = if (*sel).ex == 0 { 0 } else { (*sel).ex - 1 };
                        } else {
                            xx = (*sel).ex;
                        }
                        if px < (*sel).sx || px > xx {
                            return 0;
                        }
                    }
                }
            }
        }

        1
    }
}

/// Get selected grid cell.
pub unsafe fn screen_select_cell(
    s: *mut screen,
    dst: *mut grid_cell,
    src: *const grid_cell,
) -> bool {
    unsafe {
        let Some(sel) = (*s).sel.as_deref() else {
            return false;
        };
        if sel.hidden != 0 {
            return false;
        }

        memcpy__(dst, &raw const sel.cell);
        if COLOUR_DEFAULT((*dst).fg) {
            (*dst).fg = (*src).fg;
        }
        if COLOUR_DEFAULT((*dst).bg) {
            (*dst).bg = (*src).bg;
        }
        utf8_copy(&mut (*dst).data, &(*src).data);
        (*dst).flags = (*src).flags;

        if (*dst).attr.intersects(grid_attr::GRID_ATTR_NOATTR) {
            (*dst).attr |= (*src).attr & grid_attr::GRID_ATTR_CHARSET;
        } else {
            (*dst).attr |= (*src).attr;
        }
        true
    }
}

/// Reflow wrapped lines.
unsafe fn screen_reflow(s: *mut screen, new_x: u32, cx: *mut u32, cy: *mut u32, cursor: i32) {
    unsafe {
        let mut wx: u32 = 0;
        let mut wy: u32 = 0;

        if cursor != 0 {
            (wx, wy) = grid_wrap_position(&*screen_grid(s), *cx, *cy);
            log_debug!(
                "{}: cursor {},{} is {},{}",
                "screen_reflow",
                *cx,
                *cy,
                wx,
                wy,
            );
        }

        grid_reflow(&mut *screen_grid(s), new_x);

        if cursor != 0 {
            (*cx, *cy) = grid_unwrap_position(&*screen_grid(s), wx, wy);
            log_debug!("{}: new cursor is {},{}", "screen_reflow", *cx, *cy);
        } else {
            *cx = 0;
            *cy = (*screen_grid(s)).hsize;
        }
    }
}

/// Enter alternative screen mode. A copy of the visible screen is saved and the
/// history is not updated.
pub unsafe fn screen_alternate_on(s: *mut screen, gc: *mut grid_cell, cursor: i32) -> bool {
    unsafe {
        if SCREEN_IS_ALTERNATE(s) {
            return false;
        }
        let sx = screen_size_x(s);
        let sy = screen_size_y(s);

        let mut saved = grid_create(sx, sy, 0);
        let hsize = screen_hsize(s);
        grid_duplicate_lines(&mut saved, 0, &*screen_grid(s), hsize, sy);
        (*s).saved_grid = Some(saved);
        if cursor != 0 {
            (*s).saved_cx = (*s).cx;
            (*s).saved_cy = (*s).cy;
        }
        memcpy__(&raw mut (*s).saved_cell, gc);

        #[cfg(feature = "sixel")]
        crate::image_::image_concat(&mut (*s).saved_images, &mut (*s).images);

        grid_view_clear(&mut *screen_grid(s), 0, 0, sx, sy, 8);

        (*s).saved_flags = (*screen_grid(s)).flags;
        (*screen_grid(s)).flags &= !GRID_HISTORY;

        true
    }
}

/// Exit alternate screen mode and restore the copied grid.
pub unsafe fn screen_alternate_off(s: *mut screen, gc: *mut grid_cell, cursor: i32) -> bool {
    unsafe {
        let sx = screen_size_x(s);
        let sy = screen_size_y(s);

        // If the current size is different, temporarily resize to the old size
        // before copying back.
        if let Some(saved) = (*s).saved_grid.as_deref() {
            let (saved_sx, saved_sy) = (saved.sx, saved.sy);
            screen_resize(s, saved_sx, saved_sy, 0);
        }

        // Restore the cursor position and cell. This happens even if not
        // currently in the alternate screen.
        if cursor != 0 && (*s).saved_cx != u32::MAX && (*s).saved_cy != u32::MAX {
            (*s).cx = (*s).saved_cx;
            (*s).cy = (*s).saved_cy;
            if !gc.is_null() {
                memcpy__(gc, &raw const (*s).saved_cell);
            }
        }

        // If not in the alternate screen, do nothing more.
        if !SCREEN_IS_ALTERNATE(s) {
            if (*s).cx > screen_size_x(s) - 1 {
                (*s).cx = screen_size_x(s) - 1;
            }
            if (*s).cy > screen_size_y(s) - 1 {
                (*s).cy = screen_size_y(s) - 1;
            }
            return false;
        }

        // Restore the saved grid.
        let hsize = screen_hsize(s);
        // The screen is in the alternate screen here, so it has a saved grid.
        let Some(saved) = (*s).saved_grid.as_deref() else {
            return false;
        };
        grid_duplicate_lines(&mut *screen_grid(s), hsize, saved, 0, saved.sy);

        // Turn history back on (so resize can use it) and then resize back to
        // the current size.
        if (*s).saved_flags & GRID_HISTORY != 0 {
            (*screen_grid(s)).flags |= GRID_HISTORY;
        }
        screen_resize(s, sx, sy, 1);

        if let Some(saved) = (*s).saved_grid.take() {
            grid_destroy(saved);
        }

        #[cfg(feature = "sixel")]
        {
            crate::image_::image_free_all(&mut (*s).images);
            crate::image_::image_concat(&mut (*s).images, &mut (*s).saved_images);
        }

        if (*s).cx > screen_size_x(s) - 1 {
            (*s).cx = screen_size_x(s) - 1;
        }
        if (*s).cy > screen_size_y(s) - 1 {
            (*s).cy = screen_size_y(s) - 1;
        }

        true
    }
}

/// Get mode as a string.
pub unsafe fn screen_mode_to_string(mode: mode_flag) -> *const u8 {
    const TMP_LEN: usize = 1024;
    static mut TMP: [MaybeUninit<u8>; 1024] = [MaybeUninit::uninit(); 1024];

    unsafe {
        if mode == mode_flag::empty() {
            return c!("NONE");
        }
        if mode.is_all() {
            return c!("ALL");
        }

        *TMP[0].as_mut_ptr().cast() = 0i8;

        if mode.intersects(mode_flag::MODE_CURSOR) {
            strlcat(addr_of_mut!(TMP).cast(), c!("CURSOR,"), TMP_LEN);
        }
        if mode.intersects(mode_flag::MODE_INSERT) {
            strlcat(addr_of_mut!(TMP).cast(), c!("INSERT,"), TMP_LEN);
        }
        if mode.intersects(mode_flag::MODE_KCURSOR) {
            strlcat(addr_of_mut!(TMP).cast(), c!("KCURSOR,"), TMP_LEN);
        }
        if mode.intersects(mode_flag::MODE_KKEYPAD) {
            strlcat(addr_of_mut!(TMP).cast(), c!("KKEYPAD,"), TMP_LEN);
        }
        if mode.intersects(mode_flag::MODE_WRAP) {
            strlcat(addr_of_mut!(TMP).cast(), c!("WRAP,"), TMP_LEN);
        }
        if mode.intersects(mode_flag::MODE_MOUSE_STANDARD) {
            strlcat(addr_of_mut!(TMP).cast(), c!("MOUSE_STANDARD,"), TMP_LEN);
        }
        if mode.intersects(mode_flag::MODE_MOUSE_BUTTON) {
            strlcat(addr_of_mut!(TMP).cast(), c!("MOUSE_BUTTON,"), TMP_LEN);
        }
        if mode.intersects(mode_flag::MODE_CURSOR_BLINKING) {
            strlcat(addr_of_mut!(TMP).cast(), c!("CURSOR_BLINKING,"), TMP_LEN);
        }
        if mode.intersects(mode_flag::MODE_CURSOR_VERY_VISIBLE) {
            strlcat(
                addr_of_mut!(TMP).cast(),
                c!("CURSOR_VERY_VISIBLE,"),
                TMP_LEN,
            );
        }
        if mode.intersects(mode_flag::MODE_CURSOR_BLINKING_SET) {
            strlcat(
                addr_of_mut!(TMP).cast(),
                c!("CURSOR_BLINKING_SET,"),
                TMP_LEN,
            );
        }
        if mode.intersects(mode_flag::MODE_MOUSE_UTF8) {
            strlcat(addr_of_mut!(TMP).cast(), c!("MOUSE_UTF8,"), TMP_LEN);
        }
        if mode.intersects(mode_flag::MODE_MOUSE_SGR) {
            strlcat(addr_of_mut!(TMP).cast(), c!("MOUSE_SGR,"), TMP_LEN);
        }
        if mode.intersects(mode_flag::MODE_BRACKETPASTE) {
            strlcat(addr_of_mut!(TMP).cast(), c!("BRACKETPASTE,"), TMP_LEN);
        }
        if mode.intersects(mode_flag::MODE_FOCUSON) {
            strlcat(addr_of_mut!(TMP).cast(), c!("FOCUSON,"), TMP_LEN);
        }
        if mode.intersects(mode_flag::MODE_MOUSE_ALL) {
            strlcat(addr_of_mut!(TMP).cast(), c!("MOUSE_ALL,"), TMP_LEN);
        }
        if mode.intersects(mode_flag::MODE_ORIGIN) {
            strlcat(addr_of_mut!(TMP).cast(), c!("ORIGIN,"), TMP_LEN);
        }
        if mode.intersects(mode_flag::MODE_CRLF) {
            strlcat(addr_of_mut!(TMP).cast(), c!("CRLF,"), TMP_LEN);
        }
        if mode.intersects(mode_flag::MODE_KEYS_EXTENDED) {
            strlcat(addr_of_mut!(TMP).cast(), c!("KEYS_EXTENDED,"), TMP_LEN);
        }
        if mode.intersects(mode_flag::MODE_KEYS_EXTENDED_2) {
            strlcat(addr_of_mut!(TMP).cast(), c!("KEYS_EXTENDED_2,"), TMP_LEN);
        }
        if mode.intersects(mode_flag::MODE_THEME_UPDATES) {
            strlcat(addr_of_mut!(TMP).cast(), c!("THEME_UPDATES,"), TMP_LEN);
        }
        if mode.intersects(mode_flag::MODE_SYNC) {
            strlcat(addr_of_mut!(TMP).cast(), c!("SYNC,"), TMP_LEN);
        }

        let len = strlen(addr_of!(TMP).cast());
        if len > 0 {
            *TMP[len - 1].as_mut_ptr().cast() = 0i8;
        }
        &raw mut TMP as *mut u8
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // After `screen_take` only the result holds the grids. A copy of the grid would cost time and
    // the grid that `screen_init` then overwrites would never be freed.
    #[test]
    fn a_screen_taken_out_owns_the_same_grid() {
        // SAFETY: all zero bytes are a screen (see `screen`); the grid is set here.
        let mut s: screen = unsafe { std::mem::zeroed() };
        s.grid = Some(grid_create(5, 2, 0));
        s.saved_grid = Some(grid_create(5, 2, 0));
        let grid: *const grid = s.grid.as_deref().unwrap();
        let saved: *const grid = s.saved_grid.as_deref().unwrap();

        // SAFETY: `s` is a screen.
        let old = unsafe { screen_take(&raw mut s) };
        assert!(s.grid.is_none() && s.saved_grid.is_none());
        assert!(std::ptr::eq(old.grid.as_deref().unwrap(), grid));
        assert!(std::ptr::eq(old.saved_grid.as_deref().unwrap(), saved));
    }

    // After `screen_take` only the copy holds the tab stops and the selection.
    #[test]
    fn a_screen_taken_out_owns_the_tab_stops() {
        // SAFETY: all zero bytes are a screen (see `screen`); the fields that matter are set here.
        let mut s: screen = unsafe { std::mem::zeroed() };
        s.tabs = Some(Box::new(BitStr::new(80)));
        let tabs: *const BitStr = s.tabs.as_deref().unwrap();

        // SAFETY: `s` is a screen.
        let old = unsafe { screen_take(&raw mut s) };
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
        let mut gc = GRID_DEFAULT_CELL;
        // SAFETY: `s` is a screen, and `gc` is a grid cell.
        unsafe {
            screen_set_selection(
                &raw mut s,
                1,
                2,
                3,
                4,
                1,
                0,
                modekey::MODEKEY_VI,
                &raw mut gc,
            );
        }
        assert!(s.sel.is_some());
        // SAFETY: `s` is a screen.
        unsafe { screen_hide_selection(&raw mut s) };
        assert_eq!(s.sel.as_ref().map(|sel| sel.hidden), Some(1));
        // SAFETY: `s` is a screen. A new selection shows the selection again.
        unsafe {
            screen_set_selection(
                &raw mut s,
                5,
                6,
                7,
                8,
                0,
                0,
                modekey::MODEKEY_VI,
                &raw mut gc,
            );
        }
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
        assert_eq!(
            unsafe { CStr::from_ptr(s.title_ptr().cast()) }.to_bytes(),
            b""
        );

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
        assert_eq!(
            unsafe { CStr::from_ptr(s.path_ptr().cast()) }.to_bytes(),
            b"/tmp/a\\\\b"
        );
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

    /// The text of `mode` (it is in a static buffer, so one test uses this function).
    fn mode_text(mode: mode_flag) -> String {
        // SAFETY: the pointer is a C string in a static buffer, and it is copied at once.
        unsafe { CStr::from_ptr(screen_mode_to_string(mode).cast()) }
            .to_str()
            .unwrap()
            .to_owned()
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
