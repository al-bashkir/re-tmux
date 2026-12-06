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
use crate::*;
use crate::{cmd_::cmd_queue::cmdq_get_callback1, options_::options_get_string_};

const WINDOW_TREE_DEFAULT_COMMAND: &str = "switch-client -Zt '%%'";
const WINDOW_TREE_DEFAULT_FORMAT: &str = concat!(
    "#{?pane_format,",
    "#{?pane_marked,#[fg=thememagenta],}#{?pane_floating_flag,#[underscore],}",
    "#{pane_current_command}#[fg=themelightgrey]#{pane_flags}",
    "#{?#{&&:#{pane_title},#{!=:#{pane_title},#{host_short}}},: ",
    "\"#{pane_title}\",}",
    ",window_format,",
    "#{?window_marked_flag,#[fg=thememagenta],}",
    "#{window_name}#[fg=themelightgrey]#{window_flags}",
    "#{?#{&&:#{==:#{window_panes},1},#{&&:#{pane_title},#{!=:#{pane_title},#{",
    "host_short}}}},: \"#{pane_title}\",}",
    ",",
    "#[fg=themelightgrey]#{session_windows} windows",
    "#{?session_grouped, ",
    "(group #{session_group}: ",
    "#{session_group_list}),",
    "}",
    "#{?session_attached, (attached),}",
    "}"
);

const WINDOW_TREE_DEFAULT_KEY_FORMAT: &CStr = cstring_concat!(
    "#{?#{e|<:#{line},10},",
    "#{line}",
    ",#{e|<:#{line},36},",
    "M-#{a:#{e|+:97,#{e|-:#{line},10}}}",
    "}"
);

static WINDOW_TREE_MENU_ITEMS: [menu_item; 12] = [
    menu_item::new("Select", b'\r' as key_code, null()),
    menu_item::new("Expand", keyc::KEYC_RIGHT as key_code, null()),
    menu_item::new("Mark", 'm' as key_code, null()),
    menu_item::new("", KEYC_NONE, null()),
    menu_item::new("Tag", b't' as key_code, null()),
    menu_item::new("Tag All", b'\x14' as key_code, null()),
    menu_item::new("Tag None", b'T' as key_code, null()),
    menu_item::new("", KEYC_NONE, null()),
    menu_item::new("Kill", b'x' as key_code, null()),
    menu_item::new("Kill Tagged", b'X' as key_code, null()),
    menu_item::new("", KEYC_NONE, null()),
    menu_item::new("Cancel", b'q' as key_code, null()),
];

pub static WINDOW_TREE_MODE: window_mode = window_mode {
    name: "tree-mode",
    flags: 0,
    default_format: Some(WINDOW_TREE_DEFAULT_FORMAT),

    init: window_tree_init,
    free: window_tree_free,
    resize: window_tree_resize,
    update: Some(window_tree_update),
    style_changed: None,
    key: Some(window_tree_key),
    key_table: None,
    command: None,
    formats: None,
    get_screen: None,
};

static WINDOW_TREE_ORDER_SEQ: [sort_order; 4] = [SORT_INDEX, SORT_NAME, SORT_ACTIVITY, SORT_Z];

#[repr(i32)]
#[derive(Eq, PartialEq)]
enum window_tree_type {
    WINDOW_TREE_NONE,
    WINDOW_TREE_SESSION,
    WINDOW_TREE_WINDOW,
    WINDOW_TREE_PANE,
}

#[repr(C)]
struct window_tree_itemdata {
    type_: window_tree_type,
    session: i32,
    winlink: i32,
    pane: i32,
}

#[repr(C)]
struct window_tree_modedata {
    wp: *mut window_pane,
    dead: i32,
    references: i32,

    data: *mut mode_tree_data,
    format: *mut u8,
    key_format: *mut u8,
    command: *mut u8,
    squash_groups: bool,
    hide_preview_this_pane: bool,
    preview_is_info: bool,
    prompt_flags: prompt_flags,

    item_list: *mut *mut window_tree_itemdata,
    item_size: u32,

    entered: *const u8,

    fs: cmd_find_state,
    type_: window_tree_type,

    offset: i32,

    left: i32,
    right: i32,
    start: u32,
    end: u32,
    each: u32,
}

unsafe fn window_tree_pull_item(
    item: NonNull<window_tree_itemdata>,
    sp: *mut Option<NonNull<session>>,
    wlp: *mut Option<NonNull<winlink>>,
    wp: *mut Option<NonNull<window_pane>>,
) {
    unsafe {
        *wp = None;
        *wlp = None;
        *sp = session_find_by_id((*item.as_ptr()).session as u32);
        if (*sp).is_none() {
            return;
        }

        if (*item.as_ptr()).type_ == window_tree_type::WINDOW_TREE_SESSION {
            *wlp = std::mem::transmute::<*mut winlink, Option<NonNull<winlink>>>(
                (*(*sp).unwrap().as_ptr()).curw,
            );
            *wp = std::mem::transmute::<*mut window_pane, Option<NonNull<window_pane>>>(
                (*(*(*wlp).unwrap().as_ptr()).window).active,
            );
            return;
        }

        *wlp =
            std::mem::transmute::<*mut winlink, Option<NonNull<winlink>>>(winlink_find_by_index(
                &raw mut (*transmute_ptr(*sp)).windows,
                (*item.as_ptr()).winlink,
            ));
        if (*wlp).is_none() {
            *sp = None;
            return;
        }

        if (*item.as_ptr()).type_ == window_tree_type::WINDOW_TREE_WINDOW {
            *wp = std::mem::transmute::<*mut window_pane, Option<NonNull<window_pane>>>(
                (*(*(*wlp).unwrap().as_ptr()).window).active,
            );
            return;
        }

        *wp = std::mem::transmute::<*mut window_pane, Option<NonNull<window_pane>>>(
            window_pane_find_by_id((*item.as_ptr()).pane as u32),
        );
        if !window_has_pane((*(*wlp).unwrap().as_ptr()).window, transmute_ptr(*wp)) {
            *wp = None;
        }
        if (*wp).is_none() {
            *sp = None;
            *wlp = None;
        }
    }
}

unsafe fn window_tree_add_item(data: NonNull<window_tree_modedata>) -> *mut window_tree_itemdata {
    unsafe {
        let data = data.as_ptr();
        (*data).item_list =
            xreallocarray_((*data).item_list, (*data).item_size as usize + 1).as_ptr();
        let item: *mut window_tree_itemdata = xcalloc1() as *mut window_tree_itemdata;
        *(*data).item_list.add((*data).item_size as usize) = item;
        (*data).item_size += 1;
        item
    }
}

unsafe fn window_tree_free_item(item: *mut window_tree_itemdata) {
    unsafe {
        free_(item);
    }
}

/// Expand the format of the tree for one item. The tag is the pane, so that a job in the format is
/// run once for each pane and not once for all of the items. The tag is NULL for a window with no
/// active pane (a pane is taken out of it before the window is destroyed): `FORMAT_NONE`, as in C.
unsafe fn window_tree_expand(
    fmt: *const u8,
    tag: *mut window_pane,
    s: *mut session,
    wl: *mut winlink,
    wp: *mut window_pane,
) -> *mut u8 {
    unsafe {
        let tag = if tag.is_null() {
            FORMAT_NONE
        } else {
            (FORMAT_PANE | (*tag).id) as i32
        };
        let ft = format_create(null_mut(), null_mut(), tag, format_flags::empty());
        format_defaults(
            ft,
            null_mut(),
            NonNull::new(s),
            NonNull::new(wl),
            NonNull::new(wp),
        );
        let text = format_expand(ft, fmt);
        format_free(ft);
        text
    }
}

