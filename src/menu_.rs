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
use crate::format_ptr::{DrawCtx, ScreenDraw};
use crate::options_::*;
use crate::*;

bitflags::bitflags! {
    #[repr(transparent)]
    #[derive(Copy, Clone, Eq, PartialEq)]
    pub struct menu_flags: i32 {
        const MENU_NOMOUSE = 0x1;
        const MENU_TAB = 0x2;
        const MENU_STAYOPEN = 0x4;
    }
}
pub const MENU_NOMOUSE: menu_flags = menu_flags::MENU_NOMOUSE;
pub const MENU_STAYOPEN: menu_flags = menu_flags::MENU_STAYOPEN;

#[repr(C)]
pub struct menu_data {
    pub w: *mut window,
    pub flags: menu_flags,

    pub style: *mut u8,
    pub border_style: *mut u8,
    pub selected_style: *mut u8,

    pub style_gc: grid_cell,
    pub border_style_gc: grid_cell,
    pub selected_style_gc: grid_cell,
    pub border_lines: box_lines,

    pub fs: cmd_find_state,
    pub key: key_code,
    pub m: mouse_event,
    pub s: screen,

    pub px: u32,
    pub py: u32,

    pub menu: *mut menu,
    pub choice: i32,

    pub cb: menu_choice_cb,
    pub data: *mut c_void,
}

/// The text as a `String` of the menu had it: the text, or a marker if it is not UTF-8. The menu
/// kept a `String` of each name before it kept bytes, and this is what the `Display` of bytes
/// gives.
fn as_utf8_text(bytes: &[u8]) -> &[u8] {
    let bytes = until_nul(bytes);
    if std::str::from_utf8(bytes).is_ok() {
        bytes
    } else {
        b"%s-invalid-utf8"
    }
}

/// An item for `menu_add_item`: the name and the command are templates that the menu expands.
pub struct MenuItem<'a> {
    pub name: &'a [u8],
    pub key: key_code,
    pub command: Option<&'a [u8]>,
}

/// Add the items of a list to a menu (adapter for the modes that hold pointers and static
/// lists). `qitem` and `fs` are null or valid, and `c` is a client in the table.
///
/// # Safety
/// `menu` is a valid menu that nothing else uses, `qitem` is null or an item in the table, `c` is
/// a client in the table, and `fs` is null or a valid state.
pub unsafe fn menu_add_items(
    menu: *mut menu,
    items: &[menu_item],
    qitem: *mut cmdq_item,
    c: *mut client,
    fs: *mut cmd_find_state,
) {
    // SAFETY: as the caller says.
    let (menu, qitem, c, fs) = unsafe {
        (
            &mut *menu,
            (!qitem.is_null()).then(|| cmdq_item_id_of(qitem)),
            client_id_of(c),
            fs.as_ref(),
        )
    };
    for loop_ in items {
        // SAFETY: the command of a static item is null or a C string.
        let command = unsafe { cstr_bytes(loop_.command.as_ptr()) };
        let item = MenuItem {
            name: loop_.name.as_bytes(),
            key: loop_.key,
            command,
        };
        menu_add_item(menu, Some(item), qitem, c, fs);
    }
}

