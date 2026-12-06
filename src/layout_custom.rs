// Copyright (c) 2010 Nicholas Marriott <nicholas.marriott@gmail.com>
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
use std::cmp::Reverse;
use std::ffi::CStr;

use crate::libc::{isspace, sscanf};
use crate::*;

/// The type of a C `char`: the checksum adds a byte as one, and a byte above 127 is negative where
/// `char` is signed.
#[expect(
    clippy::disallowed_types,
    reason = "the checksum is made with the char of the platform"
)]
type CChar = std::ffi::c_char;

// Layouts can be represented as strings in a JSON format (version 2, see layout_json.rs). The
// version 1 format will be removed in the future and should no longer be used.

/// Maximum nesting depth for version 1 layouts.
const LAYOUT_V1_MAX_DEPTH: u32 = 1000;

/// A pane cell of a layout that is parsed, with what the layout says about its pane.
struct LayoutCctx {
    lc: *mut layout_cell,
    leaf: LayoutJsonLeaf,
}

/// Layout parse context.
struct LayoutParseCtx {
    version: i64,
    root: *mut layout_cell,
    /// The pane cells (version 2 only).
    cctxs: Vec<LayoutCctx>,
}

impl LayoutParseCtx {
    fn new() -> Self {
        LayoutParseCtx {
            version: -1,
            root: null_mut(),
            cctxs: Vec::new(),
        }
    }

    /// Remove a cell from the cells. Does not preserve ordering.
    fn remove_cctx(&mut self, lc: *mut layout_cell) -> bool {
        match self.cctxs.iter().position(|cctx| cctx.lc == lc) {
            Some(i) => {
                self.cctxs.swap_remove(i);
                true
            }
            None => false,
        }
    }

    /// Free what is left of the layout.
    unsafe fn free(&mut self) {
        unsafe {
            layout_free_cell(self.root, false);
        }
        self.root = null_mut();
        self.cctxs.clear();
    }
}

/// Find the bottom-right cell.
pub unsafe fn layout_find_bottomright(mut lc: *mut layout_cell) -> *mut layout_cell {
    unsafe {
        if (*lc).type_ == layout_type::LAYOUT_WINDOWPANE {
            return lc;
        }
        lc = tailq_last(&raw mut (*lc).cells);
        layout_find_bottomright(lc)
    }
}

/// Calculate layout checksum.
pub fn layout_checksum(layout: &[u8]) -> u16 {
    let mut csum = 0u16;
    for &c in layout {
        csum = (csum >> 1) + ((csum & 1) << 15);
        csum = csum.wrapping_add(c as CChar as u16); // u_short wrap is intended
    }
    csum
}

/// The flags for `layout_dump` for a client: a control client that did not ask for the new layouts
/// gets the old format.
pub unsafe fn layout_client_flags(c: *mut client) -> i32 {
    unsafe {
        if !c.is_null()
            && (*c).flags.intersects(client_flag::CONTROL)
            && !(*c).flags.intersects(client_flag::CONTROL_NEWLAYOUTS)
        {
            return LAYOUT_CUSTOM_OLD_FORMAT;
        }
        0
    }
}

/// Dump layout as a string. None if there is nothing to dump or the layout cannot be written in
/// the JSON format; the version 1 format gives "0000," then (an empty string makes old iTerm2
/// versions crash).
///
/// The layout is the whole layout of the window, with the cells that a zoom saved (`visible`
/// false), or the layout that is drawn now (`visible` true).
pub fn layout_dump(w: WindowId, visible: bool, flags: i32) -> Option<String> {
    assert_no_scope("layout_dump");
    let w = window_ptr_any(w);
    if w.is_null() {
        return None;
    }
    // SAFETY: the table gives the pointer of a window, and the cells of its layout are valid.
    unsafe {
        let lcroot = if visible || (*w).saved_layout_root.is_null() {
            (*w).layout_root
        } else {
            (*w).saved_layout_root
        };
        layout_dump_cell(lcroot, flags)
    }
}

/// Dump the layout that starts at a cell.
unsafe fn layout_dump_cell(lcroot: *mut layout_cell, flags: i32) -> Option<String> {
    unsafe {
        let old_format = flags & LAYOUT_CUSTOM_OLD_FORMAT != 0;

        let dumped = if lcroot.is_null() {
            None
        } else if old_format {
            layout_append_v1_root(lcroot)
                .map(|layout| format!("{:04x},{layout}", layout_checksum(layout.as_bytes())))
        } else {
            layout_json_cell(lcroot).and_then(|cell| layout_json_dump(&cell))
        };
        if dumped.is_none() && old_format {
            return Some("0000,".to_string());
        }
        dumped
    }
}