unsafe fn window_tree_build_pane(
    s: *mut session,
    wl: *mut winlink,
    wp: *mut window_pane,
    modedata: NonNull<c_void>,
    parent: *mut mode_tree_item,
) {
    unsafe {
        let data: NonNull<window_tree_modedata> = modedata.cast();
        let mut idx: u32 = 0;

        window_pane_index(wp, &raw mut idx);

        let item = window_tree_add_item(data);
        (*item).type_ = window_tree_type::WINDOW_TREE_PANE;
        (*item).session = (*s).id as i32;
        (*item).winlink = (*wl).idx;
        (*item).pane = (*wp).id as i32;

        let text = window_tree_expand((*data.as_ptr()).format, wp, s, wl, wp);
        let name = format_nul!("{idx}");

        let mti = mode_tree_add(
            (*data.as_ptr()).data,
            parent,
            item.cast(),
            wp as u64,
            &cstr_to_str(name),
            text,
            None,
        );
        free_(text);
        free_(name);
        mode_tree_align(mti, 1);
    }
}

unsafe fn window_tree_filter_pane(
    s: *mut session,
    wl: *mut winlink,
    wp: *mut window_pane,
    filter: Option<&str>,
) -> bool {
    unsafe {
        let Some(filter) = filter else {
            return true;
        };

        let cp: *mut u8 = format_single(null_mut(), filter, null_mut(), s, wl, wp);
        let result = format_true(cp);
        free_(cp);

        result
    }
}

unsafe fn window_tree_build_window(
    s: *mut session,
    wl: *mut winlink,
    modedata: NonNull<c_void>,
    sort_crit: *mut sort_criteria,
    parent: *mut mode_tree_item,
    filter: *const u8,
) -> i32 {
    unsafe {
        let data: NonNull<window_tree_modedata> = modedata.cast();
        let item: *mut window_tree_itemdata;

        let mti: *mut mode_tree_item;
        let name: *mut u8;
        let text: *mut u8;

        'empty: {
            item = window_tree_add_item(data);
            (*item).type_ = window_tree_type::WINDOW_TREE_WINDOW;
            (*item).session = (*s).id as i32;
            (*item).winlink = (*wl).idx;
            (*item).pane = -1;

            text = window_tree_expand(
                (*data.as_ptr()).format,
                (*(*wl).window).active,
                s,
                wl,
                null_mut(),
            );
            name = format_nul!("{}", (*wl).idx);

            let expanded = !matches!(
                (*data.as_ptr()).type_,
                window_tree_type::WINDOW_TREE_SESSION | window_tree_type::WINDOW_TREE_WINDOW
            );

            mti = mode_tree_add(
                (*data.as_ptr()).data,
                parent,
                item.cast(),
                wl as u64,
                &cstr_to_str(name),
                text,
                Some(expanded),
            );
            free_(text);
            free_(name);
            mode_tree_align(mti, 1);

            let filter = cstr_to_str_(filter);
            let panes: Vec<_> = sort_get_panes_window((*wl).window, &*sort_crit)
                .into_iter()
                .filter(|&wp| window_tree_filter_pane(s, wl, wp, filter.as_deref()))
                .collect();
            if panes.is_empty() {
                break 'empty;
            }

            for wp in panes {
                if (*data.as_ptr()).hide_preview_this_pane && wp == (*data.as_ptr()).wp {
                    continue;
                }
                window_tree_build_pane(s, wl, wp, modedata, mti);
            }
            return 1;
        }
        // empty:
        window_tree_free_item(item);
        (*data.as_ptr()).item_size -= 1;
        mode_tree_remove((*data.as_ptr()).data, mti);
        0
    }
}

unsafe fn window_tree_build_session(
    s: *mut session,
    modedata: NonNull<c_void>,
    sort_crit: *mut sort_criteria,
    filter: *const u8,
) {
    unsafe {
        let data: NonNull<window_tree_modedata> = modedata.cast();

        let item = window_tree_add_item(data);
        let data = data.as_ptr();
        (*item).type_ = window_tree_type::WINDOW_TREE_SESSION;
        (*item).session = (*s).id as i32;
        (*item).winlink = -1;
        (*item).pane = -1;

        let tag = if (*s).curw.is_null() {
            null_mut()
        } else {
            (*(*(*s).curw).window).active
        };
        let text = window_tree_expand((*data).format, tag, s, null_mut(), null_mut());

        let expanded = (*data).type_ != window_tree_type::WINDOW_TREE_SESSION;
        let mti = mode_tree_add(
            (*data).data,
            null_mut(),
            item.cast(),
            s as u64,
            &(*s).name,
            text,
            Some(expanded),
        );
        free_(text);

        let l = sort_get_winlinks_session(s, &*sort_crit);
        let mut empty = 0;
        for &wl in &l {
            if window_tree_build_window(s, wl, modedata, sort_crit, mti, filter) == 0 {
                empty += 1;
            }
        }
        if empty == l.len() {
            window_tree_free_item(item);
            (*data).item_size -= 1;
            mode_tree_remove((*data).data, mti);
        }
    }
}

unsafe fn window_tree_build(
    modedata: NonNull<c_void>,
    sort_crit: *mut sort_criteria,
    tag: *mut u64,
    filter: *const u8,
) {
    unsafe {
        let data: NonNull<window_tree_modedata> = modedata.cast();
        let data = data.as_ptr();

        let mut sg: *mut session_group;

        // u_int n, i;
        let current = session_group_contains((*data).fs.s);

        for i in 0..(*data).item_size {
            window_tree_free_item(*(*data).item_list.add(i as usize));
        }
        free_((*data).item_list);
        (*data).item_list = null_mut();
        (*data).item_size = 0;

        for s in sort_get_sessions(&*sort_crit) {
            if (*data).squash_groups
                && ({
                    sg = session_group_contains(s);
                    !sg.is_null()
                })
                && ((sg == current && s != (*data).fs.s)
                    || (sg != current && s != tailq_first(&raw mut (*sg).sessions)))
            {
                continue;
            }
            window_tree_build_session(s, modedata, sort_crit, filter);
        }

        match (*data).type_ {
            window_tree_type::WINDOW_TREE_NONE => (),
            window_tree_type::WINDOW_TREE_SESSION => *tag = (*data).fs.s as u64,
            window_tree_type::WINDOW_TREE_WINDOW => *tag = (*data).fs.wl as u64,
            window_tree_type::WINDOW_TREE_PANE => {
                if window_count_panes((*(*data).fs.wl).window, true) == 1 {
                    *tag = (*data).fs.wl as u64;
                } else {
                    *tag = (*data).fs.wp as u64;
                }
            }
        }
    }
}

unsafe fn window_tree_draw_label(
    ctx: *mut screen_write_ctx,
    px: u32,
    py: u32,
    sx: u32,
    sy: u32,
    border_gc: *const grid_cell,
    label_gc: *const grid_cell,
    label: *const u8,
) {
    unsafe {
        if sx < 5 || sy < 3 {
            return;
        }
        let orig_label = label;
        let mut label = cstr_to_str(orig_label).into_owned();
        let mut width = format_width(&label);
        if width > sx - 4 {
            let new_label = format_trim_left(orig_label, sx - 4);
            label = cstr_to_str(new_label).into_owned();
            free_(new_label);
            width = format_width(&label);
        }
        if width == 0 || width > sx - 4 {
            return;
        }
        let ox = (sx - width).div_ceil(2);
        let oy = sy.div_ceil(2);

        screen_write_cursormove(ctx, (px + ox - 2) as i32, (py + oy - 1) as i32, 0);
        screen_write_box(
            ctx,
            width + 4,
            3,
            box_lines::BOX_LINES_DEFAULT,
            border_gc,
            None,
        );
        screen_write_cursormove(ctx, (px + ox - 1) as i32, (py + oy) as i32, 0);
        screen_write_clearcharacter(ctx, width + 2, (*border_gc).bg as u32);
        screen_write_cursormove(ctx, (px + ox) as i32, (py + oy) as i32, 0);
        format_draw(ctx, label_gc, width, &label, null_mut(), 0);
    }
}

/// Get the cell of the borders of the preview: the style tree-mode-border-style.
unsafe fn window_tree_border_cell(gc: *mut grid_cell, oo: *mut options, ft: *mut format_tree) {
    unsafe {
        memcpy__(gc, &raw const GRID_DEFAULT_CELL);
        style_apply(gc, oo, c!("tree-mode-border-style"), ft);
    }
}