/// Add an item to a menu (`None` is a line). A line is not added at the start of the menu, nor
/// after another line, and an item that expands to nothing is not added.
pub fn menu_add_item(
    menu: &mut menu,
    item: Option<MenuItem<'_>>,
    qitem: Option<CmdqItemId>,
    c: ClientId,
    fs: Option<&cmd_find_state>,
) {
    let Some(item) = item.filter(|item| !item.name.is_empty()) else {
        // A line.
        if menu.items.last().is_none_or(|last| last.name.is_empty()) {
            return;
        }
        menu.items.push(MenuEntry::default());
        return;
    };

    let (s, wl, wp) = fs.map_or((None, None, None), |fs| (fs.s, fs.wl, fs.wp));
    let expanded = FormatTree::single(qitem, item.name, Some(c), s, wl, wp);
    let expanded = until_nul(&expanded);
    if expanded.is_empty() {
        return;
    }
    let mut max_width = client_fields::with_client(c, |c| c.tty.sx)
        .unwrap_or(0)
        .wrapping_sub(4);

    let mut key: Option<Vec<u8>> = None;
    let slen = expanded.len();
    if expanded[0] != b'-' && item.key != KEYC_UNKNOWN && item.key != KEYC_NONE {
        let name = key_string_lookup_key(item.key, 0);
        let keylen: usize = name.len() + 3;
        key = Some(name);

        if keylen <= max_width as usize / 4 {
            max_width -= keylen as u32;
        } else if keylen >= max_width as usize || slen >= max_width as usize - keylen {
            key = None;
        }
    }

    let suffix: &[u8] = if slen > max_width as usize {
        max_width = max_width.wrapping_sub(1);
        b">"
    } else {
        b""
    };
    let trimmed = format_trim_right(expanded, max_width);
    let mut name = as_utf8_text(&trimmed).to_vec();
    name.extend_from_slice(suffix);
    if let Some(key) = &key {
        name.extend_from_slice(b"#[default] #[align=right](");
        name.extend_from_slice(as_utf8_text(key));
        name.push(b')');
    }

    let command = item
        .command
        .map(|command| FormatTree::single(qitem, command, Some(c), s, wl, wp));

    let mut width = format_width(&name);
    if name.starts_with(b"-") {
        width -= 1;
    }
    menu.items.push(MenuEntry {
        name,
        key: item.key,
        command,
    });
    if width > menu.width {
        menu.width = width;
    }
}

/// Make a menu with a title (adapter for the modes that hold pointers and a `String`).
pub fn menu_create(title: &str) -> Box<menu> {
    Box::new(menu_new(title.as_bytes()))
}

/// Make a menu with a title.
pub fn menu_new(title: &[u8]) -> menu {
    menu {
        title: title.to_vec(),
        items: Vec::new(),
        width: format_width(title),
    }
}

/// Free a menu that `menu_create` made, and that no window shows (adapter for the modes that
/// hold pointers).
///
/// # Safety
/// `menu` is the pointer of a `Box<menu>` that `Box::leak` or `Box::into_raw` gave, and nothing
/// uses it after the call.
pub unsafe fn menu_free(menu: *mut menu) {
    // SAFETY: as the caller says.
    drop(unsafe { Box::from_raw(menu) });
}

/// Evaluate the styles of the menu again, so they follow the options.
unsafe fn menu_reapply_styles(md: *mut menu_data) {
    unsafe {
        let o = (*(*md).w).options_ptr();
        let mut s = null_mut();
        let mut wl = null_mut();
        let mut wp = null_mut();

        // The pane (or session) that the menu was opened for may be gone.
        if cmd_find_valid_state(&raw const (*md).fs) {
            s = (*md).fs.s_ptr();
            wl = (*md).fs.wl_ptr();
            wp = (*md).fs.wp_ptr();
        }
        let ft = format_create_defaults(null_mut(), null_mut(), s, wl, wp);
        menu_set_style(
            o,
            ft,
            &raw mut (*md).style_gc,
            (*md).style,
            c!("menu-style"),
        );
        menu_set_style(
            o,
            ft,
            &raw mut (*md).selected_style_gc,
            (*md).selected_style,
            c!("menu-selected-style"),
        );
        menu_set_style(
            o,
            ft,
            &raw mut (*md).border_style_gc,
            (*md).border_style,
            c!("menu-border-style"),
        );
        format_free(ft);
    }
}

