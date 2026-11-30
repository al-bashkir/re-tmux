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
use crate::libc::sscanf;
use crate::*;

pub unsafe fn layout_find_bottomright(mut lc: *mut layout_cell) -> *mut layout_cell {
    unsafe {
        if (*lc).type_ == layout_type::LAYOUT_WINDOWPANE {
            return lc;
        }
        lc = tailq_last(&raw mut (*lc).cells);
        layout_find_bottomright(lc)
    }
}

pub unsafe fn layout_checksum(mut layout: *const u8) -> u16 {
    unsafe {
        let mut csum = 0u16;
        while *layout != b'\0' {
            csum = (csum >> 1) + ((csum & 1) << 15);
            csum = csum.wrapping_add(*layout as u16); // u_short wrap is intended
            layout = layout.add(1);
        }
        csum
    }
}

/// Dump layout as a string.
pub unsafe fn layout_dump(w: *mut window, root: *mut layout_cell) -> Option<String> {
    unsafe {
        let mut layout: MaybeUninit<[u8; 8192]> = MaybeUninit::<[u8; 8192]>::uninit();
        let layout = layout.as_mut_ptr() as *mut u8;
        let mut bracket = false;

        *layout = b'\0' as _;
        if layout_append(root, layout, 8192) != 0 {
            return None;
        }

        // The floating panes are in a group in angle brackets after the tiled panes.
        for wp in tailq_foreach::<_, discr_zentry>(&raw mut (*w).z_index).map(NonNull::as_ptr) {
            if !(*wp).flags.intersects(window_pane_flags::PANE_FLOATING) {
                break;
            }
            if !bracket {
                strlcat(layout, c!("<"), 8192);
                bracket = true;
            }
            if layout_append((*wp).layout_cell, layout, 8192) != 0 {
                return None;
            }
            strlcat(layout, c!(","), 8192);
        }
        if bracket {
            *layout.add(strlen(layout) - 1) = b'>';
        }

        Some(format!("{:04x},{}", layout_checksum(layout), _s(layout)))
    }
}

pub unsafe fn layout_append(lc: *mut layout_cell, buf: *mut u8, len: usize) -> i32 {
    unsafe {
        let sizeof_tmp = 64;
        let mut tmp = MaybeUninit::<[u8; 64]>::uninit();
        let tmp = tmp.as_mut_ptr() as *mut u8;

        let mut brackets = c!("][");

        if len == 0 {
            return -1;
        }
        if lc.is_null() {
            return 0;
        }

        let tmplen = if !(*lc).wp.is_null() {
            xsnprintf_!(
                tmp,
                sizeof_tmp,
                "{}x{},{},{},{}",
                (*lc).sx,
                (*lc).sy,
                (*lc).xoff,
                (*lc).yoff,
                (*(*lc).wp).id,
            )
            .unwrap()
        } else {
            xsnprintf_!(
                tmp,
                sizeof_tmp,
                "{}x{},{},{}",
                (*lc).sx,
                (*lc).sy,
                (*lc).xoff,
                (*lc).yoff,
            )
            .unwrap()
        };

        if tmplen > sizeof_tmp - 1 {
            return -1;
        }
        if strlcat(buf, tmp, len) >= len {
            return -1;
        }

        if ((*lc).type_) == layout_type::LAYOUT_LEFTRIGHT {
            brackets = c!("}{");
        }

        match (*lc).type_ {
            layout_type::LAYOUT_LEFTRIGHT | layout_type::LAYOUT_TOPBOTTOM => {
                if strlcat(buf, brackets.add(1), len) >= len {
                    return -1;
                }
                for lcchild in tailq_foreach(&raw mut (*lc).cells) {
                    if layout_append(lcchild.as_ptr(), buf, len) != 0 {
                        return -1;
                    }
                    if strlcat(buf, c!(","), len) >= len {
                        return -1;
                    }
                }
                *buf.add(strlen(buf) - 1) = *brackets;
            }
            layout_type::LAYOUT_FLOATING | layout_type::LAYOUT_WINDOWPANE => (),
        }
    }
    0
}

