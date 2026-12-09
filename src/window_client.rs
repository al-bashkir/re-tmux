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

static WINDOW_CLIENT_DEFAULT_COMMAND: &str = "detach-client -t '%%'";
static WINDOW_CLIENT_DEFAULT_FORMAT: &str =
    "#[fg=themelightgrey]#{t/p:client_activity}: session #[default]#{session_name}";
static WINDOW_CLIENT_DEFAULT_KEY_FORMAT: &str =
    "#{?#{e|<:#{line},10},#{line},#{e|<:#{line},36},M-#{a:#{e|+:97,#{e|-:#{line},10}}}}";

/// One terminal feature in the info view: green if the client has it, grey if not.
macro_rules! window_client_feature {
    ($f:literal) => {
        concat!(
            "#{?#{I/f:",
            $f,
            "},#[fg=themegreen],#[fg=themelightgrey]}#{p/15:#{l:",
            $f,
            "}}#[default]"
        )
    };
}

/// The lines of the info view.
static WINDOW_CLIENT_INFO_LINES: &[&str] = &[
    "#[fg=themelightgrey]Client Name   #[#{E:tree-mode-border-style},acs]x#[default] #{client_name} #[fg=themelightgrey]#[fg=themelightgrey](PID #{client_pid})#[default]",
    "#[fg=themelightgrey]Session       #[#{E:tree-mode-border-style},acs]x#[default] #{session_name}",
    "#[fg=themelightgrey]Attach Time   #[#{E:tree-mode-border-style},acs]x#[default] #{t:client_created} #[fg=themelightgrey](#{t/r:client_created})#[default]",
    "#[fg=themelightgrey]Activity Time #[#{E:tree-mode-border-style},acs]x#[default] #{t:client_activity} #[fg=themelightgrey](#{t/r:client_activity})#[default]",
    "#[fg=themelightgrey]Terminal Type #[#{E:tree-mode-border-style},acs]x#[default] #{?client_termtype,#{client_termtype},Unknown}",
    "#[fg=themelightgrey]TERM          #[#{E:tree-mode-border-style},acs]x#[default] #{client_termname}",
    "#[fg=themelightgrey]Size          #[#{E:tree-mode-border-style},acs]x#[default] #{client_width}x#{client_height} #[fg=themelightgrey](cell #{client_cell_width}x#{client_cell_height})#[default]",
    "#[fg=themelightgrey]Bytes Written #[#{E:tree-mode-border-style},acs]x#[default] #{client_written} #[fg=themelightgrey](#{client_discarded} discarded)#[default]",
    concat!(
        "#[fg=themelightgrey]Features      #[#{E:tree-mode-border-style},acs]x#[default] ",
        window_client_feature!("256"),
        " ",
        window_client_feature!("RGB"),
        " ",
        window_client_feature!("bpaste"),
        " ",
        window_client_feature!("ccolour")
    ),
    concat!(
        "              #[#{E:tree-mode-border-style},acs]x#[default] ",
        window_client_feature!("clipboard"),
        " ",
        window_client_feature!("cstyle"),
        " ",
        window_client_feature!("extkeys"),
        " ",
        window_client_feature!("focus")
    ),
    concat!(
        "              #[#{E:tree-mode-border-style},acs]x#[default] ",
        window_client_feature!("hyperlinks"),
        " ",
        window_client_feature!("ignorefkeys"),
        " ",
        window_client_feature!("margins"),
        " ",
        window_client_feature!("mouse")
    ),
    concat!(
        "              #[#{E:tree-mode-border-style},acs]x#[default] ",
        window_client_feature!("osc7"),
        " ",
        window_client_feature!("overline"),
        " ",
        window_client_feature!("progressbar"),
        " ",
        window_client_feature!("rectfill")
    ),
    concat!(
        "              #[#{E:tree-mode-border-style},acs]x#[default] ",
        window_client_feature!("sixel"),
        " ",
        window_client_feature!("strikethrough"),
        " ",
        window_client_feature!("sync"),
        " ",
        window_client_feature!("title")
    ),
    concat!(
        "              #[#{E:tree-mode-border-style},acs]x#[default] ",
        window_client_feature!("usstyle"),
        " ",
        window_client_feature!("utf8")
    ),
    "#[#{E:tree-mode-border-style},acs]qqqqqqqqqqqqqqn#{R:q,#{window_width}}#[default]",
    "#[fg=themelightgrey]prefix        #[#{E:tree-mode-border-style},acs]x#[default] #{prefix}",
    "#[fg=themelightgrey]mouse         #[#{E:tree-mode-border-style},acs]x#[default] #{?mouse,#{?#{I/c:kmous},,#[fg=themered]}on,#[fg=themelightgrey]off} #{?#{I/c:kmous},,#[align=right]unavailable: [kmous] missing}",
    "#[fg=themelightgrey]set-clipboard #[#{E:tree-mode-border-style},acs]x#[default] #{?#{!=:#{set-clipboard},off},#{?#{I/c:Ms},,#[fg=themered]}#{set-clipboard},#[fg=themelightgrey]off} #{?#{I/c:Ms},,#[align=right]unavailable: [Ms] #{?clipboard_invalid,invalid,missing}}",
    "#[fg=themelightgrey]get-clipboard #[#{E:tree-mode-border-style},acs]x#[default] #{?#{!=:#{get-clipboard},off},#{?#{I/c:Ms},,#[fg=themered]}#{get-clipboard},#[fg=themelightgrey]off} #{?#{I/c:Ms},,#[align=right]unavailable: [Ms] #{?clipboard_invalid,invalid,missing}}",
    "#[fg=themelightgrey]focus-events  #[#{E:tree-mode-border-style},acs]x#[default] #{?focus-events,#{?#{I/f:focus},,#[fg=themered]}on,#[fg=themelightgrey]off} #{?#{I/f:focus},,#[align=right]unavailable: [Enfcs] or [Dcfcs] missing}",
    "#[fg=themelightgrey]extended-keys #[#{E:tree-mode-border-style},acs]x#[default] #{?#{!=:#{extended-keys},off},#{?#{I/f:extkeys},,#[fg=themered]}#{extended-keys},#[fg=themelightgrey]off} #{?#{I/f:extkeys},,#[align=right]unavailable: [Eneks] or [Dseks] missing}",
    "#[fg=themelightgrey]set-titles    #[#{E:tree-mode-border-style},acs]x#[default] #{?set-titles,on,#[fg=themelightgrey]off}",
    "#[fg=themelightgrey]escape-time   #[#{E:tree-mode-border-style},acs]x#[default] #{escape-time} ms",
];

