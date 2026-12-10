// Copyright (c) 2017 Nicholas Marriott <nicholas.marriott@gmail.com>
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
#![deny(clippy::undocumented_unsafe_blocks)]

use std::rc::Rc;

use crate::options_::{OptionsOwner, options_owner_ptr};
use crate::*;

/// The data that a mode keeps for an item of its tree: a place in a list or an ID. The tree only
/// keeps it and gives it back to the mode.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub struct ItemData(u64);

impl ItemData {
    /// The data of an item that a mode finds by a number (its place in a list, or an ID).
    pub fn new(number: u64) -> Self {
        Self(number)
    }

    /// The number of data that `new` made.
    pub fn number(self) -> u64 {
        self.0
    }
}

/// The context that the tree draws in: it writes to the screen of the tree, and a mode draws the
/// preview of an item in a part of it. The context has no pane and no callback, so it never
/// reaches a terminal or another object (see `ScreenWriter`, which has the same kind of context).
/// It holds the screen for its whole life (the borrow) and stops when it is dropped.
pub struct TreeCtx<'a> {
    ctx: screen_write_ctx,
    screen: std::marker::PhantomData<&'a mut screen>,
}

/// The text that the screen draws of the bytes of a C string, as a string: the bytes of a UTF-8
/// character stay, a byte that is not part of one is dropped (with the bytes that its sequence
/// takes), and a character that the end of the text cuts ends the text. The other bytes stay.
fn mode_tree_drawn_text(bytes: &[u8]) -> String {
    let bytes = until_nul(bytes);
    let mut kept = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while let Some(&ch) = bytes.get(i) {
        let mut ud = utf8_data::default();
        if ch > 0x7f && utf8_open(&mut ud, ch) == utf8_state::UTF8_MORE {
            let start = i;
            i += 1;
            if bytes.len() - i < usize::from(ud.size) - 1 {
                break;
            }
            let mut more;
            while {
                more = utf8_append(&mut ud, bytes[i]);
                more == utf8_state::UTF8_MORE
            } {
                i += 1;
            }
            i += 1;
            if more == utf8_state::UTF8_DONE {
                kept.extend_from_slice(&bytes[start..i]);
            }
            continue;
        }
        if ch <= 0x7f {
            kept.push(ch);
        }
        i += 1;
    }
    String::from_utf8_lossy(&kept).into_owned()
}

/// A C string from bytes: it ends at the first NUL byte.
fn mode_tree_cstring(bytes: &[u8]) -> CString {
    CString::new(until_nul(bytes)).unwrap_or_default()
}

impl<'a> TreeCtx<'a> {
    /// Start writing to the screen of a tree. This panics if the screen has no grid: the screen of
    /// a live tree comes from `screen_init`.
    fn start(s: &'a mut screen) -> Self {
        s.grid();
        // SAFETY: all zero bytes are a valid context (`screen_write_init` sets it to zero bytes
        // too).
        let mut ctx: screen_write_ctx = unsafe { zeroed() };
        // SAFETY: `ctx` is valid for writes, and `s` is a screen with a grid (checked above) that
        // the context keeps borrowed until it is dropped, so nothing else changes or frees it.
        unsafe { screen_write_start(&raw mut ctx, s) };
        Self {
            ctx,
            screen: std::marker::PhantomData,
        }
    }

    /// The screen that the context writes to.
    fn screen(&self) -> &screen {
        // SAFETY: `ctx.s` is the screen that the context borrows for `'a` (set by `start`).
        unsafe { &*self.ctx.s }
    }

    /// The screen that the context writes to, to change.
    fn screen_mut(&mut self) -> &mut screen {
        // SAFETY: as for `screen`, and `&mut self` means that no other reference of it is live.
        unsafe { &mut *self.ctx.s }
    }

    /// The width and the height of the screen.
    fn size(&self) -> (u32, u32) {
        (self.screen().grid().sx, self.screen().grid().sy)
    }

    /// The column and the line of the cursor of the screen.
    pub fn cursor(&self) -> (u32, u32) {
        (self.screen().cx, self.screen().cy)
    }

    /// Move the cursor to a column and a line of the screen.
    pub fn cursor_move(&mut self, x: i32, y: i32) {
        // SAFETY: the context is one that `start` made, with a screen that has a grid.
        unsafe { screen_write_cursormove(&raw mut self.ctx, x, y, 0) };
    }

    /// Clear the screen with a background colour.
    fn clear_screen(&mut self, bg: u32) {
        // SAFETY: as for `cursor_move`.
        unsafe { screen_write_clearscreen(&raw mut self.ctx, bg) };
    }

    /// Clear from the cursor to the end of the line.
    fn clear_end_of_line(&mut self, bg: u32) {
        // SAFETY: as for `cursor_move`.
        unsafe { screen_write_clearendofline(&raw mut self.ctx, bg) };
    }

    /// Clear `nx` cells from the cursor.
    pub fn clear_characters(&mut self, nx: u32, bg: u32) {
        // SAFETY: as for `cursor_move`.
        unsafe { screen_write_clearcharacter(&raw mut self.ctx, nx, bg) };
    }

    /// Draw a box of `nx` by `ny` cells with the cursor at its corner.
    pub fn draw_box(&mut self, nx: u32, ny: u32, gc: &grid_cell) {
        // SAFETY: as for `cursor_move`.
        unsafe {
            screen_write_box(
                &raw mut self.ctx,
                nx,
                ny,
                box_lines::BOX_LINES_DEFAULT,
                gc,
                None,
            );
        }
    }

    /// Write text at the cursor with a cell.
    pub fn puts(&mut self, gc: &grid_cell, text: &str) {
        // SAFETY: as for `cursor_move`.
        unsafe {
            screen_write_puts!(&raw mut self.ctx, gc, "{}", text);
        }
    }

    /// Write bytes at the cursor with a cell, as `screen_write_puts` writes a C string: a byte
    /// that is not part of a UTF-8 character is dropped, and a character that the bytes cut is the
    /// end of the text (the screen does not draw U+FFFD for them).
    pub fn puts_bytes(&mut self, gc: &grid_cell, text: &[u8]) {
        self.puts(gc, &mode_tree_drawn_text(text));
    }

    /// Write text that wraps over lines, `width` cells wide from the column `cx`, for at most
    /// `lines` lines, as `screen_write_text` writes a C string. The text ends at the first NUL
    /// byte, and a byte that is not part of a UTF-8 character is a cell of its own (it reaches the
    /// terminal as it is). The result is false if the text did not fit.
    pub fn text(
        &mut self,
        cx: u32,
        width: u32,
        lines: u32,
        more: bool,
        gc: &grid_cell,
        text: &[u8],
    ) -> bool {
        let chars = utf8_from_bytes(until_nul(text));
        let is = |i: usize, ch: u8| chars.get(i).is_some_and(|t| t.size == 1 && t.data[0] == ch);
        let mut cell = *gc;
        let cy = self.screen().cy;
        let mut idx = 0;

        let mut left = (cx + width) - self.screen().cx;
        loop {
            // Find the end of what can fit on the line.
            let mut at = 0;
            let mut end = idx;
            while let Some(t) = chars.get(end) {
                if is(end, b'\n') {
                    break;
                }
                if at + t.width as u32 > left {
                    break;
                }
                at += t.width as u32;
                end += 1;
            }

            // If we're on a space, that's the end. If not, walk back to try and find one.
            let next = if end >= chars.len() {
                end
            } else if is(end, b'\n') || is(end, b' ') {
                end + 1
            } else {
                let mut i = end;
                while i > idx {
                    if is(i, b' ') {
                        break;
                    }
                    i -= 1;
                }
                if i != idx {
                    end = i;
                    i + 1
                } else {
                    end
                }
            };

            // Print the line.
            for t in chars.get(idx..end).unwrap_or_default() {
                utf8_copy(&mut cell.data, t);
                // SAFETY: as for `cursor_move`. The cell is valid for the call.
                unsafe { screen_write_cell(&raw mut self.ctx, &cell) };
            }

            // If at the bottom, stop.
            idx = next;
            if self.screen().cy == cy + lines - 1 || idx >= chars.len() {
                break;
            }

            self.cursor_move(cx as i32, self.screen().cy as i32 + 1);
            left = width;
        }

        // Fail if on the last line and there is more to come or at the end, or if the text was
        // not entirely consumed.
        if (self.screen().cy == cy + lines - 1 && (!more || self.screen().cx == cx + width))
            || idx < chars.len()
        {
            return false;
        }

        // If no more to come, move to the next line. Otherwise, leave on the same line (except if
        // at the end).
        if !more || self.screen().cx == cx + width {
            self.cursor_move(cx as i32, self.screen().cy as i32 + 1);
        }
        true
    }

    /// Write one byte at the cursor with a cell.
    pub fn putc(&mut self, gc: &grid_cell, ch: u8) {
        // SAFETY: as for `cursor_move`.
        unsafe { screen_write_putc(&raw mut self.ctx, gc, ch) };
    }

    /// Draw a format that is expanded already, `available` cells wide, at the cursor, with a cell
    /// as the base.
    pub fn draw_format(
        &mut self,
        base: &grid_cell,
        available: u32,
        text: &[u8],
        default_colours: i32,
    ) {
        // SAFETY: as for `cursor_move`.
        unsafe {
            format_draw(
                &raw mut self.ctx,
                base,
                available,
                text,
                null_mut(),
                default_colours,
            );
        }
    }

    /// Write text at the cursor with the default cell, and stop after `max` cells.
    pub fn put(&mut self, max: isize, text: &[u8]) {
        // SAFETY: as for `cursor_move`.
        unsafe {
            screen_write_nputs!(
                &raw mut self.ctx,
                max,
                &raw const GRID_DEFAULT_CELL,
                "{}",
                _b(text)
            );
        }
    }

    /// Draw a format that is expanded already, `sx` cells wide, at the cursor.
    pub fn format_line(&mut self, sx: u32, text: &[u8]) {
        self.draw_format(&GRID_DEFAULT_CELL, sx, text, 0);
    }

    /// Draw a preview of a pane, `nx` by `ny` cells, at the cursor.
    pub fn preview(&mut self, pane: PaneId, nx: u32, ny: u32) {
        let wp = pane_ptr_any(pane);
        if wp.is_null() {
            return;
        }
        // SAFETY: the context is as for `cursor_move`, and the pane is in the table.
        unsafe { screen_write_preview(&raw mut self.ctx, &raw mut (*wp).base, nx, ny) };
    }

    /// Draw a line of `nx` cells to the right of the cursor, in the border style of a window.
    pub fn hline(&mut self, nx: u32, window: WindowId) {
        self.hline_cell(nx, &tree_border_cell(window));
    }

    /// Draw a line of `nx` cells to the right of the cursor with a cell.
    pub fn hline_cell(&mut self, nx: u32, gc: &grid_cell) {
        // SAFETY: as for `cursor_move`.
        unsafe {
            screen_write_hline(
                &raw mut self.ctx,
                nx,
                0,
                0,
                box_lines::BOX_LINES_DEFAULT,
                gc,
            );
        }
    }

    /// Draw a line of `ny` cells below the cursor, in the border style of a window.
    pub fn vline(&mut self, ny: u32, window: WindowId) {
        self.vline_cell(ny, &tree_border_cell(window));
    }

    /// Draw a line of `ny` cells below the cursor with a cell.
    pub fn vline_cell(&mut self, ny: u32, gc: &grid_cell) {
        // SAFETY: as for `cursor_move`.
        unsafe { screen_write_vline(&raw mut self.ctx, ny, 0, 0, gc) };
    }

    /// Copy `ny` lines of the status line of a client to the cursor, `nx` cells wide.
    pub fn copy_status(&mut self, client: ClientId, nx: u32, ny: u32) {
        let c = client_ptr_any(client);
        if c.is_null() {
            return;
        }
        // SAFETY: the context is as for `cursor_move`, and the client is in the table.
        unsafe {
            screen_write_fast_copy(&raw mut self.ctx, &raw mut (*c).status.screen, 0, 0, nx, ny);
        }
    }

    /// The context for a mode that draws with raw pointers (adapter for those modes).
    pub fn as_ptr(&mut self) -> *mut screen_write_ctx {
        &raw mut self.ctx
    }
}

impl Drop for TreeCtx<'_> {
    fn drop(&mut self) {
        // SAFETY: as for `cursor_move`.
        unsafe { screen_write_stop(&raw mut self.ctx) };
    }
}

/// The cell with a style option of a window (the default cell if the window is gone).
fn tree_style_cell(window: Option<WindowId>, name: *const u8) -> grid_cell {
    let mut gc = GRID_DEFAULT_CELL;
    let w = window.map_or(null_mut(), window_ptr_any);
    if !w.is_null() {
        // SAFETY: the window is in the table, so its pointer and its options are valid, and the
        // name is a C string of the caller.
        unsafe { style_apply(&raw mut gc, (*w).options_ptr(), name, null_mut()) };
    }
    gc
}

/// The cell with the style `tree-mode-border-style` of a window.
fn tree_border_cell(window: WindowId) -> grid_cell {
    tree_style_cell(Some(window), c!("tree-mode-border-style"))
}