/// The z-index of a floating pane cell in the layout that is dumped: the number of floating cells
/// in front of it in the same layout (the saved one when the window is zoomed).
unsafe fn layout_cell_zindex(lc: *mut layout_cell) -> u32 {
    unsafe {
        let wp = (*lc).wp;
        let w = (*wp).window;
        let saved = lc == (*wp).saved_layout_cell;
        let mut i = 0;

        if saved
            && !(*w).active.is_null()
            && (*(*w).active)
                .flags
                .intersects(window_pane_flags::PANE_ZOOMED)
            && !(*(*w).active).saved_layout_cell.is_null()
            && (*(*(*w).active).saved_layout_cell).flags & LAYOUT_CELL_FLOATING != 0
        {
            if wp == (*w).active {
                return 0;
            }
            i += 1;
        }
        for wq in window_z_panes(w).map(NonNull::as_ptr) {
            if wq == wp {
                break;
            }
            let other = if saved {
                (*wq).saved_layout_cell
            } else {
                (*wq).layout_cell
            };
            if !other.is_null() && (*other).flags & LAYOUT_CELL_FLOATING != 0 {
                i += 1;
            }
        }
        i
    }
}

/// Make the values for a cell in the JSON (version 2) format, with the cells below it.
unsafe fn layout_json_cell(lc: *mut layout_cell) -> Option<LayoutJsonCell> {
    unsafe {
        if lc.is_null() {
            return None;
        }

        let mut cell = LayoutJsonCell {
            type_: (*lc).type_,
            sx: (*lc).g.sx,
            sy: (*lc).g.sy,
            xoff: (*lc).g.xoff,
            yoff: (*lc).g.yoff,
            leaf: None,
            children: Vec::new(),
        };
        if (*lc).type_ == layout_type::LAYOUT_WINDOWPANE {
            let wp = (*lc).wp;
            if wp.is_null() {
                return None;
            }

            let mut i = 0;
            let active = wp == (*(*wp).window).active;
            let last = (!active && window_pane_last_index(wp, &mut i) == 0).then_some(i);
            let mut index = 0;
            if window_pane_index(wp, &mut index) != 0 {
                return None;
            }
            let zindex = ((*lc).flags & LAYOUT_CELL_FLOATING != 0).then(|| layout_cell_zindex(lc));
            cell.leaf = Some(LayoutJsonLeaf {
                id: Some((*wp).id),
                active,
                last,
                index,
                zindex,
            });
        } else {
            for lcchild in tailq_foreach(&raw mut (*lc).cells).map(NonNull::as_ptr) {
                cell.children.push(layout_json_cell(lcchild)?);
            }
        }
        Some(cell)
    }
}

/// Write a cell and the cells below it in the version 1 format. False if a cell is missing.
unsafe fn layout_append_v1(lc: *mut layout_cell, out: &mut String) -> bool {
    unsafe {
        if lc.is_null() {
            return false;
        }

        if !(*lc).wp.is_null() {
            out.push_str(&format!(
                "{}x{},{},{},{}",
                (*lc).g.sx,
                (*lc).g.sy,
                (*lc).g.xoff,
                (*lc).g.yoff,
                (*(*lc).wp).id
            ));
        } else {
            out.push_str(&format!(
                "{}x{},{},{}",
                (*lc).g.sx,
                (*lc).g.sy,
                (*lc).g.xoff,
                (*lc).g.yoff
            ));
        }

        let brackets = match (*lc).type_ {
            layout_type::LAYOUT_LEFTRIGHT => ['{', '}'],
            layout_type::LAYOUT_TOPBOTTOM => ['[', ']'],
            layout_type::LAYOUT_WINDOWPANE => return true,
        };
        out.push(brackets[0]);
        for lcchild in tailq_foreach(&raw mut (*lc).cells).map(NonNull::as_ptr) {
            if !layout_append_v1(lcchild, out) {
                return false;
            }
            out.push(',');
        }
        out.pop(); // removing the trailing comma
        out.push(brackets[1]);
        true
    }
}