/// Redraw the screen of the menu; the scene of the window draws it on the clients.
pub unsafe fn menu_update(md: *mut menu_data) {
    // SAFETY: the caller gives a valid menu data that nothing else uses during the call. Its
    // menu is valid, and its screen is made with a grid.
    unsafe {
        menu_reapply_styles(md);

        let menu = &*(*md).menu;
        let data = &mut *md;
        let mut draw = ScreenDraw::start(&mut data.s);
        let out = draw.draw();
        out.clearscreen(8);

        if data.border_lines != box_lines::BOX_LINES_NONE {
            out.box_(
                menu.width + 4,
                menu.items.len() as u32 + 2,
                data.border_lines,
                Some(&data.border_style_gc),
                Some(&menu.title),
            );
        }

        menu_draw(
            out,
            menu,
            data.choice,
            data.border_lines,
            &data.style_gc,
            &data.border_style_gc,
            &data.selected_style_gc,
        );
    }
}

/// Draw a menu: its box and its items, from the cursor of the screen. The chosen item has its own
/// cell, and a dim item is never chosen.
fn menu_draw(
    out: &mut DrawCtx,
    menu: &menu,
    choice: i32,
    lines: box_lines,
    menu_gc: &grid_cell,
    border_gc: &grid_cell,
    choice_gc: &grid_cell,
) {
    let mut default_gc = *menu_gc;
    let width = menu.width;
    let (cx, cy) = out.cursor();

    out.box_(
        menu.width + 4,
        menu.items.len() as u32 + 2,
        lines,
        Some(border_gc),
        Some(&menu.title),
    );

    for (i, item) in menu.items.iter().enumerate() {
        let name: &[u8] = &item.name;
        let y = (cy + 1 + i as u32) as i32;
        if name.is_empty() {
            out.cursormove(cx as i32, y);
            out.hline(width + 4, 1, 1, lines, Some(border_gc));
            continue;
        }

        let chosen = choice >= 0 && i as u32 == choice as u32 && !name.starts_with(b"-");
        let gc = if chosen { choice_gc } else { &default_gc };

        out.cursormove(cx as i32 + 1, y);
        for _ in 0..(width + 2) {
            out.putc(gc, b' ');
        }

        out.cursormove(cx as i32 + 2, y);
        if let Some(stripped) = name.strip_prefix(b"-") {
            default_gc.attr |= grid_attr::GRID_ATTR_DIM;
            format_draw_to(out, &default_gc, width, stripped, None, false);
            default_gc.attr &= !grid_attr::GRID_ATTR_DIM;
            continue;
        }

        format_draw_to(out, gc, width, name, None, false);
    }

    out.cursormove(cx as i32, cy as i32);
}

unsafe fn menu_free_data(md: *mut menu_data) {
    unsafe {
        if md.is_null() {
            return;
        }
        if let Some(cb) = (*md).cb {
            cb((*md).menu, u32::MAX, KEYC_NONE, (*md).data);
        }

        screen_free(&mut (*md).s);
        menu_free((*md).menu);
        free_((*md).style);
        free_((*md).selected_style);
        free_((*md).border_style);
        free_(md);
    }
}

/// Close the menu of the window, if there is one.
pub unsafe fn menu_close(w: *mut window) {
    unsafe {
        if !(*w).menu.is_null() {
            menu_free_data((*w).menu);
            (*w).menu = null_mut();

            redraw_invalidate_scene(w);
            window_update_focus(w);
            server_redraw_window(w);
        }
    }
}

/// Free the menu of a window that goes away.
pub unsafe fn menu_destroy(w: *mut window) {
    unsafe {
        menu_free_data((*w).menu);
        (*w).menu = null_mut();
    }
}

pub unsafe fn menu_get_cursor(md: *mut menu_data, cx: *mut u32, cy: *mut u32) {
    unsafe {
        *cx = (*md).px.wrapping_add(2);
        if (*md).choice == -1 {
            *cy = (*md).py;
        } else {
            *cy = (*md).py.wrapping_add(1).wrapping_add((*md).choice as u32);
        }
    }
}