/// The object whose options give a style or a format to a preview.
#[derive(Clone, Copy)]
pub enum StyleOwner {
    Window(WindowId),
    Pane(PaneId),
}

/// The cell with a style option of a window or of a pane (the default cell if the object is gone).
/// `ft` expands the formats in the style.
pub fn tree_style_cell_of(owner: StyleOwner, name: &str, ft: Option<&FormatTree>) -> grid_cell {
    let mut gc = GRID_DEFAULT_CELL;
    let oo = with_state(|st| match owner {
        StyleOwner::Window(w) => st.windows.with_any(w, window::options_ptr),
        StyleOwner::Pane(wp) => st.panes.with_any(wp, window_pane::options_ptr),
    })
    .filter(|oo| !oo.is_null());
    let (Some(oo), Ok(name)) = (oo, CString::new(name)) else {
        return gc;
    };
    // SAFETY: the options are those of an object of the table, which stays while this runs, and
    // the name is a C string. The format tree is valid as long as `ft` is borrowed.
    unsafe {
        style_apply(
            &raw mut gc,
            oo,
            name.as_ptr().cast(),
            ft.map_or(null_mut(), FormatTree::as_ptr),
        );
    }
    gc
}

/// The cell with a style (or colour) option of the options of an owner (the default cell if the
/// owner is gone). `ft` expands the formats in the style.
pub fn options_style_cell(owner: OptionsOwner, name: &[u8], ft: Option<&FormatTree>) -> grid_cell {
    let mut gc = GRID_DEFAULT_CELL;
    let (Some(oo), Ok(name)) = (options_owner_ptr(owner), CString::new(name)) else {
        return gc;
    };
    // SAFETY: the options are those of an owner that is in the table (or a global set), which
    // stays while this runs, and the name is a C string. The format tree is valid as long as `ft`
    // is borrowed.
    unsafe {
        style_apply(
            &raw mut gc,
            oo,
            name.as_ptr().cast(),
            ft.map_or(null_mut(), FormatTree::as_ptr),
        );
    }
    gc
}

/// The value of a flag as bytes (the last one if it is given more than once), or the default.
pub fn mode_tree_flag_or_default(args: Option<&args>, flag: u8, default: &str) -> Vec<u8> {
    args.filter(|args| args.has(flag))
        .and_then(|args| args.flag_values(flag).last())
        .map_or_else(
            || default.as_bytes().to_vec(),
            |value| value.as_string().to_bytes().to_vec(),
        )
}

/// Set the name of the view of the tree of a mode, shown in the title of the box.
pub fn mode_tree_view_name_id(mode: ModeId, name: &'static str) {
    mode_tree_with_mut(mode, |t| t.view_name = Some(name));
}

/// Ask for a redraw of a pane.
pub fn mode_tree_redraw_pane(pane: PaneId) {
    with_state(|st| {
        st.panes
            .with_mut(pane, |wp| wp.flags |= window_pane_flags::PANE_REDRAW)
    });
}

/// What a mode gives to its tree: the items, the preview and the answers that the keys need. A
/// function that a mode does not need keeps its default. Each one gets the ID of the mode and
/// finds the data of the mode in a short scope; the tree calls none of them inside a scope.
pub trait ModeTreeOps {
    /// Add the items of the tree (with `mode_tree_add_id`). `tag` is the tag of the item that stays
    /// current if it is still there; the mode can change it.
    fn build(&self, mode: ModeId, crit: &mut sort_criteria, tag: &mut u64, filter: Option<&[u8]>);

    /// Does the mode draw a preview of an item?
    fn has_draw(&self) -> bool {
        false
    }

    /// Draw the preview of an item, `sx` by `sy` cells at the cursor of the context.
    fn draw(&self, mode: ModeId, item: ItemData, ctx: &mut TreeCtx<'_>, sx: u32, sy: u32) {
        _ = (mode, item, ctx, sx, sy);
    }

    /// Does the item match the text? None: the mode has no test, and the tree compares the name.
    fn search(&self, mode: ModeId, item: ItemData, text: &[u8], icase: bool) -> Option<bool> {
        _ = (mode, item, text, icase);
        None
    }

    /// A key of the menu of the tree.
    fn menu(&self, mode: ModeId, client: Option<ClientId>, key: key_code) {
        _ = (mode, client, key);
    }

    /// The height of the preview of the tree, if the mode has a fixed one.
    fn height(&self, mode: ModeId, sy: u32) -> Option<u32> {
        _ = (mode, sy);
        None
    }

    /// The key of the item on a line. None: the mode has no keys, and the tree numbers the first
    /// lines.
    fn key(&self, mode: ModeId, item: ItemData, line: u32) -> Option<key_code> {
        _ = (mode, item, line);
        None
    }

    /// Swap two items that are next to each other (the sort order is passed because windows keep
    /// no sort state). None: the mode does not swap items.
    fn swap(
        &self,
        mode: ModeId,
        a: ItemData,
        b: ItemData,
        crit: &mut sort_criteria,
    ) -> Option<bool> {
        _ = (mode, a, b, crit);
        None
    }

    /// Set the list of sort orders of the mode, and the order if there is none.
    fn sort(&self, crit: &mut sort_criteria) {
        _ = crit;
    }

    /// The help of the mode: the width it needs (0 for the default), the name of an item (for %1
    /// in the lines) and the lines.
    fn help(&self) -> Option<(u32, &'static str, &'static [&'static str])> {
        None
    }
}

#[repr(C)]
#[derive(Copy, Clone, Eq, PartialEq)]
enum mode_tree_search_dir {
    MODE_TREE_SEARCH_FORWARD,
    MODE_TREE_SEARCH_BACKWARD,
}

#[repr(C)]
#[derive(Copy, Clone, Eq, PartialEq)]
enum mode_tree_preview {
    MODE_TREE_PREVIEW_OFF,
    MODE_TREE_PREVIEW_NORMAL,
    MODE_TREE_PREVIEW_BIG,
}

/// The place of an item in the items of a tree (the handle that the mode code keeps for the
/// parent of the items that it adds). It is valid until the item is removed, or until the next
/// build of the tree.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub struct mode_tree_item_id(u32);

/// The items of a tree: a table with the items in the order of their adding, and the roots in the
/// order of the tree. An item keeps its children in order. A removed item leaves an empty place.
#[derive(Default)]
pub struct mode_tree_list {
    items: Vec<Option<mode_tree_item>>,
    roots: Vec<mode_tree_item_id>,
}

impl mode_tree_list {
    fn get(&self, id: mode_tree_item_id) -> &mode_tree_item {
        self.items[id.0 as usize]
            .as_ref()
            .expect("the item is in the tree")
    }

    fn try_get(&self, id: mode_tree_item_id) -> Option<&mode_tree_item> {
        self.items.get(id.0 as usize)?.as_ref()
    }

    fn get_mut(&mut self, id: mode_tree_item_id) -> &mut mode_tree_item {
        self.items[id.0 as usize]
            .as_mut()
            .expect("the item is in the tree")
    }

    /// The siblings of an item, and the item itself (the children of its parent, or the roots).
    fn siblings(&self, id: mode_tree_item_id) -> &[mode_tree_item_id] {
        match self.get(id).parent {
            Some(parent) => &self.get(parent).children,
            None => &self.roots,
        }
    }

    /// The first item with a tag (the parent before its children, in tree order).
    fn find(&self, tag: u64) -> Option<mode_tree_item_id> {
        self.find_in(&self.roots, tag)
    }

    fn find_in(&self, list: &[mode_tree_item_id], tag: u64) -> Option<mode_tree_item_id> {
        list.iter().copied().find_map(|id| {
            let item = self.get(id);
            if item.tag == tag {
                return Some(id);
            }
            self.find_in(&item.children, tag)
        })
    }

    /// Add an item at the end of the children of `parent`, or of the roots.
    fn add(
        &mut self,
        parent: Option<mode_tree_item_id>,
        item: mode_tree_item,
    ) -> mode_tree_item_id {
        let id = mode_tree_item_id(self.items.len() as u32);
        self.items.push(Some(item));
        match parent {
            Some(parent) => self.get_mut(parent).children.push(id),
            None => self.roots.push(id),
        }
        id
    }

    /// Take an item and its children out of the tree.
    fn remove(&mut self, id: mode_tree_item_id) {
        let siblings = match self.get(id).parent {
            Some(parent) => &mut self.get_mut(parent).children,
            None => &mut self.roots,
        };
        siblings.retain(|&sibling| sibling != id);
        self.free(id);
    }

    fn free(&mut self, id: mode_tree_item_id) {
        if let Some(item) = self.items[id.0 as usize].take() {
            for child in item.children {
                self.free(child);
            }
        }
    }

    /// The item after this one in its siblings.
    fn next(&self, id: mode_tree_item_id) -> Option<mode_tree_item_id> {
        let siblings = self.siblings(id);
        let at = siblings.iter().position(|&sibling| sibling == id)?;
        siblings.get(at + 1).copied()
    }

    /// The item before this one in its siblings.
    fn prev(&self, id: mode_tree_item_id) -> Option<mode_tree_item_id> {
        let siblings = self.siblings(id);
        let at = siblings.iter().position(|&sibling| sibling == id)?;
        at.checked_sub(1).map(|at| siblings[at])
    }

    /// The last item of the subtree of the last of `list` (the last line that a fully expanded
    /// tree shows), or none if `list` is empty.
    fn last_leaf(&self, list: &[mode_tree_item_id]) -> Option<mode_tree_item_id> {
        let mut last = *list.last()?;
        while let Some(&child) = self.get(last).children.last() {
            last = child;
        }
        Some(last)
    }
}

#[repr(C)]
pub struct mode_tree_data {
    /// The ID of the mode that owns the tree: the key of the tree in the table `mode_trees`. The
    /// tree is live until the mode frees it, and it stays in the table while a reference to it
    /// remains.
    id: ModeId,
    zoomed: i32,

    /// The pane of the tree.
    pane: PaneId,
    menu: &'static [menu_item],
    /// What the mode gives to the tree. A call clones it out of the tree first, so the tree is not
    /// borrowed while the mode runs.
    ops: Rc<dyn ModeTreeOps>,

    sort_crit: sort_criteria,
    /// The name of the view, shown in the title of the box (a client mode has a preview and an info
    /// view).
    view_name: Option<&'static str>,

    children: mode_tree_list,
    saved: mode_tree_list,

    line_list: Vec<mode_tree_line>,

    depth: u32,
    maxdepth: u32,

    width: u32,
    height: u32,

    offset: u32,
    current: u32,

    /// The screen of the tree, which the pane of the mode shows. The draw has it open while the mode
    /// draws a preview, with no scope of the table open.
    screen: Rc<std::cell::RefCell<screen>>,
    /// The prompt of the mode, drawn over its last line (the first one when the status line is
    /// at the top). The mode holds a reference while there is a prompt: `mode_tree_clear_prompt`
    /// is the only place that frees it.
    prompt: Option<PromptId>,
    prompt_cx: u32,
    prompt_top: bool,

    preview: mode_tree_preview,
    /// The text of the last search (none: no search). It never has a NUL byte.
    search: Option<Vec<u8>>,
    /// The filter of the items (none: no filter). It never has a NUL byte.
    filter: Option<Vec<u8>>,
    no_matches: i32,
    search_dir: mode_tree_search_dir,
    search_icase: bool,
    help: bool,
}

impl mode_tree_data {
    /// The item of a line.
    fn line_item(&self, line: usize) -> &mode_tree_item {
        self.children.get(self.line_list[line].item)
    }

    /// The line of the first item with a tag.
    fn line_of_tag(&self, tag: u64) -> Option<usize> {
        self.line_list
            .iter()
            .position(|line| self.children.get(line.item).tag == tag)
    }

    /// Move the offset so that the current line is on the screen, and so that the list leaves no
    /// empty lines at the bottom.
    fn check_selected(&mut self) {
        let line_size = self.line_list.len() as u32;

        if self.height == 0 {
            return;
        }

        // If the list has shrunk, do not leave empty lines at the bottom.
        if line_size <= self.height {
            self.offset = 0;
        } else if self.offset > line_size - self.height {
            self.offset = line_size - self.height;
        }

        // If the current line would now be off screen move the offset so it is
        // visible.
        if self.current < self.offset {
            self.offset = self.current;
        } else if self.current > self.offset + self.height - 1 {
            self.offset = self.current - self.height + 1;
        }
    }

    /// Move the current line up. At the first line it goes to the last one if `wrap`.
    fn up(&mut self, wrap: bool) {
        if self.line_list.is_empty() {
            return;
        }
        if self.current == 0 {
            if wrap {
                self.current = self.line_list.len() as u32 - 1;
                if self.line_list.len() as u32 >= self.height {
                    self.offset = self.line_list.len() as u32 - self.height;
                }
            }
        } else {
            self.current -= 1;
            if self.current < self.offset {
                self.offset -= 1;
            }
        }
    }

    /// Move the current line down. At the last line it goes to the first one if `wrap`, and if not
    /// the result is false.
    fn down(&mut self, wrap: bool) -> bool {
        if self.line_list.is_empty() {
            return false;
        }
        if self.current == self.line_list.len() as u32 - 1 {
            if wrap {
                self.current = 0;
                self.offset = 0;
            } else {
                return false;
            }
        } else {
            self.current += 1;
            if self.current > (self.offset + self.height).wrapping_sub(1) {
                self.offset += 1;
            }
        }

        true
    }

