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
use std::rc::Rc;

use crate::format_ptr::{DrawCtx, OptionsSource, ScreenDraw};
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

/// What runs when an item of a menu is chosen, instead of its command: the menu, the number of the
/// item and its key. The number is `u32::MAX` and the key is `KEYC_NONE` if the menu closes with no
/// choice. It runs once.
pub type MenuChoiceCb = Box<dyn FnOnce(&menu, u32, key_code)>;

/// The menu that a window shows, with the state of its display. The window holds the ID of the
/// entry in `ServerState.menus`.
pub struct menu_data {
    pub w: WindowId,
    pub flags: menu_flags,

    pub style: Option<Vec<u8>>,
    pub border_style: Option<Vec<u8>>,
    pub selected_style: Option<Vec<u8>>,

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

    /// The menu is not changed after it is shown: a callback can hold it while the entry goes.
    pub menu: Rc<menu>,
    pub choice: i32,

    pub cb: Option<MenuChoiceCb>,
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

/// The cell for a style option of a menu or a popup: the default cell with the style option on it,
/// and then the colours of the style string of the command (if any).
fn menu_style_cell(
    source: OptionsSource,
    ft: &mut FormatTree,
    style: Option<&[u8]>,
    option: &CStr,
) -> Option<grid_cell> {
    let mut gc = GRID_DEFAULT_CELL;
    if !source.style_apply(&mut gc, option, ft) {
        return None;
    }
    if let Some(style) = style {
        let mut sytmp = STYLE_DEFAULT;

        style_set(&mut sytmp, &GRID_DEFAULT_CELL);
        if style_parse(&mut sytmp, &gc, style).is_ok() {
            gc.fg = sytmp.gc.fg;
            gc.bg = sytmp.gc.bg;
        }
    }
    Some(gc)
}

/// Evaluate the styles of the menu again, so they follow the options.
fn menu_reapply_styles(id: MenuId) {
    let Some((w, fs, style, selected_style, border_style)) = with_state(|st| {
        st.menus.with(id, |md| {
            (
                md.w,
                md.fs,
                md.style.clone(),
                md.selected_style.clone(),
                md.border_style.clone(),
            )
        })
    }) else {
        return;
    };

    // The pane (or session) that the menu was opened for may be gone.
    let (s, wl, wp) = if fs.is_valid() {
        (fs.s, fs.wl, fs.wp)
    } else {
        (None, None, None)
    };
    let mut ft = FormatTree::new(None, None, FORMAT_NONE, format_flags::empty());
    ft.defaults(None, s, wl, wp);
    let source = OptionsSource::Window(w);
    let style_gc = menu_style_cell(source, &mut ft, style.as_deref(), c"menu-style");
    let selected_style_gc = menu_style_cell(
        source,
        &mut ft,
        selected_style.as_deref(),
        c"menu-selected-style",
    );
    let border_style_gc = menu_style_cell(
        source,
        &mut ft,
        border_style.as_deref(),
        c"menu-border-style",
    );
    drop(ft);
    with_state(|st| {
        st.menus.with_mut(id, |md| {
            if let Some(gc) = style_gc {
                md.style_gc = gc;
            }
            if let Some(gc) = selected_style_gc {
                md.selected_style_gc = gc;
            }
            if let Some(gc) = border_style_gc {
                md.border_style_gc = gc;
            }
        })
    });
}

/// Redraw the screen of the menu; the scene of the window draws it on the clients.
pub fn menu_update(id: MenuId) {
    menu_reapply_styles(id);

    with_state(|st| {
        st.menus.with_mut(id, |md| {
            let menu = Rc::clone(&md.menu);
            let (choice, lines) = (md.choice, md.border_lines);
            let (style_gc, selected_style_gc, border_style_gc) =
                (md.style_gc, md.selected_style_gc, md.border_style_gc);
            let mut draw = ScreenDraw::start(&mut md.s);
            let out = draw.draw();
            out.clearscreen(8);

            if lines != box_lines::BOX_LINES_NONE {
                out.box_(
                    menu.width + 4,
                    menu.items.len() as u32 + 2,
                    lines,
                    Some(&border_style_gc),
                    Some(&menu.title),
                );
            }

            menu_draw(
                out,
                &menu,
                choice,
                lines,
                &style_gc,
                &border_style_gc,
                &selected_style_gc,
            );
        })
    });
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

/// The menu that a window shows.
pub fn window_menu(w: WindowId) -> Option<MenuId> {
    with_state(|st| st.windows.with_any(w, |win| win.menu)).flatten()
}

/// Free the menu of an entry. The callback runs first (with no choice) if the menu closes before an
/// item is chosen. The entry is in the table while the callback runs, as the menu was in C, and
/// the callback can close the menu of the window and free the entry itself.
fn menu_free_data(id: MenuId) {
    let called = with_state(|st| {
        st.menus
            .with_mut_any(id, |md| md.cb.take().map(|cb| (cb, Rc::clone(&md.menu))))
    })
    .flatten();
    if let Some((cb, menu)) = called {
        cb(&menu, u32::MAX, KEYC_NONE);
    }

    if let Some(mut md) = with_state(|st| st.menus.remove(id)) {
        screen_free(&mut md.s);
    }
}

/// Close the menu of the window, if there is one.
pub fn menu_close(w: WindowId) {
    let Some(id) = window_menu(w) else {
        return;
    };
    menu_free_data(id);
    with_state(|st| st.windows.with_mut_any(w, |win| win.menu = None));

    redraw_invalidate_scene_id(w);
    window_update_focus_id(w);
    server_redraw_window_id(w);
}

/// Free the menu of a window that goes away.
pub fn menu_destroy(w: WindowId) {
    if let Some(id) = window_menu(w) {
        menu_free_data(id);
    }
    with_state(|st| st.windows.with_mut_any(w, |win| win.menu = None));
}

/// The place of the cursor for a menu: the column of its items, and the line of the chosen item
/// (or the top line if there is none).
pub fn menu_get_cursor(id: MenuId) -> Option<(u32, u32)> {
    with_state(|st| {
        st.menus.with(id, |md| {
            let cy = if md.choice == -1 {
                md.py
            } else {
                md.py.wrapping_add(1).wrapping_add(md.choice as u32)
            };
            (md.px.wrapping_add(2), cy)
        })
    })
}

/// The place and the size of a menu in its window: the column and the line of its top left cell,
/// its width and its height.
pub fn menu_rect(id: MenuId) -> Option<(u32, u32, u32, u32)> {
    with_state(|st| {
        st.menus.with(id, |md| {
            (
                md.px,
                md.py,
                md.menu.width + 4,
                md.menu.items.len() as u32 + 2,
            )
        })
    })
}

/// The screen of a menu, for the code that draws it on a terminal (adapter for the scene and the
/// cursor of a client: they read the screen through a pointer). The pointer is valid until the
/// menu closes; null if there is no such menu.
pub fn menu_screen(id: MenuId) -> *mut screen {
    with_state(|st| st.menus.with_mut(id, |md| &raw mut md.s)).unwrap_or(null_mut())
}

/// What a key does to a menu.
enum MenuKey {
    /// Close the menu.
    Close,
    /// Keep the menu as it is.
    Keep,
    /// Keep the menu, and redraw it.
    Redraw,
    /// An item is chosen.
    Chosen,
}

/// An item or a line that cannot be chosen: a line has no name, and a dim item starts with -.
fn menu_entry_is_dim(name: &[u8]) -> bool {
    name.is_empty() || name.starts_with(b"-")
}

/// Handle a key or mouse event for a menu: move the choice, or tell what to do.
fn menu_key_step(md: &mut menu_data, event: &key_event) -> MenuKey {
    let menu = Rc::clone(&md.menu);
    let m = &event.m;
    let count = menu.items.len();
    let mut old = md.choice;

    'chosen: {
        if KEYC_IS_MOUSE(event.key) {
            // A mouse move with no button held reports as a release, so treat it as
            // highlight-only: it must never select or close the menu, otherwise a menu opened
            // without a button already down (such as a submenu opened from another menu) would
            // vanish as soon as the mouse moved over it.
            let move_ = MOUSE_DRAG(m.b) && MOUSE_RELEASE(m.b);
            if md.flags.intersects(menu_flags::MENU_NOMOUSE) {
                if MOUSE_BUTTONS(m.b) != MOUSE_BUTTON_1 {
                    return MenuKey::Close;
                }
                return MenuKey::Keep;
            }
            if m.x < md.px
                || m.x > md.px + 4 + menu.width
                || m.y < md.py + 1
                || m.y > md.py + 1 + count as u32 - 1
            {
                if !md.flags.intersects(menu_flags::MENU_STAYOPEN) {
                    if !move_ && MOUSE_RELEASE(m.b) {
                        return MenuKey::Close;
                    }
                } else if !MOUSE_RELEASE(m.b) && !MOUSE_WHEEL(m.b) && !MOUSE_DRAG(m.b) {
                    return MenuKey::Close;
                }
                if md.choice != -1 {
                    md.choice = -1;
                    return MenuKey::Redraw;
                }
                return MenuKey::Keep;
            }
            if !md.flags.intersects(MENU_STAYOPEN) {
                if !move_ && MOUSE_RELEASE(m.b) {
                    break 'chosen;
                }
            } else if !MOUSE_WHEEL(m.b) && !MOUSE_DRAG(m.b) {
                break 'chosen;
            }
            md.choice = m.y as i32 - (md.py as i32 + 1);
            if md.choice != old {
                return MenuKey::Redraw;
            }
            return MenuKey::Keep;
        }
        for (i, item) in menu.items.iter().enumerate() {
            if menu_entry_is_dim(&item.name) {
                continue;
            }
            let key = event.key & !KEYC_MASK_FLAGS;
            if key == (item.key & !KEYC_MASK_FLAGS) {
                md.choice = i as i32;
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
            match event.key & !KEYC_MASK_FLAGS {
                BTAB | UP | K => {
                    if old == -1 {
                        old = 0;
                    }
                    loop {
                        if md.choice == -1 || md.choice == 0 {
                            md.choice = count as i32 - 1;
                        } else {
                            md.choice -= 1;
                        }
                        let name = &menu.items[md.choice as usize].name;
                        if !(menu_entry_is_dim(name) && md.choice != old) {
                            break;
                        }
                    }
                    return MenuKey::Redraw;
                }
                BSPACE => {
                    if !md.flags.intersects(menu_flags::MENU_TAB) {
                        break 'match_;
                    }
                    return MenuKey::Close;
                }
                key @ (TAB | DOWN | J) => {
                    if key == TAB {
                        if !md.flags.intersects(menu_flags::MENU_TAB) {
                            break 'match_;
                        }
                        if md.choice == count as i32 - 1 {
                            return MenuKey::Close;
                        }
                    }
                    if old == -1 {
                        old = 0;
                    }
                    loop {
                        if md.choice == -1 || md.choice == count as i32 - 1 {
                            md.choice = 0;
                        } else {
                            md.choice += 1;
                        }
                        let name = &menu.items[md.choice as usize].name;
                        if !(menu_entry_is_dim(name) && md.choice != old) {
                            break;
                        }
                    }
                    return MenuKey::Redraw;
                }
                PPAGE | CTRL_B => {
                    if md.choice < 6 {
                        md.choice = 0;
                    } else {
                        let mut i = 5;
                        while i > 0 {
                            md.choice -= 1;
                            let name = &menu.items[md.choice as usize].name;
                            if md.choice != 0 && !menu_entry_is_dim(name) {
                                i -= 1;
                            } else if md.choice == 0 {
                                break;
                            }
                        }
                    }
                    return MenuKey::Redraw;
                }
                NPAGE => {
                    let mut name: &[u8];
                    if md.choice > count as i32 - 6 {
                        md.choice = count as i32 - 1;
                        name = &menu.items[md.choice as usize].name;
                    } else {
                        let mut i = 5;
                        loop {
                            md.choice += 1;
                            name = &menu.items[md.choice as usize].name;
                            if md.choice != count as i32 - 1 && !menu_entry_is_dim(name) {
                                i -= 1;
                            } else if md.choice == count as i32 - 1 {
                                break;
                            }
                            if i <= 0 {
                                break;
                            }
                        }
                    }
                    while menu_entry_is_dim(name) && md.choice != 0 {
                        md.choice -= 1;
                        name = &menu.items[md.choice as usize].name;
                    }
                    return MenuKey::Redraw;
                }
                G | HOME => {
                    md.choice = 0;
                    let mut name = &menu.items[md.choice as usize].name;
                    while menu_entry_is_dim(name) && md.choice != count as i32 - 1 {
                        md.choice += 1;
                        name = &menu.items[md.choice as usize].name;
                    }
                    return MenuKey::Redraw;
                }
                G_UPPER | END => {
                    md.choice = count as i32 - 1;
                    let mut name = &menu.items[md.choice as usize].name;
                    while menu_entry_is_dim(name) && md.choice != 0 {
                        md.choice -= 1;
                        name = &menu.items[md.choice as usize].name;
                    }
                    return MenuKey::Redraw;
                }
                CTRL_F => (),
                RETURN => break 'chosen,
                ESCAPE | CTRL_BRACKET | CTRL_C | CTRL_G | Q => return MenuKey::Close,
                _ => (),
            }
        } // 'match_
        return MenuKey::Keep;
    } // 'chosen

    MenuKey::Chosen
}

/// What happens to the item that is chosen.
enum MenuPick {
    /// The menu closes if the flag is set, else it stays.
    Done(bool),
    /// The callback of the menu runs, with the menu, the number of the item and its key.
    Callback(MenuChoiceCb, Rc<menu>, u32, key_code),
    /// The command of the item runs, with the state of the menu and the key and the mouse event
    /// that opened it.
    Command(Vec<u8>, cmd_find_state, key_code, mouse_event),
}

/// Handle a key or mouse event for the menu; it gives true when the menu is to be closed.
pub fn menu_key(c: ClientId, id: MenuId, event: &key_event) -> bool {
    let Some((step, w)) =
        with_state(|st| st.menus.with_mut(id, |md| (menu_key_step(md, event), md.w)))
    else {
        return false;
    };
    match step {
        MenuKey::Close => return true,
        MenuKey::Keep => return false,
        MenuKey::Redraw => {
            server_redraw_window_menu_id(w);
            return false;
        }
        MenuKey::Chosen => (),
    }

    let pick = with_state(|st| {
        st.menus.with_mut(id, |md| {
            if md.choice == -1 {
                return MenuPick::Done(true);
            }
            let item = &md.menu.items[md.choice as usize];
            if menu_entry_is_dim(&item.name) {
                return MenuPick::Done(!md.flags.intersects(MENU_STAYOPEN));
            }
            let (key, choice) = (item.key, md.choice as u32);
            // The callback may destroy the window, and with it the menu: clear it first and do
            // not touch the menu afterwards.
            if let Some(cb) = md.cb.take() {
                return MenuPick::Callback(cb, Rc::clone(&md.menu), choice, key);
            }
            // An item of display-menu has a command. An item that has none and no callback ends
            // the server in tmux 3.8 (a null command); here it is an empty command.
            let command = item.command.clone().unwrap_or_default();
            MenuPick::Command(command, md.fs, md.key, md.m)
        })
    });
    match pick {
        None => false,
        Some(MenuPick::Done(close)) => close,
        Some(MenuPick::Callback(cb, menu, choice, key)) => {
            cb(&menu, choice, key);
            true
        }
        Some(MenuPick::Command(command, fs, key, m)) => {
            let saved_event = (key != KEYC_NONE).then_some(key_event {
                client: null_mut(),
                key,
                m,
                buf: null_mut(),
                len: 0,
            });
            let state = Rc::new(cmdq_state::new(
                Some(&fs),
                saved_event.as_ref(),
                cmdq_state_flags::empty(),
            ));
            let item = match cmd_parse_bytes(&command, None) {
                Ok(cmdlist) => cmdq_new_commands(&cmdlist, Some(&state)),
                Err(error) => cmdq_new_callback("cmdq_error_callback", move |item| {
                    cmdq_error_bytes_id(item, &error);
                    cmd_retval::CMD_RETURN_NORMAL
                }),
            };
            cmdq_append_id(Some(c), item);
            true
        }
    }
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
pub fn menu_resize(id: MenuId, w: WindowId) {
    let Some((wsx, wsy)) = with_state(|st| st.windows.with_any(w, |win| (win.sx, win.sy))) else {
        return;
    };
    with_state(|st| {
        st.menus.with_mut(id, |md| {
            let mut nx = md.px;
            let mut ny = md.py;

            let sx = md.menu.width + 4;
            let sy = md.menu.items.len() as u32 + 2;

            if nx.wrapping_add(sx) > wsx {
                if wsx <= sx {
                    nx = 0;
                } else {
                    nx = wsx - sx;
                }
            }

            if ny.wrapping_add(sy) > wsy {
                if wsy <= sy {
                    ny = 0;
                } else {
                    ny = wsy - sy;
                }
            }
            md.px = nx;
            md.py = ny;
        })
    });
}

/// Show a menu on the window of `fs` (or the current window of the client): the menu belongs to
/// the window, replaces the menu that it has and is shown to every client on it. Nothing is shown
/// if there is no such window.
pub fn menu_open(
    menu: menu,
    flags: menu_flags,
    mut starting_choice: i32,
    item: Option<CmdqItemId>,
    mut px: u32,
    mut py: u32,
    c: ClientId,
    mut lines: box_lines,
    style: Option<&[u8]>,
    selected_style: Option<&[u8]>,
    border_style: Option<&[u8]>,
    fs: Option<&cmd_find_state>,
    cb: Option<MenuChoiceCb>,
) {
    let Some(w) = fs.map_or_else(|| client_fields::client_window(c), |fs| fs.w) else {
        return;
    };
    let Some((wsx, wsy)) = with_state(|st| st.windows.with_any(w, |win| (win.sx, win.sy))) else {
        return;
    };

    let sx = menu.width + 4;
    let sy = menu.items.len() as u32 + 2;
    if sx >= wsx {
        px = 0;
    } else if px.wrapping_add(sx) > wsx {
        px = wsx - sx;
    }
    if sy >= wsy {
        py = 0;
    } else if py.wrapping_add(sy) > wsy {
        py = wsy - sy;
    }

    // Remember where this menu is so -x/-y L can reuse the position.
    with_state(|st| {
        st.windows.with_mut_any(w, |win| {
            win.menu_last_px = px;
            win.menu_last_py = py;
        })
    });

    if lines == box_lines::BOX_LINES_DEFAULT {
        lines = OptionsSource::Window(w)
            .number("menu-border-lines")
            .and_then(|n| box_lines::try_from(n as i32).ok())
            .unwrap_or(box_lines::BOX_LINES_SINGLE);
    }

    let (key, m) = item
        .and_then(cmdq_get_event_id)
        .map_or((KEYC_NONE, mouse_event::default()), |event| {
            (event.key, event.m)
        });

    let fs = match fs {
        Some(fs) => {
            let mut copy = cmd_find_state::default();
            copy.copy_from(fs);
            copy
        }
        None => cmd_find_state::from_window(w, cmd_find_flags::empty())
            .unwrap_or_else(|| cmd_find_state::cleared(cmd_find_flags::empty())),
    };
    let mut s = screen_new(menu.width + 4, menu.items.len() as u32 + 2, 0);
    if !flags.intersects(menu_flags::MENU_NOMOUSE) {
        s.mode |= mode_flag::MODE_MOUSE_ALL | mode_flag::MODE_MOUSE_BUTTON;
    }
    s.mode &= !mode_flag::MODE_CURSOR;

    let mut choice = -1;
    if flags.intersects(MENU_NOMOUSE) {
        let can_choose = |i: i32| !menu_entry_is_dim(&menu.items[i as usize].name);
        if starting_choice >= menu.items.len() as i32 {
            starting_choice = menu.items.len() as i32 - 1;
            let mut at = starting_choice + 1;
            loop {
                if can_choose(at - 1) {
                    choice = at - 1;
                    break;
                }
                at -= 1;
                if at == 0 {
                    at = menu.items.len() as i32;
                }
                if at == starting_choice + 1 {
                    break;
                }
            }
        } else if starting_choice >= 0 {
            let mut at = starting_choice;
            loop {
                if can_choose(at) {
                    choice = at;
                    break;
                }
                at += 1;
                if at == menu.items.len() as i32 {
                    at = 0;
                }
                if at == starting_choice {
                    break;
                }
            }
        }
    }

    let md = menu_data {
        w,
        flags,
        style: style.map(<[u8]>::to_vec),
        border_style: border_style.map(<[u8]>::to_vec),
        selected_style: selected_style.map(<[u8]>::to_vec),
        style_gc: grid_cell::ZERO,
        border_style_gc: grid_cell::ZERO,
        selected_style_gc: grid_cell::ZERO,
        border_lines: lines,
        fs,
        key,
        m,
        s,
        px,
        py,
        menu: Rc::new(menu),
        choice,
        cb,
    };

    menu_close(w);
    let id = take_next_menu_id();
    with_state(|st| {
        st.menus.insert(id, Box::new(md), 0);
        st.windows.with_mut_any(w, |win| win.menu = Some(id));
    });

    redraw_invalidate_scene_id(w);
    window_update_focus_id(w);
    server_redraw_window_id(w);
}

/// Show a menu (adapter for the mode trees, which hold pointers and a callback with a data
/// pointer). The menu is shown or freed, so the caller does not use it after the call. It gives 0.
///
/// # Safety
/// `menu` is the pointer of a `Box<menu>` that `Box::leak` or `Box::into_raw` gave. `item` is null or
/// an item in the table. `c` is a client in the table. `style`, `selected_style` and
/// `border_style` are null or C strings. `fs` is null or a valid state. `cb` can be called with a
/// menu that it does not change and with `data`, once, until the menu closes.
pub unsafe fn menu_display(
    menu: *mut menu,
    flags: menu_flags,
    starting_choice: i32,
    item: *mut cmdq_item,
    px: u32,
    py: u32,
    c: *mut client,
    lines: box_lines,
    style: *const u8,
    selected_style: *const u8,
    border_style: *const u8,
    fs: *mut cmd_find_state,
    cb: menu_choice_cb,
    data: *mut c_void,
) -> i32 {
    // SAFETY: as the caller says.
    unsafe {
        let cb = cb.map(|cb| -> MenuChoiceCb {
            // The callback does not change the menu.
            Box::new(move |menu, choice, key| {
                cb(std::ptr::from_ref(menu).cast_mut(), choice, key, data);
            })
        });
        menu_open(
            *Box::from_raw(menu),
            flags,
            starting_choice,
            (!item.is_null()).then(|| cmdq_item_id_of(item)),
            px,
            py,
            client_id_of(c),
            lines,
            cstr_bytes(style),
            cstr_bytes(selected_style),
            cstr_bytes(border_style),
            fs.as_ref(),
            cb,
        );
    }
    0
}