unsafe fn window_tree_draw_session(
    data: *mut window_tree_modedata,
    s: *mut session,
    ctx: *mut screen_write_ctx,
    sx: u32,
    sy: u32,
) {
    unsafe {
        let cx: u32 = (*(*ctx).s).cx;
        let cy: u32 = (*(*ctx).s).cy;
        let mut loop_: u32;
        let mut visible: u32;
        let each: u32;
        let mut width: u32;
        let mut offset: u32;

        let mut start: u32;
        let mut end: u32;
        let mut i: u32;

        let mut gc: grid_cell = zeroed();
        let mut label_gc: grid_cell = zeroed();

        let total = winlink_count(&raw mut (*s).windows);

        if sx / total < 24 {
            visible = sx / 24;
            if visible == 0 {
                visible = 1;
            }
        } else {
            visible = total;
        }

        let mut current: u32 = 0;
        for wl in session_winlinks(s).map(NonNull::as_ptr) {
            if wl == (*s).curw {
                break;
            }
            current += 1;
        }

        if current < visible {
            start = 0;
            end = visible;
        } else if current >= total - visible {
            start = total - visible;
            end = total;
        } else {
            start = current - (visible / 2);
            end = start + visible;
        }

        if (*data).offset < -(start as i32) {
            (*data).offset = -(start as i32);
        }
        if (*data).offset > (total - end) as i32 {
            (*data).offset = (total - end) as i32;
        }
        start += (*data).offset as u32;
        end += (*data).offset as u32;

        let mut left = start != 0;
        let mut right = end != total;
        if ((left && right) && sx <= 6) || ((left || right) && sx <= 3) {
            left = false;
            right = false;
        }
        let remaining: u32 = if left && right {
            each = (sx - 6) / visible;
            (sx - 6) - (visible * each)
        } else if left || right {
            each = (sx - 3) / visible;
            (sx - 3) - (visible * each)
        } else {
            each = sx / visible;
            sx - (visible * each)
        };
        if each == 0 {
            return;
        }

        window_tree_border_cell(
            &raw mut gc,
            (*(*(*data).wp).window).options_ptr(),
            null_mut(),
        );
        if left {
            (*data).left = (cx + 2) as i32;
            screen_write_cursormove(ctx, (cx + 2) as i32, cy as i32, 0);
            screen_write_vline(ctx, sy, 0, 0, &raw const gc);
            screen_write_cursormove(ctx, cx as i32, (cy + sy / 2) as i32, 0);
            screen_write_puts!(ctx, &raw const gc, "<");
        } else {
            (*data).left = -1;
        }
        if right {
            (*data).right = (cx + sx - 3) as i32;
            screen_write_cursormove(ctx, (cx + sx - 3) as i32, cy as i32, 0);
            screen_write_vline(ctx, sy, 0, 0, &raw const gc);
            screen_write_cursormove(ctx, (cx + sx - 1) as i32, (cy + sy / 2) as i32, 0);
            screen_write_puts!(ctx, &raw const gc, ">");
        } else {
            (*data).right = -1;
        }

        (*data).start = start;
        (*data).end = end;
        (*data).each = each;

        loop_ = 0;
        i = 0;
        for wl in session_winlinks(s).map(NonNull::as_ptr) {
            if loop_ == end {
                break;
            }
            if loop_ < start {
                loop_ += 1;
                continue;
            }
            let w = (*wl).window;
            let oo = (*w).options_ptr();

            let ft = format_create(
                null_mut(),
                null_mut(),
                (FORMAT_WINDOW | (*w).id) as i32,
                format_flags::empty(),
            );
            format_defaults(ft, null_mut(), NonNull::new(s), NonNull::new(wl), None);

            window_tree_border_cell(&raw mut gc, oo, ft);
            memcpy__(&raw mut label_gc, &raw const GRID_DEFAULT_CELL);
            style_apply(&raw mut label_gc, oo, c!("tree-mode-preview-style"), ft);
            label_gc.bg = gc.bg;

            if left {
                offset = 3 + (i * each);
            } else {
                offset = i * each;
            }
            if loop_ == end - 1 {
                width = each + remaining;
            } else {
                width = each - 1;
            }

            screen_write_cursormove(ctx, (cx + offset) as i32, cy as i32, 0);
            screen_write_preview(ctx, &raw mut (*(*w).active).base, width, sy);

            let format = options_get_string_(oo, "tree-mode-preview-format");
            if *format != b'\0' {
                let label = format_expand(ft, format);
                if *label != b'\0' {
                    window_tree_draw_label(
                        ctx,
                        cx + offset,
                        cy,
                        width,
                        sy,
                        &raw const gc,
                        &raw const label_gc,
                        label,
                    );
                }
                free_(label);
            }
            format_free(ft);

            if loop_ != end - 1 {
                screen_write_cursormove(ctx, (cx + offset + width) as i32, cy as i32, 0);
                screen_write_vline(ctx, sy, 0, 0, &raw const gc);
            }
            loop_ += 1;

            i += 1;
        }
    }
}

unsafe fn window_tree_draw_window(
    data: *mut window_tree_modedata,
    s: *mut session,
    wl: *mut winlink,
    ctx: *mut screen_write_ctx,
    sx: u32,
    sy: u32,
) {
    unsafe {
        let w = (*wl).window;
        let cx = (*(*ctx).s).cx;
        let cy = (*(*ctx).s).cy;
        let mut gc: grid_cell = zeroed();
        let mut label_gc: grid_cell = zeroed();

        let mut total = window_count_panes(w, true);
        if (*data).hide_preview_this_pane && (*(*data).wp).window == w {
            total = total.saturating_sub(1);
        }
        if total == 0 {
            return;
        }

        let visible = if sx / total < 24 {
            if sx / 24 != 0 { sx / 24 } else { 1 }
        } else {
            total
        };

        let mut current: u32 = 0;
        for wp in tailq_foreach::<_, discr_entry>(&raw mut (*w).panes).map(NonNull::as_ptr) {
            if (*data).hide_preview_this_pane && wp == (*data).wp {
                continue;
            }
            if wp == (*w).active {
                break;
            }
            current += 1;
        }

        let (mut start, mut end) = if current < visible {
            (0, visible)
        } else if current >= total - visible {
            (total - visible, total)
        } else {
            let start = current - (visible / 2);
            (start, start + visible)
        };

        if (*data).offset < -(start as i32) {
            (*data).offset = -(start as i32);
        }
        if (*data).offset > (total - end) as i32 {
            (*data).offset = (total - end) as i32;
        }
        start += (*data).offset as u32;
        end += (*data).offset as u32;

        let mut left = start != 0;
        let mut right = end != total;
        if ((left && right) && sx <= 6) || ((left || right) && sx <= 3) {
            left = false;
            right = false;
        }

        let each;
        let remaining = if left && right {
            each = (sx - 6) / visible;
            (sx - 6) - (visible * each)
        } else if left || right {
            each = (sx - 3) / visible;
            (sx - 3) - (visible * each)
        } else {
            each = sx / visible;
            sx - (visible * each)
        };

        if each == 0 {
            return;
        }

        window_tree_border_cell(
            &raw mut gc,
            (*(*(*data).wp).window).options_ptr(),
            null_mut(),
        );
        if left {
            (*data).left = (cx + 2) as i32;
            screen_write_cursormove(ctx, (cx + 2) as i32, cy as i32, 0);
            screen_write_vline(ctx, sy, 0, 0, &raw const gc);
            screen_write_cursormove(ctx, cx as i32, (cy + sy / 2) as i32, 0);
            screen_write_puts!(ctx, &raw const gc, "<");
        } else {
            (*data).left = -1;
        }
        if right {
            (*data).right = (cx + sx - 3) as i32;
            screen_write_cursormove(ctx, (cx + sx - 3) as i32, cy as i32, 0);
            screen_write_vline(ctx, sy, 0, 0, &raw const gc);
            screen_write_cursormove(ctx, (cx + sx - 1) as i32, (cy + sy / 2) as i32, 0);
            screen_write_puts!(ctx, &raw const gc, ">");
        } else {
            (*data).right = -1;
        }

        (*data).start = start;
        (*data).end = end;
        (*data).each = each;

        let mut i = 0;
        let mut loop_ = 0;
        for wp in tailq_foreach::<_, discr_entry>(&raw mut (*w).panes).map(NonNull::as_ptr) {
            if (*data).hide_preview_this_pane && wp == (*data).wp {
                continue;
            }
            if loop_ == end {
                break;
            }
            if loop_ < start {
                loop_ += 1;
                continue;
            }

            let oo = (*wp).options_ptr();

            let ft = format_create(
                null_mut(),
                null_mut(),
                (FORMAT_PANE | (*wp).id) as i32,
                format_flags::empty(),
            );
            format_defaults(
                ft,
                null_mut(),
                NonNull::new(s),
                NonNull::new(wl),
                NonNull::new(wp),
            );

            window_tree_border_cell(&raw mut gc, oo, ft);
            memcpy__(&raw mut label_gc, &raw const GRID_DEFAULT_CELL);
            style_apply(&raw mut label_gc, oo, c!("tree-mode-preview-style"), ft);
            label_gc.bg = gc.bg;

            let offset = if left { 3 + (i * each) } else { i * each };
            let width = if loop_ == end - 1 {
                each + remaining
            } else {
                each - 1
            };

            screen_write_cursormove(ctx, (cx + offset) as i32, cy as i32, 0);
            screen_write_preview(ctx, &raw mut (*wp).base, width, sy);

            let format = options_get_string_(oo, "tree-mode-preview-format");
            if *format != b'\0' {
                let label = format_expand(ft, format);
                if *label != b'\0' {
                    window_tree_draw_label(
                        ctx,
                        cx + offset,
                        cy,
                        width,
                        sy,
                        &raw const gc,
                        &raw const label_gc,
                        label,
                    );
                }
                free_(label);
            }
            format_free(ft);

            if loop_ != end - 1 {
                screen_write_cursormove(ctx, (cx + offset + width) as i32, cy as i32, 0);
                screen_write_vline(ctx, sy, 0, 0, &raw const gc);
            }
            loop_ += 1;

            i += 1;
        }
    }
}