    /// Make the line of the item with a tag the current one. The result is false if no line has
    /// the tag (the current line stays, but it is moved to the last line if it is past it).
    fn set_current(&mut self, tag: u64) -> bool {
        if let Some(found) = self.line_of_tag(tag) {
            self.current = found as u32;
            self.check_selected();
            return true;
        }
        let line_size = self.line_list.len() as u32;
        if self.current >= line_size {
            if line_size == 0 {
                return false;
            }
            self.current = line_size - 1;
            self.check_selected();
        }
        false
    }

    /// Open the item on a line, if it is closed. The result is true if it was.
    fn expand_line(&mut self, line: usize) -> bool {
        match self.line_list.get(line) {
            Some(line) if !self.children.get(line.item).expanded => {
                let id = line.item;
                self.children.get_mut(id).expanded = true;
                true
            }
            _ => false,
        }
    }

    /// The number of tagged items on the lines.
    fn count_tagged(&self) -> u32 {
        self.line_list
            .iter()
            .filter(|line| self.children.get(line.item).tagged != 0)
            .count() as u32
    }

    /// The name of the item on the current line (none if there are no lines).
    fn current_name(&self) -> Option<Vec<u8>> {
        let line = self.line_list.get(self.current as usize)?;
        Some(self.children.get(line.item).name.to_bytes().to_vec())
    }

    /// The width and the height of the screen of the tree.
    fn screen_size(&self) -> (u32, u32) {
        let screen = self.screen.borrow();
        (screen.grid().sx, screen.grid().sy)
    }

    /// Make the lines of the items `ids` (and of the children of those that are open), at a depth.
    /// `keyed` gets the items in the order in which their keys are asked for: the key of an item
    /// is asked for after the lines of its children, with the data of the item and its line.
    fn build_lines(
        &mut self,
        ids: &[mode_tree_item_id],
        depth: u32,
        keyed: &mut Vec<(mode_tree_item_id, ItemData, u32)>,
    ) {
        let mut flat = 1;

        self.depth = depth;
        if depth > self.maxdepth {
            self.maxdepth = depth;
        }
        for &id in ids {
            self.line_list.push(mode_tree_line {
                item: id,
                depth,
                last: (Some(&id) == ids.last()) as i32,
                flat: 0,
            });

            let line = self.line_list.len() as u32 - 1;
            let item = self.children.get_mut(id);
            item.line = line;
            if !item.children.is_empty() {
                flat = 0;
            }
            if item.expanded {
                let children = item.children.clone();
                self.build_lines(&children, depth + 1, keyed);
            }

            keyed.push((id, self.children.get(id).itemdata, line));
        }
        for &id in ids {
            for line in &mut self.line_list {
                if line.item == id {
                    line.flat = flat;
                }
            }
        }
    }

    /// Set the height of the list: `fixed` is the height of the preview if the mode has one.
    fn set_height(&mut self, fixed: Option<u32>) {
        let sy = self.screen_size().1;

        if let Some(height) = fixed {
            if height < sy {
                self.height = sy - height;
            }
        } else if self.preview == mode_tree_preview::MODE_TREE_PREVIEW_NORMAL {
            self.height = (sy / 3) * 2;
            if self.height > self.line_list.len() as u32 {
                self.height = sy / 2;
            }
            if self.height < 10 {
                self.height = sy;
            }
        } else if self.preview == mode_tree_preview::MODE_TREE_PREVIEW_BIG {
            self.height = sy / 4;
            if self.height > self.line_list.len() as u32 {
                self.height = self.line_list.len() as u32;
            }
            if self.height < 2 {
                self.height = 2;
            }
        } else {
            self.height = sy;
        }
        if sy - self.height < 2 {
            self.height = sy;
        }
    }

    /// Add an item at the end of the children of `parent` (or of the roots), with data and text
    /// that are already made. The item keeps the expanded state and the tag mark that the item with
    /// the same tag had before the build.
    fn add(
        &mut self,
        parent: Option<mode_tree_item_id>,
        itemdata: ItemData,
        tag: u64,
        name: &[u8],
        text: Option<CString>,
        expanded: Option<bool>,
    ) -> mode_tree_item_id {
        // log_debug("%s: %llu, %s %s", __func__, (unsigned long long)tag, name, (text == NULL ? "" : text));

        // A name that has a NUL byte ends there, as the C string of the item did.
        let name = CString::new(until_nul(name)).unwrap_or_default();

        let mut item = mode_tree_item {
            parent,
            itemdata,
            line: 0,
            key: KEYC_NONE,
            keystr: None,
            tag,
            name,
            text,
            expanded: false,
            tagged: 0,
            draw_as_parent: 0,
            no_tag: 0,
            align: 0,
            children: Vec::new(),
        };

        if let Some(saved) = self.saved.find(tag) {
            let saved = self.saved.get(saved);
            if parent.is_none_or(|parent| self.children.get(parent).expanded) {
                item.tagged = saved.tagged;
            }
            item.expanded = saved.expanded;
        } else {
            item.expanded = expanded.unwrap_or(true);
        }

        self.children.add(parent, item)
    }
}

pub struct mode_tree_item {
    parent: Option<mode_tree_item_id>,
    itemdata: ItemData,
    line: u32,

    key: key_code,
    /// The name of the key, if there is a key.
    keystr: Option<CString>,

    tag: u64,
    name: CString,
    text: Option<CString>,

    expanded: bool,
    tagged: i32,

    draw_as_parent: i32,
    no_tag: i32,
    align: i32,

    children: Vec<mode_tree_item_id>,
}

struct mode_tree_line {
    item: mode_tree_item_id,
    depth: u32,
    last: i32,
    flat: i32,
}

/// A reference to the tree of a mode: the tree stays in the table (also when its mode has freed it)
/// until the reference is dropped.
#[derive(Copy, Clone)]
struct TreeRef(ModeId);

impl Counted for TreeRef {
    fn add_ref(self, _from: &'static str) {
        mode_tree_add_ref(self.0);
    }