/// Handle a key or mouse event for the menu; returns 1 when the menu is to be closed.
pub unsafe fn menu_key(c: *mut client, md: *mut menu_data, mut event: *mut key_event) -> i32 {
    unsafe {
        let menu = (*md).menu;
        let m = &raw mut (*event).m;
        let count = (*menu).items.len();
        let mut old = (*md).choice;

        let mut error = null_mut();

        'chosen: {
            if KEYC_IS_MOUSE((*event).key) {
                // A mouse move with no button held reports as a release, so treat it as
                // highlight-only: it must never select or close the menu, otherwise a menu opened
                // without a button already down (such as a submenu opened from another menu) would
                // vanish as soon as the mouse moved over it.
                let move_ = MOUSE_DRAG((*m).b) && MOUSE_RELEASE((*m).b);
                if (*md).flags.intersects(menu_flags::MENU_NOMOUSE) {
                    if MOUSE_BUTTONS((*m).b) != MOUSE_BUTTON_1 {
                        return 1;
                    }
                    return 0;
                }
                if (*m).x < (*md).px
                    || (*m).x > (*md).px + 4 + (*menu).width
                    || (*m).y < (*md).py + 1
                    || (*m).y > (*md).py + 1 + count as u32 - 1
                {
                    if !(*md).flags.intersects(menu_flags::MENU_STAYOPEN) {
                        if !move_ && MOUSE_RELEASE((*m).b) {
                            return 1;
                        }
                    } else if !MOUSE_RELEASE((*m).b) && !MOUSE_WHEEL((*m).b) && !MOUSE_DRAG((*m).b)
                    {
                        return 1;
                    }
                    if (*md).choice != -1 {
                        (*md).choice = -1;
                        server_redraw_window_menu((*md).w);
                    }
                    return 0;
                }
                if !(*md).flags.intersects(MENU_STAYOPEN) {
                    if !move_ && MOUSE_RELEASE((*m).b) {
                        break 'chosen;
                    }
                } else if !MOUSE_WHEEL((*m).b) && !MOUSE_DRAG((*m).b) {
                    break 'chosen;
                }
                (*md).choice = (*m).y as i32 - ((*md).py as i32 + 1);
                if (*md).choice != old {
                    server_redraw_window_menu((*md).w);
                }
                return 0;
            }
            for i in 0..count {
                let name = &(&mut (*menu).items)[i].name;
                if name.is_empty() || name.starts_with(b"-") {
                    continue;
                }
                let key = (*event).key & !KEYC_MASK_FLAGS;
                if key == ((&(*menu).items)[i].key & !KEYC_MASK_FLAGS) {
                    (*md).choice = i as i32;
                    break 'chosen;
                }
            }

            const G: u64 = 'g' as u64;
            const J: u64 = 'j' as u64;
            const K: u64 = 'k' as u64;
            const Q: u64 = 'q' as u64;

            const UP: u64 = keyc::KEYC_UP as u64;
            const DOWN: u64 = keyc::KEYC_DOWN as u64;
            const BTAB: u64 = keyc::KEYC_BTAB as u64;
            const BSPACE: u64 = keyc::KEYC_BSPACE as u64;
            const HOME: u64 = keyc::KEYC_HOME as u64;
            const END: u64 = keyc::KEYC_END as u64;
            const NPAGE: u64 = keyc::KEYC_NPAGE as u64;
            const PPAGE: u64 = keyc::KEYC_PPAGE as u64;

            const TAB: u64 = b'\x09' as u64;
            const ESCAPE: u64 = b'\x1b' as u64;
            const CTRL_BRACKET: u64 = '[' as u64 | KEYC_CTRL;
            const RETURN: u64 = b'\r' as u64;

            const G_UPPER: u64 = 'G' as u64;
            const CTRL_B: u64 = 'b' as u64 | KEYC_CTRL;
            const CTRL_C: u64 = 'c' as u64 | KEYC_CTRL;
            const CTRL_G: u64 = 'g' as u64 | KEYC_CTRL;
            const CTRL_F: u64 = 'f' as u64 | KEYC_CTRL;

            'match_: {
                match (*event).key & !KEYC_MASK_FLAGS {
                    BTAB | UP | K => {
                        if old == -1 {
                            old = 0;
                        }
                        loop {
                            if (*md).choice == -1 || (*md).choice == 0 {
                                (*md).choice = count as i32 - 1;
                            } else {
                                (*md).choice -= 1;
                            }
                            let name = &(&(*menu).items)[(*md).choice as usize].name;
                            if !((name.is_empty() || name.starts_with(b"-")) && (*md).choice != old)
                            {
                                break;
                            }
                        }
                        server_redraw_window_menu((*md).w);
                        return 0;
                    }
                    BSPACE => {
                        if !(*md).flags.intersects(menu_flags::MENU_TAB) {
                            break 'match_;
                        }
                        return 1;
                    }
                    key @ (TAB | DOWN | J) => {
                        if key == TAB {
                            if !(*md).flags.intersects(menu_flags::MENU_TAB) {
                                break 'match_;
                            }
                            if (*md).choice == count as i32 - 1 {
                                return 1;
                            }
                        }
                        if old == -1 {
                            old = 0;
                        }
                        loop {
                            if (*md).choice == -1 || (*md).choice == count as i32 - 1 {
                                (*md).choice = 0;
                            } else {
                                (*md).choice += 1;
                            }
                            let name = &(&(*menu).items)[(*md).choice as usize].name;
                            if !((name.is_empty() || name.starts_with(b"-")) && (*md).choice != old)
                            {
                                break;
                            }
                        }
                        server_redraw_window_menu((*md).w);
                        return 0;
                    }
                    PPAGE | CTRL_B => {
                        if (*md).choice < 6 {
                            (*md).choice = 0;
                        } else {
                            let mut i = 5;
                            while i > 0 {
                                (*md).choice -= 1;
                                let name = &(&(*menu).items)[(*md).choice as usize].name;
                                if (*md).choice != 0
                                    && (!name.is_empty() && !name.starts_with(b"-"))
                                {
                                    i -= 1;
                                } else if (*md).choice == 0 {
                                    break;
                                }
                            }
                        }
                        server_redraw_window_menu((*md).w);
                    }
                    NPAGE => {
                        let mut name: &[u8];
                        if (*md).choice > count as i32 - 6 {
                            (*md).choice = count as i32 - 1;
                            name = &(&mut (*menu).items)[(*md).choice as usize].name;
                        } else {
                            let mut i = 5;
                            loop {
                                (*md).choice += 1;
                                name = &(&mut (*menu).items)[(*md).choice as usize].name;
                                if (*md).choice != count as i32 - 1
                                    && (!name.is_empty() && !name.starts_with(b"-"))
                                {
                                    i -= 1;
                                } else if (*md).choice == count as i32 - 1 {
                                    break;
                                }
                                if i <= 0 {
                                    break;
                                }
                            }
                        }
                        while (name.is_empty() || name.starts_with(b"-")) && (*md).choice != 0 {
                            (*md).choice -= 1;
                            name = &(&(*menu).items)[(*md).choice as usize].name;
                        }
                        server_redraw_window_menu((*md).w);
                    }
                    G | HOME => {
                        (*md).choice = 0;
                        let mut name = &(&(*menu).items)[(*md).choice as usize].name;
                        while (name.is_empty() || name.starts_with(b"-"))
                            && (*md).choice != count as i32 - 1
                        {
                            (*md).choice += 1;
                            name = &(&(*menu).items)[(*md).choice as usize].name;
                        }
                        server_redraw_window_menu((*md).w);
                    }
                    G_UPPER | END => {
                        (*md).choice = count as i32 - 1;
                        let mut name = &(&mut (*menu).items)[(*md).choice as usize].name;
                        while (name.is_empty() || name.starts_with(b"-")) && (*md).choice != 0 {
                            (*md).choice -= 1;
                            name = &(&mut (*menu).items)[(*md).choice as usize].name;
                        }
                        server_redraw_window_menu((*md).w);
                    }
                    CTRL_F => (),
                    RETURN => break 'chosen,
                    ESCAPE | CTRL_BRACKET | CTRL_C | CTRL_G | Q => return 1,
                    _ => (),
                }
            } // 'match_
            return 0;
        } // 'chosen

        if (*md).choice == -1 {
            return 1;
        }
        let item = &mut (&mut (*menu).items)[(*md).choice as usize];
        if item.name.is_empty() || item.name.starts_with(b"-") {
            if (*md).flags.intersects(MENU_STAYOPEN) {
                return 0;
            }
            return 1;
        }
        if let Some(cb) = (*md).cb {
            // The callback may destroy the window, and with it the menu: clear it first and do
            // not touch the menu afterwards.
            let key = item.key;
            (*md).cb = None;
            cb((*md).menu, (*md).choice as u32, key, (*md).data);
            return 1;
        }

        let mut saved_event: key_event = std::mem::zeroed();
        if (*md).key != KEYC_NONE {
            saved_event.key = (*md).key;
            memcpy__(&raw mut saved_event.m, &raw const (*md).m);
            event = &raw mut saved_event;
        } else {
            event = null_mut();
        }
        let state = cmdq_new_state(&raw mut (*md).fs, event, cmdq_state_flags::empty());

        // An item of display-menu has a command. An item that has none and no callback ends the
        // server in tmux 3.8 (a null command); here it is an empty command.
        let cmd = item.command.as_deref().unwrap_or_default();
        let status = cmd_parse_and_append_bytes(cmd, None, c, state, &raw mut error);
        if status == cmd_parse_status::CMD_PARSE_ERROR {
            cmdq_append(c, cmdq_get_error(error).as_ptr());
            free_(error);
        }
        cmdq_free_state(state);
    }

    1
}