/// One flag in the info view: green if the condition is true, grey if not.
macro_rules! window_tree_flag {
    ($label:literal, $cond:literal) => {
        concat!(
            "#{?",
            $cond,
            ",#[fg=themegreen],#[fg=themelightgrey]}",
            $label,
            "#[default]"
        )
    };
}

/// A row of the info view: a grey label, a border and the value.
macro_rules! window_tree_info_row {
    ($label:literal, $($value:expr),+) => {
        concat!("#[fg=themelightgrey]", $label, " #[#{E:tree-mode-border-style},acs]x#[default] ", $($value),+)
    };
}

static WINDOW_TREE_PANE_INFO_LINES: &[&str] = &[
    window_tree_info_row!(
        "Pane         ",
        "#{pane_index} #[fg=themelightgrey](#{pane_id})#[default]"
    ),
    window_tree_info_row!("Title        ", "#{pane_title}"),
    window_tree_info_row!(
        "Command      ",
        "#{pane_current_command} #[fg=themelightgrey](PID #{pane_pid})#[default]"
    ),
    window_tree_info_row!("Path         ", "#{pane_current_path}"),
    window_tree_info_row!("TTY          ", "#{pane_tty}"),
    window_tree_info_row!(
        "Position     ",
        "#{pane_x},#{pane_y} #{pane_width}x#{pane_height}"
    ),
    window_tree_info_row!("Mode         ", "#{?pane_in_mode,#{pane_mode},none}"),
    window_tree_info_row!(
        "Flags        ",
        window_tree_flag!("active", "pane_active"),
        " ",
        window_tree_flag!("zoomed", "window_zoomed_flag"),
        " ",
        window_tree_flag!("marked", "pane_marked"),
        " ",
        window_tree_flag!("sync", "pane_synchronized"),
        " ",
        window_tree_flag!("dead", "pane_dead"),
        " ",
        window_tree_flag!("piped", "pane_pipe")
    ),
];

static WINDOW_TREE_WINDOW_INFO_LINES: &[&str] = &[
    window_tree_info_row!(
        "Window       ",
        "#{window_index}: #{window_name} #[fg=themelightgrey](#{window_id})#[default]"
    ),
    window_tree_info_row!("Size         ", "#{window_width}x#{window_height}"),
    window_tree_info_row!("Panes        ", "#{window_panes}"),
    window_tree_info_row!(
        "Activity Time",
        "#{t:window_activity} #[fg=themelightgrey](#{t/r:window_activity})#[default]"
    ),
    window_tree_info_row!("Sessions     ", "#{s/,/ /:window_linked_sessions_list}"),
    window_tree_info_row!(
        "Flags        ",
        window_tree_flag!("active", "window_active"),
        " ",
        window_tree_flag!("last", "window_last_flag"),
        " ",
        window_tree_flag!("bell", "window_bell_flag"),
        " ",
        window_tree_flag!("activity", "window_activity_flag"),
        " ",
        window_tree_flag!("silence", "window_silence_flag"),
        " ",
        window_tree_flag!("zoomed", "window_zoomed_flag"),
        " ",
        window_tree_flag!("marked", "window_marked_flag")
    ),
];

static WINDOW_TREE_SESSION_INFO_LINES: &[&str] = &[
    window_tree_info_row!(
        "Session      ",
        "#{session_name} #[fg=themelightgrey](#{session_id})#[default]"
    ),
    window_tree_info_row!(
        "Created Time ",
        "#{t:session_created} #[fg=themelightgrey](#{t/r:session_created})#[default]"
    ),
    window_tree_info_row!(
        "Activity Time",
        "#{t:session_activity} #[fg=themelightgrey](#{t/r:session_activity})#[default]"
    ),
    window_tree_info_row!(
        "Attached Time",
        "#{?#{t:session_last_attached},#{t:session_last_attached} ",
        "#[fg=themelightgrey](#{t/r:session_last_attached})#[default],never}"
    ),
    window_tree_info_row!("Clients      ", "#{s/,/ /:session_attached_list}"),
    window_tree_info_row!("Windows      ", "#{session_windows}"),
    window_tree_info_row!("Path         ", "#{session_path}"),
    window_tree_info_row!(
        "Group        ",
        "#{?session_grouped,#{session_group} (#{session_group_size}),none}"
    ),
    window_tree_info_row!(
        "Flags        ",
        window_tree_flag!("attached", "session_attached"),
        " ",
        window_tree_flag!("grouped", "session_grouped"),
        " ",
        window_tree_flag!("marked", "session_marked"),
        " ",
        window_tree_flag!("bell", "session_bell_flag"),
        " ",
        window_tree_flag!("activity", "session_activity_flag"),
        " ",
        window_tree_flag!("silence", "session_silence_flag")
    ),
];