    fn remove_ref(self, _from: &'static str) {
        mode_tree_remove_ref_id(self.0);
    }
}

/// What the menu of a tree keeps while it is shown, and gives to its function when a key is chosen
/// (the function owns it). The fields drop in this order: the client, then the tree.
struct TreeMenu {
    client: Held<ClientId>,
    tree: Held<TreeRef>,
    /// The line of the tree that the menu is for.
    line: u32,
}

/// The style of the prefix of a line: grey on the default background. The selected line is drawn
/// with the default colours of its style, so it has the colours of the mode instead.
macro_rules! mode_tree_prefix_style {
    () => {
        "#[fg=themelightgrey]#[bg=default]#[noacs]"
    };
}

/// The format of the prefix of a line (NUL terminated): the key, the lines of the tree and the
/// + or - of an item with children.
const MODE_TREE_PREFIX_FORMAT: &str = concat!(
    mode_tree_prefix_style!(),
    "#{p/#{mode_tree_key_width}:",
    "#{?#{!=:#{mode_tree_key},},(#{mode_tree_key}),}}",
    "#{R:#{?mode_tree_parent_last,    ,",
    "#[acs]x",
    mode_tree_prefix_style!(),
    "   },",
    "#{mode_tree_repeat}}",
    "#{?mode_tree_branch,",
    "#[acs]#{?mode_tree_last,mq,tq}+",
    mode_tree_prefix_style!(),
    " ,}",
    "#{?mode_tree_has_children,",
    "#{?mode_tree_expanded,#[fg=themered]-",
    mode_tree_prefix_style!(),
    " ,",
    "#[fg=themegreen]+",
    mode_tree_prefix_style!(),
    " },",
    "#{?mode_tree_flat,,  }}",
    "\0"
);

/// Expand the prefix of a line from the values of the line in the format tree.
fn mode_tree_prefix(ft: &FormatTree) -> String {
    String::from_utf8_lossy(&ft.expand(MODE_TREE_PREFIX_FORMAT.as_bytes())).into_owned()
}

static MODE_TREE_MENU_ITEMS: [menu_item; 4] = [
    menu_item::new("Scroll Left", '<' as u64, null_mut()),
    menu_item::new("Scroll Right", '>' as u64, null_mut()),
    menu_item::new("", KEYC_NONE, null_mut()),
    menu_item::new("Cancel", 'q' as u64, null_mut()),
];

/// The key of the item on a line: the one that the mode gives, or the number of the line (the
/// digits, then the letters with Meta), or none.
fn mode_tree_line_key(
    ops: &dyn ModeTreeOps,
    mode: ModeId,
    itemdata: ItemData,
    line: u32,
) -> key_code {
    if let Some(key) = ops.key(mode, itemdata, line) {
        if key == KEYC_UNKNOWN { KEYC_NONE } else { key }
    } else if line < 10 {
        (b'0' as u32 + line) as u64
    } else if line < 36 {
        KEYC_META | (b'a' as u32 + line - 10) as u64
    } else {
        KEYC_NONE
    }
}

/// Build the tree of a mode again.
pub fn mode_tree_build_id(mode: ModeId) {
    // The mode adds the items (and gives the key of each line) with no scope open: it looks the tree
    // up again for each item. The sort criteria and the tag are copies that it changes, and the tree
    // gets the criteria back.
    let Some((ops, mut crit, filter, mut tag)) = mode_tree_with_mut(mode, |t| {
        let tag = t
            .line_list
            .get(t.current as usize)
            .map_or(u64::MAX, |line| t.children.get(line.item).tag);
        t.saved = std::mem::take(&mut t.children);
        (t.ops.clone(), t.sort_crit, t.filter.clone(), tag)
    }) else {
        return;
    };

    ops.sort(&mut crit);
    ops.build(mode, &mut crit, &mut tag, filter.as_deref());
    let Some(no_matches) = mode_tree_with_mut(mode, |t| {
        t.no_matches = t.children.roots.is_empty() as i32;
        t.no_matches != 0
    }) else {
        return;
    };
    if no_matches {
        ops.build(mode, &mut crit, &mut tag, None);
    }

    let Some(keyed) = mode_tree_with_mut(mode, |t| {
        t.sort_crit = crit;
        t.saved = mode_tree_list::default();

        t.line_list = Vec::new();
        t.maxdepth = 0;
        let roots = t.children.roots.clone();
        let mut keyed = Vec::new();
        t.build_lines(&roots, 0, &mut keyed);
        keyed
    }) else {
        return;
    };
    let keys: Vec<_> = keyed
        .into_iter()
        .map(|(id, itemdata, line)| (id, mode_tree_line_key(&*ops, mode, itemdata, line)))
        .collect();

    let Some((preview, sy)) = mode_tree_with_mut(mode, |t| {
        for (id, key) in keys {
            let item = t.children.get_mut(id);
            item.key = key;
            item.keystr = (key != KEYC_NONE)
                .then(|| CString::new(key_string_lookup_key(key, 0)).unwrap_or_default());
        }

        if tag == u64::MAX
            && let Some(line) = t.line_list.get(t.current as usize)
        {
            tag = t.children.get(line.item).tag;
        }

        let (sx, sy) = t.screen_size();
        t.width = sx;
        (t.preview != mode_tree_preview::MODE_TREE_PREVIEW_OFF, sy)
    }) else {
        return;
    };
    let fixed = if preview { ops.height(mode, sy) } else { None };
    mode_tree_with_mut(mode, |t| {
        if preview {
            t.set_height(fixed);
        } else {
            t.height = sy;
        }
        t.set_current(tag);
        t.check_selected();
    });
}

fn mode_tree_clear_tagged(list: &mut mode_tree_list, ids: &[mode_tree_item_id]) {
    for &id in ids {
        let item = list.get_mut(id);
        item.tagged = 0;
        let children = item.children.clone();
        mode_tree_clear_tagged(list, &children);
    }
}

/// Swap the current item with the next one (`direction` 1) or previous one (-1) at the same depth
/// and with the same parent, if the mode allows it.
fn mode_tree_swap(mode: ModeId, direction: isize) {
    // The mode swaps the items with no scope open, so it gets a copy of the sort criteria and the
    // tree gets them back.
    let Some(Some((ops, cur_itemdata, other_itemdata, swap_with, mut crit))) =
        mode_tree_with_ref(mode, |t| {
            let line_list = &t.line_list;
            let current = line_list.get(t.current as usize)?;
            let current_depth = current.depth;

            // Find the next line at the same depth with the same parent.
            let mut swap_with = t.current as usize;
            let swap_with_depth = loop {
                match swap_with.checked_add_signed(direction) {
                    Some(next) if next < line_list.len() => swap_with = next,
                    _ => return None,
                }
                let depth = line_list[swap_with].depth;
                if depth <= current_depth {
                    break depth;
                }
            };
            if swap_with_depth != current_depth {
                return None;
            }

            Some((
                t.ops.clone(),
                t.children.get(current.item).itemdata,
                t.children.get(line_list[swap_with].item).itemdata,
                swap_with,
                t.sort_crit,
            ))
        })
    else {
        return;
    };

    let swapped = ops.swap(mode, cur_itemdata, other_itemdata, &mut crit) == Some(true);
    mode_tree_with_mut(mode, |t| {
        t.sort_crit = crit;
        if swapped {
            t.current = swap_with as u32;
        }
    });
    if swapped {
        mode_tree_build_id(mode);
    }
}

/// Make a tree and put it in the table, with one reference. The result is the screen of the tree,
/// which the mode gives to its pane (none if the pane is gone).
fn mode_tree_make(
    mode: ModeId,
    pane: PaneId,
    args: &args,
    ops: Rc<dyn ModeTreeOps>,
    menu: &'static [menu_item],
) -> Option<Rc<std::cell::RefCell<screen>>> {
    let (sx, sy) = with_state(|st| {
        st.panes
            .with_any(pane, |wp| (wp.base.grid().sx, wp.base.grid().sy))
    })?;
    let mut screen = screen_new(sx, sy, 0);
    screen.mode &= !mode_flag::MODE_CURSOR;
    let screen = Rc::new(std::cell::RefCell::new(screen));

    let mtd = Box::new(mode_tree_data {
        id: mode,
        pane,
        menu,
        preview: match args.has_count(b'N') {
            _ if !ops.has_draw() => mode_tree_preview::MODE_TREE_PREVIEW_OFF,
            0 => mode_tree_preview::MODE_TREE_PREVIEW_NORMAL,
            1 => mode_tree_preview::MODE_TREE_PREVIEW_OFF,
            _ => mode_tree_preview::MODE_TREE_PREVIEW_BIG,
        },
        ops,
        zoomed: 0,
        sort_crit: sort_criteria_of_args(args),
        view_name: None,
        children: mode_tree_list::default(),
        saved: mode_tree_list::default(),
        line_list: Vec::default(),
        depth: Default::default(),
        maxdepth: Default::default(),
        width: Default::default(),
        height: Default::default(),
        offset: Default::default(),
        current: Default::default(),
        screen: Rc::clone(&screen),
        prompt: None,
        prompt_cx: 0,
        prompt_top: false,
        search: None,
        filter: args
            .flag_values(b'f')
            .last()
            .and_then(args_value::as_bytes)
            .map(<[u8]>::to_vec),
        no_matches: Default::default(),
        search_dir: mode_tree_search_dir::MODE_TREE_SEARCH_FORWARD,
        search_icase: false,
        help: false,
    });

    // The table owns the tree.
    with_state(|st| st.mode_trees.insert(mode, mtd, 1));
    Some(screen)
}

/// Zoom the pane of the tree of a mode if the arguments have `-Z`, and keep what the zoom was.
pub fn mode_tree_zoom_id(mode: ModeId, args: Option<&args>) {
    let zoom = args.is_some_and(|args| args.has(b'Z'));
    let Some(pane) = mode_tree_with_ref(mode, |t| t.pane) else {
        return;
    };

    if zoom {
        let window = pane_window_id(pane);
        let zoomed = window
            .and_then(|w| with_state(|st| st.windows.with_any(w, |w| w.flags)))
            .map_or(0, |flags| (flags & window_flag::ZOOMED).bits());
        mode_tree_with_mut(mode, |t| t.zoomed = zoomed);
        if zoomed == 0 && window_zoom_id(pane) == 0 {
            // The pane has a window if the zoom worked.
            if let Some(window) = window {
                server_redraw_window_id(window);
            }
        }
    } else {
        mode_tree_with_mut(mode, |t| t.zoomed = -1);
    }
}

/// The tree of a mode if it is live (adapter for the code of this file that has the pointer).
fn mode_tree_live(mode: ModeId) -> Option<NonNull<mode_tree_data>> {
    with_state(|st| st.mode_trees.find(mode))
}

/// Is the tree in the table, and not freed by its mode?
fn mode_tree_is_live(mode: ModeId) -> bool {
    mode_tree_live(mode).is_some()
}

/// Add a reference to the tree of a mode (live or freed).
fn mode_tree_add_ref(mode: ModeId) {
    with_state(|st| st.mode_trees.add_ref(mode));
}

/// Remove a reference from the tree of a mode. The tree ends with the last one.
fn mode_tree_remove_ref_id(mode: ModeId) {
    if with_state(|st| st.mode_trees.remove_ref(mode)) == Some(0) {
        // The tree drops here, outside the table.
        drop(with_state(|st| st.mode_trees.remove(mode)));
    }
}

/// Free the tree of a mode: it stays in the table while a reference to it remains.
pub fn mode_tree_free_id(mode: ModeId) {
    let Some((pane, zoomed)) = mode_tree_with_ref(mode, |t| (t.pane, t.zoomed)) else {
        return;
    };

    if zoomed == 0
        && let Some(window) = pane_window_id(pane)
    {
        server_unzoom_window_id(window);
    }

    mode_tree_clear_prompt(mode);
    mode_tree_with_mut(mode, |t| {
        t.children = mode_tree_list::default();
        t.line_list = Vec::new();
        screen_free(&mut t.screen.borrow_mut());

        t.search = None;
        t.filter = None;
    });

    with_state(|st| st.mode_trees.close(mode));
    mode_tree_remove_ref_id(mode);
}

/// Give the tree of a mode a new size.
pub fn mode_tree_resize_id(mode: ModeId, sx: u32, sy: u32) {
    let Some(pane) = mode_tree_with_mut(mode, |t| {
        screen_resize(&mut t.screen.borrow_mut(), sx, sy, false);
        t.pane
    }) else {
        return;
    };

    mode_tree_build_id(mode);
    mode_tree_draw_id(mode);

    mode_tree_redraw_pane(pane);
}

/// A line of the tree that the draw shows, copied from the tree.
struct DrawRow {
    /// The number of the line.
    line: usize,
    depth: u32,
    last: i32,
    flat: i32,
    /// The name of the key (none: the item has no key).
    key: Option<String>,
    /// The line of the parent of the item is the last of its siblings.
    parent_last: bool,
    has_children: bool,
    expanded: bool,
    tagged: bool,
    align: i32,
    /// The cells that put the name in line with the others of its depth.
    name_pad: usize,
    name: Vec<u8>,
    text: Option<Vec<u8>>,
}

/// What the draw of a tree needs, copied from the tree. The mode draws a preview with no scope of
/// the table open, so the draw keeps nothing of the tree borrowed.
struct TreeDraw {
    mode: ModeId,
    pane: PaneId,
    screen: Rc<std::cell::RefCell<screen>>,
    ops: Rc<dyn ModeTreeOps>,
    width: u32,
    height: u32,
    offset: u32,
    current: u32,
    /// The width of the column of the keys.
    keylen: i32,
    /// The lines from the offset on that fit in the height.
    rows: Vec<DrawRow>,
    /// The name and the data of the item that the preview shows (the item of the current line, or
    /// its parent), if the tree has a preview.
    preview: Option<(Vec<u8>, ItemData)>,
    sort_crit: sort_criteria,
    view_name: Option<&'static str>,
    has_filter: bool,
    no_matches: bool,
    help: bool,
    prompt: Option<PromptId>,
    prompt_top: bool,
    prompt_cx: u32,
}

impl mode_tree_data {
    /// Copy what the draw needs. The result is none if nothing is drawn: the tree has no lines or no
    /// room.
    fn draw_data(&self) -> Option<TreeDraw> {
        if self.line_list.is_empty() {
            return None;
        }
        if self.width == 0 || self.height == 0 {
            return None;
        }
        let items = &self.children;

        let mut keylen: i32 = 0;
        for line in &self.line_list {
            let mti = items.get(line.item);
            if mti.key == KEYC_NONE {
                continue;
            }
            let len = mti.keystr.as_ref().map_or(0, |key| key.as_bytes().len());
            if len as i32 + 3 > keylen {
                keylen = len as i32 + 3;
            }
        }

        // Width in bytes (like strlen) of the longest aligned name at each depth.
        let mut alignlen = vec![0usize; self.maxdepth as usize + 1];
        for line in &self.line_list {
            let len = items.get(line.item).name.as_bytes().len();
            if items.get(line.item).align != 0
                && let Some(max) = alignlen.get_mut(line.depth as usize)
                && len > *max
            {
                *max = len;
            }
        }

        let mut rows = Vec::new();
        for (i, line) in self.line_list.iter().enumerate() {
            if (i as u32) < self.offset {
                continue;
            }
            if i as u32 > (self.offset + self.height).wrapping_sub(1) {
                break;
            }
            let mti = items.get(line.item);
            rows.push(DrawRow {
                line: i,
                depth: line.depth,
                last: line.last,
                flat: line.flat,
                key: mti
                    .keystr
                    .as_ref()
                    .map(|key| key.to_string_lossy().into_owned()),
                parent_last: mti.parent.is_some_and(|parent| {
                    self.line_list[items.get(parent).line as usize].last != 0
                }),
                has_children: !mti.children.is_empty(),
                expanded: mti.expanded,
                tagged: mti.tagged != 0,
                align: mti.align,
                name_pad: match mti.align {
                    0 => 0,
                    _ => alignlen
                        .get(line.depth as usize)
                        .map_or(0, |len| len.saturating_sub(mti.name.as_bytes().len())),
                },
                name: mti.name.to_bytes().to_vec(),
                text: mti.text.as_ref().map(|text| text.to_bytes().to_vec()),
            });
        }

        let preview = (self.preview != mode_tree_preview::MODE_TREE_PREVIEW_OFF)
            .then(|| {
                let mut mti = items.get(self.line_list.get(self.current as usize)?.item);
                if mti.draw_as_parent != 0 {
                    // C reads the parent of a root through a null pointer; a root draws itself.
                    mti = mti.parent.map_or(mti, |parent| items.get(parent));
                }
                Some((mti.name.to_bytes().to_vec(), mti.itemdata))
            })
            .flatten();

        Some(TreeDraw {
            mode: self.id,
            pane: self.pane,
            screen: Rc::clone(&self.screen),
            ops: self.ops.clone(),
            width: self.width,
            height: self.height,
            offset: self.offset,
            current: self.current,
            keylen,
            rows,
            preview,
            sort_crit: self.sort_crit,
            view_name: self.view_name,
            has_filter: self.filter.is_some(),
            no_matches: self.no_matches != 0,
            help: self.help,
            prompt: self.prompt,
            prompt_top: self.prompt_top,
            prompt_cx: self.prompt_cx,
        })
    }
}

/// Draw the tree of a mode.
pub fn mode_tree_draw_id(mode: ModeId) {
    let Some(Some(mut mtd)) = mode_tree_with_ref(mode, mode_tree_data::draw_data) else {
        return;
    };
    let w = mtd.width;
    let h = mtd.height;

    let window = pane_window_id(mtd.pane);
    let mut gc0 = GRID_DEFAULT_CELL;
    let mut gc = tree_style_cell(window, c!("tree-mode-selection-style"));
    let box_gc = tree_style_cell(window, c!("tree-mode-border-style"));

    let dfg = gc.fg;
    let dfg0 = gc0.fg;

    let screen = Rc::clone(&mtd.screen);
    let mut screen = screen.borrow_mut();
    let mut ctx = TreeCtx::start(&mut screen);
    ctx.clear_screen(8);
    let mut ft = FormatTree::new(None, None, FORMAT_NONE, format_flags::empty());
    ft.defaults(None, None, None, Some(mtd.pane));

    'done: {
        let keylen = mtd.keylen;
        for row in &mtd.rows {
            let i = row.line;

            ctx.cursor_move(0, i as i32 - mtd.offset as i32);

            // The prefix (the key, the lines of the tree and the + or -) is a format with the
            // values of the line; only the text of the program is expanded.
            if let Some(key) = &row.key {
                ft.add("mode_tree_key", key);
            } else {
                ft.add("mode_tree_key", "");
            }
            ft.add("mode_tree_key_width", keylen);
            ft.add("mode_tree_selected", (i as u32 == mtd.current) as i32);
            let depth = row.depth;
            if depth == 0 {
                ft.add("mode_tree_repeat", 0);
                ft.add("mode_tree_branch", "0");
                ft.add("mode_tree_parent_last", "0");
            } else {
                ft.add("mode_tree_repeat", depth - 1);
                ft.add("mode_tree_branch", "1");
                if row.parent_last {
                    ft.add("mode_tree_parent_last", "1");
                } else {
                    ft.add("mode_tree_parent_last", "0");
                }
            }
            if row.has_children {
                ft.add("mode_tree_has_children", "1");
            } else {
                ft.add("mode_tree_has_children", "0");
            }
            ft.add("mode_tree_last", row.last);
            ft.add("mode_tree_expanded", row.expanded as i32);
            ft.add("mode_tree_flat", row.flat);
            let prefix = mode_tree_prefix(&ft);
            let prefix_width = format_width(prefix.as_bytes()).min(w);

            let tag = if row.tagged { "*" } else { "" };
            // Like "%*s": padded on the left for a positive align, on the right for a
            // negative one.
            let name_pad = row.name_pad;
            let (pad_left, pad_right) = if row.align < 0 {
                (0, name_pad)
            } else {
                (name_pad, 0)
            };
            let separator = if row.text.is_none() {
                ""
            } else {
                "#[fg=themelightgrey]: #[default]"
            };
            // The name keeps its bytes: the screen drops those that are not UTF-8, as in tmux.
            let text = [
                " ".repeat(pad_left).as_bytes(),
                row.name.as_slice(),
                " ".repeat(pad_right).as_bytes(),
                tag.as_bytes(),
                separator.as_bytes(),
            ]
            .concat();
            let left = w.saturating_sub(prefix_width);
            let text_width = format_width(&text).min(left);
            let width = prefix_width + text_width;

            if row.tagged {
                gc.fg = COLOUR_THEME_CYAN | COLOUR_FLAG_THEME;
                gc0.fg = COLOUR_THEME_CYAN | COLOUR_FLAG_THEME;
            }

            let y = i as i32 - mtd.offset as i32;
            // The prefix is drawn with the default cell: its own styles reset to it. The
            // selected line is drawn with the style of the mode and the default colours of
            // that style, so that every style in the line gives way to it.
            let (line_gc, prefix_gc, bg, default_colours) = if i as u32 != mtd.current {
                (&gc0, &GRID_DEFAULT_CELL, 8, 0)
            } else {
                (&gc, &gc, gc.bg as u32, 1)
            };
            ctx.clear_end_of_line(bg);
            ctx.draw_format(prefix_gc, prefix_width, prefix.as_bytes(), default_colours);
            if left != 0 {
                ctx.cursor_move(prefix_width as i32, y);
                ctx.draw_format(line_gc, left, &text, default_colours);
                if let Some(item_text) = &row.text
                    && width < w
                {
                    ctx.cursor_move(width as i32, y);
                    ctx.draw_format(line_gc, w - width, item_text, default_colours);
                }
            }

            if row.tagged {
                gc.fg = dfg;
                gc0.fg = dfg0;
            }
        }

        let Some((name, itemdata)) = &mtd.preview else {
            break 'done;
        };

        let sy = ctx.size().1;
        if sy <= 4 || h < 2 || sy - h <= 4 || w <= 4 {
            break 'done;
        }

        ctx.cursor_move(0, h as i32);
        ctx.draw_box(w, sy - h, &box_gc);

        // The name is bytes: the text is the bytes of C, and the screen drops those that are not UTF-8.
        let mut text = [b" ", name.as_slice()].concat();
        if mtd.sort_crit.order_seq.is_some() {
            text.extend_from_slice(
                format!(
                    " (sort: {}{}){}",
                    sort_order_to_string(mtd.sort_crit.order).unwrap_or_default(),
                    if mtd.sort_crit.reversed {
                        ", reversed"
                    } else {
                        ""
                    },
                    mtd.view_name
                        .map_or_else(String::new, |name| format!(" (view: {name})")),
                )
                .as_bytes(),
            );
        }
        if w - 2 >= text.len() as u32 {
            ctx.cursor_move(1, h as i32);
            ctx.puts_bytes(&box_gc, &text);

            let n = if mtd.no_matches {
                "no matches".len()
            } else {
                "active".len()
            };

            if mtd.has_filter && w as usize - 2 >= text.len() + 10 + n + 2 {
                ctx.puts(&box_gc, " (filter: ");
                if mtd.no_matches {
                    ctx.puts(&box_gc, "no matches");
                } else {
                    ctx.puts(&box_gc, "active");
                }
                ctx.puts(&box_gc, ") ");
            } else {
                ctx.puts(&box_gc, " ");
            }
        }

        let box_x = w - 4;
        let box_y = sy - h - 2;

        // The v key can turn the preview on for a mode that has no draw callback.
        if box_x != 0 && box_y != 0 && mtd.ops.has_draw() {
            ctx.cursor_move(2, h as i32 + 1);
            mtd.ops.draw(mtd.mode, *itemdata, &mut ctx, box_x, box_y);
        }
    }
    // done:
    if mtd.help {
        mode_tree_draw_help(&mtd.ops, mtd.pane, &mut ctx);
    }
    if let Some(prompt) = mtd.prompt {
        mode_tree_draw_prompt(prompt, mtd.prompt_top, &mut mtd.prompt_cx, &mut ctx);
        // The prompt gives the cursor back to the tree. The mode can have ended the tree while it
        // drew the preview.
        let prompt_cx = mtd.prompt_cx;
        drop(ctx);
        drop(screen);
        mode_tree_with_mut(mode, |t| t.prompt_cx = prompt_cx);
    } else {
        ctx.screen_mut().mode &= !mode_flag::MODE_CURSOR;
        ctx.cursor_move(0, mtd.current as i32 - mtd.offset as i32);
    }
}

