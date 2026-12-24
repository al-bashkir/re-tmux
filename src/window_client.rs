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
#![forbid(unsafe_code)]

use std::rc::Rc;

use crate::*;

/// Is the client attached to a session and able to show a mode? It is false if the client is
/// gone.
fn client_attached(c: ClientId) -> bool {
    with_client(c, client::is_attached).unwrap_or(false)
}

/// The text of a field of a client: none if the client is gone, and some of none if the field is
/// null (the client has not sent it yet).
fn client_text(c: ClientId, which: ClientText) -> Option<Option<Vec<u8>>> {
    with_client(c, |c| c.text(which))
}

/// Does the terminal of a client lack the `Ms` capability in a valid form? It is false if the
/// client is gone or has no terminal description.
fn client_term_invalid_ms(c: ClientId) -> bool {
    with_client(c, client::has_invalid_ms).unwrap_or(false)
}

/// The number of lines of the status line of a client (0 for off) and the line of the terminal
/// where it is (-1 for off): none if the client is gone or has no session.
fn client_status_lines(c: ClientId) -> Option<(u32, i32)> {
    // The functions read the table of sessions only, so the scope of the clients can last for both.
    with_state(|st| {
        st.clients.with_any(c, |c| {
            c.session
                .is_some()
                .then(|| (status_line_size_in(st, c), status_at_line_in(st, c)))
        })
    })
    .flatten()
}

/// The pane that was the active one before the active pane of a window: none if there is none.
fn window_last_pane_first_id(w: WindowId) -> Option<PaneId> {
    pane_list_first(w, PaneList::LastPanes).map(|item| item.id)
}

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
        window_client_feature!("extkeys")
    ),
    concat!(
        "              #[#{E:tree-mode-border-style},acs]x#[default] ",
        window_client_feature!("focus"),
        " ",
        window_client_feature!("hyperlinks"),
        " ",
        window_client_feature!("ignorefkeys"),
        " ",
        window_client_feature!("imagescroll")
    ),
    concat!(
        "              #[#{E:tree-mode-border-style},acs]x#[default] ",
        window_client_feature!("kittygraphics"),
        " ",
        window_client_feature!("margins"),
        " ",
        window_client_feature!("mouse"),
        " ",
        window_client_feature!("osc7")
    ),
    concat!(
        "              #[#{E:tree-mode-border-style},acs]x#[default] ",
        window_client_feature!("overline"),
        " ",
        window_client_feature!("programstatus"),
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
    menu_item::new("Detach", b'd' as _),
    menu_item::new("Detach Tagged", b'D' as _),
    menu_item::new("", KEYC_NONE),
    menu_item::new("Tag", b't' as _),
    menu_item::new("Tag All", b'\x14' as _),
    menu_item::new("Tag None", b'T' as _),
    menu_item::new("", KEYC_NONE),
    menu_item::new("Cancel", b'q' as _),
];

pub static WINDOW_CLIENT_MODE: window_mode = window_mode {
    name: "client-mode",
    flags: 0,
    default_format: Some(WINDOW_CLIENT_DEFAULT_FORMAT),

    ops: ModeOps {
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
        with_screen: mode_tree_with_screen,
    },
};

static WINDOW_CLIENT_ORDER_SEQ: [sort_order; 4] =
    [SORT_NAME, SORT_SIZE, SORT_CREATION, SORT_ACTIVITY];

/// The number of clients that are attached to a session and can show a mode (the clients that
/// `choose-client` lists).
pub fn window_client_how_many() -> u32 {
    all_client_ids().filter(|&c| client_attached(c)).count() as u32
}

/// A client in the tree. The item holds a reference, so the client stays in the table while the
/// item is in the list.
struct ClientItem {
    client: Held<ClientId>,
    // A copy: the client frees its own name when it is lost, while the item holds a reference.
    ttyname: Vec<u8>,
}

/// What the client mode keeps for a pane (`ModeData::Client`).
pub struct ClientMode {
    pane: PaneId,

    format: Vec<u8>,
    key_format: Vec<u8>,
    command: Vec<u8>,
    hide_preview_this_pane: bool,
    preview_is_info: bool,