/// Draw the info view: the lines of the pane, window and session of the item, one group each.
unsafe fn window_tree_draw_info(
    data: *mut window_tree_modedata,
    item: NonNull<window_tree_itemdata>,
    ctx: *mut screen_write_ctx,
    sx: u32,
    sy: u32,
) {
    unsafe {
        let s = (*ctx).s;
        let (cx, cy) = ((*s).cx, (*s).cy);
        let mut gc: grid_cell = zeroed();

        let mut sp = None;
        let mut wl = None;
        let mut wp = None;
        window_tree_pull_item(item, &raw mut sp, &raw mut wl, &raw mut wp);
        if sp.is_none() || wp.is_none() {
            return;
        }

        let mut groups: Vec<&[&str]> = Vec::with_capacity(3);
        if (*item.as_ptr()).type_ == window_tree_type::WINDOW_TREE_PANE {
            groups.push(WINDOW_TREE_PANE_INFO_LINES);
        }
        if matches!(
            (*item.as_ptr()).type_,
            window_tree_type::WINDOW_TREE_PANE | window_tree_type::WINDOW_TREE_WINDOW
        ) {
            groups.push(WINDOW_TREE_WINDOW_INFO_LINES);
        }
        groups.push(WINDOW_TREE_SESSION_INFO_LINES);

        let ft = format_create(null_mut(), null_mut(), FORMAT_NONE, format_flags::empty());
        format_defaults(ft, null_mut(), sp, wl, wp);

        let mut i: u32 = 0;
        'groups: for (j, lines) in groups.iter().enumerate() {
            if j != 0 {
                if i == sy {
                    break;
                }
                window_tree_border_cell(
                    &raw mut gc,
                    (*(*(*data).wp).window).options_ptr(),
                    null_mut(),
                );
                screen_write_cursormove(ctx, cx as i32, (cy + i) as i32, 0);
                screen_write_hline(ctx, sx, 0, 0, box_lines::BOX_LINES_DEFAULT, &raw const gc);
                if sx > 14 {
                    gc.attr |= grid_attr::GRID_ATTR_CHARSET;
                    screen_write_cursormove(ctx, (cx + 14) as i32, (cy + i) as i32, 0);
                    screen_write_putc(ctx, &raw const gc, b'n');
                }
                i += 1;
            }
            for line in *lines {
                if i == sy {
                    break 'groups;
                }
                let template = CString::new(*line).unwrap();
                let expanded = format_expand(ft, template.as_ptr().cast());
                screen_write_cursormove(ctx, cx as i32, (cy + i) as i32, 0);
                format_draw(
                    ctx,
                    &GRID_DEFAULT_CELL,
                    sx,
                    &cstr_to_str(expanded),
                    null_mut(),
                    0,
                );
                free_(expanded);
                i += 1;
            }
            if i == sy {
                break;
            }
        }
        if sx > 14 && i < sy {
            window_tree_border_cell(
                &raw mut gc,
                (*(*(*data).wp).window).options_ptr(),
                null_mut(),
            );
            screen_write_cursormove(ctx, (cx + 14) as i32, (cy + i) as i32, 0);
            screen_write_vline(ctx, sy - i, 0, 0, &raw const gc);
        }

        format_free(ft);
    }
}

unsafe fn window_tree_draw(
    modedata: *mut c_void,
    itemdata: Option<NonNull<c_void>>,
    ctx: *mut screen_write_ctx,
    sx: u32,
    sy: u32,
) {
    unsafe {
        let item: Option<NonNull<window_tree_itemdata>> = itemdata.map(NonNull::cast);
        let mut sp: Option<NonNull<session>> = None;
        let mut wlp: Option<NonNull<winlink>> = None;
        let mut wp: Option<NonNull<window_pane>> = None;

        window_tree_pull_item(item.unwrap(), &raw mut sp, &raw mut wlp, &raw mut wp);
        let Some(wp) = wp else {
            return;
        };

        if (*modedata.cast::<window_tree_modedata>()).preview_is_info {
            window_tree_draw_info(modedata.cast(), item.unwrap(), ctx, sx, sy);
            return;
        }

        match (*item.unwrap().as_ptr()).type_ {
            window_tree_type::WINDOW_TREE_NONE => (),
            window_tree_type::WINDOW_TREE_SESSION => {
                window_tree_draw_session(modedata.cast(), transmute_ptr(sp), ctx, sx, sy);
            }
            window_tree_type::WINDOW_TREE_WINDOW => window_tree_draw_window(
                modedata.cast(),
                transmute_ptr(sp),
                transmute_ptr(wlp),
                ctx,
                sx,
                sy,
            ),
            window_tree_type::WINDOW_TREE_PANE => {
                let data: *mut window_tree_modedata = modedata.cast();
                if !(*data).hide_preview_this_pane || wp.as_ptr() != (*data).wp {
                    screen_write_preview(ctx, &raw mut (*wp.as_ptr()).base, sx, sy);
                }
            }
        }
    }
}

unsafe fn window_tree_search(
    _modedata: *mut c_void,
    itemdata: NonNull<c_void>,
    ss: *const u8,
    icase: bool,
) -> bool {
    unsafe {
        let ss = CStr::from_ptr(ss.cast()).to_bytes();
        let item: NonNull<window_tree_itemdata> = itemdata.cast();
        let mut s: Option<NonNull<session>> = None;
        let mut wl: Option<NonNull<winlink>> = None;
        let mut wp: Option<NonNull<window_pane>> = None;
        window_tree_pull_item(item, &raw mut s, &raw mut wl, &raw mut wp);

        match (*item.as_ptr()).type_ {
            window_tree_type::WINDOW_TREE_NONE => return false,
            window_tree_type::WINDOW_TREE_SESSION => {
                if let Some(s) = s {
                    return mode_tree_find((*s.as_ptr()).name.as_bytes(), ss, icase);
                }
            }
            window_tree_type::WINDOW_TREE_WINDOW => {
                if let (Some(_s), Some(wl)) = (s, wl) {
                    return mode_tree_find(
                        CStr::from_ptr((*(*wl.as_ptr()).window).name.cast()).to_bytes(),
                        ss,
                        icase,
                    );
                }
            }
            window_tree_type::WINDOW_TREE_PANE => {
                if let (Some(_s), Some(_wl), Some(wp)) = (s, wl, wp) {
                    let cmd: *mut u8 =
                        osdep_get_name((*wp.as_ptr()).fd, (&raw const (*wp.as_ptr()).tty).cast());
                    if cmd.is_null() || *cmd == b'\0' {
                        free_(cmd);
                        return false;
                    } else {
                        let retval =
                            mode_tree_find(CStr::from_ptr(cmd.cast()).to_bytes(), ss, icase);
                        free_(cmd);
                        return retval;
                    }
                }
            }
        }

        false
    }
}

unsafe fn window_tree_menu(modedata: NonNull<c_void>, c: *mut client, key: key_code) {
    unsafe {
        let data: NonNull<window_tree_modedata> = modedata.cast();
        let wp: NonNull<window_pane> = NonNull::new_unchecked((*data.as_ptr()).wp);
        if let Some(wme) = NonNull::new(tailq_first(&raw mut (*wp.as_ptr()).modes))
            && (*wme.as_ptr()).data == modedata.as_ptr()
        {
            window_tree_key(wme, c, null_mut(), null_mut(), key, null_mut());
        }
    }
}

unsafe fn window_tree_get_key(
    modedata: NonNull<c_void>,
    itemdata: NonNull<c_void>,
    line: u32,
) -> key_code {
    unsafe {
        let data: NonNull<window_tree_modedata> = modedata.cast();
        let item: NonNull<window_tree_itemdata> = itemdata.cast();
        // struct format_tree *ft;

        let mut s = None;
        let mut wl = None;
        let mut wp = None;

        let ft = format_create(null_mut(), null_mut(), FORMAT_NONE, format_flags::empty());
        window_tree_pull_item(item, &raw mut s, &raw mut wl, &raw mut wp);
        if (*item.as_ptr()).type_ == window_tree_type::WINDOW_TREE_SESSION {
            format_defaults(ft, null_mut(), s, None, None);
        } else if (*item.as_ptr()).type_ == window_tree_type::WINDOW_TREE_WINDOW {
            format_defaults(ft, null_mut(), s, wl, None);
        } else {
            format_defaults(ft, null_mut(), s, wl, wp);
        }
        format_add!(ft, "line", "{line}");

        let expanded = format_expand(ft, (*data.as_ptr()).key_format);
        let key = key_string_lookup_string(cstr_bytes(expanded).unwrap_or_default());
        free_(expanded);
        format_free(ft);
        key
    }
}

