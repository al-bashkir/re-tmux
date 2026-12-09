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
use std::rc::Rc;

use crate::*;

pub type mode_tree_build_cb =
    Option<unsafe fn(_: NonNull<c_void>, _: *mut sort_criteria, _: *mut u64, _: *const u8)>;
pub type mode_tree_draw_cb = Option<
    unsafe fn(
        _: *mut c_void,
        _: Option<NonNull<c_void>>,
        _: *mut screen_write_ctx,
        _: c_uint,
        _: c_uint,
    ),
>;
/// Search an item for a string, ignoring the case if the last argument is true.
pub type mode_tree_search_cb =
    Option<unsafe fn(_: *mut c_void, _: NonNull<c_void>, _: *const u8, _: bool) -> bool>;
pub type mode_tree_menu_cb = Option<unsafe fn(_: NonNull<c_void>, _: *mut client, _: key_code)>;
pub type mode_tree_height_cb = Option<unsafe fn(_: *mut c_void, _: c_uint) -> c_uint>;
pub type mode_tree_key_cb =
    Option<unsafe fn(_: NonNull<c_void>, _: NonNull<c_void>, _: c_uint) -> key_code>;
/// Swap two items of the tree, the sort order is passed because windows keep no sort state.
pub type mode_tree_swap_cb =
    Option<unsafe fn(_: NonNull<c_void>, _: NonNull<c_void>, _: *mut sort_criteria) -> bool>;
