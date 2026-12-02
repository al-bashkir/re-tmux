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

const WINDOW_BUFFER_DEFAULT_COMMAND: &str = "paste-buffer -p -b '%%'";
const WINDOW_BUFFER_DEFAULT_FORMAT: &str = "#{t/p:buffer_created}: #{buffer_sample}";

const WINDOW_BUFFER_DEFAULT_KEY_FORMAT: &str = concat!(
    "#{?#{e|<:#{line},10},", //
    "#{line}",
    ",#{e|<:#{line},36},",
    "M-#{a:#{e|+:97,#{e|-:#{line},10}}}",
    "}"
);

static WINDOW_BUFFER_MENU_ITEMS: [menu_item; 11] = [
    menu_item::new("Paste", 'p' as u64, null_mut()),
    menu_item::new("Paste Tagged", 'P' as u64, null_mut()),
    menu_item::new("", KEYC_NONE, null_mut()),
    menu_item::new("Tag", 't' as u64, null_mut()),
    menu_item::new("Tag All", '\x14' as u64, null_mut()),
    menu_item::new("Tag None", 'T' as u64, null_mut()),
    menu_item::new("", KEYC_NONE, null_mut()),
    menu_item::new("Delete", 'd' as u64, null_mut()),
    menu_item::new("Delete Tagged", 'D' as u64, null_mut()),
    menu_item::new("", KEYC_NONE, null_mut()),
    menu_item::new("Cancel", 'q' as u64, null_mut()),
];

pub static WINDOW_BUFFER_MODE: window_mode = window_mode {
    name: "buffer-mode",
    default_format: Some(WINDOW_BUFFER_DEFAULT_FORMAT),

    init: window_buffer_init,
    free: window_buffer_free,
    resize: window_buffer_resize,
    update: Some(window_buffer_update),
    style_changed: None,
    key: Some(window_buffer_key),
    key_table: None,
    command: None,
    formats: None,
    get_screen: None,
};

static WINDOW_BUFFER_ORDER_SEQ: [sort_order; 3] = [SORT_CREATION, SORT_NAME, SORT_SIZE];

struct window_buffer_itemdata {
    name: String,
    order: u32,
    size: usize,
}

struct window_buffer_modedata {
    wp: *mut window_pane,
    fs: cmd_find_state,

    data: *mut mode_tree_data,
    /// The editor that is open for a buffer, with the data for its callback.
    editor: *mut spawn_editor_state,
    edit: *mut window_buffer_editdata,
    command: *mut u8,
    format: *mut u8,
    key_format: *mut u8,

    item_list: *mut *mut window_buffer_itemdata,
    item_size: u32,
}

pub struct window_buffer_editdata {
    pub wp_id: u32,
    pub name: String,
    pub pb: *mut paste_buffer,
    pub editor: *mut spawn_editor_state,
}

unsafe fn window_buffer_add_item(data: *mut window_buffer_modedata) -> *mut window_buffer_itemdata {
    unsafe {
        (*data).item_list =
            xreallocarray_((*data).item_list, (*data).item_size as usize + 1).as_ptr();
        let item = xcalloc1::<window_buffer_itemdata>();
        *(*data).item_list.add((*data).item_size as usize) = item;
        (*data).item_size += 1;
        item
    }
}

unsafe fn window_buffer_free_item(item: *mut window_buffer_itemdata) {
    unsafe {
        (*item).name = String::new();
        free_(item);
    }
}