/// Draw the prompt over the last line of the mode (the first one when the status line is at the
/// top).
fn mode_tree_draw_prompt(prompt: PromptId, top: bool, cursor_x: &mut u32, ctx: &mut TreeCtx<'_>) {
    let (sx, sy) = ctx.size();

    if sx == 0 || sy == 0 {
        return;
    }
    let py = if top { 0 } else { sy - 1 };

    let mut pdd = prompt_draw_data {
        ctx: ctx.as_ptr(),
        cursor_x: &raw mut *cursor_x,
        area_x: 0,
        area_width: sx,
        prompt_line: py,
    };

    ctx.screen_mut().mode |= mode_flag::MODE_CURSOR;
    // SAFETY: the context is valid for the call, and `cursor_x` is the cursor of the tree, which
    // the call changes through the pointer only.
    unsafe { prompt_draw_id(prompt, &mut pdd) };
    ctx.cursor_move(*cursor_x as i32, py as i32);
}

/// A mouse event for the prompt of the mode: only a click of the first button on the line of the
/// prompt is for it.
fn mode_tree_prompt_mouse(
    mode: ModeId,
    m: Option<&mouse_event>,
    redraw: &mut bool,
) -> prompt_key_result {
    let Some(m) = m else {
        return prompt_key_result::PROMPT_KEY_NOT_HANDLED;
    };
    if MOUSE_BUTTONS(m.b) != MOUSE_BUTTON_1 || MOUSE_DRAG(m.b) || MOUSE_RELEASE(m.b) {
        return prompt_key_result::PROMPT_KEY_NOT_HANDLED;
    }
    let Some((pane, (sx, sy), top, prompt)) =
        mode_tree_with_ref(mode, |t| (t.pane, t.screen_size(), t.prompt_top, t.prompt))
    else {
        return prompt_key_result::PROMPT_KEY_NOT_HANDLED;
    };
    let Some((x, y)) = mouse_at(pane, m, false) else {
        return prompt_key_result::PROMPT_KEY_NOT_HANDLED;
    };
    let py = if top { Some(0) } else { sy.checked_sub(1) };
    if py != Some(y) {
        return prompt_key_result::PROMPT_KEY_NOT_HANDLED;
    }
    match prompt {
        Some(id) => prompt_mouse(id, x, 0, sx, redraw),
        None => prompt_key_result::PROMPT_KEY_NOT_HANDLED,
    }
}

/// Close the prompt of the mode and let go of the reference that it holds.
fn mode_tree_clear_prompt(mode: ModeId) {
    let prompt = with_state(|st| st.mode_trees.with_mut_any(mode, |t| t.prompt.take())).flatten();
    if let Some(prompt) = prompt {
        // The free function of the prompt can call any code: no scope is open here.
        prompt_free(prompt);
        with_state(|st| {
            st.mode_trees.with_mut_any(mode, |t| {
                t.screen.borrow_mut().mode &= !mode_flag::MODE_CURSOR;
            })
        });
        // The reference is the last thing: it can be the last one.
        mode_tree_remove_ref_id(mode);
    }
}

/// Accept the prompt as if the key y was typed (a single key prompt with ACCEPT), from the queue
/// so that the client that runs the command is known. Releases the reference of the item.
///
/// # Safety
/// `item` is the queue item that runs this function, and `data` is the ID of a mode tree in the
/// bits of a pointer (see `mode_tree_set_prompt_id`).
unsafe fn mode_tree_prompt_accept(item: *mut cmdq_item, data: *mut c_void) -> cmd_retval {
    let mode: ModeId = id_from_bits(data);
    // SAFETY: the caller gives a valid item.
    let c = unsafe { cmdq_get_client(item) };
    let mut key: key_code = 'y' as key_code;

    if let Some(mtd) = mode_tree_live(mode)
        // SAFETY: the tree is live, so its pointer is valid (and `c` is null or a valid client).
        && unsafe { (*mtd.as_ptr()).prompt.is_some() }
        && !c.is_null()
    {
        // SAFETY: as above.
        unsafe {
            mode_tree_key(
                mtd.as_ptr(),
                c,
                &raw mut key,
                null_mut(),
                null_mut(),
                null_mut(),
            )
        };
    }

    mode_tree_remove_ref_id(mode);
    cmd_retval::CMD_RETURN_NORMAL
}

/// Open a prompt for the mode: the handler gets the input and the client that types. The drop of
/// the handler is the free function of the prompt.
pub fn mode_tree_set_prompt_id(
    mode: ModeId,
    c: Option<ClientId>,
    prompt: &[u8],
    input: &[u8],
    type_: prompt_type,
    flags: prompt_flags,
    handler: Rc<dyn PromptHandler>,
) {
    let s = c.and_then(|c| with_state(|st| st.clients.with_any(c, client_session_id)).flatten());

    mode_tree_clear_prompt(mode);

    mode_tree_add_ref(mode);
    // SAFETY: the options are those of a session of the table, or the global ones.
    let prompt_top = unsafe {
        let oo = s
            .and_then(|s| with_state(|st| st.sessions.with_any(s, session::options_ptr)))
            .unwrap_or(GLOBAL_S_OPTIONS);
        crate::options_::options_get_number_(oo, "status-position") == 0
    };
    with_state(|st| {
        st.mode_trees
            .with_mut_any(mode, |t| t.prompt_top = prompt_top)
    });

    let mut pd = prompt_create_data::new();
    prompt_set_options_id(&mut pd, s);
    pd.prompt = prompt.to_vec();
    pd.input = input.to_vec();
    pd.type_ = type_;
    pd.flags = flags | prompt_flags::PROMPT_ISMODE;
    pd.handler = Some(handler);
    let prompt = prompt_create(&pd);
    with_state(|st| {
        st.mode_trees
            .with_mut_any(mode, |t| t.prompt = Some(prompt))
    });

    if let Some(pane) = with_state(|st| st.mode_trees.with_any(mode, |t| t.pane)) {
        mode_tree_draw_id(mode);
        mode_tree_redraw_pane(pane);
    }

    if flags.intersects(prompt_flags::PROMPT_SINGLE)
        && flags.intersects(prompt_flags::PROMPT_ACCEPT)
        && let Some(c) = c.map(client_ptr_any).filter(|c| !c.is_null())
    {
        mode_tree_add_ref(mode);
        // SAFETY: `c` is a client of the table, and the callback takes the ID of the tree.
        unsafe {
            cmdq_append(
                c,
                cmdq_get_callback!(mode_tree_prompt_accept, id_bits(mode).cast()).as_ptr(),
            );
        }
    }
}

/// A search text with no capital letter ignores the case, as in copy mode.
fn mode_tree_is_lowercase(s: &[u8]) -> bool {
    s.iter().all(|b| !b.is_ascii_uppercase())
}

/// Whether `needle` is in `haystack`, ignoring the case of ASCII letters if `icase`.
pub fn mode_tree_find(haystack: &[u8], needle: &[u8], icase: bool) -> bool {
    if icase {
        needle.is_empty()
            || haystack
                .windows(needle.len())
                .any(|w| w.eq_ignore_ascii_case(needle))
    } else {
        memchr::memmem::find(haystack, needle).is_some()
    }
}

/// Does an item match the search string of the tree? The mode can have its own test.
unsafe fn mode_tree_search_match(mtd: *mut mode_tree_data, id: mode_tree_item_id) -> bool {
    // SAFETY: the caller gives a valid tree that has a search string, and an item of it.
    unsafe {
        let icase = (*mtd).search_icase;
        let item = (*mtd).children.get(id);
        let search = (*mtd).search.clone().unwrap_or_default();
        match (*mtd)
            .ops
            .clone()
            .search((*mtd).id, item.itemdata, &search, icase)
        {
            None => mode_tree_find(item.name.as_bytes(), &search, icase),
            Some(found) => found,
        }
    }
}

pub unsafe fn mode_tree_search_backward(mtd: *mut mode_tree_data) -> Option<mode_tree_item_id> {
    // SAFETY: the caller gives a valid tree.
    unsafe {
        (*mtd).search.as_ref()?;

        let last = (&(*mtd).line_list)[(*mtd).current as usize].item;
        let mut mti = last;

        loop {
            let list = &(*mtd).children;
            mti = match list.prev(mti) {
                // Point to the last child in the previous subtree.
                Some(prev) => list.last_leaf(&[prev])?,
                // If there is no previous item, jump to the parent, or to the last child in the
                // last root subtree.
                None => match list.get(mti).parent {
                    Some(parent) => parent,
                    None => list.last_leaf(&list.roots)?,
                },
            };
            if mti == last {
                break;
            }
            if mode_tree_search_match(mtd, mti) {
                return Some(mti);
            }
        }
        None
    }
}