static WINDOW_CLIENT_MENU_ITEMS: [menu_item; 8] = [
    menu_item::new("Detach", b'd' as _, null()),
    menu_item::new("Detach Tagged", b'D' as _, null()),
    menu_item::new("", KEYC_NONE, null()),
    menu_item::new("Tag", b't' as _, null()),
    menu_item::new("Tag All", b'\x14' as _, null()),
    menu_item::new("Tag None", b'T' as _, null()),
    menu_item::new("", KEYC_NONE, null()),
    menu_item::new("Cancel", b'q' as _, null()),
];

pub static WINDOW_CLIENT_MODE: window_mode = window_mode {
    name: "client-mode",
    flags: 0,
    default_format: Some(WINDOW_CLIENT_DEFAULT_FORMAT),

    ops: ModeOps::Raw(RawModeOps {
        init: window_client_init,
        free: window_client_free,
        resize: window_client_resize,
        update: Some(window_client_update),
        style_changed: None,
        key: Some(window_client_key),
        key_table: None,
        command: None,
        formats: None,
        get_screen: None,
    }),
};

static WINDOW_CLIENT_ORDER_SEQ: [sort_order; 4] =
    [SORT_NAME, SORT_SIZE, SORT_CREATION, SORT_ACTIVITY];

/// The number of clients that are attached to a session and can show a mode (the clients that
/// `choose-client` lists).
pub fn window_client_how_many() -> u32 {
    all_client_ids()
        .filter(|&c| {
            with_state(|st| {
                st.clients.with(c, |c| {
                    !c.session.is_null() && !c.flags.intersects(CLIENT_UNATTACHEDFLAGS)
                })
            }) == Some(true)
        })
        .count() as u32
}