pub unsafe fn window_buffer_build(
    modedata: NonNull<c_void>,
    sort_crit: *mut sort_criteria,
    _tag: *mut u64,
    filter: *const u8,
) {
    unsafe {
        let data: NonNull<window_buffer_modedata> = modedata.cast();
        let mut item: *mut window_buffer_itemdata;
        let data = data.as_ptr();
        // char *text, *cp;
        // struct format_tree *ft;
        let mut s = None;
        let mut wl = None;
        let mut wp = None;

        for i in 0..(*data).item_size {
            window_buffer_free_item(*(*data).item_list.add(i as usize));
        }
        free_((*data).item_list);
        (*data).item_list = null_mut();
        (*data).item_size = 0;

        for pb in sort_get_buffers(&*sort_crit) {
            let Some(pb_non_null) = NonNull::new(pb) else {
                continue;
            };
            let item = window_buffer_add_item(data);
            (*item).name = (paste_buffer_name(pb_non_null)).to_string();
            paste_buffer_data(pb, &raw mut (*item).size); // I'm sure if we follow alias rules on item.size here, so keep using older function
            (*item).order = paste_buffer_order(pb_non_null);
        }

        if cmd_find_valid_state(&raw mut (*data).fs) {
            s = NonNull::new((*data).fs.s);
            wl = NonNull::new((*data).fs.wl);
            wp = NonNull::new((*data).fs.wp);
        }

        for i in 0..(*data).item_size {
            item = *(*data).item_list.add(i as usize);

            let pb = paste_get_name(Some(&(*item).name));
            if pb.is_null() {
                continue;
            }
            let ft = format_create(null_mut(), null_mut(), FORMAT_NONE, format_flags::empty());
            format_defaults(ft, null_mut(), s, wl, wp);
            format_defaults_paste_buffer(ft, pb);

            if !filter.is_null() {
                let cp = format_expand(ft, filter);
                if !format_true(cp) {
                    free_(cp);
                    format_free(ft);
                    continue;
                }
                free_(cp);
            }

            let text = format_expand(ft, (*data).format);
            mode_tree_add(
                (*data).data.cast(),
                null_mut(),
                item.cast(),
                (*item).order as u64,
                &(*item).name,
                text,
                None,
            );
            free_(text);

            format_free(ft);
        }
    }
}

pub unsafe fn window_buffer_draw(
    _modedata: *mut c_void,
    itemdata: Option<NonNull<c_void>>,
    ctx: *mut screen_write_ctx,
    sx: u32,
    sy: u32,
) {
    unsafe {
        let item: Option<NonNull<window_buffer_itemdata>> = itemdata.map(NonNull::cast);
        let cx = (*(*ctx).s).cx;
        let cy = (*(*ctx).s).cy;

        let Some(pb) = NonNull::new(paste_get_name(Some(&(*item.unwrap().as_ptr()).name))) else {
            return;
        };

        let mut psize: usize = 0;
        let mut buf: *mut u8 = null_mut();
        let mut end = paste_buffer_data_(pb, &mut psize);
        let pdata = end;
        for i in 0..sy {
            let start = end;
            while end != pdata.add(psize) && *end != b'\n' {
                end = end.add(1);
            }
            buf = xreallocarray(buf.cast(), 4, end.offset_from(start) as usize + 1)
                .as_ptr()
                .cast();
            utf8_strvis(
                buf,
                start,
                end.offset_from(start) as usize,
                vis_flags::VIS_OCTAL | vis_flags::VIS_CSTYLE | vis_flags::VIS_TAB,
            );
            if *buf != b'\0' {
                screen_write_cursormove(ctx, cx as i32, (cy + i) as i32, 0);
                screen_write_nputs!(
                    ctx,
                    sx as isize,
                    &raw const GRID_DEFAULT_CELL,
                    "{}",
                    _s(buf),
                );
            }

            if end == pdata.add(psize) {
                break;
            }
            end = end.add(1);
        }
        free_(buf);
    }
}