    /// The clients of the last build, in the order of the tree. The data of an item of the tree
    /// is its place in this list.
    items: Vec<ClientItem>,
}

/// Run a function on the data of a client mode. It gets no call if the mode is gone. The scope of
/// the table lasts for the function only: it calls no server code (a `Held` drops outside it).
fn with_data<R>(mode: ModeId, f: impl FnOnce(&mut ClientMode) -> R) -> Option<R> {
    with_state(|st| {
        st.modes.with_mut_any(mode, |wme| match &mut wme.mode_data {
            ModeData::Client(data) => Some(f(data)),
            _ => None,
        })
    })
    .flatten()
}

/// The client of an item (none if the item is not in the last build).
fn item_client(mode: ModeId, item: ItemData) -> Option<ClientId> {
    with_data(mode, |data| {
        data.items
            .get(item.number() as usize)
            .map(|item| item.client.id())
    })
    .flatten()
}

/// The set of functions that the tree of the client mode calls.
struct ClientTree;

impl ModeTreeOps for ClientTree {
    fn build(&self, mode: ModeId, crit: &mut sort_criteria, _tag: &mut u64, filter: Option<&[u8]>) {
        window_client_build(mode, crit, filter);
    }

    fn has_draw(&self) -> bool {
        true
    }

    fn draw(&self, mode: ModeId, item: ItemData, ctx: &mut TreeCtx<'_>, sx: u32, sy: u32) {
        window_client_draw(mode, item, ctx, sx, sy);
    }

    fn menu(&self, mode: ModeId, client: Option<ClientId>, key: key_code) {
        let Some(pane) = with_data(mode, |data| data.pane) else {
            return;
        };
        if window_pane_mode_first_id(pane) == Some(mode) {
            window_client_key(mode, client, None, None, key, None);
        }
    }

    fn key(&self, mode: ModeId, item: ItemData, line: u32) -> Option<key_code> {
        let Some(key_format) = with_data(mode, |data| data.key_format.clone()) else {
            return Some(KEYC_NONE);
        };
        let client = item_client(mode, item)?;

        let mut ft = FormatTree::new(None, None, FORMAT_NONE, format_flags::empty());
        ft.defaults(Some(client), None, None, None);
        ft.add("line", line);

        Some(key_string_lookup_string(&ft.expand(&key_format)))
    }

    fn sort(&self, crit: &mut sort_criteria) {
        sort_use_order_seq(crit, &WINDOW_CLIENT_ORDER_SEQ);
    }