/// Swap the windows of two winlinks of one session, so they change places in the tree.
unsafe fn window_tree_swap(
    cur_itemdata: NonNull<c_void>,
    other_itemdata: NonNull<c_void>,
    sort_crit: *mut sort_criteria,
) -> bool {
    unsafe {
        let cur: NonNull<window_tree_itemdata> = cur_itemdata.cast();
        let other: NonNull<window_tree_itemdata> = other_itemdata.cast();
        let mut cur_session = None;
        let mut cur_winlink = None;
        let mut cur_pane = None;
        let mut other_session = None;
        let mut other_winlink = None;
        let mut other_pane = None;

        if (*cur.as_ptr()).type_ != (*other.as_ptr()).type_ {
            return false;
        }
        if (*cur.as_ptr()).type_ != window_tree_type::WINDOW_TREE_WINDOW {
            return false;
        }

        window_tree_pull_item(
            cur,
            &raw mut cur_session,
            &raw mut cur_winlink,
            &raw mut cur_pane,
        );
        window_tree_pull_item(
            other,
            &raw mut other_session,
            &raw mut other_winlink,
            &raw mut other_pane,
        );
        let (Some(cur_session), Some(cur_winlink), Some(other_session), Some(other_winlink)) =
            (cur_session, cur_winlink, other_session, other_winlink)
        else {
            return false;
        };
        let (cur_session, cur_winlink) = (cur_session.as_ptr(), cur_winlink.as_ptr());
        let (other_session, other_winlink) = (other_session.as_ptr(), other_winlink.as_ptr());

        if cur_session != other_session {
            return false;
        }

        // Swapping indexes would not swap positions in the tree, so prevent swapping to avoid
        // confusing the user.
        if sort_would_window_tree_swap(&*sort_crit, cur_winlink, other_winlink) {
            return false;
        }

        let other_window = (*other_winlink).window;
        tailq_remove::<_, discr_wentry>(&raw mut (*other_window).winlinks, other_winlink);
        let cur_window = (*cur_winlink).window;
        tailq_remove::<_, discr_wentry>(&raw mut (*cur_window).winlinks, cur_winlink);

        (*other_winlink).window = cur_window;
        tailq_insert_tail::<_, discr_wentry>(&raw mut (*cur_window).winlinks, other_winlink);
        (*cur_winlink).window = other_window;
        tailq_insert_tail::<_, discr_wentry>(&raw mut (*other_window).winlinks, cur_winlink);
        // The reference to a window goes with the window.
        std::ptr::swap(
            &raw mut (*cur_winlink).window_ref,
            &raw mut (*other_winlink).window_ref,
        );

        if (*cur_session).curw == cur_winlink {
            session_set_current(cur_session, other_winlink);
        } else if (*cur_session).curw == other_winlink {
            session_set_current(cur_session, cur_winlink);
        }
        session_group_synchronize_from(cur_session);
        server_redraw_session_group(cur_session);
        recalculate_sizes();

        true
    }
}

const WINDOW_TREE_HELP_LINES: [&str; 13] = [
    "#[fg=themelightgrey]      Enter #[#{E:tree-mode-border-style},acs]x#[default] Choose selected item",
    "#[fg=themelightgrey]       S-Up #[#{E:tree-mode-border-style},acs]x#[default] Swap current and previous window",
    "#[fg=themelightgrey]     S-Down #[#{E:tree-mode-border-style},acs]x#[default] Swap current and next window",
    "#[fg=themelightgrey]          x #[#{E:tree-mode-border-style},acs]x#[default] Kill selected item",
    "#[fg=themelightgrey]          X #[#{E:tree-mode-border-style},acs]x#[default] Kill tagged items",
    "#[fg=themelightgrey]          < #[#{E:tree-mode-border-style},acs]x#[default] Scroll previews left",
    "#[fg=themelightgrey]          > #[#{E:tree-mode-border-style},acs]x#[default] Scroll previews right",
    "#[fg=themelightgrey]          m #[#{E:tree-mode-border-style},acs]x#[default] Set the marked pane",
    "#[fg=themelightgrey]          M #[#{E:tree-mode-border-style},acs]x#[default] Clear the marked pane",
    "#[fg=themelightgrey]          i #[#{E:tree-mode-border-style},acs]x#[default] Toggle session, window and pane information",
    "#[fg=themelightgrey]          : #[#{E:tree-mode-border-style},acs]x#[default] Run a command for each tagged item",
    "#[fg=themelightgrey]          f #[#{E:tree-mode-border-style},acs]x#[default] Enter a format",
    "#[fg=themelightgrey]          H #[#{E:tree-mode-border-style},acs]x#[default] Jump to the starting pane",
];