/// Copy the tiled part of a layout. Only what is needed to write a version 1 layout string is
/// filled in.
unsafe fn layout_custom_copy_layout(lc: *mut layout_cell) -> *mut layout_cell {
    unsafe {
        if (*lc).type_ == layout_type::LAYOUT_WINDOWPANE && (*lc).flags & LAYOUT_CELL_FLOATING != 0
        {
            return null_mut();
        }

        let lcnew = layout_create_cell(null_mut());

        (*lcnew).type_ = (*lc).type_;
        (*lcnew).flags = (*lc).flags;
        if (*lc).type_ == layout_type::LAYOUT_WINDOWPANE {
            (*lcnew).wp = (*lc).wp;
        }
        layout_set_size(lcnew, (*lc).g.sx, (*lc).g.sy, (*lc).g.xoff, (*lc).g.yoff);

        match (*lc).type_ {
            layout_type::LAYOUT_WINDOWPANE => (),
            layout_type::LAYOUT_TOPBOTTOM | layout_type::LAYOUT_LEFTRIGHT => {
                for lcchild in tailq_foreach(&raw mut (*lc).cells).map(NonNull::as_ptr) {
                    let lcnewchild = layout_custom_copy_layout(lcchild);
                    if lcnewchild.is_null() {
                        continue;
                    }
                    tailq_insert_tail(&raw mut (*lcnew).cells, lcnewchild);
                    (*lcnewchild).parent = lcnew;
                }

                let lconly = tailq_first(&raw mut (*lcnew).cells);
                if lconly.is_null() {
                    layout_free_cell(lcnew, false);
                    return null_mut();
                }
                if tailq_next(lconly).is_null() {
                    tailq_remove(&raw mut (*lcnew).cells, lconly);
                    (*lconly).parent = null_mut();
                    layout_free_cell(lcnew, false);
                    return lconly;
                }
            }
        }

        lcnew
    }
}

/// Create a compatibility layout for writing a version 1 layout string.
unsafe fn layout_custom_create_compat(lcroot: *mut layout_cell) -> *mut layout_cell {
    unsafe {
        let lccompat = layout_custom_copy_layout(lcroot);
        if !lccompat.is_null() && layout_cell_is_tiled(lccompat) {
            (*lccompat).g.xoff = 0;
            (*lccompat).g.yoff = 0;
        }

        lccompat
    }
}

/// Unlink all panes from the given layout.
unsafe fn layout_custom_unlink_panes(lc: *mut layout_cell) {
    unsafe {
        match (*lc).type_ {
            layout_type::LAYOUT_WINDOWPANE => (*lc).wp = null_mut(),
            layout_type::LAYOUT_LEFTRIGHT | layout_type::LAYOUT_TOPBOTTOM => {
                for lcchild in tailq_foreach(&raw mut (*lc).cells).map(NonNull::as_ptr) {
                    layout_custom_unlink_panes(lcchild);
                }
            }
        }
    }
}

/// Free the compatibility layout.
unsafe fn layout_custom_free_compat(lcroot: *mut layout_cell) {
    unsafe {
        if lcroot.is_null() {
            return;
        }
        layout_custom_unlink_panes(lcroot);
        layout_free_cell(lcroot, false);
    }
}

/// Write a layout in the version 1 format.
unsafe fn layout_append_v1_root(lcroot: *mut layout_cell) -> Option<String> {
    unsafe {
        if !layout_cell_is_tiled(lcroot) && !layout_cell_has_tiled_child(lcroot) {
            return None;
        }
        let lccompat = layout_custom_create_compat(lcroot);
        let mut out = String::new();
        let written = layout_append_v1(lccompat, &mut out);
        layout_custom_free_compat(lccompat);

        written.then_some(out)
    }
}