#[repr(C)]
pub struct window_client_itemdata {
    c: *mut client,
    // A copy: the client frees its own name when it is lost, while the item holds a reference.
    ttyname: *mut u8,
}

#[repr(C)]
pub struct window_client_modedata {
    wp: *mut window_pane,

    data: *mut mode_tree_data,
    format: *mut u8,
    key_format: *mut u8,
    command: *mut u8,
    hide_preview_this_pane: bool,
    preview_is_info: bool,

    item_list: Vec<*mut window_client_itemdata>,
}

pub unsafe fn window_client_add_item(
    data: *mut window_client_modedata,
) -> *mut window_client_itemdata {
    unsafe {
        (*data)
            .item_list
            .push(xcalloc1::<window_client_itemdata>() as *mut window_client_itemdata);

        (*data).item_list.last().copied().unwrap()
    }
}

pub unsafe fn window_client_free_item(item: *mut window_client_itemdata) {
    unsafe {
        server_client_unref((*item).c);
        free_((*item).ttyname);
        free_(item);
    }
}

pub unsafe fn window_client_build(
    modedata: NonNull<c_void>,
    sort_crit: *mut sort_criteria,
    _tag: *mut u64,
    filter: *const u8,
) {
    unsafe {
        let data: NonNull<window_client_modedata> = modedata.cast();
        let data = data.as_ptr();

        for item in (*data).item_list.drain(..) {
            window_client_free_item(item);
        }
        (*data).item_list = Vec::new();

        for c in sort_get_clients(&*sort_crit) {
            if (*c).session.is_null() || (*c).flags.intersects(CLIENT_UNATTACHEDFLAGS) {
                continue;
            }

            let item = window_client_add_item(data);
            (*item).c = c;
            (*item).ttyname = if (*c).ttyname.is_null() {
                xstrdup_(c"").as_ptr()
            } else {
                xstrdup((*c).ttyname).as_ptr()
            };

            (*c).references += 1;
        }

        for item in (*data).item_list.iter().copied() {
            let c = (*item).c;

            if !filter.is_null() {
                let cp = format_single(
                    null_mut(),
                    &cstr_to_str(filter),
                    c,
                    null_mut(),
                    null_mut(),
                    null_mut(),
                );
                if !format_true(cp) {
                    free_(cp);
                    continue;
                }
                free_(cp);
            }

            let text = format_single(
                null_mut(),
                &cstr_to_str((*data).format),
                c,
                null_mut(),
                null_mut(),
                null_mut(),
            );
            mode_tree_add(
                (*data).data,
                None,
                item.cast(),
                c as u64,
                &cstr_to_str((*c).name),
                text,
                None,
            );
            free_(text);
        }
    }
}

/// Draw the info view: a summary of the terminal of the client and some options that depend on it.
unsafe fn window_client_draw_info(
    itemdata: NonNull<window_client_itemdata>,
    ctx: *mut screen_write_ctx,
    sx: u32,
    sy: u32,
) {
    unsafe {
        let c = (*itemdata.as_ptr()).c;
        let s = (*ctx).s;
        let (cx, cy) = ((*s).cx, (*s).cy);

        let ft = format_create_defaults(null_mut(), c, null_mut(), null_mut(), null_mut());
        if (*(*c).tty.term)
            .flags
            .intersects(term_flags::TERM_INVALIDMS)
        {
            format_add!(ft, "clipboard_invalid", "1");
        } else {
            format_add!(ft, "clipboard_invalid", "0");
        }

        screen_write_cursormove(ctx, cx as i32, cy as i32, 0);
        for (i, line) in WINDOW_CLIENT_INFO_LINES.iter().enumerate() {
            if i as u32 == sy {
                break;
            }
            let template = CString::new(*line).unwrap();
            let expanded = format_expand(ft, template.as_ptr().cast());
            screen_write_cursormove(ctx, cx as i32, (cy + i as u32) as i32, 0);
            format_draw(
                ctx,
                &GRID_DEFAULT_CELL,
                sx,
                cstr_to_str(expanded).as_bytes(),
                null_mut(),
                0,
            );
            free_(expanded);
        }

        // Continue the line of the table to the bottom of the preview.
        let drawn = WINDOW_CLIENT_INFO_LINES.len().min(sy as usize) as u32;
        if sx > 14 && drawn < sy {
            let w = (*(*(*c).session).curw).window;
            let mut gc: grid_cell = zeroed();
            memcpy__(&raw mut gc, &raw const GRID_DEFAULT_CELL);
            style_apply(
                &raw mut gc,
                (*w).options_ptr(),
                c!("tree-mode-border-style"),
                null_mut(),
            );
            screen_write_cursormove(ctx, (cx + 14) as i32, (cy + drawn) as i32, 0);
            screen_write_vline(ctx, sy - drawn, 0, 0, &raw const gc);
        }

        format_free(ft);
    }
}