fn window_tree_help() -> (u32, &'static str, &'static [&'static str]) {
    (51, "item", &WINDOW_TREE_HELP_LINES)
}

fn window_tree_sort(sort_crit: &mut sort_criteria) {
    sort_use_order_seq(sort_crit, &WINDOW_TREE_ORDER_SEQ);
}

unsafe fn window_tree_init(
    wme: NonNull<window_mode_entry>,
    _item: *mut cmdq_item,
    fs: *mut cmd_find_state,
    args: *mut args,
) -> *mut screen {
    unsafe {
        let wp: *mut window_pane = (*wme.as_ptr()).wp;
        // window_tree_modedata *data;
        // screen *s;
        let mut s = null_mut();

        let data: *mut window_tree_modedata = xcalloc1::<'static, window_tree_modedata>();
        (*wme.as_ptr()).data = data.cast();
        (*data).wp = wp;
        (*data).references = 1;

        if args_has(args, 's') {
            (*data).type_ = window_tree_type::WINDOW_TREE_SESSION;
        } else if args_has(args, 'w') {
            (*data).type_ = window_tree_type::WINDOW_TREE_WINDOW;
        } else {
            (*data).type_ = window_tree_type::WINDOW_TREE_PANE;
        }
        memcpy__(&raw mut (*data).fs, fs);

        if args.is_null() || !args_has(args, 'F') {
            (*data).format = xstrdup__(WINDOW_TREE_DEFAULT_FORMAT);
        } else {
            (*data).format = xstrdup(args_get_(args, 'F')).as_ptr();
        }
        if args.is_null() || !args_has(args, 'K') {
            (*data).key_format = xstrdup_(WINDOW_TREE_DEFAULT_KEY_FORMAT).as_ptr();
        } else {
            (*data).key_format = xstrdup(args_get_(args, 'K')).as_ptr();
        }
        if args.is_null() || args_count(args) == 0 {
            (*data).command = xstrdup__(WINDOW_TREE_DEFAULT_COMMAND);
        } else {
            (*data).command = xstrdup(args_string(args, 0)).as_ptr();
        }
        (*data).squash_groups = !args_has(args, 'G');
        (*data).hide_preview_this_pane = args_has(args, 'h');
        if args_has(args, 'y') {
            (*data).prompt_flags = prompt_flags::PROMPT_ACCEPT;
        }

        (*data).data = mode_tree_start(
            wp,
            args,
            Some(window_tree_build),
            Some(window_tree_draw),
            Some(window_tree_search),
            Some(window_tree_menu),
            None,
            Some(window_tree_get_key),
            Some(window_tree_swap),
            Some(window_tree_sort),
            Some(window_tree_help),
            data.cast(),
            WINDOW_TREE_MENU_ITEMS.as_slice(),
            &raw mut s,
        );
        mode_tree_zoom((*data).data, args);
        mode_tree_view_name((*data).data, "preview");

        mode_tree_build((*data).data);
        mode_tree_draw(&mut *(*data).data);

        (*data).type_ = window_tree_type::WINDOW_TREE_NONE;

        s
    }
}

unsafe fn window_tree_destroy(data: NonNull<window_tree_modedata>) {
    unsafe {
        let data = data.as_ptr();
        (*data).references -= 1;
        if (*data).references != 0 {
            return;
        }

        for i in 0..(*data).item_size {
            window_tree_free_item(*(*data).item_list.add(i as usize));
        }
        free_((*data).item_list);

        free_((*data).format);
        free_((*data).key_format);
        free_((*data).command);

        free_(data);
    }
}

unsafe fn window_tree_free(wme: NonNull<window_mode_entry>) {
    unsafe {
        if let Some(data) = NonNull::new((*wme.as_ptr()).data.cast::<window_tree_modedata>()) {
            (*data.as_ptr()).dead = 1;
            mode_tree_free((*data.as_ptr()).data);
            window_tree_destroy(data);
        }
    }
}

unsafe fn window_tree_resize(wme: NonNull<window_mode_entry>, sx: u32, sy: u32) {
    unsafe {
        let data: *mut window_tree_modedata = (*wme.as_ptr()).data.cast();
        mode_tree_resize((*data).data, sx, sy);
    }
}

unsafe fn window_tree_update(wme: NonNull<window_mode_entry>) {
    unsafe {
        let data: *mut window_tree_modedata = (*wme.as_ptr()).data.cast();

        mode_tree_build((*data).data);
        mode_tree_draw(&mut *(*data).data);
        (*(*data).wp).flags |= window_pane_flags::PANE_REDRAW;
    }
}

unsafe fn window_tree_get_target(
    item: NonNull<window_tree_itemdata>,
    fs: *mut cmd_find_state,
) -> Option<String> {
    unsafe {
        let mut s = None;
        let mut wl = None;
        let mut wp = None;

        window_tree_pull_item(item, &raw mut s, &raw mut wl, &raw mut wp);

        let mut target = None;
        match (*item.as_ptr()).type_ {
            window_tree_type::WINDOW_TREE_NONE => (),
            window_tree_type::WINDOW_TREE_SESSION => {
                if let Some(s) = s {
                    target = Some(format!("={}:", (*s.as_ptr()).name));
                }
            }
            window_tree_type::WINDOW_TREE_WINDOW => {
                if let (Some(s), Some(wl)) = (s, wl) {
                    target = Some(format!("={}:{}.", (*s.as_ptr()).name, (*wl.as_ptr()).idx));
                }
            }
            window_tree_type::WINDOW_TREE_PANE => {
                if let (Some(s), Some(wl), Some(wp)) = (s, wl, wp) {
                    target = Some(format!(
                        "={}:{}.%{}",
                        (*s.as_ptr()).name,
                        (*wl.as_ptr()).idx,
                        (*wp.as_ptr()).id
                    ));
                }
            }
        }

        if target.is_none() {
            cmd_find_clear_state(fs, cmd_find_flags::empty());
        } else {
            cmd_find_from_winlink_pane(
                fs,
                transmute_ptr(wl),
                transmute_ptr(wp),
                cmd_find_flags::empty(),
            );
        }

        target
    }
}

unsafe fn window_tree_command_each(
    modedata: NonNull<c_void>,
    itemdata: NonNull<c_void>,
    c: *mut client,
    _key: key_code,
) {
    unsafe {
        let item: NonNull<window_tree_itemdata> = itemdata.cast();
        let mut fs: cmd_find_state = zeroed();

        if let Some(name) = window_tree_get_target(item, &raw mut fs) {
            let data: NonNull<window_tree_modedata> = modedata.cast();
            mode_tree_run_command(c, &raw mut fs, (*data.as_ptr()).entered, Some(&name));
        }
    }
}

unsafe fn window_tree_command_done(_: *mut cmdq_item, modedata: *mut c_void) -> cmd_retval {
    unsafe {
        let data: NonNull<window_tree_modedata> = NonNull::new(modedata.cast()).unwrap();

        if (*data.as_ptr()).dead == 0 {
            mode_tree_build((*data.as_ptr()).data);
            mode_tree_draw(&mut *(*data.as_ptr()).data);
            (*(*data.as_ptr()).wp).flags |= window_pane_flags::PANE_REDRAW;
        }
        window_tree_destroy(data);

        cmd_retval::CMD_RETURN_NORMAL
    }
}

unsafe fn window_tree_command_callback(
    c: *mut client,
    data: NonNull<window_tree_modedata>,
    s: *const u8,
    _key: prompt_key_result,
) -> prompt_result {
    unsafe {
        if s.is_null() || *s == b'\0' || (*data.as_ptr()).dead != 0 {
            return prompt_result::PROMPT_CLOSE;
        }

        // The reference is for the command that is queued below. It is taken first: the commands
        // can end the mode (and its prompt, which holds the other reference).
        (*data.as_ptr()).references += 1;
        (*data.as_ptr()).entered = s;
        mode_tree_each_tagged(
            (*data.as_ptr()).data,
            Some(window_tree_command_each),
            c,
            KEYC_NONE,
            1,
        );
        (*data.as_ptr()).entered = null_mut();

        let data = data.as_ptr();
        cmdq_append(
            c,
            cmdq_get_callback!(window_tree_command_done, data.cast()).as_ptr(),
        );

        prompt_result::PROMPT_CLOSE
    }
}

unsafe fn window_tree_command_free(modedata: NonNull<window_tree_modedata>) {
    unsafe {
        window_tree_destroy(modedata);
    }
}

unsafe fn window_tree_kill_each(
    _: NonNull<c_void>,
    itemdata: NonNull<c_void>,
    _: *mut client,
    _: key_code,
) {
    unsafe {
        let item: NonNull<window_tree_itemdata> = itemdata.cast();

        let mut s = None;
        let mut wl = None;
        let mut wp = None;
        window_tree_pull_item(item, &raw mut s, &raw mut wl, &raw mut wp);

        match (*item.as_ptr()).type_ {
            window_tree_type::WINDOW_TREE_NONE => (),
            window_tree_type::WINDOW_TREE_SESSION => {
                if let Some(s) = s {
                    server_destroy_session(s.as_ptr());
                    session_destroy(s.as_ptr(), 1, c!("window_tree_kill_each"));
                }
            }
            window_tree_type::WINDOW_TREE_WINDOW => {
                if let Some(wl) = wl {
                    server_kill_window((*wl.as_ptr()).window, 0);
                }
            }
            window_tree_type::WINDOW_TREE_PANE => {
                if let Some(wp) = wp {
                    server_kill_pane(wp.as_ptr());
                }
            }
        }
    }
}

unsafe fn window_tree_kill_current_callback(
    c: *mut client,
    data: NonNull<window_tree_modedata>,
    s: *const u8,
    _key: prompt_key_result,
) -> prompt_result {
    unsafe {
        let mtd: *mut mode_tree_data = (*data.as_ptr()).data;

        if s.is_null() || *s == b'\0' || (*data.as_ptr()).dead != 0 {
            return prompt_result::PROMPT_CLOSE;
        }
        if !(*s).eq_ignore_ascii_case(&b'y') || *s.add(1) != b'\0' {
            return prompt_result::PROMPT_CLOSE;
        }

        // The reference is for the command that is queued below. It is taken first: the kill can
        // end the mode (the window of the tree) and with it the prompt that runs this function.
        (*data.as_ptr()).references += 1;
        window_tree_kill_each(data.cast(), mode_tree_get_current(mtd), c, KEYC_NONE);
        server_renumber_all();

        cmdq_append(
            c,
            cmdq_get_callback!(window_tree_command_done, data.as_ptr().cast()).as_ptr(),
        );

        prompt_result::PROMPT_CLOSE
    }
}

unsafe fn window_tree_kill_tagged_callback(
    c: *mut client,
    data: NonNull<window_tree_modedata>,
    s: *const u8,
    _key: prompt_key_result,
) -> prompt_result {
    unsafe {
        let mtd: *mut mode_tree_data = (*data.as_ptr()).data;

        if s.is_null() || *s == b'\0' || (*data.as_ptr()).dead != 0 {
            return prompt_result::PROMPT_CLOSE;
        }
        if !(*s).eq_ignore_ascii_case(&b'y') || *s.add(1) != b'\0' {
            return prompt_result::PROMPT_CLOSE;
        }

        // The reference is for the command that is queued below (see the other kill callback).
        (*data.as_ptr()).references += 1;
        mode_tree_each_tagged(mtd, Some(window_tree_kill_each), c, KEYC_NONE, 1);
        server_renumber_all();

        cmdq_append(
            c,
            cmdq_get_callback1(
                "window_tree_command_done",
                Some(window_tree_command_done),
                data.cast().as_ptr(),
            )
            .as_ptr(),
        );

        prompt_result::PROMPT_CLOSE
    }
}

unsafe fn window_tree_mouse(
    data: *mut window_tree_modedata,
    key: key_code,
    mut x: u32,
    item: NonNull<window_tree_itemdata>,
) -> key_code {
    unsafe {
        let mut s = None;
        let mut wl = None;
        let mut wp = None;

        if key != KEYC_MOUSEDOWN1_PANE {
            return KEYC_NONE;
        }

        if (*data).left != -1 && x <= (*data).left as u32 {
            return '<' as key_code;
        }
        if (*data).right != -1 && x >= (*data).right as u32 {
            return '>' as key_code;
        }

        if (*data).left != -1 {
            x -= (*data).left as u32;
        } else {
            x = x.saturating_sub(1);
        }
        if x == 0 || (*data).end == 0 {
            x = 0;
        } else {
            x /= (*data).each;
            if (*data).start + x >= (*data).end {
                x = (*data).end - 1;
            }
        }

        window_tree_pull_item(item, &raw mut s, &raw mut wl, &raw mut wp);
        if (*item.as_ptr()).type_ == window_tree_type::WINDOW_TREE_SESSION {
            let Some(s) = s else {
                return KEYC_NONE;
            };
            mode_tree_expand_current((*data).data);

            for (loop_, wl_) in session_winlinks(s.as_ptr()).enumerate() {
                wl = Some(wl_);
                if loop_ as u32 == (*data).start + x {
                    break;
                }
            }
            if let Some(wl) = wl {
                mode_tree_set_current((*data).data, wl.addr().get() as u64);
            }
            return '\r' as key_code;
        }
        if (*item.as_ptr()).type_ == window_tree_type::WINDOW_TREE_WINDOW {
            let Some(wl) = wl else {
                return KEYC_NONE;
            };
            mode_tree_expand_current((*data).data);
            for (loop_, wp_) in
                tailq_foreach::<_, discr_entry>(&raw mut (*(*wl.as_ptr()).window).panes).enumerate()
            {
                wp = Some(wp_);
                if loop_ as u32 == (*data).start + x {
                    break;
                }
            }
            if let Some(wp) = wp {
                mode_tree_set_current((*data).data, wp.addr().get() as u64);
            }
            return '\r' as key_code;
        }
        KEYC_NONE
    }
}

unsafe fn window_tree_key(
    wme: NonNull<window_mode_entry>,
    c: *mut client,
    _: *mut session,
    _: *mut winlink,
    mut key: key_code,
    m: *mut mouse_event,
) {
    unsafe {
        let wp = (*wme.as_ptr()).wp;
        let data = (*wme.as_ptr()).data as *mut window_tree_modedata;

        let mut prompt: *mut u8 = null_mut();

        let mut fs: cmd_find_state = zeroed();
        let fsp = &raw mut (*data).fs;

        let tagged: u32;
        let mut x: u32 = 0;
        let mut y: u32 = 0;
        let mut idx: u32 = 0;

        let mut ns = None;
        let mut nwl = None;
        let mut nwp = None;

        let mut item: NonNull<window_tree_itemdata> = mode_tree_get_current((*data).data).cast();

        // A prompt callback in mode_tree_key can end this mode (a kill of the own window): hold
        // a reference, and leave when the mode is gone.
        (*data).references += 1;
        let mut finished = mode_tree_key((*data).data, c, &raw mut key, m, &raw mut x, &raw mut y);
        let dead = (*data).dead != 0;
        window_tree_destroy(NonNull::new_unchecked(data));
        if dead {
            return;
        }

        'again: loop {
            let new_item: NonNull<window_tree_itemdata> =
                mode_tree_get_current((*data).data).cast();
            if item != new_item {
                item = new_item;
                (*data).offset = 0;
            }
            if KEYC_IS_MOUSE(key) && !m.is_null() {
                key = window_tree_mouse(data, key, x, item);
                continue 'again;
            }

            match u8::try_from(key).ok() {
                Some(b'<') => (*data).offset -= 1,
                Some(b'>') => (*data).offset += 1,
                Some(b'H') => {
                    mode_tree_expand((*data).data, (*fsp).s as u64);
                    mode_tree_expand((*data).data, (*fsp).wl as u64);
                    if !mode_tree_set_current((*data).data, (*wme.as_ptr()).wp as u64) {
                        mode_tree_set_current((*data).data, (*fsp).wl as u64);
                    }
                }
                Some(b'm') => {
                    window_tree_pull_item(item, &raw mut ns, &raw mut nwl, &raw mut nwp);
                    server_set_marked(transmute_ptr(ns), transmute_ptr(nwl), transmute_ptr(nwp));
                    mode_tree_build((*data).data);
                }
                Some(b'M') => {
                    server_clear_marked();
                    mode_tree_build((*data).data);
                }
                Some(b'i') => {
                    (*data).preview_is_info = !(*data).preview_is_info;
                    mode_tree_view_name(
                        (*data).data,
                        if (*data).preview_is_info {
                            "info"
                        } else {
                            "preview"
                        },
                    );
                }
                Some(b'x') => {
                    window_tree_pull_item(item, &raw mut ns, &raw mut nwl, &raw mut nwp);
                    // TODO there were breaks here which would have broken out
                    match (*item.as_ptr()).type_ {
                        window_tree_type::WINDOW_TREE_NONE => (),
                        window_tree_type::WINDOW_TREE_SESSION => {
                            if let Some(ns) = ns {
                                prompt = format_nul!("Kill session {}? ", (*ns.as_ptr()).name);
                            }
                        }
                        window_tree_type::WINDOW_TREE_WINDOW => {
                            if let Some(nwl) = nwl {
                                prompt = format_nul!("Kill window {}? ", (*nwl.as_ptr()).idx);
                            }
                        }
                        window_tree_type::WINDOW_TREE_PANE => {
                            if nwp.is_some_and(|nwp| {
                                window_pane_index(nwp.as_ptr(), &raw mut idx) == 0
                            }) {
                                prompt = format_nul!("Kill pane {}? ", idx);
                            }
                        }
                    }
                    if prompt.is_null() {
                        break;
                    }
                    (*data).references += 1;
                    mode_tree_set_prompt(
                        (*data).data,
                        c,
                        prompt,
                        c!(""),
                        prompt_type::PROMPT_TYPE_COMMAND,
                        prompt_flags::PROMPT_SINGLE
                            | prompt_flags::PROMPT_NOFORMAT
                            | (*data).prompt_flags,
                        window_tree_kill_current_callback,
                        Some(window_tree_command_free),
                        data,
                    );
                    free_(prompt);
                }
                Some(b'X') => {
                    tagged = mode_tree_count_tagged((*data).data);
                    if tagged == 0 {
                        break;
                    }
                    prompt = format_nul!("Kill {} tagged? ", tagged);
                    (*data).references += 1;
                    mode_tree_set_prompt(
                        (*data).data,
                        c,
                        prompt,
                        c!(""),
                        prompt_type::PROMPT_TYPE_COMMAND,
                        prompt_flags::PROMPT_SINGLE
                            | prompt_flags::PROMPT_NOFORMAT
                            | (*data).prompt_flags,
                        window_tree_kill_tagged_callback,
                        Some(window_tree_command_free),
                        data,
                    );
                    free_(prompt);
                }
                Some(b':') => {
                    tagged = mode_tree_count_tagged((*data).data);
                    prompt = if tagged != 0 {
                        format_nul!("({} tagged) ", tagged)
                    } else {
                        format_nul!("(current) ")
                    };
                    (*data).references += 1;
                    mode_tree_set_prompt(
                        (*data).data,
                        c,
                        prompt,
                        c!(""),
                        prompt_type::PROMPT_TYPE_COMMAND,
                        prompt_flags::PROMPT_NOFORMAT,
                        window_tree_command_callback,
                        Some(window_tree_command_free),
                        data,
                    );
                    free_(prompt);
                }
                Some(b'\r') => {
                    if let Some(name) = window_tree_get_target(item, &raw mut fs) {
                        mode_tree_run_command(c, null_mut(), (*data).command, Some(&name));
                    }
                    finished = 1;
                }
                _ => (),
            }

            if finished != 0 {
                window_pane_reset_mode(wp);
            } else {
                mode_tree_draw(&mut *(*data).data);
                (*wp).flags |= window_pane_flags::PANE_REDRAW;
            }
            break 'again;
        }
    }
}