/// Check layout sizes fit.
pub unsafe fn layout_check(lc: *mut layout_cell) -> bool {
    unsafe {
        let mut n = 0u32;

        match (*lc).type_ {
            layout_type::LAYOUT_WINDOWPANE => (),
            layout_type::LAYOUT_LEFTRIGHT => {
                for lcchild in tailq_foreach(&raw mut (*lc).cells).map(NonNull::as_ptr) {
                    if !layout_cell_takes_part(lcchild) {
                        continue;
                    }
                    if (*lcchild).g.sy != (*lc).g.sy {
                        return false;
                    }
                    if !layout_check(lcchild) {
                        return false;
                    }
                    n = n.wrapping_add((*lcchild).g.sx.wrapping_add(1));
                }
                if n != 0 && n.wrapping_sub(1) != (*lc).g.sx {
                    return false;
                }
            }
            layout_type::LAYOUT_TOPBOTTOM => {
                for lcchild in tailq_foreach(&raw mut (*lc).cells).map(NonNull::as_ptr) {
                    if !layout_cell_takes_part(lcchild) {
                        continue;
                    }
                    if (*lcchild).g.sx != (*lc).g.sx {
                        return false;
                    }
                    if !layout_check(lcchild) {
                        return false;
                    }
                    n = n.wrapping_add((*lcchild).g.sy.wrapping_add(1));
                }
                if n != 0 && n.wrapping_sub(1) != (*lc).g.sy {
                    return false;
                }
            }
        }
    }
    true
}

/// Parse a layout string and arrange window as layout.
///
/// # Safety
/// `input` is a valid C string and `cause` is valid for a write.
pub unsafe fn layout_parse(w: WindowId, input: *const u8, cause: *mut *mut u8) -> i32 {
    assert_no_scope("layout_parse");
    let w = window_ptr_any(w);
    if w.is_null() {
        // SAFETY: the caller gives a valid `cause`.
        unsafe { *cause = xstrdup_(c"no such window").as_ptr() };
        return -1;
    }
    unsafe {
        let mut pctx = LayoutParseCtx::new();
        // The root once it is taken from the parse context; it is freed here if the layout is refused.
        let mut lc: *mut layout_cell = null_mut();

        let result = layout_parse_apply(w, input, &mut pctx, &mut lc);
        let retval = match result {
            Ok(()) => 0,
            Err(text) => {
                *cause = format_nul!("{}", text);
                layout_free_cell(lc, false);
                -1
            }
        };
        pctx.free();
        retval
    }
}

/// The steps of `layout_parse`. The error is the cause text.
unsafe fn layout_parse_apply(
    w: *mut window,
    input: *const u8,
    pctx: &mut LayoutParseCtx,
    lc_out: &mut *mut layout_cell,
) -> Result<(), String> {
    let __func__ = c!("layout_parse");
    unsafe {
        // Build the layout.
        layout_construct(input, pctx)?;
        let with_floating = pctx.version > 1;

        // Check this window will fit into the layout.
        let npanes = window_count_panes(w, with_floating);
        if npanes == 0 {
            return Err(format!("window @{} has no panes", (*w).id));
        }
        loop {
            let ncells = layout_count_cells(pctx.root, with_floating);
            if npanes > ncells {
                return Err(format!("have {npanes} panes but need {ncells}"));
            }
            if npanes == ncells {
                break;
            }

            // Fewer panes than cells, close the bottom right until none remain.
            let lcchild = layout_find_bottomright(pctx.root);
            if pctx.version > 1 && !pctx.remove_cctx(lcchild) {
                return Err("empty/missing layout parse context".to_string());
            }
            layout_destroy_cell(null_mut(), lcchild, &raw mut pctx.root);
        }

        // The root is now owned by lc.
        let lc = pctx.root;
        pctx.root = null_mut();
        *lc_out = lc;

        // It appears older versions of tmux were able to generate layouts with an incorrect top cell
        // size - if it is larger than the top child then correct that (if this is still wrong the
        // check code will catch it).
        let mut sx = 0u32;
        let mut sy = 0u32;
        match (*lc).type_ {
            layout_type::LAYOUT_WINDOWPANE => (),
            layout_type::LAYOUT_LEFTRIGHT => {
                for lcchild in tailq_foreach(&raw mut (*lc).cells).map(NonNull::as_ptr) {
                    if layout_cell_takes_part(lcchild) {
                        sy = (*lcchild).g.sy.wrapping_add(1);
                        sx = sx.wrapping_add((*lcchild).g.sx.wrapping_add(1));
                    }
                }
            }
            layout_type::LAYOUT_TOPBOTTOM => {
                for lcchild in tailq_foreach(&raw mut (*lc).cells).map(NonNull::as_ptr) {
                    if layout_cell_takes_part(lcchild) {
                        sx = (*lcchild).g.sx.wrapping_add(1);
                        sy = sy.wrapping_add((*lcchild).g.sy.wrapping_add(1));
                    }
                }
            }
        }
        if (*lc).type_ != layout_type::LAYOUT_WINDOWPANE
            && sx != 0
            && sy != 0
            && ((*lc).g.sx != sx || (*lc).g.sy != sy)
        {
            layout_print_cell(lc, __func__, 0);
            (*lc).g.sx = sx.wrapping_sub(1);
            (*lc).g.sy = sy.wrapping_sub(1);
        }

        // Check the new layout.
        if !layout_check(lc) {
            return Err("size mismatch after applying layout".to_string());
        }

        // Resize window to the layout size.
        if layout_cell_takes_part(lc) {
            window_resize(w, (*lc).g.sx, (*lc).g.sy, -1, -1);
        }

        // Preserve floating panes for version 1.
        if pctx.version == 1 {
            for wp in window_panes(w).map(NonNull::as_ptr) {
                if !window_pane_is_floating(wp) {
                    continue;
                }
                let lcchild = (*wp).layout_cell;
                tailq_remove(&raw mut (*(*lcchild).parent).cells, lcchild);
                (*lcchild).parent = null_mut();
            }
        }

        // Destroy the old layout and swap to the new.
        layout_free_cell((*w).layout_root, false);
        (*w).layout_root = lc;
        *lc_out = null_mut();

        // Assign the panes into the cells.
        layout_assign(w, pctx);

        // Update pane attributes.
        layout_fix_offsets(window_id_of(w));
        layout_fix_panes(window_id_of(w), None);
        if pctx.version > 1 {
            layout_parse_apply_ctx(w, pctx);
        }
        recalculate_sizes();
        layout_print_cell(lc, __func__, 0);

        // Backwards compatibility.
        if pctx.version == 1 {
            events_fire_window("window-layout-changed", window_id_of(w));
        }

        Ok(())
    }
}