pub unsafe fn window_client_draw(
    modedata: *mut c_void,
    itemdata: Option<NonNull<c_void>>,
    ctx: *mut screen_write_ctx,
    sx: u32,
    sy: u32,
) {
    unsafe {
        let data: *mut window_client_modedata = modedata.cast();
        let item: Option<NonNull<window_client_itemdata>> = itemdata.map(NonNull::cast);
        let c = (*item.unwrap().as_ptr()).c;
        let s = (*ctx).s;

        let cx = (*s).cx;
        let cy = (*s).cy;

        if (*c).session.is_null() || (*c).flags.intersects(CLIENT_UNATTACHEDFLAGS) {
            return;
        }
        if (*data).preview_is_info {
            window_client_draw_info(item.unwrap(), ctx, sx, sy);
            return;
        }
        let w = (*(*(*c).session).curw).window;
        let mut wp = (*w).active;
        if (*data).hide_preview_this_pane && wp == (*data).wp {
            wp = window_last_pane_first(w);
        }

        let mut lines = status_line_size(c);
        if lines >= sy {
            lines = 0;
        }
        let at = if status_at_line(c) == 0 { lines } else { 0 };

        screen_write_cursormove(ctx, cx as i32, (cy + at) as i32, 0);
        if !wp.is_null() {
            screen_write_preview(ctx, &raw mut (*wp).base, sx, sy - 2 - lines);
        }

        if at != 0 {
            screen_write_cursormove(ctx, cx as i32, (cy + 2) as i32, 0);
        } else {
            screen_write_cursormove(ctx, cx as i32, (cy + sy - 1 - lines) as i32, 0);
        }
        let mut gc: grid_cell = zeroed();
        memcpy__(&raw mut gc, &raw const GRID_DEFAULT_CELL);
        style_apply(
            &raw mut gc,
            (*w).options_ptr(),
            c!("tree-mode-border-style"),
            null_mut(),
        );
        screen_write_hline(ctx, sx, 0, 0, box_lines::BOX_LINES_DEFAULT, &raw const gc);

        if at != 0 {
            screen_write_cursormove(ctx, cx as i32, cy as i32, 0);
        } else {
            screen_write_cursormove(ctx, cx as i32, (cy + sy - lines) as i32, 0);
        }
        screen_write_fast_copy(ctx, &raw mut (*c).status.screen, 0, 0, sx, lines);
    }
}

pub unsafe fn window_client_menu(modedata: NonNull<c_void>, c: *mut client, key: key_code) {
    unsafe {
        let data: NonNull<window_client_modedata> = modedata.cast();
        let wp: *mut window_pane = (*data.as_ptr()).wp;

        if let Some(wme) = NonNull::new(window_pane_mode_first(wp))
            && (*wme.as_ptr()).data == modedata.as_ptr()
        {
            window_client_key(wme, c, null_mut(), null_mut(), key, null_mut());
        }
    }
}

pub unsafe fn window_client_get_key(
    modedata: NonNull<c_void>,
    itemdata: NonNull<c_void>,
    line: u32,
) -> key_code {
    unsafe {
        let data: NonNull<window_client_modedata> = modedata.cast();
        let item: NonNull<window_client_itemdata> = itemdata.cast();

        let ft = format_create(null_mut(), null_mut(), FORMAT_NONE, format_flags::empty());
        format_defaults(ft, (*item.as_ptr()).c, None, None, None);
        format_add!(ft, "line", "{line}");

        let expanded = format_expand(ft, (*data.as_ptr()).key_format);
        let key = key_string_lookup_string(cstr_bytes(expanded).unwrap_or_default());
        free_(expanded);
        format_free(ft);
        key
    }
}