/// Set `gc` from the style option `option`, then the fg and bg of the style string `style` (if
/// any) of the command on top of it.
pub unsafe fn menu_set_style(
    o: *mut options,
    ft: *mut format_tree,
    gc: *mut grid_cell,
    style: *const u8,
    option: *const u8,
) {
    unsafe {
        memcpy__(gc, &raw const GRID_DEFAULT_CELL);
        style_apply(gc, o, option, ft);
        if !style.is_null() {
            let mut sytmp = STYLE_DEFAULT;

            style_set(&mut sytmp, &GRID_DEFAULT_CELL);
            if style_parse(&mut sytmp, &*gc, cstr_bytes(style).unwrap_or_default()).is_ok() {
                (*gc).fg = sytmp.gc.fg;
                (*gc).bg = sytmp.gc.bg;
            }
        }
    }
}

/// Move the menu so it is inside the window again, after the window has been resized.
pub unsafe fn menu_resize(md: *mut menu_data, w: *mut window) {
    unsafe {
        if md.is_null() {
            return;
        }

        let mut nx = (*md).px;
        let mut ny = (*md).py;

        let sx = (*(*md).menu).width + 4;
        let sy = (*(*md).menu).items.len() as u32 + 2;

        if nx.wrapping_add(sx) > (*w).sx {
            if (*w).sx <= sx {
                nx = 0;
            } else {
                nx = (*w).sx - sx;
            }
        }

        if ny.wrapping_add(sy) > (*w).sy {
            if (*w).sy <= sy {
                ny = 0;
            } else {
                ny = (*w).sy - sy;
            }
        }
        (*md).px = nx;
        (*md).py = ny;
    }
}