/// Assign panes into cells from the cell contexts.
unsafe fn layout_assign_from_ctx(w: *mut window, pctx: &mut LayoutParseCtx) {
    unsafe {
        pctx.cctxs.sort_by_key(|cctx| cctx.leaf.index);

        let mut wp = window_pane_first(w);
        for cctx in &pctx.cctxs {
            layout_make_leaf(cctx.lc, wp);
            wp = window_pane_next(w, wp);
        }
    }
}

/// Assign tiled cells to available panes. Panes that already have a cell are floating and are
/// skipped over.
unsafe fn layout_assign_fallback_tiled(
    w: *mut window,
    wp: &mut *mut window_pane,
    lc: *mut layout_cell,
) {
    unsafe {
        if lc.is_null() {
            return;
        }

        match (*lc).type_ {
            layout_type::LAYOUT_WINDOWPANE => {
                while !wp.is_null() && !(**wp).layout_cell.is_null() {
                    *wp = window_pane_next(w, *wp);
                }
                if wp.is_null() {
                    return;
                }
                layout_make_leaf(lc, *wp);
                *wp = window_pane_next(w, *wp);
            }
            layout_type::LAYOUT_LEFTRIGHT | layout_type::LAYOUT_TOPBOTTOM => {
                for lcchild in tailq_foreach(&raw mut (*lc).cells).map(NonNull::as_ptr) {
                    layout_assign_fallback_tiled(w, wp, lcchild);
                }
            }
        }
    }
}

/// Assign panes into cells when there are no cell contexts. This will be removed when the non-JSON
/// format is deprecated.
unsafe fn layout_assign_fallback(w: *mut window, mut lcroot: *mut layout_cell) {
    unsafe {
        let mut wp = window_pane_first(w);

        layout_assign_fallback_tiled(w, &mut wp, lcroot);

        if window_count_panes(w, true) > 1 && (*lcroot).type_ == layout_type::LAYOUT_WINDOWPANE {
            lcroot = layout_replace_with_node(w, lcroot, layout_type::LAYOUT_TOPBOTTOM);
        }

        wp = window_pane_first(w);
        while !wp.is_null() {
            if window_pane_is_floating(wp) {
                let lc = (*wp).layout_cell;
                (*lc).parent = lcroot;
                tailq_insert_tail(&raw mut (*lcroot).cells, lc);
            }
            wp = window_pane_next(w, wp);
        }
    }
}

/// Assign panes into cells. Number of cells must match the number of panes.
unsafe fn layout_assign(w: *mut window, pctx: &mut LayoutParseCtx) {
    unsafe {
        if !pctx.cctxs.is_empty() {
            layout_assign_from_ctx(w, pctx);
        } else {
            layout_assign_fallback(w, (*w).layout_root);
        }
    }
}