pub unsafe fn mode_tree_search_forward(mtd: *mut mode_tree_data) -> Option<mode_tree_item_id> {
    // SAFETY: the caller gives a valid tree.
    unsafe {
        (*mtd).search.as_ref()?;

        let last = (&(*mtd).line_list)[(*mtd).current as usize].item;
        let mut mti = last;
        loop {
            let list = &(*mtd).children;
            let next = if let Some(&child) = list.get(mti).children.first() {
                Some(child)
            } else if let Some(next) = list.next(mti) {
                Some(next)
            } else {
                let mut up = list.get(mti).parent;
                let mut next = None;
                while let Some(parent) = up {
                    next = list.next(parent);
                    if next.is_some() {
                        break;
                    }
                    up = list.get(parent).parent;
                }
                next
            };
            mti = match next.or_else(|| list.roots.first().copied()) {
                Some(next) => next,
                None => break,
            };
            if mti == last {
                break;
            }
            if mode_tree_search_match(mtd, mti) {
                return Some(mti);
            }
        }
        None
    }
}

pub unsafe fn mode_tree_search_set(mtd: *mut mode_tree_data) {
    // SAFETY: the caller gives a valid tree.
    unsafe {
        let found = match (*mtd).search_dir {
            mode_tree_search_dir::MODE_TREE_SEARCH_FORWARD => mode_tree_search_forward(mtd),
            mode_tree_search_dir::MODE_TREE_SEARCH_BACKWARD => mode_tree_search_backward(mtd),
        };
        let Some(mti) = found else {
            return;
        };
        let tag = (*mtd).children.get(mti).tag;

        let mut up = (*mtd).children.get(mti).parent;
        while let Some(parent) = up {
            let item = (*mtd).children.get_mut(parent);
            item.expanded = true;
            up = item.parent;
        }

        mode_tree_build_id((*mtd).id);
        (*mtd).set_current(tag);
        mode_tree_draw_id((*mtd).id);
        mode_tree_redraw_pane((*mtd).pane);
    }
}

/// The prompt of a search: it gets the text typed and looks for it in the tree of its mode.
struct SearchPrompt {
    mode: ModeId,
}

impl PromptHandler for SearchPrompt {
    fn input(
        &self,
        _client: Option<ClientId>,
        text: Option<&[u8]>,
        key: prompt_key_result,
    ) -> prompt_result {
        let Some(mtd) = mode_tree_live(self.mode) else {
            return prompt_result::PROMPT_CLOSE;
        };

        // The text is empty or none when the search ends without text.
        let search = text.filter(|text| !text.is_empty()).map(<[u8]>::to_vec);
        // SAFETY: the tree is live, so its pointer is valid.
        unsafe {
            (*mtd.as_ptr()).search = search;
            if let Some(search) = &(*mtd.as_ptr()).search {
                (*mtd.as_ptr()).search_icase = mode_tree_is_lowercase(search);
                mode_tree_search_set(mtd.as_ptr());
            }
        }

        if key == prompt_key_result::PROMPT_KEY_HANDLED {
            return prompt_result::PROMPT_CONTINUE;
        }
        prompt_result::PROMPT_CLOSE
    }
}

/// The prompt of a filter: it gets the text typed and builds the tree of its mode with it.
struct FilterPrompt {
    mode: ModeId,
}

impl PromptHandler for FilterPrompt {
    fn input(
        &self,
        _client: Option<ClientId>,
        text: Option<&[u8]>,
        key: prompt_key_result,
    ) -> prompt_result {
        let Some(mtd) = mode_tree_live(self.mode) else {
            return prompt_result::PROMPT_CLOSE;
        };

        let filter = text.filter(|text| !text.is_empty()).map(<[u8]>::to_vec);
        // SAFETY: the tree is live, so its pointer is valid.
        unsafe {
            (*mtd.as_ptr()).filter = filter;
            mode_tree_build_id(self.mode);
            mode_tree_draw_id(self.mode);
            mode_tree_redraw_pane((*mtd.as_ptr()).pane);
        }

        if key == prompt_key_result::PROMPT_KEY_HANDLED {
            return prompt_result::PROMPT_CONTINUE;
        }
        prompt_result::PROMPT_CLOSE
    }
}

unsafe fn mode_tree_clear_filter(mtd: *mut mode_tree_data) {
    unsafe {
        // SAFETY: the caller gives a valid tree.
        (*mtd).filter = None;

        mode_tree_build_id((*mtd).id);
        mode_tree_draw_id((*mtd).id);
        mode_tree_redraw_pane((*mtd).pane);
    }
}

/// The function of the menu of a tree: a key was chosen (`KEYC_NONE` if the menu ended without
/// one). It sets the current line to the one of the menu and gives the key to the mode. The menu
/// calls it once, and `tm` drops at its end: the client reference goes first, then the one of the
/// tree.
fn mode_tree_menu_callback(tm: TreeMenu, key: key_code) {
    let mode = tm.tree.id().0;
    let client = tm.client.id();
    let client_dead = with_state(|st| {
        st.clients
            .with_any(client, |c| c.flags.intersects(client_flag::DEAD))
    })
    .unwrap_or(true);

    if client_dead || key == KEYC_NONE {
        return;
    }

    // The tree is not live if its mode freed it: the menu does nothing then.
    let ops = with_state(|st| {
        st.mode_trees.with_mut(mode, |t| {
            if tm.line >= t.line_list.len() as u32 {
                return None;
            }
            t.current = tm.line;
            Some(t.ops.clone())
        })
    })
    .flatten();
    if let Some(ops) = ops {
        ops.menu(mode, Some(client), key);
    }
}

const MODE_TREE_HELP_START: [&str; 20] = [
    "#[fg=themelightgrey]      Up, k #[#{E:tree-mode-border-style},acs]x#[default] Move cursor up",
    "#[fg=themelightgrey]    Down, j #[#{E:tree-mode-border-style},acs]x#[default] Move cursor down",
    "#[fg=themelightgrey]          g #[#{E:tree-mode-border-style},acs]x#[default] Go to top",
    "#[fg=themelightgrey]          G #[#{E:tree-mode-border-style},acs]x#[default] Go to bottom",
    "#[fg=themelightgrey] PPage, C-b #[#{E:tree-mode-border-style},acs]x#[default] Page up",
    "#[fg=themelightgrey] NPage, C-f #[#{E:tree-mode-border-style},acs]x#[default] Page down",
    "#[fg=themelightgrey]    Left, h #[#{E:tree-mode-border-style},acs]x#[default] Collapse %1",
    "#[fg=themelightgrey]   Right, l #[#{E:tree-mode-border-style},acs]x#[default] Expand %1",
    "#[fg=themelightgrey]        M-- #[#{E:tree-mode-border-style},acs]x#[default] Collapse all %1s",
    "#[fg=themelightgrey]        M-+ #[#{E:tree-mode-border-style},acs]x#[default] Expand all %1s",
    "#[fg=themelightgrey]          t #[#{E:tree-mode-border-style},acs]x#[default] Toggle %1 tag",
    "#[fg=themelightgrey]          T #[#{E:tree-mode-border-style},acs]x#[default] Untag all %1s",
    "#[fg=themelightgrey]        C-t #[#{E:tree-mode-border-style},acs]x#[default] Tag all %1s",
    "#[fg=themelightgrey]        C-s #[#{E:tree-mode-border-style},acs]x#[default] Search forward",
    "#[fg=themelightgrey]          n #[#{E:tree-mode-border-style},acs]x#[default] Repeat search forward",
    "#[fg=themelightgrey]          N #[#{E:tree-mode-border-style},acs]x#[default] Repeat search backward",
    "#[fg=themelightgrey]          f #[#{E:tree-mode-border-style},acs]x#[default] Filter %1s",
    "#[fg=themelightgrey]          O #[#{E:tree-mode-border-style},acs]x#[default] Change sort order",
    "#[fg=themelightgrey]          r #[#{E:tree-mode-border-style},acs]x#[default] Reverse sort order",
    "#[fg=themelightgrey]          v #[#{E:tree-mode-border-style},acs]x#[default] Toggle preview",
];
const MODE_TREE_HELP_END: [&str; 1] =
    ["#[fg=themelightgrey]  q, Escape #[#{E:tree-mode-border-style},acs]x#[default] Exit mode"];
const MODE_TREE_HELP_DEFAULT_WIDTH: u32 = 39;

/// Draw one line of the help.
fn mode_tree_draw_help_line(
    ctx: &mut TreeCtx<'_>,
    gc: &grid_cell,
    ft: &FormatTree,
    line: &str,
    item: &str,
    x: u32,
    y: u32,
    w: u32,
) {
    // The lines are text of the program and the item is a name of the program: only the
    // option tree-mode-border-style (set by the user) is expanded.
    let expanded = ft.expand(line.replace("%1", item).as_bytes());
    ctx.cursor_move(x as i32, y as i32);
    ctx.clear_characters(w, gc.bg as u32);
    ctx.cursor_move(x as i32, y as i32);
    ctx.draw_format(gc, w, &expanded, 0);
}

/// Draw the help of the mode in a box in the middle of the screen of the mode.
fn mode_tree_draw_help(ops: &Rc<dyn ModeTreeOps>, pane: PaneId, ctx: &mut TreeCtx<'_>) {
    let (mut w, item, lines) = match ops.help() {
        None => (MODE_TREE_HELP_DEFAULT_WIDTH, "item", &[][..]),
        Some(help) => help,
    };
    w = w.max(MODE_TREE_HELP_DEFAULT_WIDTH);
    let (sx, sy) = ctx.size();
    let h = (MODE_TREE_HELP_START.len() + lines.len() + MODE_TREE_HELP_END.len()) as u32;

    let box_w = w + 2;
    let box_h = h + 2;
    if sx < box_w || sy < box_h {
        return;
    }
    let mut x = (sx - box_w) / 2;
    let mut y = (sy - box_h) / 2;

    let box_gc = tree_style_cell(pane_window_id(pane), c!("tree-mode-border-style"));
    let gc = GRID_DEFAULT_CELL;
    let mut ft = FormatTree::new(None, None, FORMAT_NONE, format_flags::empty());
    ft.defaults(None, None, None, Some(pane));
    ctx.cursor_move(x as i32, y as i32);
    ctx.draw_box(box_w, box_h, &box_gc);

    y += 1;
    x += 1;
    for line in MODE_TREE_HELP_START
        .iter()
        .chain(lines)
        .chain(&MODE_TREE_HELP_END)
    {
        mode_tree_draw_help_line(ctx, &gc, &ft, line, item, x, y, w);
        y += 1;
    }
}

/// Show the help of the mode; the next key closes it.
fn mode_tree_display_help(mode: ModeId) {
    mode_tree_with_mut(mode, |t| t.help = true);
    mode_tree_draw_id(mode);
}

/// Show a menu to a client at the place (`x`, `y`) of the pane of a tree: the menu of the line at
/// that row, or the menu for a place outside the lines if `outside` is not 0.
fn mode_tree_display_menu(mode: ModeId, client: ClientId, mut x: u32, y: u32, outside: i32) {
    let Some(mtd) = mode_tree_live(mode) else {
        return;
    };
    let mtd = mtd.as_ptr();
    if client_ptr_any(client).is_null() {
        return;
    }
    // SAFETY: the tree is live, so the pointer is valid, and so is the pane of the tree.
    let (line, items, title, xoff, yoff) = unsafe {
        let line = if (*mtd).offset + y > (*mtd).line_list.len() as u32 - 1 {
            (*mtd).current
        } else {
            (*mtd).offset + y
        };
        let mti = (*mtd).line_item(line as usize);

        let (items, title) = if outside == 0 {
            (
                (*mtd).menu,
                [b"#[align=centre]".as_slice(), mti.name.to_bytes()].concat(),
            )
        } else {
            (MODE_TREE_MENU_ITEMS.as_slice(), Vec::new())
        };
        let (xoff, yoff) = with_state(|st| {
            st.panes
                .with_any((*mtd).pane, |wp| (wp.xoff as u32, wp.yoff as u32))
        })
        .unwrap_or_default();
        (line, items, title, xoff, yoff)
    };
    let mut menu = menu_new(&title);
    menu_add_items(&mut menu, items, None, client, None);

    let tm = TreeMenu {
        client: Held::new(client, "mode_tree_display_menu"),
        tree: Held::new(TreeRef(mode), "mode_tree_display_menu"),
        line,
    };

    #[expect(
        clippy::manual_midpoint,
        reason = "not really being used as midpoint calculation"
    )]
    if x >= (menu.width + 4) / 2 {
        x -= (menu.width + 4) / 2;
    } else {
        x = 0;
    }
    // The menu is in window positions: the position is relative to the pane.
    x = x.wrapping_add(xoff);
    let y = y.wrapping_add(yoff);
    menu_open(
        menu,
        menu_flags::empty(),
        0,
        None,
        x,
        y,
        client,
        box_lines::BOX_LINES_DEFAULT,
        None,
        None,
        None,
        None,
        Some(Box::new(move |_menu, _choice, key| {
            mode_tree_menu_callback(tm, key);
        })),
    );
}