pub unsafe fn window_buffer_search(
    _modedata: *mut c_void,
    itemdata: NonNull<c_void>,
    ss: *const u8,
    icase: bool,
) -> bool {
    unsafe {
        let item: NonNull<window_buffer_itemdata> = itemdata.cast();
        let Some(pb) = NonNull::new(paste_get_name(Some(&(*item.as_ptr()).name))) else {
            return false;
        };
        let s = CStr::from_ptr(ss.cast()).to_bytes();
        if mode_tree_find((*item.as_ptr()).name.as_bytes(), s, icase) {
            return true;
        }
        let mut bufsize = 0;
        let bufdata = paste_buffer_data_(pb, &mut bufsize);
        // SAFETY: the paste buffer owns bufsize bytes at bufdata.
        let buf = std::slice::from_raw_parts(bufdata, bufsize);

        // Like the C code, an empty search or data shorter than the search never matches.
        !s.is_empty() && mode_tree_find(buf, s, icase)
    }
}

pub unsafe fn window_buffer_menu(modedata: NonNull<c_void>, c: *mut client, key: key_code) {
    unsafe {
        let data: NonNull<window_buffer_modedata> = modedata.cast();
        let wp: *mut window_pane = (*data.as_ptr()).wp;

        if let Some(wme) = NonNull::new(tailq_first(&raw mut (*wp).modes))
            && (*wme.as_ptr()).data == modedata.as_ptr()
        {
            window_buffer_key(wme, c, null_mut(), null_mut(), key, null_mut());
        }
    }
}

pub unsafe fn window_buffer_get_key(
    modedata: NonNull<c_void>,
    itemdata: NonNull<c_void>,
    line: u32,
) -> key_code {
    unsafe {
        let data: NonNull<window_buffer_modedata> = modedata.cast();
        let item: NonNull<window_buffer_itemdata> = itemdata.cast();
        let mut s = None;
        let mut wl = None;
        let mut wp = None;

        if cmd_find_valid_state(&raw mut (*data.as_ptr()).fs) {
            s = NonNull::new((*data.as_ptr()).fs.s);
            wl = NonNull::new((*data.as_ptr()).fs.wl);
            wp = NonNull::new((*data.as_ptr()).fs.wp);
        }
        let Some(pb) = NonNull::new(paste_get_name(Some(&(*item.as_ptr()).name))) else {
            return KEYC_NONE;
        };

        let ft = format_create(null_mut(), null_mut(), FORMAT_NONE, format_flags::empty());
        format_defaults(ft, null_mut(), None, None, None);
        format_defaults(ft, null_mut(), s, wl, wp);
        format_defaults_paste_buffer(ft, pb.as_ptr());
        format_add!(ft, "line", "{line}");

        let expanded = format_expand(ft, (*data.as_ptr()).key_format);
        let key = key_string_lookup_string(expanded);
        free_(expanded);
        format_free(ft);
        key
    }
}

const WINDOW_BUFFER_HELP_LINES: [&str; 7] = [
    "#[fg=themelightgrey]      Enter #[#{E:tree-mode-border-style},acs]x#[default] Paste selected %1",
    "#[fg=themelightgrey]          p #[#{E:tree-mode-border-style},acs]x#[default] Paste selected %1",
    "#[fg=themelightgrey]          P #[#{E:tree-mode-border-style},acs]x#[default] Paste tagged %1s",
    "#[fg=themelightgrey]          d #[#{E:tree-mode-border-style},acs]x#[default] Delete selected %1",
    "#[fg=themelightgrey]          D #[#{E:tree-mode-border-style},acs]x#[default] Delete tagged %1s",
    "#[fg=themelightgrey]          e #[#{E:tree-mode-border-style},acs]x#[default] Open %1 in editor",
    "#[fg=themelightgrey]          f #[#{E:tree-mode-border-style},acs]x#[default] Enter a filter",
];