/// Construct one cell from the start of a layout string in the version 1 format, or return
/// null if there is none.
unsafe fn layout_construct_cell(
    lcparent: *mut layout_cell,
    layout: *mut *const u8,
) -> *mut layout_cell {
    unsafe {
        let lc;
        let mut sx = 0u32;
        let mut sy = 0u32;
        let mut xoff = 0i32;
        let mut yoff = 0i32;

        {
            if !(**layout).is_ascii_digit() {
                return null_mut();
            }
            if sscanf(
                (*layout).cast(),
                c"%5ux%5u,%5d,%5d".as_ptr(),
                &raw mut sx,
                &raw mut sy,
                &raw mut xoff,
                &raw mut yoff,
            ) != 4
            {
                return null_mut();
            }
            if !(PANE_MINIMUM..=PANE_MAXIMUM).contains(&sx)
                || !(PANE_MINIMUM..=PANE_MAXIMUM).contains(&sy)
                || !(0..=WINDOW_MAXIMUM as i32).contains(&xoff)
                || !(0..=WINDOW_MAXIMUM as i32).contains(&yoff)
            {
                return null_mut();
            }

            while (**layout).is_ascii_digit() {
                (*layout) = (*layout).add(1);
            }
            if **layout != b'x' {
                return null_mut();
            }
            (*layout) = (*layout).add(1);
            while (**layout).is_ascii_digit() {
                (*layout) = (*layout).add(1);
            }
            if **layout != b',' {
                return null_mut();
            }
            (*layout) = (*layout).add(1);
            while (**layout).is_ascii_digit() {
                (*layout) = (*layout).add(1);
            }
            if **layout != b',' {
                return null_mut();
            }
            (*layout) = (*layout).add(1);
            while (**layout).is_ascii_digit() {
                (*layout) = (*layout).add(1);
            }
            if **layout == b',' {
                let saved = *layout;
                (*layout) = (*layout).add(1);
                while (**layout).is_ascii_digit() {
                    (*layout) = (*layout).add(1);
                }
                if **layout == b'x' {
                    *layout = saved;
                }
            }

            lc = layout_create_cell(lcparent);
            (*lc).g.sx = sx;
            (*lc).g.sy = sy;
            (*lc).g.xoff = xoff;
            (*lc).g.yoff = yoff;
        }

        lc
    }
}

/// Given a character string layout in the version 1 format, recursively construct cells.
/// Return the cell, which is a pane cell with no children or a node cell with children, or null on
/// error (the cells made are freed).
unsafe fn layout_construct_v1(
    lcparent: *mut layout_cell,
    layout: *mut *const u8,
    depth: u32,
) -> *mut layout_cell {
    unsafe {
        if depth > LAYOUT_V1_MAX_DEPTH {
            return null_mut();
        }

        let lc = layout_construct_cell(lcparent, layout);
        if lc.is_null() {
            return null_mut();
        }

        'fail: {
            match **layout {
                b',' | b'}' | b']' | b'\0' => return lc,
                b'{' => (*lc).type_ = layout_type::LAYOUT_LEFTRIGHT,
                b'[' => (*lc).type_ = layout_type::LAYOUT_TOPBOTTOM,
                _ => break 'fail,
            }

            loop {
                (*layout) = (*layout).add(1);
                let lcchild = layout_construct_v1(lc, layout, depth + 1);
                if lcchild.is_null() {
                    break 'fail;
                }
                tailq_insert_tail(&raw mut (*lc).cells, lcchild);
                if **layout != b',' {
                    break;
                }
            }

            match (*lc).type_ {
                layout_type::LAYOUT_LEFTRIGHT => {
                    if **layout != b'}' {
                        break 'fail;
                    }
                }
                layout_type::LAYOUT_TOPBOTTOM => {
                    if **layout != b']' {
                        break 'fail;
                    }
                }
                layout_type::LAYOUT_WINDOWPANE => break 'fail,
            }
            (*layout) = (*layout).add(1);

            return lc;
        }
        // fail:
        layout_free_cell(lc, false);
        null_mut()
    }
}