/// Show a menu on the window of `fs` (or the current window of the client): the menu belongs to
/// the window, replaces the menu that it has and is shown to every client on it.
pub unsafe fn menu_display(
    menu: *mut menu,
    flags: menu_flags,
    mut starting_choice: i32,
    item: *mut cmdq_item,
    mut px: u32,
    mut py: u32,
    c: *mut client,
    mut lines: box_lines,
    style: *const u8,
    selected_style: *const u8,
    border_style: *const u8,
    fs: *mut cmd_find_state,
    cb: menu_choice_cb,
    data: *mut c_void,
) -> i32 {
    unsafe {
        let mut choice;
        let mut name: &[u8];

        let w = if fs.is_null() {
            (*(*(*c).session).curw).window
        } else {
            (*fs).w_ptr()
        };
        let o = (*w).options_ptr();

        let sx = (*menu).width + 4;
        let sy = (*menu).items.len() as u32 + 2;
        if sx >= (*w).sx {
            px = 0;
        } else if px.wrapping_add(sx) > (*w).sx {
            px = (*w).sx - sx;
        }
        if sy >= (*w).sy {
            py = 0;
        } else if py.wrapping_add(sy) > (*w).sy {
            py = (*w).sy - sy;
        }

        // Remember where this menu is so -x/-y L can reuse the position.
        (*w).menu_last_px = px;
        (*w).menu_last_py = py;

        if lines == box_lines::BOX_LINES_DEFAULT {
            lines =
                box_lines::try_from(options_get_number_(o, "menu-border-lines") as i32).unwrap();
        }

        let md = xcalloc1::<menu_data>() as *mut menu_data;
        (*md).w = w;
        (*md).flags = flags;
        (*md).border_lines = lines;
        (*md).key = KEYC_NONE;

        if !item.is_null() {
            let event = cmdq_get_event(item);
            (*md).key = (*event).key;
            memcpy__(&raw mut (*md).m, &raw const (*event).m);
        }

        if !style.is_null() {
            (*md).style = xstrdup(style).as_ptr();
        }
        if !selected_style.is_null() {
            (*md).selected_style = xstrdup(selected_style).as_ptr();
        }
        if !border_style.is_null() {
            (*md).border_style = xstrdup(border_style).as_ptr();
        }

        if !fs.is_null() {
            cmd_find_copy_state(&raw mut (*md).fs, fs);
        } else if cmd_find_from_window(&raw mut (*md).fs, w, cmd_find_flags::empty()) != 0 {
            cmd_find_clear_state(&raw mut (*md).fs, cmd_find_flags::empty());
        }
        screen_init(
            &raw mut (*md).s,
            (*menu).width + 4,
            (*menu).items.len() as u32 + 2,
            0,
        );
        if !(*md).flags.intersects(menu_flags::MENU_NOMOUSE) {
            (*md).s.mode |= mode_flag::MODE_MOUSE_ALL | mode_flag::MODE_MOUSE_BUTTON;
        }
        (*md).s.mode &= !mode_flag::MODE_CURSOR;

        (*md).px = px;
        (*md).py = py;

        (*md).menu = menu;
        (*md).choice = -1;

        (*md).cb = cb;
        (*md).data = data;

        if (*md).flags.intersects(MENU_NOMOUSE) {
            if starting_choice >= (*menu).items.len() as i32 {
                starting_choice = (*menu).items.len() as i32 - 1;
                choice = starting_choice + 1;
                loop {
                    name = &(&(*menu).items)[choice as usize - 1].name;
                    if !name.is_empty() && !name.starts_with(b"-") {
                        (*md).choice = choice - 1;
                        break;
                    }
                    choice -= 1;
                    if choice == 0 {
                        choice = (*menu).items.len() as i32;
                    }
                    if choice == starting_choice + 1 {
                        break;
                    }
                }
            } else if starting_choice >= 0 {
                choice = starting_choice;
                loop {
                    name = &(&(*menu).items)[choice as usize].name;
                    if !name.is_empty() && !name.starts_with(b"-") {
                        (*md).choice = choice;
                        break;
                    }
                    choice += 1;
                    if choice == (*menu).items.len() as i32 {
                        choice = 0;
                    }
                    if choice == starting_choice {
                        break;
                    }
                }
            }
        }

        menu_close((*md).w);
        (*(*md).w).menu = md;

        redraw_invalidate_scene((*md).w);
        window_update_focus((*md).w);
        server_redraw_window((*md).w);
    }
    0
}