fn window_buffer_help() -> (u32, &'static str, &'static [&'static str]) {
    (0, "buffer", &WINDOW_BUFFER_HELP_LINES)
}

fn window_buffer_sort(sort_crit: &mut sort_criteria) {
    sort_use_order_seq(sort_crit, &WINDOW_BUFFER_ORDER_SEQ);
}

pub unsafe fn window_buffer_init(
    wme: NonNull<window_mode_entry>,
    fs: *mut cmd_find_state,
    args: *mut args,
) -> *mut screen {
    unsafe {
        let mut s = null_mut();
        let wp = (*wme.as_ptr()).wp;
        let data = xcalloc1::<window_buffer_modedata>();
        (*wme.as_ptr()).data = data as *mut window_buffer_modedata as *mut c_void;
        data.wp = wp;
        cmd_find_copy_state(&raw mut data.fs, fs);

        if args.is_null() || !args_has(args, 'F') {
            data.format = xstrdup__(WINDOW_BUFFER_DEFAULT_FORMAT);
        } else {
            data.format = xstrdup(args_get_(args, 'F')).as_ptr();
        }
        if args.is_null() || !args_has(args, 'K') {
            data.key_format = xstrdup__(WINDOW_BUFFER_DEFAULT_KEY_FORMAT);
        } else {
            data.key_format = xstrdup(args_get_(args, 'K')).as_ptr();
        }
        if args.is_null() || args_count(args) == 0 {
            data.command = xstrdup__(WINDOW_BUFFER_DEFAULT_COMMAND);
        } else {
            data.command = xstrdup(args_string(args, 0)).as_ptr();
        }

        data.data = mode_tree_start(
            wp,
            args,
            Some(window_buffer_build),
            Some(window_buffer_draw),
            Some(window_buffer_search),
            Some(window_buffer_menu),
            None,
            Some(window_buffer_get_key),
            None,
            Some(window_buffer_sort),
            Some(window_buffer_help),
            data as *mut window_buffer_modedata as *mut c_void,
            WINDOW_BUFFER_MENU_ITEMS.as_slice(),
            &raw mut s,
        );
        mode_tree_zoom(data.data, args);

        mode_tree_build(data.data);
        mode_tree_draw(&mut *data.data);

        s
    }
}

pub unsafe fn window_buffer_free(wme: NonNull<window_mode_entry>) {
    unsafe {
        let data = (*wme.as_ptr()).data as *mut window_buffer_modedata;

        if data.is_null() {
            return;
        }

        // The editor goes on in its pane, but nobody wants the text any more.
        if !(*data).editor.is_null() {
            spawn_cancel_editor((*data).editor);
            window_buffer_finish_edit((*data).edit);
        }

        mode_tree_free((*data).data);

        for i in 0..(*data).item_size {
            window_buffer_free_item(*(*data).item_list.add(i as usize));
        }
        free_((*data).item_list);

        free_((*data).format);
        free_((*data).key_format);
        free_((*data).command);

        free_(data);
    }
}

pub unsafe fn window_buffer_resize(wme: NonNull<window_mode_entry>, sx: u32, sy: u32) {
    unsafe {
        let data = (*wme.as_ptr()).data as *mut window_buffer_modedata;
        mode_tree_resize((*data).data, sx, sy);
    }
}

pub unsafe fn window_buffer_update(wme: NonNull<window_mode_entry>) {
    unsafe {
        let data = (*wme.as_ptr()).data as *mut window_buffer_modedata;

        mode_tree_build((*data).data);
        mode_tree_draw(&mut *(*data).data);
        window_buffer_draw_waiting(data);
        (*(*data).wp).flags |= window_pane_flags::PANE_REDRAW;
    }
}

pub unsafe fn window_buffer_do_delete(
    modedata: NonNull<c_void>,
    itemdata: NonNull<c_void>,
    _c: *mut client,
    _key: key_code,
) {
    unsafe {
        let data: NonNull<window_buffer_modedata> = modedata.cast();
        let item: NonNull<window_buffer_itemdata> = itemdata.cast();

        if item == mode_tree_get_current((*data.as_ptr()).data).cast()
            && !mode_tree_down((*data.as_ptr()).data, 0)
        {
            // If we were unable to select the item further down we are at
            // the end of the list. Move one element up instead, to make
            // sure that we preserve a valid selection or we risk having
            // the tree build logic reset it to the first item.
            mode_tree_up((*data.as_ptr()).data, 0);
        }

        if let Some(pb) = NonNull::new(paste_get_name(Some(&(*item.as_ptr()).name))) {
            paste_free(pb);
        }
    }
}

pub unsafe fn window_buffer_do_paste(
    modedata: NonNull<c_void>,
    itemdata: NonNull<c_void>,
    c: *mut client,
    _key: key_code,
) {
    unsafe {
        let data: NonNull<window_buffer_modedata> = modedata.cast();
        let item: NonNull<window_buffer_itemdata> = itemdata.cast();

        if !paste_get_name(Some(&(*item.as_ptr()).name)).is_null() {
            mode_tree_run_command(
                c,
                null_mut(),
                (*data.as_ptr()).command,
                Some(&(*item.as_ptr()).name),
            );
        }
    }
}

pub unsafe fn window_buffer_finish_edit(ed: *mut window_buffer_editdata) {
    unsafe {
        drop(Box::from_raw(ed));
    }
}

/// While an editor is open, say so in the middle of the screen of the mode.
unsafe fn window_buffer_draw_waiting(data: *mut window_buffer_modedata) {
    unsafe {
        if (*data).editor.is_null() {
            return;
        }
        let s = (*(*data).wp).screen;
        let sx = screen_size_x(s);
        let sy = screen_size_y(s);
        if sx == 0 || sy == 0 {
            return;
        }

        let pid = spawn_get_editor_pid((*data).editor);
        let text = if pid == -1 {
            "WAITING FOR EDITOR".to_string()
        } else {
            format!("WAITING FOR EDITOR (PID {pid})")
        };

        let textlen = text.len() as u32;
        let box_w = textlen + 4;
        let box_h = 3;
        if sx < box_w || sy < box_h {
            return;
        }
        let x = (sx - box_w) / 2;
        let y = (sy - box_h) / 2;
        let text_x = x + (box_w - textlen) / 2;

        let mut gc: grid_cell = zeroed();
        memcpy__(&raw mut gc, &raw const GRID_DEFAULT_CELL);
        let mut ctx: screen_write_ctx = zeroed();
        screen_write_start(&raw mut ctx, s);
        screen_write_cursormove(&raw mut ctx, x as i32, y as i32, 0);
        screen_write_box(
            &raw mut ctx,
            box_w,
            box_h,
            box_lines::BOX_LINES_DEFAULT,
            &gc,
            None,
        );
        screen_write_cursormove(&raw mut ctx, text_x as i32, y as i32 + 1, 0);
        screen_write_nputs!(&raw mut ctx, (box_w - 2) as isize, &raw mut gc, "{}", text);
        screen_write_stop(&raw mut ctx);
    }
}

pub unsafe fn window_buffer_edit_close_cb(buf: *mut u8, mut len: usize, arg: *mut c_void) {
    unsafe {
        let ed = arg as *mut window_buffer_editdata;

        // The mode does not wait for this editor any more.
        let wp = window_pane_find_by_id((*ed).wp_id);
        if !wp.is_null() {
            let wme = tailq_first(&raw mut (*wp).modes);
            if !wme.is_null() && (*wme).mode == &raw const WINDOW_BUFFER_MODE {
                let data = (*wme).data as *mut window_buffer_modedata;
                if (*data).editor == (*ed).editor {
                    (*data).editor = null_mut();
                    (*data).edit = null_mut();
                }
            }
        }

        if buf.is_null() || len == 0 {
            window_buffer_finish_edit(ed);
            return;
        }

        let pb = paste_get_name(Some(&(*ed).name));
        if pb.is_null() || pb != (*ed).pb {
            window_buffer_finish_edit(ed);
            return;
        }
        let pb = NonNull::new(pb).expect("just checked");

        let mut oldlen = 0;
        let oldbuf = paste_buffer_data_(pb, &mut oldlen);
        if oldlen != 0 && *oldbuf.add(oldlen - 1) != b'\n' && *buf.add(len - 1) == b'\n' {
            len -= 1;
        }
        if len != 0 {
            paste_replace(pb, buf, len);
        }

        let wp = window_pane_find_by_id((*ed).wp_id);
        if !wp.is_null() {
            let wme = tailq_first(&raw mut (*wp).modes);
            if !wme.is_null() && (*wme).mode == &raw const WINDOW_BUFFER_MODE {
                let data = (*wme).data as *mut window_buffer_modedata;
                mode_tree_build((*data).data);
                mode_tree_draw(&mut *(*data).data);
                window_buffer_draw_waiting(data);
            }
            (*wp).flags |= window_pane_flags::PANE_REDRAW;
        }
        window_buffer_finish_edit(ed);
    }
}

unsafe fn window_buffer_start_edit(
    data: *mut window_buffer_modedata,
    item: *mut window_buffer_itemdata,
    c: *mut client,
) {
    unsafe {
        if !(*data).editor.is_null() {
            return;
        }
        let Some(pb) = NonNull::new(paste_get_name(Some(&(*item).name))) else {
            return;
        };
        let mut len = 0;
        let buf = paste_buffer_data_(pb, &mut len);

        let ed = Box::leak(Box::new(window_buffer_editdata {
            wp_id: (*(*data).wp).id,
            name: paste_buffer_name(pb).to_string(),
            pb: pb.as_ptr(),
            editor: null_mut(),
        })) as *mut window_buffer_editdata;

        let buf = std::slice::from_raw_parts(buf, len);
        (*ed).editor = spawn_editor(c, buf, Some(window_buffer_edit_close_cb), ed.cast());
        if (*ed).editor.is_null() {
            window_buffer_finish_edit(ed);
        } else {
            (*data).editor = (*ed).editor;
            (*data).edit = ed;
        }
    }
}

pub unsafe fn window_buffer_key(
    wme: NonNull<window_mode_entry>,
    c: *mut client,
    _s: *mut session,
    _wl: *mut winlink,
    mut key: key_code,
    m: *mut mouse_event,
) {
    unsafe {
        let wp = (*wme.as_ptr()).wp;
        let data = (*wme.as_ptr()).data as *mut window_buffer_modedata;
        let mtd: *mut mode_tree_data = (*data).data;
        let mut finished;

        'out: {
            if paste_is_empty() {
                finished = true;
                break 'out;
            }
            // While an editor is open, only the keys that end the mode are used.
            if !(*data).editor.is_null() {
                finished = key == b'q' as u64 || key == b'\x1b' as u64 || key == b'\x03' as u64;
                break 'out;
            }

            finished = mode_tree_key(mtd, c, &raw mut key, m, null_mut(), null_mut()) != 0;
            match key as u8 {
                b'e' => {
                    let item: NonNull<window_buffer_itemdata> = mode_tree_get_current(mtd).cast();
                    window_buffer_start_edit(data, item.as_ptr(), c);
                }
                b'd' => {
                    let item = mode_tree_get_current(mtd);
                    window_buffer_do_delete(NonNull::new(data.cast()).unwrap(), item, c, key);
                    mode_tree_build(mtd);
                }
                b'D' => {
                    mode_tree_each_tagged(mtd, Some(window_buffer_do_delete), c, key, 0);
                    mode_tree_build(mtd);
                }
                b'P' => {
                    mode_tree_each_tagged(mtd, Some(window_buffer_do_paste), c, key, 0);
                    finished = true;
                }
                b'p' | b'\r' => {
                    let item = mode_tree_get_current(mtd);
                    window_buffer_do_paste(NonNull::new(data.cast()).unwrap(), item, c, key);
                    finished = true;
                }
                _ => (),
            }
        }
        // out:
        if finished || paste_is_empty() {
            window_pane_reset_mode(wp);
        } else {
            mode_tree_draw(&mut *mtd);
            window_buffer_draw_waiting(data);
            (*wp).flags |= window_pane_flags::PANE_REDRAW;
        }
    }
}