    fn help(&self) -> Option<(u32, &'static str, &'static [&'static str])> {
        Some((0, "client", &WINDOW_CLIENT_HELP_LINES))
    }
}

/// Add an item to the tree for each attached client that the filter keeps.
fn window_client_build(mode: ModeId, crit: &sort_criteria, filter: Option<&[u8]>) {
    // The old items go outside the scope: dropping a reference to a client is server code.
    let old = with_data(mode, |data| std::mem::take(&mut data.items));
    drop(old);
    let Some(format) = with_data(mode, |data| data.format.clone()) else {
        return;
    };

    let items: Vec<ClientItem> = sort_get_client_ids(crit)
        .into_iter()
        .filter(|&c| client_attached(c))
        .map(|c| ClientItem {
            client: Held::new(c, "window_client_build"),
            ttyname: client_text(c, ClientText::TtyName)
                .flatten()
                .unwrap_or_default(),
        })
        .collect();
    let clients: Vec<ClientId> = items.iter().map(|item| item.client.id()).collect();
    with_data(mode, |data| data.items = items);

    for (i, c) in clients.into_iter().enumerate() {
        if let Some(filter) = filter
            && !format_true_bytes(&FormatTree::single(None, filter, Some(c), None, None, None))
        {
            continue;
        }

        let text = FormatTree::single(None, &format, Some(c), None, None, None);
        let name = client_text(c, ClientText::Name)
            .flatten()
            .unwrap_or_default();
        mode_tree_add_id(
            mode,
            None,
            ItemData::new(i as u64),
            c.0,
            String::from_utf8_lossy(&name).as_bytes(),
            Some(&text),
            None,
        );
    }
}

/// Draw the info view: a summary of the terminal of the client and some options that depend on it.
fn window_client_draw_info(client: ClientId, ctx: &mut TreeCtx<'_>, sx: u32, sy: u32) {
    let (cx, cy) = ctx.cursor();

    let mut ft = FormatTree::new(None, None, FORMAT_NONE, format_flags::empty());
    ft.defaults(Some(client), None, None, None);
    ft.add(
        "clipboard_invalid",
        if client_term_invalid_ms(client) {
            "1"
        } else {
            "0"
        },
    );

    ctx.cursor_move(cx as i32, cy as i32);
    for (i, line) in WINDOW_CLIENT_INFO_LINES.iter().enumerate() {
        if i as u32 == sy {
            break;
        }
        let expanded = ft.expand(line.as_bytes());
        ctx.cursor_move(cx as i32, (cy + i as u32) as i32);
        ctx.format_line(sx, &expanded);
    }

    // Continue the line of the table to the bottom of the preview.
    let drawn = WINDOW_CLIENT_INFO_LINES.len().min(sy as usize) as u32;
    if sx > 14
        && drawn < sy
        && let Some(w) = client_window(client)
    {
        ctx.cursor_move((cx + 14) as i32, (cy + drawn) as i32);
        ctx.vline(sy - drawn, w);
    }
}

/// Draw the preview of the client of an item (or its info), `sx` by `sy` cells.
fn window_client_draw(mode: ModeId, item: ItemData, ctx: &mut TreeCtx<'_>, sx: u32, sy: u32) {
    let (cx, cy) = ctx.cursor();

    let Some(c) = item_client(mode, item) else {
        return;
    };
    let Some((pane, hide, info)) = with_data(mode, |data| {
        (data.pane, data.hide_preview_this_pane, data.preview_is_info)
    }) else {
        return;
    };

    if !client_attached(c) {
        return;
    }
    if info {
        window_client_draw_info(c, ctx, sx, sy);
        return;
    }
    let Some(w) = client_window(c) else {
        return;
    };
    let mut wp = window_active_id(w);
    if hide && wp == Some(pane) {
        wp = window_last_pane_first_id(w);
    }

    let (mut lines, status_at) = client_status_lines(c).unwrap_or((0, -1));
    if lines >= sy {
        lines = 0;
    }
    let at = if status_at == 0 { lines } else { 0 };

    ctx.cursor_move(cx as i32, (cy + at) as i32);
    if let Some(wp) = wp {
        ctx.preview(wp, sx, sy - 2 - lines);
    }

    if at != 0 {
        ctx.cursor_move(cx as i32, (cy + 2) as i32);
    } else {
        ctx.cursor_move(cx as i32, (cy + sy - 1 - lines) as i32);
    }
    ctx.hline(sx, w);

    if at != 0 {
        ctx.cursor_move(cx as i32, cy as i32);
    } else {
        ctx.cursor_move(cx as i32, (cy + sy - lines) as i32);
    }
    ctx.copy_status(c, sx, lines);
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

/// The name of the view that the tree shows in the title of its box.
fn window_client_view_name(preview_is_info: bool) -> &'static str {
    if preview_is_info { "info" } else { "preview" }
}

fn window_client_init(
    mode: ModeId,
    _item: Option<CmdqItemId>,
    _fs: Option<cmd_find_state>,
    args: Option<&args>,
) -> bool {
    let Some(pane) = with_state(|st| st.modes.with_any(mode, |wme| wme.pane)) else {
        return false;
    };

    let command = args
        .filter(|args| args.count() != 0)
        .and_then(|args| args.string(0))
        .map_or_else(
            || WINDOW_CLIENT_DEFAULT_COMMAND.as_bytes().to_vec(),
            |command| command.to_bytes().to_vec(),
        );
    let preview_is_info = args.is_some_and(|args| args.has(b'i'));
    let data = ClientMode {
        pane,
        format: mode_tree_flag_or_default(args, b'F', WINDOW_CLIENT_DEFAULT_FORMAT),
        key_format: mode_tree_flag_or_default(args, b'K', WINDOW_CLIENT_DEFAULT_KEY_FORMAT),
        command,
        hide_preview_this_pane: args.is_some_and(|args| args.has(b'h')),
        preview_is_info,
        items: Vec::new(),
    };
    with_state(|st| {
        st.modes.with_mut_any(mode, |wme| {
            wme.mode_data = ModeData::Client(Box::new(data));
        })
    });

    if !mode_tree_start_ops(
        mode,
        pane,
        args,
        Rc::new(ClientTree),
        WINDOW_CLIENT_MENU_ITEMS.as_slice(),
    ) {
        return false;
    }
    mode_tree_zoom_id(mode, args);

    mode_tree_view_name_id(mode, window_client_view_name(preview_is_info));

    mode_tree_build_id(mode);
    mode_tree_draw_id(mode);

    true
}

fn window_client_free(mode: ModeId) {
    let data = with_state(|st| {
        st.modes.with_mut_any(mode, |wme| {
            std::mem::replace(&mut wme.mode_data, ModeData::None)
        })
    });
    let Some(ModeData::Client(data)) = data else {
        return;
    };

    mode_tree_free_id(mode);

    // The references of the items go here, outside the table.
    drop(data);
}

fn window_client_resize(mode: ModeId, sx: u32, sy: u32) {
    mode_tree_resize_id(mode, sx, sy);
}

fn window_client_update(mode: ModeId) {
    mode_tree_build_id(mode);
    mode_tree_draw_id(mode);
    if let Some(pane) = with_data(mode, |data| data.pane) {
        mode_tree_redraw_pane(pane);
    }
}

/// Detach, detach and kill, or suspend the client of an item, as the key says. If the item is the
/// current one, the current line moves to the next one first.
fn window_client_do_detach(mode: ModeId, item: ItemData, key: key_code) {
    if mode_tree_current_item(mode) == Some(item) {
        mode_tree_down_id(mode, false);
    }
    let Some(c) = item_client(mode, item) else {
        return;
    };
    if key == 'd' as key_code || key == 'D' as key_code {
        server_client_detach_id(c, msgtype::MSG_DETACH);
    } else if key == 'x' as key_code || key == 'X' as key_code {
        server_client_detach_id(c, msgtype::MSG_DETACHKILL);
    } else if key == 'z' as key_code || key == 'Z' as key_code {
        server_client_suspend_id(c);
    }
}

fn window_client_key(
    mode: ModeId,
    client: Option<ClientId>,
    _s: Option<SessionId>,
    _wl: Option<WinlinkId>,
    mut key: key_code,
    mouse: Option<&mouse_event>,
) {
    let Some(pane) = with_data(mode, |data| data.pane) else {
        return;
    };

    let mut finished = mode_tree_key_id(mode, client, &mut key, mouse, None);
    match u8::try_from(key).ok() {
        Some(b'd' | b'x' | b'z') => {
            if let Some(item) = mode_tree_current_item(mode) {
                window_client_do_detach(mode, item, key);
            }
            mode_tree_build_id(mode);
        }
        Some(b'D' | b'X' | b'Z') => {
            mode_tree_each_tagged_id(mode, false, |item| window_client_do_detach(mode, item, key));
            mode_tree_build_id(mode);
        }
        Some(b'i') => {
            let info = with_data(mode, |data| {
                data.preview_is_info = !data.preview_is_info;
                data.preview_is_info
            });
            if let Some(info) = info {
                mode_tree_view_name_id(mode, window_client_view_name(info));
            }
            mode_tree_build_id(mode);
        }
        Some(b'\r') => {
            let ttyname = mode_tree_current_item(mode).and_then(|item| {
                with_data(mode, |data| {
                    data.items
                        .get(item.number() as usize)
                        .map(|item| item.ttyname.clone())
                })
                .flatten()
            });
            if let (Some(ttyname), Some(command)) =
                (ttyname, with_data(mode, |data| data.command.clone()))
            {
                mode_tree_run_command_bytes(client, None, &command, Some(&ttyname));
            }
            finished = true;
        }
        _ => (),
    }

    if finished || window_client_how_many() == 0 {
        window_pane_reset_mode_id(pane);
    } else {
        mode_tree_draw_id(mode);
        mode_tree_redraw_pane(pane);
    }
}