/// Give a key to a tree (adapter for the modes that have a pointer to their tree, a client
/// pointer and a mouse pointer).
pub unsafe fn mode_tree_key(
    mtd: *mut mode_tree_data,
    c: *mut client,
    key: *mut key_code,
    m: *mut mouse_event,
    xp: *mut u32,
    yp: *mut u32,
) -> i32 {
    // SAFETY: the caller gives a valid tree, a valid or null client and mouse event, a valid key,
    // and valid or null places for the position.
    unsafe {
        // The places keep their value for a key that is not a mouse event in the pane.
        let mut position = (
            if xp.is_null() { 0 } else { *xp },
            if yp.is_null() { 0 } else { *yp },
        );
        let result = mode_tree_key_run(
            mtd,
            prompt_client(c),
            &mut *key,
            m.as_ref(),
            Some(&mut position),
        );
        if !xp.is_null() {
            *xp = position.0;
        }
        if !yp.is_null() {
            *yp = position.1;
        }
        result
    }
}

/// Give a key (or a mouse event) to a tree. The key becomes `KEYC_NONE` if the tree used it, or
/// `\r` for a choice that the mode must act on. The result is 1 if the mode must end. For a mouse
/// event in the pane `position` gets the column and the line of the pane (and keeps its value for
/// the other keys).
unsafe fn mode_tree_key_run(
    mtd: *mut mode_tree_data,
    client: Option<ClientId>,
    key: &mut key_code,
    mouse: Option<&mouse_event>,
    position: Option<&mut (u32, u32)>,
) -> i32 {
    unsafe {
        // SAFETY: the caller gives a valid tree.
        if (*mtd).line_list.is_empty() {
            *key = KEYC_NONE;
            return 1;
        }

        if let Some(prompt) = (*mtd).prompt {
            // A callback can end the mode and free it (the kill of its own window): hold a
            // reference, and leave when it is dead.
            mode_tree_add_ref((*mtd).id);
            let mut redraw = false;
            let result = if KEYC_IS_MOUSE(*key) {
                mode_tree_prompt_mouse((*mtd).id, mouse, &mut redraw)
            } else {
                prompt_key(prompt, client, *key, &mut redraw)
            };

            // Only an explicit close or the prompt marking itself closed ends it; cursor
            // movement and editing keep it open.
            let alive = prompt_is_open(prompt);
            if alive && (result == prompt_key_result::PROMPT_KEY_CLOSE || prompt_closed(prompt)) {
                mode_tree_clear_prompt((*mtd).id);
            }
            let dead = !mode_tree_is_live((*mtd).id);
            if !dead && (redraw || !alive) {
                mode_tree_draw_id((*mtd).id);
                mode_tree_redraw_pane((*mtd).pane);
            }
            mode_tree_remove_ref_id((*mtd).id);
            if dead || result != prompt_key_result::PROMPT_KEY_NOT_HANDLED {
                *key = KEYC_NONE;
                return 0;
            }
        }

        // A key closes the help and is not used for anything else; the mouse is ignored.
        if (*mtd).help {
            if KEYC_IS_MOUSE(*key)
                || *key == keyc::KEYC_FOCUS_IN as u64
                || *key == keyc::KEYC_FOCUS_OUT as u64
            {
                *key = KEYC_NONE;
                return 0;
            }
            (*mtd).help = false;
            mode_tree_draw_id((*mtd).id);
            *key = KEYC_NONE;
            return 0;
        }

        if let (true, Some(mouse)) = (KEYC_IS_MOUSE(*key), mouse) {
            let Some(at) = mouse_at((*mtd).pane, mouse, false) else {
                *key = KEYC_NONE;
                return 0;
            };
            let (x, y) = at;
            if let Some(position) = position {
                *position = at;
            }
            if x > (*mtd).width || y > (*mtd).height {
                // The menu can end the mode and free mtd: read what is needed first.
                let preview = (*mtd).preview;
                if let (true, Some(client)) = (*key == KEYC_MOUSEDOWN3_PANE, client) {
                    mode_tree_display_menu((*mtd).id, client, x, y, 1);
                }
                if preview == mode_tree_preview::MODE_TREE_PREVIEW_OFF {
                    *key = KEYC_NONE;
                }
                return 0;
            }
            if (*mtd).offset + y < (*mtd).line_list.len() as u32 {
                if *key == KEYC_MOUSEDOWN1_PANE
                    || *key == KEYC_MOUSEDOWN3_PANE
                    || *key == KEYC_DOUBLECLICK1_PANE
                {
                    (*mtd).current = (*mtd).offset + y;
                }
                if *key == KEYC_DOUBLECLICK1_PANE {
                    *key = b'\r' as u64;
                } else {
                    if let (true, Some(client)) = (*key == KEYC_MOUSEDOWN3_PANE, client) {
                        mode_tree_display_menu((*mtd).id, client, x, y, 0);
                    }
                    *key = KEYC_NONE;
                }
            } else {
                if let (true, Some(client)) = (*key == KEYC_MOUSEDOWN3_PANE, client) {
                    mode_tree_display_menu((*mtd).id, client, x, y, 0);
                }
                *key = KEYC_NONE;
            }
            return 0;
        }

        let line = &((&(*mtd).line_list)[(*mtd).current as usize]);
        let mut current = Some(line.item);

        if let Some(choice) = (*mtd)
            .line_list
            .iter()
            .position(|line| *key == (*mtd).children.get(line.item).key)
        {
            if (choice as u32) > (*mtd).line_list.len() as u32 - 1 {
                *key = KEYC_NONE;
                return 0;
            }
            (*mtd).current = choice as u32;
            *key = b'\r' as u64;
            return 0;
        }

        mod code {
            use super::*;

            pub const Q: u64 = 'q' as u64;
            pub const ESC: u64 = '\x1b' as u64;
            pub const BRACKET_CTRL: u64 = '[' as u64 | KEYC_CTRL;
            pub const G_CTRL: u64 = 'g' as u64 | KEYC_CTRL;
            pub const H_CTRL: u64 = 'h' as u64 | KEYC_CTRL;
            pub const KEYC_F1: u64 = keyc::KEYC_F1 as u64;

            pub const K: u64 = 'k' as u64;
            pub const P_CTRL: u64 = 'p' as u64 | KEYC_CTRL;

            pub const J: u64 = 'j' as u64;

            pub const F: u64 = 'f' as u64;
            pub const C: u64 = 'c' as u64;
            pub const V: u64 = 'v' as u64;

            pub const N: u64 = 'n' as u64;
            pub const N_UPPER: u64 = 'N' as u64;
            pub const N_CTRL: u64 = 'n' as u64 | KEYC_CTRL;

            pub const B_CTRL: u64 = 'b' as u64 | KEYC_CTRL;

            pub const F_CTRL: u64 = 'f' as u64 | KEYC_CTRL;

            pub const G: u64 = 'g' as u64;
            pub const G_UPPER: u64 = 'G' as u64;

            pub const T: u64 = 't' as u64;
            pub const T_CTRL: u64 = 't' as u64 | KEYC_CTRL;
            pub const T_UPPER: u64 = 'T' as u64;

            pub const O_UPPER: u64 = 'O' as u64;
            pub const R: u64 = 'r' as u64;

            pub const L: u64 = 'l' as u64;
            pub const H: u64 = 'h' as u64;
            pub const MINUS: u64 = '-' as u64;
            pub const PLUS: u64 = '+' as u64;

            pub const MINUS_META: u64 = '-' as u64 | KEYC_META;
            pub const PLUS_META: u64 = '+' as u64 | KEYC_META;

            pub const QUESTION_MARK: u64 = '?' as u64;
            pub const SLASH: u64 = '/' as u64;
            pub const S_CTRL: u64 = 's' as u64 | KEYC_CTRL;

            pub const KEYC_UP: u64 = keyc::KEYC_UP as u64;
            pub const KEYC_DOWN: u64 = keyc::KEYC_DOWN as u64;
            pub const KEYC_UP_SHIFT: u64 = keyc::KEYC_UP as u64 | KEYC_SHIFT;
            pub const KEYC_DOWN_SHIFT: u64 = keyc::KEYC_DOWN as u64 | KEYC_SHIFT;
            pub const K_UPPER: u64 = 'K' as u64;
            pub const J_UPPER: u64 = 'J' as u64;

            pub const KEYC_WHEELUP_PANE: u64 = crate::KEYC_WHEELUP_PANE;
            pub const KEYC_WHEELDOWN_PANE: u64 = crate::KEYC_WHEELDOWN_PANE;

            pub const KEYC_PPAGE: u64 = keyc::KEYC_PPAGE as u64;
            pub const KEYC_NPAGE: u64 = keyc::KEYC_NPAGE as u64;

            pub const KEYC_HOME: u64 = keyc::KEYC_HOME as u64;
            pub const KEYC_END: u64 = keyc::KEYC_END as u64;
            pub const KEYC_LEFT: u64 = keyc::KEYC_LEFT as u64;
            pub const KEYC_RIGHT: u64 = keyc::KEYC_RIGHT as u64;
        }

        match *key {
            code::Q | code::ESC | code::BRACKET_CTRL | code::G_CTRL => return 1,

            code::KEYC_F1 | code::H_CTRL => mode_tree_display_help((*mtd).id),

            code::KEYC_UP | code::K | code::KEYC_WHEELUP_PANE | code::P_CTRL => {
                (*mtd).up(true);
            }

            code::KEYC_DOWN | code::J | code::KEYC_WHEELDOWN_PANE | code::N_CTRL => {
                (*mtd).down(true);
            }

            code::KEYC_UP_SHIFT | code::K_UPPER => mode_tree_swap((*mtd).id, -1),

            code::KEYC_DOWN_SHIFT | code::J_UPPER => mode_tree_swap((*mtd).id, 1),

            code::KEYC_PPAGE | code::B_CTRL => {
                for _ in 0..(*mtd).height {
                    if (*mtd).current == 0 {
                        break;
                    }
                    (*mtd).up(true);
                }
            }
            code::KEYC_NPAGE | code::F_CTRL => {
                for _ in 0..(*mtd).height {
                    if (*mtd).current == (*mtd).line_list.len() as u32 - 1 {
                        break;
                    }
                    (*mtd).down(true);
                }
            }
            code::G | code::KEYC_HOME => {
                (*mtd).current = 0;
                (*mtd).offset = 0;
            }
            code::G_UPPER | code::KEYC_END => {
                (*mtd).current = (*mtd).line_list.len() as u32 - 1;
                if (*mtd).current > (*mtd).height.wrapping_sub(1) {
                    (*mtd).offset = (*mtd).current - (*mtd).height + 1;
                } else {
                    (*mtd).offset = 0;
                }
            }
            code::T => {
                // Do not allow parents and children to both be tagged: untag
                // all parents and children of current.
                let current = current.unwrap();
                let list = &mut (*mtd).children;
                if list.get(current).no_tag == 0 {
                    if list.get(current).tagged == 0 {
                        let mut parent = list.get(current).parent;
                        while let Some(id) = parent {
                            list.get_mut(id).tagged = 0;
                            parent = list.get(id).parent;
                        }
                        let children = list.get(current).children.clone();
                        mode_tree_clear_tagged(list, &children);
                        list.get_mut(current).tagged = 1;
                    } else {
                        list.get_mut(current).tagged = 0;
                    }
                    if mouse.is_some() {
                        (*mtd).down(false);
                    }
                }
            }
            code::T_UPPER => {
                for line in &(*mtd).line_list {
                    (*mtd).children.get_mut(line.item).tagged = 0;
                }
            }
            code::T_CTRL => {
                for line in &(*mtd).line_list {
                    let list = &mut (*mtd).children;
                    let item = list.get(line.item);
                    let tagged = match item.parent {
                        None => item.no_tag == 0,
                        Some(parent) => list.get(parent).no_tag != 0,
                    };
                    list.get_mut(line.item).tagged = tagged as i32;
                }
            }
            code::O_UPPER => {
                sort_next_order(&mut (*mtd).sort_crit);
                mode_tree_build_id((*mtd).id);
            }
            code::R => {
                (*mtd).sort_crit.reversed = !(*mtd).sort_crit.reversed;
                mode_tree_build_id((*mtd).id);
            }
            code::KEYC_LEFT | code::H | code::MINUS => {
                let list = &mut (*mtd).children;
                if line.flat != 0 || !list.get(current.unwrap()).expanded {
                    current = list.get(current.unwrap()).parent;
                }
                if let Some(current) = current {
                    let item = list.get_mut(current);
                    item.expanded = false;
                    (*mtd).current = item.line;
                    mode_tree_build_id((*mtd).id);
                } else {
                    (*mtd).up(false);
                }
            }
            code::KEYC_RIGHT | code::L | code::PLUS => {
                let current = current.unwrap();
                if line.flat != 0 || (*mtd).children.get(current).expanded {
                    (*mtd).down(false);
                } else if line.flat == 0 {
                    (*mtd).children.get_mut(current).expanded = true;
                    mode_tree_build_id((*mtd).id);
                }
            }
            code::MINUS_META => {
                for id in (*mtd).children.roots.clone() {
                    (*mtd).children.get_mut(id).expanded = false;
                }
                mode_tree_build_id((*mtd).id);
            }
            code::PLUS_META => {
                for id in (*mtd).children.roots.clone() {
                    (*mtd).children.get_mut(id).expanded = true;
                }
                mode_tree_build_id((*mtd).id);
            }
            code::QUESTION_MARK | code::SLASH | code::S_CTRL => {
                (*mtd).search_dir = mode_tree_search_dir::MODE_TREE_SEARCH_FORWARD;
                mode_tree_set_prompt_id(
                    (*mtd).id,
                    client,
                    b"(search) ",
                    b"",
                    prompt_type::PROMPT_TYPE_SEARCH,
                    prompt_flags::PROMPT_NOFORMAT,
                    Rc::new(SearchPrompt { mode: (*mtd).id }),
                );
            }
            code::N => {
                (*mtd).search_dir = mode_tree_search_dir::MODE_TREE_SEARCH_FORWARD;
                mode_tree_search_set(mtd);
            }
            code::N_UPPER => {
                (*mtd).search_dir = mode_tree_search_dir::MODE_TREE_SEARCH_BACKWARD;
                mode_tree_search_set(mtd);
            }
            code::F => {
                let filter = (*mtd).filter.clone().unwrap_or_default();
                mode_tree_set_prompt_id(
                    (*mtd).id,
                    client,
                    b"(filter) ",
                    &filter,
                    prompt_type::PROMPT_TYPE_SEARCH,
                    prompt_flags::PROMPT_NOFORMAT,
                    Rc::new(FilterPrompt { mode: (*mtd).id }),
                );
            }
            code::C => {
                mode_tree_clear_prompt((*mtd).id);
                mode_tree_clear_filter(mtd);
            }
            code::V => {
                (*mtd).preview = match (*mtd).preview {
                    mode_tree_preview::MODE_TREE_PREVIEW_OFF => {
                        mode_tree_preview::MODE_TREE_PREVIEW_BIG
                    }
                    mode_tree_preview::MODE_TREE_PREVIEW_NORMAL => {
                        mode_tree_preview::MODE_TREE_PREVIEW_OFF
                    }
                    mode_tree_preview::MODE_TREE_PREVIEW_BIG => {
                        mode_tree_preview::MODE_TREE_PREVIEW_NORMAL
                    }
                };
                mode_tree_build_id((*mtd).id);
                if (*mtd).preview != mode_tree_preview::MODE_TREE_PREVIEW_OFF {
                    (*mtd).check_selected();
                }
            }
            _ => (),
        }
        0
    }
}