const WINDOW_CLIENT_HELP_LINES: [&str; 9] = [
    "#[fg=themelightgrey]          i #[#{E:tree-mode-border-style},acs]x#[default] Toggle info view",
    "#[fg=themelightgrey]      Enter #[#{E:tree-mode-border-style},acs]x#[default] Choose selected %1",
    "#[fg=themelightgrey]          d #[#{E:tree-mode-border-style},acs]x#[default] Detach selected %1",
    "#[fg=themelightgrey]          D #[#{E:tree-mode-border-style},acs]x#[default] Detach tagged %1s",
    "#[fg=themelightgrey]          x #[#{E:tree-mode-border-style},acs]x#[default] Detach selected %1",
    "#[fg=themelightgrey]          X #[#{E:tree-mode-border-style},acs]x#[default] Detach tagged %1s",
    "#[fg=themelightgrey]          z #[#{E:tree-mode-border-style},acs]x#[default] Suspend selected %1",
    "#[fg=themelightgrey]          Z #[#{E:tree-mode-border-style},acs]x#[default] Suspend tagged %1s",
    "#[fg=themelightgrey]          f #[#{E:tree-mode-border-style},acs]x#[default] Enter a filter",
];

fn window_client_help() -> (u32, &'static str, &'static [&'static str]) {
    (0, "client", &WINDOW_CLIENT_HELP_LINES)
}

fn window_client_sort(sort_crit: &mut sort_criteria) {
    sort_use_order_seq(sort_crit, &WINDOW_CLIENT_ORDER_SEQ);
}

pub unsafe fn window_client_init(
    wme: NonNull<window_mode_entry>,
    _item: *mut cmdq_item,
    _fs: *mut cmd_find_state,
    args: *mut args,
) -> *mut screen {
    unsafe {
        let wp: *mut window_pane = (*wme.as_ptr()).wp;
        let mut s: *mut screen = null_mut();

        let data: *mut window_client_modedata =
            xcalloc1::<window_client_modedata>() as *mut window_client_modedata;
        std::ptr::write(&raw mut (*data).item_list, Vec::new()); // xcalloc leaves a null Vec
        (*wme.as_ptr()).data = data.cast();
        (*data).wp = wp;
        (*data).hide_preview_this_pane = !args.is_null() && args_has(args, 'h');
        (*data).preview_is_info = !args.is_null() && args_has(args, 'i');

        if args.is_null() || !args_has(args, 'F') {
            (*data).format = xstrdup__(WINDOW_CLIENT_DEFAULT_FORMAT);
        } else {
            (*data).format = xstrdup(args_get_(args, 'F')).as_ptr();
        }
        if args.is_null() || !args_has(args, 'K') {
            (*data).key_format = xstrdup__(WINDOW_CLIENT_DEFAULT_KEY_FORMAT);
        } else {
            (*data).key_format = xstrdup(args_get_(args, 'K')).as_ptr();
        }
        if args.is_null() || args_count(args) == 0 {
            (*data).command = xstrdup__(WINDOW_CLIENT_DEFAULT_COMMAND);
        } else {
            (*data).command = xstrdup(args_string(args, 0)).as_ptr();
        }

        (*data).data = mode_tree_start(
            (*wme.as_ptr()).id,
            wp,
            args,
            Some(window_client_build),
            Some(window_client_draw),
            None,
            Some(window_client_menu),
            None,
            Some(window_client_get_key),
            None,
            Some(window_client_sort),
            Some(window_client_help),
            data.cast(),
            WINDOW_CLIENT_MENU_ITEMS.as_slice(),
            &raw mut s,
        );
        mode_tree_zoom((*data).data, args);

        mode_tree_view_name(
            (*data).data,
            if (*data).preview_is_info {
                "info"
            } else {
                "preview"
            },
        );

        mode_tree_build((*data).data);
        mode_tree_draw(&mut *(*data).data);

        s
    }
}

pub unsafe fn window_client_free(wme: NonNull<window_mode_entry>) {
    unsafe {
        let data: *mut window_client_modedata = (*wme.as_ptr()).data as *mut window_client_modedata;

        if data.is_null() {
            return;
        }

        mode_tree_free((*data).data);

        for item in (*data).item_list.drain(..) {
            window_client_free_item(item);
        }
        (*data).item_list = Vec::new();

        free_((*data).format);
        free_((*data).key_format);
        free_((*data).command);

        free_(data);
    }
}

pub unsafe fn window_client_resize(wme: NonNull<window_mode_entry>, sx: u32, sy: u32) {
    unsafe {
        let data = (*wme.as_ptr()).data as *mut window_client_modedata;

        mode_tree_resize((*data).data, sx, sy);
    }
}

pub unsafe fn window_client_update(wme: NonNull<window_mode_entry>) {
    unsafe {
        let data = (*wme.as_ptr()).data as *mut window_client_modedata;

        mode_tree_build((*data).data);
        mode_tree_draw(&mut *(*data).data);
        (*(*data).wp).flags |= window_pane_flags::PANE_REDRAW;
    }
}

pub unsafe fn window_client_do_detach(
    modedata: NonNull<c_void>,
    itemdata: NonNull<c_void>,
    _c: *mut client,
    key: key_code,
) {
    let data: NonNull<window_client_modedata> = modedata.cast();
    let item: NonNull<window_client_itemdata> = itemdata.cast();

    // TODO I'm not conviced this NonNull (item) is correct here

    unsafe {
        if item == mode_tree_get_current((*data.as_ptr()).data).cast() {
            mode_tree_down((*data.as_ptr()).data, 0);
        }
        if key == 'd' as key_code || key == 'D' as key_code {
            server_client_detach((*item.as_ptr()).c, msgtype::MSG_DETACH);
        } else if key == 'x' as key_code || key == 'X' as key_code {
            server_client_detach((*item.as_ptr()).c, msgtype::MSG_DETACHKILL);
        } else if key == 'z' as key_code || key == 'Z' as key_code {
            server_client_suspend((*item.as_ptr()).c);
        }
    }
}

pub unsafe fn window_client_key(
    wme: NonNull<window_mode_entry>,
    c: *mut client,
    _: *mut session,
    _wl: *mut winlink,
    mut key: key_code,
    m: *mut mouse_event,
) {
    unsafe {
        let wp = (*wme.as_ptr()).wp;
        let data = (*wme.as_ptr()).data as *mut window_client_modedata;
        let mtd: *mut mode_tree_data = (*data).data;

        let mut finished = mode_tree_key(mtd, c, &raw mut key, m, null_mut(), null_mut()) != 0;
        match u8::try_from(key).ok() {
            Some(b'd' | b'x' | b'z') => {
                let item: NonNull<window_client_itemdata> = mode_tree_get_current(mtd).cast();
                window_client_do_detach(NonNull::new(data.cast()).unwrap(), item.cast(), c, key);
                mode_tree_build(mtd);
            }
            Some(b'D' | b'X' | b'Z') => {
                mode_tree_each_tagged(mtd, Some(window_client_do_detach), c, key, 0);
                mode_tree_build(mtd);
            }
            Some(b'i') => {
                (*data).preview_is_info = !(*data).preview_is_info;
                mode_tree_view_name(
                    mtd,
                    if (*data).preview_is_info {
                        "info"
                    } else {
                        "preview"
                    },
                );
                mode_tree_build(mtd);
            }
            Some(b'\r') => {
                let item: NonNull<window_client_itemdata> = mode_tree_get_current(mtd).cast();
                mode_tree_run_command(
                    c,
                    null_mut(),
                    (*data).command,
                    cstr_to_str_((*item.as_ptr()).ttyname).as_deref(),
                );
                finished = true;
            }
            _ => (),
        }

        if finished || server_client_how_many() == 0 {
            window_pane_reset_mode(wp);
        } else {
            mode_tree_draw(&mut *mtd);
            (*wp).flags |= window_pane_flags::PANE_REDRAW;
        }
    }
}