/// Check layout sizes fit.
pub unsafe fn layout_check(lc: *mut layout_cell) -> bool {
    unsafe {
        let mut n = 0u32;

        match (*lc).type_ {
            layout_type::LAYOUT_FLOATING | layout_type::LAYOUT_WINDOWPANE => (),
            layout_type::LAYOUT_LEFTRIGHT => {
                for lcchild in tailq_foreach(&raw mut (*lc).cells).map(NonNull::as_ptr) {
                    if (*lcchild).sy != (*lc).sy {
                        return false;
                    }
                    if !layout_check(lcchild) {
                        return false;
                    }
                    n += (*lcchild).sx + 1;
                }
                if n.wrapping_sub(1) != (*lc).sx {
                    return false;
                }
            }
            layout_type::LAYOUT_TOPBOTTOM => {
                for lcchild in tailq_foreach(&raw mut (*lc).cells).map(NonNull::as_ptr) {
                    if (*lcchild).sx != (*lc).sx {
                        return false;
                    }
                    if !layout_check(lcchild) {
                        return false;
                    }
                    n += (*lcchild).sy + 1;
                }
                if n.wrapping_sub(1) != (*lc).sy {
                    return false;
                }
            }
        }
    }
    true
}

pub unsafe fn layout_parse(w: *mut window, mut layout: *const u8, cause: *mut *mut u8) -> i32 {
    let __func__ = c!("layout_parse");
    unsafe {
        let mut tiled_lc: *mut layout_cell = null_mut();
        let mut floating_lc: *mut layout_cell = null_mut();
        let mut csum: u16 = 0;
        let mut n: i32 = 0;

        'fail: {
            // Check validity.
            if sscanf(layout.cast(), c"%hx,%n".as_ptr(), &raw mut csum, &raw mut n) != 1 || n != 5 {
                *cause = xstrdup_(c"invalid layout").as_ptr();
                return -1;
            }
            layout = layout.add(n as usize);
            if csum != layout_checksum(layout) {
                *cause = xstrdup_(c"invalid layout").as_ptr();
                return -1;
            }

            // Build the layout.
            if layout_construct(
                null_mut(),
                &raw mut layout,
                &raw mut tiled_lc,
                &raw mut floating_lc,
            ) != 0
            {
                *cause = xstrdup_(c"invalid layout").as_ptr();
                return -1;
            }
            if tiled_lc.is_null() {
                // A stub layout cell for an empty window.
                tiled_lc = layout_create_cell(null_mut());
                (*tiled_lc).type_ = layout_type::LAYOUT_LEFTRIGHT;
                layout_set_size(tiled_lc, (*w).sx, (*w).sy, 0, 0);
            }
            if *layout != b'\0' {
                *cause = xstrdup_(c"invalid layout").as_ptr();
                break 'fail;
            }

            // Check this window will fit into the layout.
            let npanes = window_count_panes(w, true);
            loop {
                let mut ncells = layout_count_cells(tiled_lc);
                if !floating_lc.is_null() {
                    ncells += layout_count_cells(floating_lc);
                }
                if npanes > ncells {
                    *cause = format_nul!("have {} panes but need {}", npanes, ncells);
                    break 'fail;
                }
                if npanes == ncells {
                    break;
                }

                // Fewer panes than cells - close floating panes first then close the bottom right
                // until none remain.
                if !floating_lc.is_null() && !tailq_empty(&raw mut (*floating_lc).cells) {
                    let lcchild = tailq_first(&raw mut (*floating_lc).cells);
                    layout_destroy_cell(w, lcchild, &raw mut floating_lc);
                } else {
                    let lcchild = layout_find_bottomright(tiled_lc);
                    layout_destroy_cell(w, lcchild, &raw mut tiled_lc);
                }
            }

            // It appears older versions of tmux were able to generate layouts with
            // an incorrect top cell size - if it is larger than the top child then
            // correct that (if this is still wrong the check code will catch it).
            let mut sy = 0;
            let mut sx = 0;
            match (*tiled_lc).type_ {
                layout_type::LAYOUT_WINDOWPANE => (),
                layout_type::LAYOUT_LEFTRIGHT => {
                    for lcchild in tailq_foreach(&raw mut (*tiled_lc).cells).map(NonNull::as_ptr) {
                        sy = (*lcchild).sy + 1;
                        sx += (*lcchild).sx + 1;
                        continue;
                    }
                }
                layout_type::LAYOUT_TOPBOTTOM => {
                    for lcchild in tailq_foreach(&raw mut (*tiled_lc).cells).map(NonNull::as_ptr) {
                        sx = (*lcchild).sx + 1;
                        sy += (*lcchild).sy + 1;
                        continue;
                    }
                }
                layout_type::LAYOUT_FLOATING => {
                    *cause = xstrdup_(c"invalid layout").as_ptr();
                    break 'fail;
                }
            }
            if (*tiled_lc).type_ != layout_type::LAYOUT_WINDOWPANE
                && ((*tiled_lc).sx != sx || (*tiled_lc).sy != sy)
            {
                layout_print_cell(tiled_lc, __func__, 0);
                (*tiled_lc).sx = sx.wrapping_sub(1);
                (*tiled_lc).sy = sy.wrapping_sub(1);
            }

            // Check the new layout.
            if !layout_check(tiled_lc) {
                *cause = xstrdup_(c"size mismatch after applying layout").as_ptr();
                break 'fail;
            }

            // Resize window to the layout size.
            if sx != 0 && sy != 0 {
                window_resize(w, (*tiled_lc).sx, (*tiled_lc).sy, -1, -1);
            }

            // Destroy the old layout and swap to the new.
            layout_free_cell((*w).layout_root);
            (*w).layout_root = tiled_lc;

            // Assign the panes into the cells.
            let mut wp = tailq_first(&raw mut (*w).panes);
            layout_assign(&raw mut wp, tiled_lc, 0);
            if !floating_lc.is_null() {
                layout_assign(&raw mut wp, floating_lc, window_pane_flags::PANE_FLOATING.bits());
            }

            // Fix pane Z indexes.
            while !tailq_empty(&raw mut (*w).z_index) {
                wp = tailq_first(&raw mut (*w).z_index);
                tailq_remove::<_, discr_zentry>(&raw mut (*w).z_index, wp);
            }
            if !floating_lc.is_null() {
                layout_fix_zindexes(w, floating_lc);
            }
            layout_fix_zindexes(w, tiled_lc);

            // Update pane offsets and sizes.
            layout_fix_offsets(w);
            layout_fix_panes(w, null_mut());
            recalculate_sizes();
            layout_print_cell(tiled_lc, __func__, 0);

            // Free the floating layout cell, no longer needed.
            if !floating_lc.is_null() {
                layout_free_cell(floating_lc);
            }

            notify_window(c"window-layout-changed", w);

            return 0;
        }
        // fail:
        layout_free_cell(tiled_lc);
        layout_free_cell(floating_lc);
        -1
    }
}