/// Set the list of sort orders of a mode, and the order if there is none.
pub type mode_tree_sort_cb = Option<fn(_: &mut sort_criteria)>;
/// The help of a mode: the width it needs (0 for the default), the name of an item (for %1 in the
/// lines) and the lines.
pub type mode_tree_help_cb = Option<fn() -> (u32, &'static str, &'static [&'static str])>;
pub type mode_tree_each_cb =
    Option<unsafe fn(_: NonNull<c_void>, _: NonNull<c_void>, _: *mut client, _: key_code)>;

/// The data that a mode keeps for an item of its tree: a pointer for the modes that have raw
/// pointers (zero for none), a place in a list or an ID for the others. The tree only keeps it
/// and gives it back to the mode.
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

    /// The data of a mode that has a pointer for the item (adapter for those modes).
    pub fn from_ptr(ptr: *mut c_void) -> Self {
        Self(ptr.expose_provenance() as u64)
    }

    /// The pointer of data that `from_ptr` made (null for none).
    pub fn to_ptr(self) -> *mut c_void {
        std::ptr::with_exposed_provenance_mut(self.0 as usize)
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

/// The value of a flag as bytes (the last one if it is given more than once), or the default.
pub fn mode_tree_flag_or_default(args: Option<&args>, flag: u8, default: &str) -> Vec<u8> {
    args.filter(|args| args.has(flag))
        .and_then(|args| args.flag_values(flag).last())
        .map_or_else(
            || default.as_bytes().to_vec(),
            |value| value.as_string().to_bytes().to_vec(),
        )
}

/// Set the name of the view of the tree of a mode (see `mode_tree_view_name`).
pub fn mode_tree_view_name_id(mode: ModeId, name: &'static str) {
    // SAFETY: the tree is live, so its pointer is valid.
    mode_tree_with(mode, |mtd| unsafe { mode_tree_view_name(mtd, name) });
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
    /// Add the items of the tree (with `mode_tree_add`). `tag` is the tag of the item that stays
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

/// The functions of a mode that has raw pointers (adapter for the modes that are not rewritten).
struct RawModeTreeOps {
    /// The data of the mode: the first argument of its functions.
    modedata: *mut c_void,
    buildcb: mode_tree_build_cb,
    drawcb: mode_tree_draw_cb,
    searchcb: mode_tree_search_cb,
    menucb: mode_tree_menu_cb,
    heightcb: mode_tree_height_cb,
    keycb: mode_tree_key_cb,
    swapcb: mode_tree_swap_cb,
    sortcb: mode_tree_sort_cb,
    helpcb: mode_tree_help_cb,
}

// SAFETY (for every call of a function of `RawModeTreeOps`): the struct is made by
// `mode_tree_start`, whose caller promises that the functions can be called with `modedata` for as
// long as the tree is live. The tree calls them only from the mode functions of the server.
impl ModeTreeOps for RawModeTreeOps {
    fn build(&self, _mode: ModeId, crit: &mut sort_criteria, tag: &mut u64, filter: Option<&[u8]>) {
        let filter = filter.map(mode_tree_cstring);
        // SAFETY: see above. The filter is a C string that lives to the end of the call.
        unsafe {
            (self.buildcb.unwrap())(
                NonNull::new(self.modedata).unwrap(),
                crit,
                tag,
                filter.as_ref().map_or(null(), |f| f.as_ptr().cast()),
            );
        }
    }

    fn has_draw(&self) -> bool {
        self.drawcb.is_some()
    }

    fn draw(&self, _mode: ModeId, item: ItemData, ctx: &mut TreeCtx<'_>, sx: u32, sy: u32) {
        if let Some(drawcb) = self.drawcb {
            // SAFETY: see above. The context is valid for the call.
            unsafe {
                drawcb(
                    self.modedata,
                    NonNull::new(item.to_ptr()),
                    ctx.as_ptr(),
                    sx,
                    sy,
                );
            }
        }
    }

    fn search(&self, _mode: ModeId, item: ItemData, text: &[u8], icase: bool) -> Option<bool> {
        let searchcb = self.searchcb?;
        let text = mode_tree_cstring(text);
        // SAFETY: see above. The text is a C string that lives to the end of the call.
        Some(unsafe {
            searchcb(
                self.modedata,
                NonNull::new(item.to_ptr()).unwrap(),
                text.as_ptr().cast(),
                icase,
            )
        })
    }

    fn menu(&self, _mode: ModeId, client: Option<ClientId>, key: key_code) {
        if let Some(menucb) = self.menucb {
            let c = client.map_or(null_mut(), client_ptr_any);
            // SAFETY: see above. The client is a client of the table or null.
            unsafe { menucb(NonNull::new(self.modedata).unwrap(), c, key) }
        }
    }

    fn height(&self, mode: ModeId, sy: u32) -> Option<u32> {
        let heightcb = self.heightcb?;
        let mtd = with_state(|st| st.mode_trees.get(mode)).map_or(null_mut(), NonNull::as_ptr);
        // SAFETY: see above. The first argument is the tree, as in C.
        Some(unsafe { heightcb(mtd.cast(), sy) })
    }

    fn key(&self, _mode: ModeId, item: ItemData, line: u32) -> Option<key_code> {
        let keycb = self.keycb?;
        // SAFETY: see above.
        Some(unsafe {
            keycb(
                NonNull::new(self.modedata).unwrap(),
                NonNull::new(item.to_ptr()).unwrap(),
                line,
            )
        })
    }

    fn swap(
        &self,
        _mode: ModeId,
        a: ItemData,
        b: ItemData,
        crit: &mut sort_criteria,
    ) -> Option<bool> {
        let swapcb = self.swapcb?;
        let (a, b) = (NonNull::new(a.to_ptr())?, NonNull::new(b.to_ptr())?);
        // SAFETY: see above.
        Some(unsafe { swapcb(a, b, crit) })
    }

    fn sort(&self, crit: &mut sort_criteria) {
        if let Some(sortcb) = self.sortcb {
            sortcb(crit);
        }
    }

    fn help(&self) -> Option<(u32, &'static str, &'static [&'static str])> {
        self.helpcb.map(|helpcb| helpcb())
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

    wp: *mut window_pane,
    /// The pane of the tree (the ID of `wp`).
    pane: PaneId,
    /// The data of a mode that has raw pointers (null for the others): `mode_tree_each_tagged`
    /// gives it to its function.
    modedata: *mut c_void,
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

    screen: screen,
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

    fn line_item_mut(&mut self, line: usize) -> &mut mode_tree_item {
        let id = self.line_list[line].item;
        self.children.get_mut(id)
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

unsafe fn mode_tree_check_selected(mtd: *mut mode_tree_data) {
    unsafe {
        let line_size = (*mtd).line_list.len() as u32;

        if (*mtd).height == 0 {
            return;
        }

        // If the list has shrunk, do not leave empty lines at the bottom.
        if line_size <= (*mtd).height {
            (*mtd).offset = 0;
        } else if (*mtd).offset > line_size - (*mtd).height {
            (*mtd).offset = line_size - (*mtd).height;
        }

        // If the current line would now be off screen move the offset so it is
        // visible.
        if (*mtd).current < (*mtd).offset {
            (*mtd).offset = (*mtd).current;
        } else if (*mtd).current > (*mtd).offset + (*mtd).height - 1 {
            (*mtd).offset = (*mtd).current - (*mtd).height + 1;
        }
    }
}

unsafe fn mode_tree_clear_lines(mtd: *mut mode_tree_data) {
    unsafe {
        (*mtd).line_list = Vec::new();
    }
}

unsafe fn mode_tree_build_lines(mtd: *mut mode_tree_data, ids: &[mode_tree_item_id], depth: u32) {
    // SAFETY: the caller gives a valid tree. The mode callback gets the data of the mode and the
    // data of an item, and does not touch the tree.
    unsafe {
        let mut flat = 1;

        (*mtd).depth = depth;
        if depth > (*mtd).maxdepth {
            (*mtd).maxdepth = depth;
        }
        for &id in ids {
            (*mtd).line_list.push(mode_tree_line {
                item: id,
                depth,
                last: (Some(&id) == ids.last()) as i32,
                flat: 0,
            });

            let line = (*mtd).line_list.len() as u32 - 1;
            let item = (*mtd).children.get_mut(id);
            item.line = line;
            if !item.children.is_empty() {
                flat = 0;
            }
            if item.expanded {
                let children = item.children.clone();
                mode_tree_build_lines(mtd, &children, depth + 1);
            }

            let itemdata = (*mtd).children.get(id).itemdata;
            let ops = (*mtd).ops.clone();
            let key = if let Some(key) = ops.key((*mtd).id, itemdata, line) {
                if key == KEYC_UNKNOWN { KEYC_NONE } else { key }
            } else if line < 10 {
                (b'0' as u32 + line) as u64
            } else if line < 36 {
                KEYC_META | (b'a' as u32 + line - 10) as u64
            } else {
                KEYC_NONE
            };
            let item = (*mtd).children.get_mut(id);
            item.key = key;
            item.keystr = (key != KEYC_NONE)
                .then(|| CString::new(key_string_lookup_key(key, 0)).unwrap_or_default());
        }
        for &id in ids {
            for line in &mut (*mtd).line_list {
                if line.item == id {
                    line.flat = flat;
                }
            }
        }
    }
}

fn mode_tree_clear_tagged(list: &mut mode_tree_list, ids: &[mode_tree_item_id]) {
    for &id in ids {
        let item = list.get_mut(id);
        item.tagged = 0;
        let children = item.children.clone();
        mode_tree_clear_tagged(list, &children);
    }
}

pub unsafe fn mode_tree_up(mtd: *mut mode_tree_data, wrap: i32) {
    unsafe {
        if (*mtd).line_list.is_empty() {
            return;
        }
        if (*mtd).current == 0 {
            if wrap != 0 {
                (*mtd).current = (*mtd).line_list.len() as u32 - 1;
                if (*mtd).line_list.len() as u32 >= (*mtd).height {
                    (*mtd).offset = (*mtd).line_list.len() as u32 - (*mtd).height;
                }
            }
        } else {
            (*mtd).current -= 1;
            if (*mtd).current < (*mtd).offset {
                (*mtd).offset -= 1;
            }
        }
    }
}

pub unsafe fn mode_tree_down(mtd: *mut mode_tree_data, wrap: i32) -> bool {
    unsafe {
        if (*mtd).line_list.is_empty() {
            return false;
        }
        if (*mtd).current == (*mtd).line_list.len() as u32 - 1 {
            if wrap != 0 {
                (*mtd).current = 0;
                (*mtd).offset = 0;
            } else {
                return false;
            }
        } else {
            (*mtd).current += 1;
            if (*mtd).current > ((*mtd).offset + (*mtd).height).wrapping_sub(1) {
                (*mtd).offset += 1;
            }
        }

        true
    }
}

/// Swap the current item with the next one (`direction` 1) or previous one (-1) at the same depth
/// and with the same parent, if the mode allows it.
unsafe fn mode_tree_swap(mtd: *mut mode_tree_data, direction: isize) {
    unsafe {
        let line_list = &(*mtd).line_list;
        let Some(current) = line_list.get((*mtd).current as usize) else {
            return;
        };
        let current_depth = current.depth;

        // Find the next line at the same depth with the same parent.
        let mut swap_with = (*mtd).current as usize;
        let swap_with_depth = loop {
            match swap_with.checked_add_signed(direction) {
                Some(next) if next < line_list.len() => swap_with = next,
                _ => return,
            }
            let depth = line_list[swap_with].depth;
            if depth <= current_depth {
                break depth;
            }
        };
        if swap_with_depth != current_depth {
            return;
        }

        let cur_itemdata = (*mtd).children.get(current.item).itemdata;
        let other_itemdata = (*mtd).children.get(line_list[swap_with].item).itemdata;
        let ops = (*mtd).ops.clone();
        let mode = (*mtd).id;
        if ops.swap(mode, cur_itemdata, other_itemdata, &mut (*mtd).sort_crit) == Some(true) {
            (*mtd).current = swap_with as u32;
            mode_tree_build(mtd);
        }
    }
}

// As C: NULL for customize-mode top-level lines (and, as master, for no lines).
pub unsafe fn mode_tree_get_current_ptr(mtd: *mut mode_tree_data) -> *mut c_void {
    unsafe {
        let line_list = &(*mtd).line_list;
        line_list
            .get((*mtd).current as usize)
            .map_or(null_mut(), |l| {
                (*mtd).children.get(l.item).itemdata.to_ptr()
            })
    }
}

/// The name of the current line; null if there are no lines (C reads it through a null pointer).
pub unsafe fn mode_tree_get_current_name(mtd: *mut mode_tree_data) -> *const u8 {
    unsafe {
        let line_list = &(*mtd).line_list;
        line_list
            .get((*mtd).current as usize)
            .map_or(null(), |line| {
                (*mtd).children.get(line.item).name.as_ptr().cast()
            })
    }
}

pub unsafe fn mode_tree_expand_current(mtd: *mut mode_tree_data) {
    unsafe {
        if !(*mtd).line_item((*mtd).current as usize).expanded {
            (*mtd).line_item_mut((*mtd).current as usize).expanded = true;
            mode_tree_build(mtd);
        }
    }
}

#[expect(dead_code, reason = "no mode collapses the current item any more")]
pub unsafe fn mode_tree_collapse_current(mtd: *mut mode_tree_data) {
    unsafe {
        if (*mtd).line_item((*mtd).current as usize).expanded {
            (*mtd).line_item_mut((*mtd).current as usize).expanded = false;
            mode_tree_build(mtd);
        }
    }
}

pub fn mode_tree_get_tag(mtd: &mode_tree_data, tag: u64) -> Option<usize> {
    mtd.line_list
        .iter()
        .position(|line| mtd.children.get(line.item).tag == tag)
}

pub unsafe fn mode_tree_expand(mtd: *mut mode_tree_data, tag: u64) {
    unsafe {
        let Some(found) = mode_tree_get_tag(&*mtd, tag) else {
            return;
        };
        if !(*mtd).line_item(found).expanded {
            (*mtd).line_item_mut(found).expanded = true;
            mode_tree_build(mtd);
        }
    }
}

pub unsafe fn mode_tree_set_current(mtd: *mut mode_tree_data, tag: u64) -> bool {
    unsafe {
        if let Some(found) = mode_tree_get_tag(&*mtd, tag) {
            (*mtd).current = found as u32;
            mode_tree_check_selected(mtd);
            return true;
        }
        let line_size = (*mtd).line_list.len() as u32;
        if (*mtd).current >= line_size {
            if line_size == 0 {
                return false;
            }
            (*mtd).current = line_size - 1;
            mode_tree_check_selected(mtd);
        }
        false
    }
}

pub unsafe fn mode_tree_count_tagged(mtd: *mut mode_tree_data) -> u32 {
    unsafe {
        (*mtd)
            .line_list
            .iter()
            .filter(|line| (*mtd).children.get(line.item).tagged != 0)
            .count() as u32
    }
}

pub unsafe fn mode_tree_each_tagged(
    mtd: *mut mode_tree_data,
    cb: mode_tree_each_cb,
    c: *mut client,
    key: key_code,
    current: i32,
) {
    // SAFETY: the caller gives a valid tree. The function of the mode is valid for the data of the
    // mode and of its items, as for `mode_tree_start`.
    unsafe {
        let modedata = (*mtd).modedata;
        mode_tree_each_tagged_with(mtd, current != 0, &mut |item| {
            cb.unwrap()(
                NonNull::new(modedata).unwrap(),
                NonNull::new(item.to_ptr()).unwrap(),
                c,
                key,
            );
        });
    }
}

/// Call a function with the data of each tagged item, or with the data of the current one if no
/// item is tagged and `current` is true.
///
/// # Safety
/// `mtd` is a valid tree.
unsafe fn mode_tree_each_tagged_with(
    mtd: *mut mode_tree_data,
    current: bool,
    f: &mut dyn FnMut(ItemData),
) {
    unsafe {
        let mut fired = false;
        // A callback can kill the window of the mode itself: mode_tree_free then
        // frees the items and the line list. Hold a reference so that the data
        // stays readable, and stop when it is dead.
        mode_tree_add_ref((*mtd).id);
        let mut i = 0;
        while mode_tree_is_live((*mtd).id) && i < (*mtd).line_list.len() {
            let id = (&(*mtd).line_list)[i].item;
            i += 1;
            // A callback can build the tree again: an item that is gone has no data.
            let Some(mti) = (*mtd).children.try_get(id) else {
                continue;
            };
            if mti.tagged != 0 {
                fired = true;
                f(mti.itemdata);
            }
        }
        if mode_tree_is_live((*mtd).id) && !fired && current {
            f((*mtd).line_item((*mtd).current as usize).itemdata);
        }
        mode_tree_remove_ref(mtd);
    }
}

/// Make the tree of a mode (adapter for the modes that have raw pointers): the tree has one
/// reference, and it is in the table until the last one goes. `mode` is the ID of the entry of the
/// mode.
pub unsafe fn mode_tree_start(
    mode: ModeId,
    wp: *mut window_pane,
    args: *mut args,
    buildcb: mode_tree_build_cb,
    drawcb: mode_tree_draw_cb,
    searchcb: mode_tree_search_cb,
    menucb: mode_tree_menu_cb,
    heightcb: mode_tree_height_cb,
    keycb: mode_tree_key_cb,
    swapcb: mode_tree_swap_cb,
    sortcb: mode_tree_sort_cb,
    helpcb: mode_tree_help_cb,
    modedata: *mut c_void,
    menu: &'static [menu_item],
    s: *mut *mut screen,
) -> *mut mode_tree_data {
    unsafe {
        let ops = Rc::new(RawModeTreeOps {
            modedata,
            buildcb,
            drawcb,
            searchcb,
            menucb,
            heightcb,
            keycb,
            swapcb,
            sortcb,
            helpcb,
        });
        let mtd = mode_tree_make(mode, wp, args, ops, modedata, menu);
        *s = &raw mut (*mtd.as_ptr()).screen;
        mtd.as_ptr()
    }
}

/// Make a tree and put it in the table, with one reference.
///
/// # Safety
/// `wp` is a valid pane and `args` are valid arguments.
unsafe fn mode_tree_make(
    mode: ModeId,
    wp: *mut window_pane,
    args: *mut args,
    ops: Rc<dyn ModeTreeOps>,
    modedata: *mut c_void,
    menu: &'static [menu_item],
) -> NonNull<mode_tree_data> {
    // SAFETY: the caller gives a valid pane. A zeroed `screen` is made valid by `screen_init`, and
    // a zeroed direction is `MODE_TREE_SEARCH_FORWARD`.
    unsafe {
        let mut mtd = Box::new(mode_tree_data {
            id: mode,
            wp,
            pane: PaneId((*wp).id),
            modedata,
            menu,
            preview: match args_has_count(args, b'N') {
                _ if !ops.has_draw() => mode_tree_preview::MODE_TREE_PREVIEW_OFF,
                0 => mode_tree_preview::MODE_TREE_PREVIEW_NORMAL,
                1 => mode_tree_preview::MODE_TREE_PREVIEW_OFF,
                _ => mode_tree_preview::MODE_TREE_PREVIEW_BIG,
            },
            ops,
            zoomed: 0,
            sort_crit: sort_criteria_from_args(args),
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
            screen: zeroed(),
            prompt: None,
            prompt_cx: 0,
            prompt_top: false,
            search: None,
            filter: if args_has(args, 'f') {
                cstr_bytes(args_get_(args, 'f')).map(<[u8]>::to_vec)
            } else {
                None
            },
            no_matches: Default::default(),
            search_dir: zeroed(),
            search_icase: false,
            help: false,
        });

        let s = &raw mut mtd.screen;
        screen_init(
            s,
            screen_size_x(&raw mut (*wp).base),
            screen_size_y(&raw mut (*wp).base),
            0,
        );
        (*s).mode &= !mode_flag::MODE_CURSOR;

        // The table owns the tree. The pointer stays valid until the last reference goes.
        with_state(|st| st.mode_trees.insert(mode, mtd, 1))
    }
}

pub unsafe fn mode_tree_zoom(mtd: *mut mode_tree_data, args: *mut args) {
    // SAFETY: the caller gives a valid tree and valid arguments.
    unsafe { mode_tree_zoom_flag(mtd, (*args).has(b'Z')) }
}

/// Zoom the pane of the tree if the flag is set, and keep what the zoom was.
///
/// # Safety
/// `mtd` is a valid tree.
unsafe fn mode_tree_zoom_flag(mtd: *mut mode_tree_data, zoom: bool) {
    unsafe {
        let wp: *mut window_pane = (*mtd).wp;

        if zoom {
            (*mtd).zoomed = ((*(*wp).window).flags & window_flag::ZOOMED).bits();
            if (*mtd).zoomed == 0 && window_zoom(wp) == 0 {
                server_redraw_window((*wp).window);
            }
        } else {
            (*mtd).zoomed = -1;
        }
    }
}

pub unsafe fn mode_tree_set_height(mtd: *mut mode_tree_data) {
    unsafe {
        let s: *mut screen = &raw mut (*mtd).screen;

        let ops = (*mtd).ops.clone();
        if let Some(height) = ops.height((*mtd).id, screen_size_y(s)) {
            if height < screen_size_y(s) {
                (*mtd).height = screen_size_y(s) - height;
            }
        } else if (*mtd).preview == mode_tree_preview::MODE_TREE_PREVIEW_NORMAL {
            (*mtd).height = (screen_size_y(s) / 3) * 2;
            if (*mtd).height > (*mtd).line_list.len() as u32 {
                (*mtd).height = screen_size_y(s) / 2;
            }
            if (*mtd).height < 10 {
                (*mtd).height = screen_size_y(s);
            }
        } else if (*mtd).preview == mode_tree_preview::MODE_TREE_PREVIEW_BIG {
            (*mtd).height = screen_size_y(s) / 4;
            if (*mtd).height > (*mtd).line_list.len() as u32 {
                (*mtd).height = (*mtd).line_list.len() as u32;
            }
            if (*mtd).height < 2 {
                (*mtd).height = 2;
            }
        } else {
            (*mtd).height = screen_size_y(s);
        }
        if screen_size_y(s) - (*mtd).height < 2 {
            (*mtd).height = screen_size_y(s);
        }
    }
}

pub unsafe fn mode_tree_build(mtd: *mut mode_tree_data) {
    unsafe {
        let s = &raw mut (*mtd).screen;

        let mut tag = if !(*mtd).line_list.is_empty() {
            (*mtd).line_item((*mtd).current as usize).tag
        } else {
            u64::MAX
        };

        (*mtd).saved = std::mem::take(&mut (*mtd).children);

        let ops = (*mtd).ops.clone();
        ops.sort(&mut (*mtd).sort_crit);
        let filter = (*mtd).filter.clone();
        ops.build(
            (*mtd).id,
            &mut (*mtd).sort_crit,
            &mut tag,
            filter.as_deref(),
        );
        (*mtd).no_matches = (*mtd).children.roots.is_empty() as i32;
        if (*mtd).no_matches != 0 {
            ops.build((*mtd).id, &mut (*mtd).sort_crit, &mut tag, None);
        }

        (*mtd).saved = mode_tree_list::default();

        mode_tree_clear_lines(mtd);
        (*mtd).maxdepth = 0;
        let roots = (*mtd).children.roots.clone();
        mode_tree_build_lines(mtd, &roots, 0);

        if !(*mtd).line_list.is_empty() && tag == u64::MAX {
            tag = (*mtd).line_item((*mtd).current as usize).tag;
        }

        (*mtd).width = screen_size_x(s);
        if (*mtd).preview != mode_tree_preview::MODE_TREE_PREVIEW_OFF {
            mode_tree_set_height(mtd);
        } else {
            (*mtd).height = screen_size_y(s);
        }
        mode_tree_set_current(mtd, tag);
        mode_tree_check_selected(mtd);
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

/// Remove a reference from a tree (adapter for the code that has the pointer of the tree).
///
/// # Safety
/// `mtd` is a tree of the table (live or freed).
pub unsafe fn mode_tree_remove_ref(mtd: *mut mode_tree_data) {
    // SAFETY: the caller gives a valid tree.
    mode_tree_remove_ref_id(unsafe { (*mtd).id });
}

pub unsafe fn mode_tree_free(mtd: *mut mode_tree_data) {
    unsafe {
        let wp = (*mtd).wp;

        if (*mtd).zoomed == 0 {
            server_unzoom_window((*wp).window);
        }

        mode_tree_clear_prompt((*mtd).id);
        (*mtd).children = mode_tree_list::default();
        mode_tree_clear_lines(mtd);
        screen_free(&mut (*mtd).screen);

        (*mtd).search = None;
        (*mtd).filter = None;

        with_state(|st| st.mode_trees.close((*mtd).id));
        mode_tree_remove_ref(mtd);
    }
}

pub unsafe fn mode_tree_resize(mtd: *mut mode_tree_data, sx: u32, sy: u32) {
    unsafe {
        let s: *mut screen = &raw mut (*mtd).screen;

        screen_resize(&mut *s, sx, sy, false);

        mode_tree_build(mtd);
        mode_tree_draw(&mut *mtd);

        (*(*mtd).wp).flags |= window_pane_flags::PANE_REDRAW;
    }
}

/// Set the name of the view that is shown in the title of the box.
pub unsafe fn mode_tree_view_name(mtd: *mut mode_tree_data, name: &'static str) {
    unsafe {
        (*mtd).view_name = Some(name);
    }
}

/// Add an item at the end of the children of `parent` (or of the roots). The item keeps the
/// expanded state and the tag mark that the item with the same tag had before the build.
pub unsafe fn mode_tree_add(
    mtd: *mut mode_tree_data,
    parent: Option<mode_tree_item_id>,
    itemdata: *mut c_void,
    tag: u64,
    name: &str,
    text: *const u8,
    expanded: Option<bool>,
) -> mode_tree_item_id {
    // SAFETY: the caller gives a valid tree, and `text` is null or a C string.
    unsafe {
        let text = (!text.is_null()).then(|| CStr::from_ptr(text.cast()).to_owned());
        mode_tree_add_data(
            mtd,
            parent,
            ItemData::from_ptr(itemdata),
            tag,
            name,
            text,
            expanded,
        )
    }
}

/// Add an item with data and text that are already made (`mode_tree_add` and `mode_tree_add_id`).
///
/// # Safety
/// `mtd` is a valid tree.
unsafe fn mode_tree_add_data(
    mtd: *mut mode_tree_data,
    parent: Option<mode_tree_item_id>,
    itemdata: ItemData,
    tag: u64,
    name: &str,
    text: Option<CString>,
    expanded: Option<bool>,
) -> mode_tree_item_id {
    // SAFETY: the caller gives a valid tree.
    unsafe {
        // log_debug("%s: %llu, %s %s", __func__, (unsigned long long)tag, name, (text == NULL ? "" : text));

        // A name that has a NUL byte ends there, as the C string of the item did.
        let name = CString::new(name.split('\0').next().unwrap_or_default()).unwrap_or_default();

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

        let list = &mut (*mtd).children;
        if let Some(saved) = (*mtd).saved.find(tag) {
            let saved = (*mtd).saved.get(saved);
            if parent.is_none_or(|parent| list.get(parent).expanded) {
                item.tagged = saved.tagged;
            }
            item.expanded = saved.expanded;
        } else {
            item.expanded = expanded.unwrap_or(true);
        }

        list.add(parent, item)
    }
}

pub unsafe fn mode_tree_draw_as_parent(mtd: *mut mode_tree_data, mti: mode_tree_item_id) {
    // SAFETY: the caller gives a valid tree and an item of it.
    unsafe { (*mtd).children.get_mut(mti).draw_as_parent = 1 };
}

pub unsafe fn mode_tree_no_tag(mtd: *mut mode_tree_data, mti: mode_tree_item_id) {
    // SAFETY: the caller gives a valid tree and an item of it.
    unsafe { (*mtd).children.get_mut(mti).no_tag = 1 };
}

/// Set the alignment of the name of an item: -1 to align left, 0 (default) to not align, or 1 to
/// align right.
pub unsafe fn mode_tree_align(mtd: *mut mode_tree_data, mti: mode_tree_item_id, align: i32) {
    // SAFETY: the caller gives a valid tree and an item of it.
    unsafe { (*mtd).children.get_mut(mti).align = align };
}

pub unsafe fn mode_tree_remove(mtd: *mut mode_tree_data, mti: mode_tree_item_id) {
    // SAFETY: the caller gives a valid tree and an item of it.
    unsafe { (*mtd).children.remove(mti) };
}

pub fn mode_tree_draw(mtd: &mut mode_tree_data) {
    if mtd.line_list.is_empty() {
        return;
    }

    let w = mtd.width;
    let h = mtd.height;
    if w == 0 || h == 0 {
        return;
    }

    let window = pane_window_id(mtd.pane);
    let mut gc0 = GRID_DEFAULT_CELL;
    let mut gc = tree_style_cell(window, c!("tree-mode-selection-style"));
    let box_gc = tree_style_cell(window, c!("tree-mode-border-style"));

    let dfg = gc.fg;
    let dfg0 = gc0.fg;

    let mut ctx = TreeCtx::start(&mut mtd.screen);
    ctx.clear_screen(8);
    let mut ft = FormatTree::new(None, None, FORMAT_NONE, format_flags::empty());
    ft.defaults(None, None, None, Some(mtd.pane));

    'done: {
        let items = &mtd.children;
        let mut keylen: i32 = 0;
        for line in &mtd.line_list {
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
        let mut alignlen = vec![0usize; mtd.maxdepth as usize + 1];
        for line in &mtd.line_list {
            let len = items.get(line.item).name.as_bytes().len();
            if items.get(line.item).align != 0
                && let Some(max) = alignlen.get_mut(line.depth as usize)
                && len > *max
            {
                *max = len;
            }
        }

        for i in 0..mtd.line_list.len() {
            // line = &mtd.line_list[i] // but we don't want to borrow
            if (i as u32) < mtd.offset {
                continue;
            }
            if i as u32 > (mtd.offset + h).wrapping_sub(1) {
                break;
            }
            let mti = items.get(mtd.line_list[i].item);

            ctx.cursor_move(0, i as i32 - mtd.offset as i32);

            // The prefix (the key, the lines of the tree and the + or -) is a format with the
            // values of the line; only the text of the program is expanded.
            if let Some(keystr) = &mti.keystr {
                ft.add("mode_tree_key", keystr.to_string_lossy());
            } else {
                ft.add("mode_tree_key", "");
            }
            ft.add("mode_tree_key_width", keylen);
            ft.add("mode_tree_selected", (i as u32 == mtd.current) as i32);
            let depth = mtd.line_list[i].depth;
            if depth == 0 {
                ft.add("mode_tree_repeat", 0);
                ft.add("mode_tree_branch", "0");
                ft.add("mode_tree_parent_last", "0");
            } else {
                ft.add("mode_tree_repeat", depth - 1);
                ft.add("mode_tree_branch", "1");
                if let Some(parent) = mti.parent
                    && mtd.line_list[items.get(parent).line as usize].last != 0
                {
                    ft.add("mode_tree_parent_last", "1");
                } else {
                    ft.add("mode_tree_parent_last", "0");
                }
            }
            if mti.children.is_empty() {
                ft.add("mode_tree_has_children", "0");
            } else {
                ft.add("mode_tree_has_children", "1");
            }
            ft.add("mode_tree_last", mtd.line_list[i].last);
            ft.add("mode_tree_expanded", mti.expanded as i32);
            ft.add("mode_tree_flat", mtd.line_list[i].flat);
            let prefix = mode_tree_prefix(&ft);
            let prefix_width = format_width(prefix.as_bytes()).min(w);

            let tag = if mti.tagged != 0 { "*" } else { "" };
            // Like "%*s": padded on the left for a positive align, on the right for a
            // negative one.
            let name_pad = match mti.align {
                0 => 0,
                _ => alignlen
                    .get(mtd.line_list[i].depth as usize)
                    .map_or(0, |len| len.saturating_sub(mti.name.as_bytes().len())),
            };
            let (pad_left, pad_right) = if mti.align < 0 {
                (0, name_pad)
            } else {
                (name_pad, 0)
            };
            let separator = if mti.text.is_none() {
                ""
            } else {
                "#[fg=themelightgrey]: #[default]"
            };
            // The name keeps its bytes: the screen drops those that are not UTF-8, as in tmux.
            let text = [
                " ".repeat(pad_left).as_bytes(),
                mti.name.as_bytes(),
                " ".repeat(pad_right).as_bytes(),
                tag.as_bytes(),
                separator.as_bytes(),
            ]
            .concat();
            let left = w.saturating_sub(prefix_width);
            let text_width = format_width(&text).min(left);
            let width = prefix_width + text_width;

            if mti.tagged != 0 {
                gc.fg = COLOUR_THEME_CYAN | COLOUR_FLAG_THEME;
                gc0.fg = COLOUR_THEME_CYAN | COLOUR_FLAG_THEME;
            }

            let row = i as i32 - mtd.offset as i32;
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
                ctx.cursor_move(prefix_width as i32, row);
                ctx.draw_format(line_gc, left, &text, default_colours);
                if let Some(item_text) = &mti.text
                    && width < w
                {
                    ctx.cursor_move(width as i32, row);
                    ctx.draw_format(line_gc, w - width, item_text.to_bytes(), default_colours);
                }
            }

            if mti.tagged != 0 {
                gc.fg = dfg;
                gc0.fg = dfg0;
            }
        }

        if mtd.preview == mode_tree_preview::MODE_TREE_PREVIEW_OFF {
            break 'done;
        }

        let sy = ctx.size().1;
        if sy <= 4 || h < 2 || sy - h <= 4 || w <= 4 {
            break 'done;
        }

        let line = &mtd.line_list[mtd.current as usize];
        let mut mti = items.get(line.item);
        if mti.draw_as_parent != 0 {
            // C reads the parent of a root through a null pointer; a root draws itself.
            mti = mti.parent.map_or(mti, |parent| items.get(parent));
        }

        ctx.cursor_move(0, h as i32);
        ctx.draw_box(w, sy - h, &box_gc);

        let name = mti.name.to_string_lossy();
        let text = if mtd.sort_crit.order_seq.is_some() {
            format!(
                " {} (sort: {}{}){}",
                name,
                sort_order_to_string(mtd.sort_crit.order).unwrap_or_default(),
                if mtd.sort_crit.reversed {
                    ", reversed"
                } else {
                    ""
                },
                mtd.view_name
                    .map_or_else(String::new, |name| format!(" (view: {name})")),
            )
        } else {
            format!(" {name}")
        };
        if w - 2 >= text.len() as u32 {
            ctx.cursor_move(1, h as i32);
            ctx.puts(&box_gc, &text);

            let n = if mtd.no_matches != 0 {
                "no matches".len()
            } else {
                "active".len()
            };

            if mtd.filter.is_some() && w as usize - 2 >= text.len() + 10 + n + 2 {
                ctx.puts(&box_gc, " (filter: ");
                if mtd.no_matches != 0 {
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
            let ops = mtd.ops.clone();
            ops.draw(mtd.id, mti.itemdata, &mut ctx, box_x, box_y);
        }
    }
    // done:
    if mtd.help {
        mode_tree_draw_help(&mtd.ops, mtd.pane, &mut ctx);
    }
    if let Some(prompt) = mtd.prompt {
        mode_tree_draw_prompt(prompt, mtd.prompt_top, &mut mtd.prompt_cx, &mut ctx);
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
unsafe fn mode_tree_prompt_mouse(
    mtd: *mut mode_tree_data,
    m: Option<&mouse_event>,
    redraw: &mut bool,
) -> prompt_key_result {
    unsafe {
        let Some(m) = m else {
            return prompt_key_result::PROMPT_KEY_NOT_HANDLED;
        };
        if MOUSE_BUTTONS(m.b) != MOUSE_BUTTON_1 || MOUSE_DRAG(m.b) || MOUSE_RELEASE(m.b) {
            return prompt_key_result::PROMPT_KEY_NOT_HANDLED;
        }
        let Some((x, y)) = mouse_at(PaneId((*(*mtd).wp).id), m, false) else {
            return prompt_key_result::PROMPT_KEY_NOT_HANDLED;
        };
        let sx = screen_size_x(&raw mut (*mtd).screen);
        let py = if (*mtd).prompt_top {
            Some(0)
        } else {
            screen_size_y(&raw mut (*mtd).screen).checked_sub(1)
        };
        if py != Some(y) {
            return prompt_key_result::PROMPT_KEY_NOT_HANDLED;
        }
        match (*mtd).prompt {
            Some(id) => prompt_mouse(id, x, 0, sx, redraw),
            None => prompt_key_result::PROMPT_KEY_NOT_HANDLED,
        }
    }
}

/// Close the prompt of the mode and let go of the reference that it holds.
fn mode_tree_clear_prompt(mode: ModeId) {
    let prompt = with_state(|st| st.mode_trees.with_mut_any(mode, |t| t.prompt.take())).flatten();
    if let Some(prompt) = prompt {
        // The free function of the prompt can call any code: no scope is open here.
        prompt_free(prompt);
        with_state(|st| {
            st.mode_trees
                .with_mut_any(mode, |t| t.screen.mode &= !mode_flag::MODE_CURSOR)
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

    if let Some(mtd) = with_state(|st| st.mode_trees.get(mode)) {
        // SAFETY: the tree is in the table (this mode is calling), so its pointer is valid.
        unsafe {
            mode_tree_draw(&mut *mtd.as_ptr());
            (*(*mtd.as_ptr()).wp).flags |= window_pane_flags::PANE_REDRAW;
        }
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

/// Open a prompt for the mode, with C functions (adapter for the modes that have raw pointers):
/// the callbacks get `c`, the client that types. `freecb` is called when the prompt goes (None for
/// no call).
///
/// # Safety
/// `mtd` is a tree of the table, and `c` is null or a valid client. `prompt` and `input` are C
/// strings. `inputcb` and `freecb` can be called with `data` until the prompt goes.
pub unsafe fn mode_tree_set_prompt<T: 'static>(
    mtd: *mut mode_tree_data,
    c: *mut client,
    prompt: *const u8,
    input: *const u8,
    type_: prompt_type,
    flags: prompt_flags,
    inputcb: unsafe fn(*mut client, NonNull<T>, *const u8, prompt_key_result) -> prompt_result,
    freecb: Option<unsafe fn(NonNull<T>)>,
    data: *mut T,
) {
    unsafe fn no_free<T>(_: NonNull<T>) {}

    // SAFETY: as the caller says.
    unsafe {
        mode_tree_set_prompt_id(
            (*mtd).id,
            prompt_client(c),
            cstr_bytes(prompt).unwrap_or_default(),
            cstr_bytes(input).unwrap_or_default(),
            type_,
            flags,
            RawPromptHandler::wrap(inputcb, freecb.unwrap_or(no_free::<T>), data),
        );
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

        mode_tree_build(mtd);
        mode_tree_set_current(mtd, tag);
        mode_tree_draw(&mut *mtd);
        (*(*mtd).wp).flags |= window_pane_flags::PANE_REDRAW;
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
            mode_tree_build(mtd.as_ptr());
            mode_tree_draw(&mut *mtd.as_ptr());
            (*(*mtd.as_ptr()).wp).flags |= window_pane_flags::PANE_REDRAW;
        }

        if key == prompt_key_result::PROMPT_KEY_HANDLED {
            return prompt_result::PROMPT_CONTINUE;
        }
        prompt_result::PROMPT_CLOSE
    }
}

unsafe fn mode_tree_clear_filter(mtd: *mut mode_tree_data) {
    unsafe {
        (*mtd).filter = None;

        mode_tree_build(mtd);
        mode_tree_draw(&mut *mtd);
        (*(*mtd).wp).flags |= window_pane_flags::PANE_REDRAW;
    }
}

/// The function of the menu of a tree: a key was chosen (`KEYC_NONE` if the menu ended without
/// one). It sets the current line to the one of the menu and gives the key to the mode.
///
/// # Safety
/// `data` is the `TreeMenu` that `mode_tree_display_menu` gave to the menu with `Box::into_raw`.
/// The menu calls this function once, and nothing uses `data` after it.
unsafe fn mode_tree_menu_callback(_menu: *mut menu, _idx: u32, key: key_code, data: *mut c_void) {
    // SAFETY: as the caller says. The data drops at the end of this function: the client reference
    // goes first, then the one of the tree.
    let tm = unsafe { Box::from_raw(data.cast::<TreeMenu>()) };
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
    ctx.draw_format(gc, w, String::from_utf8_lossy(&expanded).as_bytes(), 0);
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
unsafe fn mode_tree_display_help(mtd: *mut mode_tree_data) {
    unsafe {
        (*mtd).help = true;
        mode_tree_draw(&mut *mtd);
    }
}

/// Show a menu to a client at the place (`x`, `y`) of the pane of a tree: the menu of the line at
/// that row, or the menu for a place outside the lines if `outside` is not 0.
fn mode_tree_display_menu(mode: ModeId, client: ClientId, mut x: u32, y: u32, outside: i32) {
    let Some(mtd) = mode_tree_live(mode) else {
        return;
    };
    let mtd = mtd.as_ptr();
    let c = client_ptr_any(client);
    if c.is_null() {
        return;
    }
    // SAFETY: the tree is live and the client is in the table, so both pointers are valid. The
    // menu gets the data of `TreeMenu`, which it gives back to `mode_tree_menu_callback`.
    unsafe {
        let line = if (*mtd).offset + y > (*mtd).line_list.len() as u32 - 1 {
            (*mtd).current
        } else {
            (*mtd).offset + y
        };
        let mti = (*mtd).line_item(line as usize);

        let (items, title) = if outside == 0 {
            (
                (*mtd).menu,
                format!("#[align=centre]{}", mti.name.to_string_lossy()),
            )
        } else {
            (MODE_TREE_MENU_ITEMS.as_slice(), String::new())
        };
        let menu = Box::leak(menu_create(&title));
        menu_add_items(menu, items, null_mut(), c, null_mut());

        let tm = Box::into_raw(Box::new(TreeMenu {
            client: Held::new(client, "mode_tree_display_menu"),
            tree: Held::new(TreeRef(mode), "mode_tree_display_menu"),
            line,
        }));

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
        x = x.wrapping_add((*(*mtd).wp).xoff as u32);
        let y = y.wrapping_add((*(*mtd).wp).yoff as u32);
        if menu_display(
            menu,
            menu_flags::empty(),
            0,
            null_mut(),
            x,
            y,
            c,
            box_lines::BOX_LINES_DEFAULT,
            null_mut(),
            null_mut(),
            null_mut(),
            null_mut(),
            Some(mode_tree_menu_callback),
            tm.cast(),
        ) != 0
        {
            // The menu did not take the data: the client reference goes, then the tree one.
            drop(Box::from_raw(tm));
            menu_free(menu);
        }
    }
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
                mode_tree_prompt_mouse(mtd, mouse, &mut redraw)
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
                mode_tree_draw(&mut *mtd);
                (*(*mtd).wp).flags |= window_pane_flags::PANE_REDRAW;
            }
            mode_tree_remove_ref(mtd);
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
            mode_tree_draw(&mut *mtd);
            *key = KEYC_NONE;
            return 0;
        }

        if let (true, Some(mouse)) = (KEYC_IS_MOUSE(*key), mouse) {
            let Some(at) = mouse_at(PaneId((*(*mtd).wp).id), mouse, false) else {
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

            code::KEYC_F1 | code::H_CTRL => mode_tree_display_help(mtd),

            code::KEYC_UP | code::K | code::KEYC_WHEELUP_PANE | code::P_CTRL => {
                mode_tree_up(mtd, 1);
            }

            code::KEYC_DOWN | code::J | code::KEYC_WHEELDOWN_PANE | code::N_CTRL => {
                mode_tree_down(mtd, 1);
            }

            code::KEYC_UP_SHIFT | code::K_UPPER => mode_tree_swap(mtd, -1),

            code::KEYC_DOWN_SHIFT | code::J_UPPER => mode_tree_swap(mtd, 1),

            code::KEYC_PPAGE | code::B_CTRL => {
                for _ in 0..(*mtd).height {
                    if (*mtd).current == 0 {
                        break;
                    }
                    mode_tree_up(mtd, 1);
                }
            }
            code::KEYC_NPAGE | code::F_CTRL => {
                for _ in 0..(*mtd).height {
                    if (*mtd).current == (*mtd).line_list.len() as u32 - 1 {
                        break;
                    }
                    mode_tree_down(mtd, 1);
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
                        mode_tree_down(mtd, 0);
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
                mode_tree_build(mtd);
            }
            code::R => {
                (*mtd).sort_crit.reversed = !(*mtd).sort_crit.reversed;
                mode_tree_build(mtd);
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
                    mode_tree_build(mtd);
                } else {
                    mode_tree_up(mtd, 0);
                }
            }
            code::KEYC_RIGHT | code::L | code::PLUS => {
                let current = current.unwrap();
                if line.flat != 0 || (*mtd).children.get(current).expanded {
                    mode_tree_down(mtd, 0);
                } else if line.flat == 0 {
                    (*mtd).children.get_mut(current).expanded = true;
                    mode_tree_build(mtd);
                }
            }
            code::MINUS_META => {
                for id in (*mtd).children.roots.clone() {
                    (*mtd).children.get_mut(id).expanded = false;
                }
                mode_tree_build(mtd);
            }
            code::PLUS_META => {
                for id in (*mtd).children.roots.clone() {
                    (*mtd).children.get_mut(id).expanded = true;
                }
                mode_tree_build(mtd);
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
                mode_tree_build(mtd);
                if (*mtd).preview != mode_tree_preview::MODE_TREE_PREVIEW_OFF {
                    mode_tree_check_selected(mtd);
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
    let wp = pane_ptr_any(pane);
    if wp.is_null() {
        return None;
    }
    // A mode that has no arguments gets the defaults of none.
    let none = args::default();
    let args = std::ptr::from_ref(args.unwrap_or(&none)).cast_mut();
    // SAFETY: the pane is in the table and the arguments are valid for the call.
    let mtd = unsafe { mode_tree_make(mode, wp, args, ops, null_mut(), menu) };
    // SAFETY: the tree is in the table, so its pointer is valid.
    Some(unsafe { NonNull::from(&mut (*mtd.as_ptr()).screen) })
}

/// Run a function on the pointer of the live tree of a mode (adapter for the ID forms below). It
/// is not run if the tree is gone. No scope of the table is open while it runs.
fn mode_tree_with<R>(mode: ModeId, f: impl FnOnce(*mut mode_tree_data) -> R) -> Option<R> {
    mode_tree_live(mode).map(|mtd| f(mtd.as_ptr()))
}

/// Zoom the pane of the tree of a mode if the arguments have `-Z`.
pub fn mode_tree_zoom_id(mode: ModeId, args: Option<&args>) {
    let zoom = args.is_some_and(|args| args.has(b'Z'));
    // SAFETY: the tree is live, so its pointer is valid.
    mode_tree_with(mode, |mtd| unsafe { mode_tree_zoom_flag(mtd, zoom) });
}

/// Build the tree of a mode again.
pub fn mode_tree_build_id(mode: ModeId) {
    // SAFETY: the tree is live, so its pointer is valid.
    mode_tree_with(mode, |mtd| unsafe { mode_tree_build(mtd) });
}

/// Draw the tree of a mode.
pub fn mode_tree_draw_id(mode: ModeId) {
    // SAFETY: the tree is live, so its pointer is valid.
    mode_tree_with(mode, |mtd| unsafe { mode_tree_draw(&mut *mtd) });
}

/// Give the tree of a mode a new size.
pub fn mode_tree_resize_id(mode: ModeId, sx: u32, sy: u32) {
    // SAFETY: the tree is live, so its pointer is valid.
    mode_tree_with(mode, |mtd| unsafe { mode_tree_resize(mtd, sx, sy) });
}

/// Free the tree of a mode: it stays in the table while a reference to it remains.
pub fn mode_tree_free_id(mode: ModeId) {
    // SAFETY: the tree is live, so its pointer is valid.
    mode_tree_with(mode, |mtd| unsafe { mode_tree_free(mtd) });
}

/// Add an item at the end of the children of `parent` (or of the roots) of the tree of a mode (see
/// `mode_tree_add`). The result is none if the tree is gone.
pub fn mode_tree_add_id(
    mode: ModeId,
    parent: Option<mode_tree_item_id>,
    itemdata: ItemData,
    tag: u64,
    name: &str,
    text: Option<&[u8]>,
    expanded: Option<bool>,
) -> Option<mode_tree_item_id> {
    // The text ends at its first NUL byte, as a C string.
    let text = text.map(mode_tree_cstring);
    // SAFETY: the tree is live, so its pointer is valid.
    mode_tree_with(mode, |mtd| unsafe {
        mode_tree_add_data(mtd, parent, itemdata, tag, name, text, expanded)
    })
}

/// Set the alignment of the name of an item of the tree of a mode (see `mode_tree_align`). The item
/// is one that `mode_tree_add_id` gave for the build that runs.
pub fn mode_tree_align_id(mode: ModeId, mti: mode_tree_item_id, align: i32) {
    // SAFETY: the tree is live, so its pointer is valid, and the item is an item of it.
    mode_tree_with(mode, |mtd| unsafe { mode_tree_align(mtd, mti, align) });
}

/// Make an item of the tree of a mode one that cannot be tagged (see `mode_tree_no_tag`). The item
/// is one that `mode_tree_add_id` gave for the build that runs.
pub fn mode_tree_no_tag_id(mode: ModeId, mti: mode_tree_item_id) {
    // SAFETY: as for `mode_tree_align_id`.
    mode_tree_with(mode, |mtd| unsafe { mode_tree_no_tag(mtd, mti) });
}

/// Make an item of the tree of a mode draw as its parent (see `mode_tree_draw_as_parent`). The item
/// is one that `mode_tree_add_id` gave for the build that runs.
pub fn mode_tree_draw_as_parent_id(mode: ModeId, mti: mode_tree_item_id) {
    // SAFETY: as for `mode_tree_align_id`.
    mode_tree_with(mode, |mtd| unsafe { mode_tree_draw_as_parent(mtd, mti) });
}

/// Take an item out of the tree of a mode (see `mode_tree_remove`). The item is one that
/// `mode_tree_add_id` gave for the build that runs.
pub fn mode_tree_remove_id(mode: ModeId, mti: mode_tree_item_id) {
    // SAFETY: as for `mode_tree_align_id`.
    mode_tree_with(mode, |mtd| unsafe { mode_tree_remove(mtd, mti) });
}

/// Expand the item with a tag, if the tree shows it (see `mode_tree_expand`).
pub fn mode_tree_expand_id(mode: ModeId, tag: u64) {
    // SAFETY: the tree is live, so its pointer is valid.
    mode_tree_with(mode, |mtd| unsafe { mode_tree_expand(mtd, tag) });
}

/// Expand the item on the current line (see `mode_tree_expand_current`). A tree with no lines has
/// no item to expand: nothing happens.
pub fn mode_tree_expand_current_id(mode: ModeId) {
    // SAFETY: the tree is live, so its pointer is valid, and it has a current line.
    mode_tree_with(mode, |mtd| unsafe {
        if !(*mtd).line_list.is_empty() {
            mode_tree_expand_current(mtd);
        }
    });
}

/// Make the item with a tag the current one (see `mode_tree_set_current`). The result is true if
/// the tree shows the item.
pub fn mode_tree_set_current_id(mode: ModeId, tag: u64) -> bool {
    // SAFETY: the tree is live, so its pointer is valid.
    mode_tree_with(mode, |mtd| unsafe { mode_tree_set_current(mtd, tag) }).unwrap_or(false)
}

/// The number of tagged items (see `mode_tree_count_tagged`).
pub fn mode_tree_count_tagged_id(mode: ModeId) -> u32 {
    // SAFETY: the tree is live, so its pointer is valid.
    mode_tree_with(mode, |mtd| unsafe { mode_tree_count_tagged(mtd) }).unwrap_or(0)
}

/// The data of the item on the current line of the tree of a mode (none if the tree has no lines).
pub fn mode_tree_current_item(mode: ModeId) -> Option<ItemData> {
    // SAFETY: the tree is live, so its pointer is valid.
    mode_tree_with(mode, |mtd| unsafe {
        let line_list = &(*mtd).line_list;
        line_list
            .get((*mtd).current as usize)
            .map(|line| (*mtd).children.get(line.item).itemdata)
    })
    .flatten()
}

/// Move the current line down (see `mode_tree_down`).
pub fn mode_tree_down_id(mode: ModeId, wrap: bool) -> bool {
    // SAFETY: the tree is live, so its pointer is valid.
    mode_tree_with(mode, |mtd| unsafe { mode_tree_down(mtd, wrap as i32) }).unwrap_or(false)
}

/// Move the current line up (see `mode_tree_up`).
pub fn mode_tree_up_id(mode: ModeId, wrap: bool) {
    // SAFETY: the tree is live, so its pointer is valid.
    mode_tree_with(mode, |mtd| unsafe { mode_tree_up(mtd, wrap as i32) });
}

/// Call a function with the data of each tagged item of the tree of a mode, or with the data of
/// the current item if no item is tagged and `current` is true. The function can end the mode: the
/// walk stops when the tree is freed.
pub fn mode_tree_each_tagged_id(mode: ModeId, current: bool, mut f: impl FnMut(ItemData)) {
    // SAFETY: the tree is live, so its pointer is valid.
    mode_tree_with(mode, |mtd| unsafe {
        mode_tree_each_tagged_with(mtd, current, &mut f);
    });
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

/// Run a command from a template (adapter for the modes that have a client pointer, a target
/// pointer and a C string).
pub unsafe fn mode_tree_run_command(
    c: *mut client,
    fs: *mut cmd_find_state,
    template: *const u8,
    name: Option<&str>,
) {
    // SAFETY: the caller gives a C string for `template`, a valid or null client `c`, and a valid
    // or null state `fs`.
    unsafe {
        mode_tree_run_command_bytes(
            (!c.is_null()).then(|| client_id_of(c)),
            fs.as_ref(),
            CStr::from_ptr(template.cast()).to_bytes(),
            name.map(str::as_bytes),
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;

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