/// Make the tree of a mode that has a set of functions (`ModeTreeOps`) in place of raw pointers.
/// The result is the screen of the tree, which the mode gives to its pane. A pane that is gone
/// has no tree: the result is none.
pub fn mode_tree_start_ops(
    mode: ModeId,
    pane: PaneId,
    args: Option<&args>,
    ops: Rc<dyn ModeTreeOps>,
    menu: &'static [menu_item],
) -> Option<NonNull<screen>> {
    // A mode that has no arguments gets the defaults of none.
    let none = args::default();
    let screen = mode_tree_make(mode, pane, args.unwrap_or(&none), ops, menu)?;
    // The tree keeps the screen as long as the pane shows it.
    NonNull::new(screen.as_ptr())
}

/// Run a function on the live tree of a mode, in a scope of the table: it is not run if the tree is
/// gone. The function calls no other server code, and no function of the mode.
fn mode_tree_with_mut<R>(mode: ModeId, f: impl FnOnce(&mut mode_tree_data) -> R) -> Option<R> {
    with_state(|st| st.mode_trees.with_mut(mode, f))
}

/// Like `mode_tree_with_mut`, to read.
fn mode_tree_with_ref<R>(mode: ModeId, f: impl FnOnce(&mode_tree_data) -> R) -> Option<R> {
    with_state(|st| st.mode_trees.with(mode, f))
}

/// Add an item at the end of the children of `parent` (or of the roots) of the tree of a mode. The
/// item keeps the expanded state and the tag mark that the item with the same tag had before the
/// build. The result is none if the tree is gone.
pub fn mode_tree_add_id(
    mode: ModeId,
    parent: Option<mode_tree_item_id>,
    itemdata: ItemData,
    tag: u64,
    name: &[u8],
    text: Option<&[u8]>,
    expanded: Option<bool>,
) -> Option<mode_tree_item_id> {
    // The text ends at its first NUL byte, as a C string.
    let text = text.map(mode_tree_cstring);
    mode_tree_with_mut(mode, |t| t.add(parent, itemdata, tag, name, text, expanded))
}

/// Set the alignment of the name of an item of the tree of a mode: -1 to align left, 0 (default) to
/// not align, or 1 to align right. The item is one that `mode_tree_add_id` gave for the build that
/// runs.
pub fn mode_tree_align_id(mode: ModeId, mti: mode_tree_item_id, align: i32) {
    mode_tree_with_mut(mode, |t| t.children.get_mut(mti).align = align);
}

/// Make an item of the tree of a mode one that cannot be tagged. The item is one that
/// `mode_tree_add_id` gave for the build that runs.
pub fn mode_tree_no_tag_id(mode: ModeId, mti: mode_tree_item_id) {
    mode_tree_with_mut(mode, |t| t.children.get_mut(mti).no_tag = 1);
}

/// Make an item of the tree of a mode draw as its parent. The item is one that `mode_tree_add_id`
/// gave for the build that runs.
pub fn mode_tree_draw_as_parent_id(mode: ModeId, mti: mode_tree_item_id) {
    mode_tree_with_mut(mode, |t| t.children.get_mut(mti).draw_as_parent = 1);
}

/// Take an item out of the tree of a mode. The item is one that `mode_tree_add_id` gave for the
/// build that runs.
pub fn mode_tree_remove_id(mode: ModeId, mti: mode_tree_item_id) {
    mode_tree_with_mut(mode, |t| t.children.remove(mti));
}

/// Expand the item with a tag, if the tree shows it, and build the tree again if the item was
/// closed.
pub fn mode_tree_expand_id(mode: ModeId, tag: u64) {
    let opened = mode_tree_with_mut(mode, |t| {
        t.line_of_tag(tag).is_some_and(|line| t.expand_line(line))
    });
    if opened == Some(true) {
        mode_tree_build_id(mode);
    }
}

/// Expand the item on the current line, and build the tree again if it was closed. A tree with no
/// lines has no item to expand: nothing happens.
pub fn mode_tree_expand_current_id(mode: ModeId) {
    let opened = mode_tree_with_mut(mode, |t| t.expand_line(t.current as usize));
    if opened == Some(true) {
        mode_tree_build_id(mode);
    }
}

/// Make the item with a tag the current one. The result is true if the tree shows the item.
pub fn mode_tree_set_current_id(mode: ModeId, tag: u64) -> bool {
    mode_tree_with_mut(mode, |t| t.set_current(tag)).unwrap_or(false)
}

/// The number of tagged items.
pub fn mode_tree_count_tagged_id(mode: ModeId) -> u32 {
    mode_tree_with_ref(mode, mode_tree_data::count_tagged).unwrap_or(0)
}

/// The data of the item on the current line of the tree of a mode (none if the tree has no lines).
pub fn mode_tree_current_item(mode: ModeId) -> Option<ItemData> {
    mode_tree_with_ref(mode, |t| {
        let line = t.line_list.get(t.current as usize)?;
        Some(t.children.get(line.item).itemdata)
    })
    .flatten()
}

/// The name of the current line of the tree of a mode (none if the tree has no lines).
pub fn mode_tree_current_name_id(mode: ModeId) -> Option<Vec<u8>> {
    mode_tree_with_ref(mode, mode_tree_data::current_name).flatten()
}

/// Show a message in the status line of a client, for a prompt of a mode (in the log if there is
/// no client).
pub fn mode_tree_message(client: Option<ClientId>, text: &[u8]) {
    let c = client.map_or(null_mut(), client_ptr_any);
    // SAFETY: `c` is null or a client of the table.
    unsafe { status_message_set_bytes(c, -1, 1, false, false, text) }
}

/// Move the current line down. The result is false if the tree has no next line and `wrap` is
/// false.
pub fn mode_tree_down_id(mode: ModeId, wrap: bool) -> bool {
    mode_tree_with_mut(mode, |t| t.down(wrap)).unwrap_or(false)
}

/// Move the current line up.
pub fn mode_tree_up_id(mode: ModeId, wrap: bool) {
    mode_tree_with_mut(mode, |t| t.up(wrap));
}

/// Call a function with the data of each tagged item of the tree of a mode, or with the data of
/// the current item if no item is tagged and `current` is true. The function can end the mode: the
/// walk stops when the tree is freed, and it can build the tree again: the walk goes on with the
/// lines of the new tree. The function runs with no scope of the table open.
pub fn mode_tree_each_tagged_id(mode: ModeId, current: bool, mut f: impl FnMut(ItemData)) {
    if !mode_tree_is_live(mode) {
        return;
    }
    // A callback can kill the window of the mode itself: the tree is then freed (its items and its
    // line list go). Hold a reference so that the entry stays, and stop when it is dead.
    mode_tree_add_ref(mode);
    let mut fired = false;
    let mut i = 0;
    // The line `i` is read again at each step: a callback can build the tree again, and an item
    // that is gone has no data.
    while let Some(step) = mode_tree_with_ref(mode, |t| {
        let line = t.line_list.get(i)?;
        Some(
            t.children
                .try_get(line.item)
                .filter(|item| item.tagged != 0)
                .map(|item| item.itemdata),
        )
    })
    .flatten()
    {
        i += 1;
        if let Some(data) = step {
            fired = true;
            f(data);
        }
    }
    if !fired
        && current
        && let Some(data) = mode_tree_current_item(mode)
    {
        f(data);
    }
    mode_tree_remove_ref_id(mode);
}

/// Give a key (or a mouse event) to the tree of a mode. The key becomes `KEYC_NONE` if the tree
/// used it, or `\r` for a choice that the mode must act on. The result is true if the mode must
/// end. For a mouse event in the pane `position` gets the column and the line of the pane (and
/// keeps its value for the other keys). A mode that calls has its tree in the table: for a tree
/// that is gone the key is used and the mode does not end.
pub fn mode_tree_key_id(
    mode: ModeId,
    client: Option<ClientId>,
    key: &mut key_code,
    mouse: Option<&mouse_event>,
    position: Option<&mut (u32, u32)>,
) -> bool {
    let Some(mtd) = mode_tree_live(mode) else {
        *key = KEYC_NONE;
        return false;
    };
    // SAFETY: the tree is live, so its pointer is valid.
    unsafe { mode_tree_key_run(mtd.as_ptr(), client, key, mouse, position) != 0 }
}

/// Run a command from a template: `%1` in it is the name (if there is one). The command keeps its
/// bytes: they are not text. The client gets the error of a command that does not parse, in its
/// status line, and the server gets the error if there is no client. `fs` is the target that the
/// command starts with.
pub fn mode_tree_run_command_bytes(
    client: Option<ClientId>,
    fs: Option<&cmd_find_state>,
    template: &[u8],
    name: Option<&[u8]>,
) {
    let command = template_replace(template, name, 1);
    let command = until_nul(&command);
    if command.is_empty() {
        return;
    }
    let c = client.map_or(null_mut(), client_ptr_any);
    let fs = fs.map_or(null(), std::ptr::from_ref);

    // SAFETY: `c` is null or a client of the table, and `fs` is null or valid for the call. The
    // parser gives the error as a C string that is freed here.
    unsafe {
        let mut error: *mut u8 = null_mut();
        let state = cmdq_new_state(fs, null(), cmdq_state_flags::empty());
        let status = cmd_parse_and_append_bytes(command, None, c, state, &raw mut error);
        if status == cmd_parse_status::CMD_PARSE_ERROR {
            if !c.is_null() {
                *error = (*error).to_ascii_uppercase();
                status_message_set_bytes(
                    c,
                    -1,
                    1,
                    false,
                    false,
                    CStr::from_ptr(error.cast()).to_bytes(),
                );
            }
            free_(error);
        }
        cmdq_free_state(state);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn drawn_text_drops_the_bytes_that_are_not_utf8() {
        assert_eq!(mode_tree_drawn_text(b"xay"), "xay");
        // A byte that starts no character is dropped, and the text goes on.
        assert_eq!(mode_tree_drawn_text(b"x\x80y"), "xy");
        // A start byte takes the bytes of its sequence with it; a cut sequence ends the text.
        assert_eq!(mode_tree_drawn_text(b"x\xe9yzw"), "xw");
        assert_eq!(mode_tree_drawn_text(b"x\xe9y"), "x");
        // The text ends at a NUL byte.
        assert_eq!(mode_tree_drawn_text(b"ab\0cd"), "ab");
    }

    #[test]
    fn lowercase_search_ignores_case() {
        assert!(mode_tree_is_lowercase(b"beta 1-2"));
        assert!(mode_tree_is_lowercase(b""));
        assert!(!mode_tree_is_lowercase(b"Beta"));
        assert!(!mode_tree_is_lowercase(b"betA"));
    }

    #[test]
    fn find_with_and_without_case() {
        assert!(mode_tree_find(b"Alpha Beta", b"beta", true));
        assert!(!mode_tree_find(b"Alpha Beta", b"beta", false));
        assert!(mode_tree_find(b"Alpha Beta", b"Beta", false));
        assert!(!mode_tree_find(b"Alpha", b"alphabet", true));
        // A byte which is not UTF-8 is compared as a byte.
        assert!(mode_tree_find(b"a\xffB", b"\xffb", true));
        assert!(!mode_tree_find(b"a\xffB", b"\xfeb", true));
    }
}