/// Assign panes into cells. The flags are or-ed into the panes of the cells. C 3.7 (572e26deb8)
/// gives every child `PANE_FLOATING`, also below a tiled group, which would make all panes of a
/// nested tiled layout floating; the flags go down unchanged here (differences.md).
unsafe fn layout_assign(wp: *mut *mut window_pane, lc: *mut layout_cell, flags: i32) {
    unsafe {
        if lc.is_null() {
            return;
        }

        match (*lc).type_ {
            layout_type::LAYOUT_WINDOWPANE => {
                // There may be fewer panes than cells if the layout was built from a string for a
                // different number of panes, but the cells were destroyed to match above.
                if (*wp).is_null() {
                    return;
                }
                layout_make_leaf(lc, *wp);
                (**wp).flags |= window_pane_flags::from_bits_retain(flags);
                *wp = tailq_next::<_, _, discr_entry>(*wp);
            }
            layout_type::LAYOUT_LEFTRIGHT
            | layout_type::LAYOUT_TOPBOTTOM
            | layout_type::LAYOUT_FLOATING => {
                for lcchild in tailq_foreach(&raw mut (*lc).cells).map(NonNull::as_ptr) {
                    layout_assign(wp, lcchild, flags);
                }
            }
        }
    }
}

/// Construct one cell from the start of a layout string, or return null if there is none.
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
                c"%ux%u,%d,%d".as_ptr(),
                &raw mut sx,
                &raw mut sy,
                &raw mut xoff,
                &raw mut yoff,
            ) != 4
            {
                return null_mut();
            }

            while isdigit(**layout as i32) != 0 {
                (*layout) = (*layout).add(1);
            }
            if **layout != b'x' {
                return null_mut();
            }
            (*layout) = (*layout).add(1);
            while isdigit(**layout as i32) != 0 {
                (*layout) = (*layout).add(1);
            }
            if **layout != b',' {
                return null_mut();
            }
            (*layout) = (*layout).add(1);
            while isdigit(**layout as i32) != 0 {
                (*layout) = (*layout).add(1);
            }
            if **layout != b',' {
                return null_mut();
            }
            (*layout) = (*layout).add(1);
            while isdigit(**layout as i32) != 0 {
                (*layout) = (*layout).add(1);
            }
            if **layout == b',' {
                let saved = *layout;
                (*layout) = (*layout).add(1);
                while isdigit(**layout as i32) != 0 {
                    (*layout) = (*layout).add(1);
                }
                if **layout == b'x' {
                    *layout = saved;
                }
            }

            lc = layout_create_cell(lcparent);
            (*lc).sx = sx;
            (*lc).sy = sy;
            (*lc).xoff = xoff;
            (*lc).yoff = yoff;
        }

        lc
    }
}