/// Make the layout cells of a JSON layout, and the cell contexts of the pane cells.
unsafe fn layout_construct_json(
    cell: &LayoutJsonCell,
    lcparent: *mut layout_cell,
    cctxs: &mut Vec<LayoutCctx>,
) -> *mut layout_cell {
    unsafe {
        let lc = layout_create_cell(lcparent);

        (*lc).type_ = cell.type_;
        layout_set_size(lc, cell.sx, cell.sy, cell.xoff, cell.yoff);
        if let Some(leaf) = cell.leaf {
            if leaf.zindex.is_some() {
                (*lc).flags |= LAYOUT_CELL_FLOATING;
            }
            cctxs.push(LayoutCctx { lc, leaf });
        }
        for child in &cell.children {
            tailq_insert_tail(
                &raw mut (*lc).cells,
                layout_construct_json(child, lc, cctxs),
            );
        }
        lc
    }
}

/// Construct a layout root from a formatted string.
unsafe fn layout_construct(mut input: *const u8, pctx: &mut LayoutParseCtx) -> Result<(), String> {
    unsafe {
        while isspace(*input as i32) != 0 {
            input = input.add(1);
        }

        if *input != b'{' {
            // Sniffing version.
            let mut csum = 0u16;
            let mut n = 0i32;
            if sscanf(input.cast(), c"%hx,%n".as_ptr(), &raw mut csum, &raw mut n) != 1 || n != 5 {
                return Err("malformed layout header".to_string());
            }
            input = input.add(n as usize);
            if csum != layout_checksum(CStr::from_ptr(input.cast()).to_bytes()) {
                return Err("invalid layout checksum".to_string());
            }
            pctx.root = layout_construct_v1(null_mut(), &raw mut input, 0);
            if pctx.root.is_null() {
                return Err("invalid layout".to_string());
            }
            if *input != b'\0' {
                return Err("trailing data".to_string());
            }
            pctx.version = 1;
        } else {
            let root = layout_json_parse(CStr::from_ptr(input.cast()).to_bytes())?;
            pctx.version = 2;
            pctx.root = layout_construct_json(&root, null_mut(), &mut pctx.cctxs);
        }

        Ok(())
    }
}

/// Apply the remaining context to the layout.
unsafe fn layout_parse_apply_ctx(w: *mut window, pctx: &mut LayoutParseCtx) {
    unsafe {
        // Apply z-indexes.
        let mut wp = window_z_panes(w).next().map_or(null_mut(), NonNull::as_ptr);
        while !wp.is_null() {
            let wpnext = window_pane_z_next(w, wp);
            if window_pane_is_floating(wp) {
                window_pane_list_remove(w, PaneList::ZIndex, wp);
            }
            wp = wpnext;
        }

        pctx.cctxs.sort_by_key(|cctx| cctx.leaf.zindex_key());

        for cctx in &pctx.cctxs {
            let wp = (*cctx.lc).wp;
            if window_pane_is_floating(wp) {
                window_pane_list_insert(w, PaneList::ZIndex, wp, PaneListPos::Head);
            }
        }

        // Set the active pane.
        if let Some(cctx) = pctx.cctxs.iter().find(|cctx| cctx.leaf.active) {
            window_set_active_pane(w, (*cctx.lc).wp, 1);
        }

        // Apply last panes.
        while !window_last_pane_first(w).is_null() {
            wp = window_last_pane_first(w);
            window_pane_stack_remove(w, wp);
        }

        pctx.cctxs.sort_by_key(|cctx| Reverse(cctx.leaf.last));

        // The active pane has no last index.
        for cctx in pctx.cctxs.iter().filter(|cctx| cctx.leaf.last.is_some()) {
            window_pane_stack_push(w, (*cctx.lc).wp);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn checksum_of_a_layout_body() {
        assert_eq!(layout_checksum(b"80x24,0,0,0"), 0xb25d);
        assert_eq!(layout_checksum(b""), 0);
        assert_eq!(layout_checksum(b"a"), 0x61);
        // The rotation: bit 0 goes to bit 15.
        assert_eq!(layout_checksum(b"aa"), 0x8000 + 0x30 + 0x61);
    }

    #[test]
    fn checksum_adds_a_byte_as_a_c_char() {
        // 0xc3 0xa9: the sum is of a signed char where char is signed.
        let expected = if CChar::MIN < 0 { 0xff8a } else { 0x810a };
        assert_eq!(layout_checksum(b"\xc3\xa9"), expected);
    }
}