/// Given a character string layout, recursively construct cells. Possible results:
///  `*lc` `LAYOUT_WINDOWPANE`, no children
///  `*lc` `LAYOUT_LEFTRIGHT` or `LAYOUT_TOPBOTTOM`, with children
///  `*floating_lc` `LAYOUT_FLOATING`, with children
/// Return 0 on success or -1 on error (the cells made are freed).
unsafe fn layout_construct(
    lcparent: *mut layout_cell,
    layout: *mut *const u8,
    lc: *mut *mut layout_cell,
    floating_lc: *mut *mut layout_cell,
) -> i32 {
    unsafe {
        let mut saved_lc: *mut layout_cell = null_mut();

        *lc = layout_construct_cell(lcparent, layout);

        'fail: {
            match **layout {
                b',' | b'}' | b']' | b'>' | b'\0' => return 0,
                b'{' | b'[' if (*lc).is_null() => break 'fail,
                b'{' => (**lc).type_ = layout_type::LAYOUT_LEFTRIGHT,
                b'[' => (**lc).type_ = layout_type::LAYOUT_TOPBOTTOM,
                b'<' => {
                    saved_lc = *lc;
                    *lc = layout_create_cell(lcparent);
                    (**lc).type_ = layout_type::LAYOUT_FLOATING;
                }
                _ => break 'fail,
            }

            loop {
                let mut lcchild: *mut layout_cell = null_mut();

                (*layout) = (*layout).add(1);
                if layout_construct(*lc, layout, &raw mut lcchild, floating_lc) != 0 {
                    break 'fail;
                }
                if lcchild.is_null() {
                    break 'fail;
                }
                tailq_insert_tail(&raw mut (**lc).cells, lcchild);
                if **layout != b',' {
                    break;
                }
            }

            match (**lc).type_ {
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
                layout_type::LAYOUT_FLOATING => {
                    if **layout != b'>' {
                        break 'fail;
                    }
                    if !(*floating_lc).is_null() {
                        // A second group of floating panes.
                        break 'fail;
                    }
                    *floating_lc = *lc;
                    *lc = saved_lc;
                }
                _ => break 'fail,
            }
            (*layout) = (*layout).add(1);

            return 0;
        }
        // fail:
        layout_free_cell(*lc);
        *lc = null_mut();
        layout_free_cell(saved_lc);
        layout_free_cell(*floating_lc);
        *floating_lc = null_mut();
        -1
    }
}
