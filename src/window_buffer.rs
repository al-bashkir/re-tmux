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
    flags: 0,
    default_format: Some(WINDOW_BUFFER_DEFAULT_FORMAT),

    ops: ModeOps::Safe(SafeModeOps {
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
    }),
};

static WINDOW_BUFFER_ORDER_SEQ: [sort_order; 3] = [SORT_CREATION, SORT_NAME, SORT_SIZE];

/// What the buffer mode keeps for a pane (`ModeData::Buffer`).
pub struct BufferMode {
    pane: PaneId,
    /// The target that the mode started with.
    fs: cmd_find_state,

    /// The editor that is open for a buffer.
    editor: Option<ModeEditor>,
    /// The command for a paste: `%%` in it is the name of the buffer.
    command: Vec<u8>,
    format: Vec<u8>,
    key_format: Vec<u8>,

    /// The names of the buffers at the last build, in the order of the tree. The data of an item
    /// of the tree is its place in this list.
    names: Vec<String>,
}

/// Run a function on the data of a buffer mode. It gets no call if the mode is gone. The scope of
/// the table lasts for the function only: it calls no server code.
fn with_data<R>(mode: ModeId, f: impl FnOnce(&mut BufferMode) -> R) -> Option<R> {
    with_state(|st| {
        st.modes.with_mut_any(mode, |wme| match &mut wme.mode_data {
            ModeData::Buffer(data) => Some(f(data)),
            ModeData::None => None,
        })
    })
    .flatten()
}

/// The name of the buffer of an item (none if the item is not in the last build).
fn item_name(mode: ModeId, item: ItemData) -> Option<String> {
    with_data(mode, |data| data.names.get(item.number() as usize).cloned()).flatten()
}

/// Is there a buffer with this name?
fn buffer_exists(name: &str) -> bool {
    with_paste(|store| store.get(name).is_some())
}

/// Ask for a redraw of the pane of a mode.
fn window_buffer_redraw_pane(pane: PaneId) {
    with_state(|st| {
        st.panes
            .with_mut(pane, |wp| wp.flags |= window_pane_flags::PANE_REDRAW)
    });
}

/// The set of functions that the tree of the buffer mode calls.
struct BufferTree;

impl ModeTreeOps for BufferTree {
    fn build(&self, mode: ModeId, crit: &mut sort_criteria, _tag: &mut u64, filter: Option<&[u8]>) {
        window_buffer_build(mode, crit, filter);
    }

    fn has_draw(&self) -> bool {
        true
    }

    fn draw(&self, mode: ModeId, item: ItemData, ctx: &mut TreeCtx<'_>, sx: u32, sy: u32) {
        window_buffer_draw(mode, item, ctx, sx, sy);
    }

    fn search(&self, mode: ModeId, item: ItemData, text: &[u8], icase: bool) -> Option<bool> {
        let Some(name) = item_name(mode, item) else {
            return Some(false);
        };
        // Like the C code, an empty search or data shorter than the search never matches the data.
        Some(
            with_paste(|store| {
                store.get(&name).map(|pb| {
                    mode_tree_find(name.as_bytes(), text, icase)
                        || (!text.is_empty() && mode_tree_find(&pb.data, text, icase))
                })
            })
            .unwrap_or(false),
        )
    }

    fn menu(&self, mode: ModeId, client: Option<ClientId>, key: key_code) {
        let Some(pane) = with_data(mode, |data| data.pane) else {
            return;
        };
        if window_pane_mode_first_id(pane) == Some(mode) {
            window_buffer_key(mode, client, None, None, key, None);
        }
    }

    fn key(&self, mode: ModeId, item: ItemData, line: u32) -> Option<key_code> {
        let Some((fs, key_format)) = with_data(mode, |data| (data.fs, data.key_format.clone()))
        else {
            return Some(KEYC_NONE);
        };
        let (s, wl, wp) = if fs.is_valid() {
            (fs.s, fs.wl, fs.wp)
        } else {
            (None, None, None)
        };
        let name = item_name(mode, item).filter(|name| buffer_exists(name));
        let Some(name) = name else {
            return Some(KEYC_NONE);
        };

        let mut ft = FormatTree::new(None, None, FORMAT_NONE, format_flags::empty());
        ft.defaults(None, None, None, None);
        ft.defaults(None, s, wl, wp);
        ft.defaults_paste_buffer(&name);
        ft.add("line", line);

        Some(key_string_lookup_string(&ft.expand(&key_format)))
    }

    fn sort(&self, crit: &mut sort_criteria) {
        sort_use_order_seq(crit, &WINDOW_BUFFER_ORDER_SEQ);
    }

    fn help(&self) -> Option<(u32, &'static str, &'static [&'static str])> {
        Some((0, "buffer", &WINDOW_BUFFER_HELP_LINES))
    }
}

/// Add an item to the tree for each buffer that the filter keeps.
fn window_buffer_build(mode: ModeId, crit: &sort_criteria, filter: Option<&[u8]>) {
    let Some((fs, format)) = with_data(mode, |data| (data.fs, data.format.clone())) else {
        return;
    };
    let names = sort_get_buffer_names(crit);
    with_data(mode, |data| data.names.clone_from(&names));

    let (s, wl, wp) = if fs.is_valid() {
        (fs.s, fs.wl, fs.wp)
    } else {
        (None, None, None)
    };
    for (i, name) in names.iter().enumerate() {
        let Some(order) = with_paste(|store| store.get(name).map(|pb| pb.order)) else {
            continue;
        };
        let mut ft = FormatTree::new(None, None, FORMAT_NONE, format_flags::empty());
        ft.defaults(None, s, wl, wp);
        ft.defaults_paste_buffer(name);

        if let Some(filter) = filter
            && !format_true_bytes(&ft.expand(filter))
        {
            continue;
        }

        let text = ft.expand(&format);
        mode_tree_add_id(
            mode,
            None,
            ItemData::new(i as u64),
            u64::from(order),
            name,
            Some(&text),
            None,
        );
    }
}

/// Draw the first lines of the buffer of an item, `sx` by `sy` cells.
fn window_buffer_draw(mode: ModeId, item: ItemData, ctx: &mut TreeCtx<'_>, sx: u32, sy: u32) {
    let (cx, cy) = ctx.cursor();

    let Some(name) = item_name(mode, item) else {
        return;
    };
    // Only the lines that the preview shows are copied.
    let Some(data) = with_paste(|store| {
        store.get(&name).map(|pb| {
            let lines = pb
                .data
                .iter()
                .enumerate()
                .filter(|&(_, &byte)| byte == b'\n')
                .nth(sy.saturating_sub(1) as usize);
            pb.data[..lines.map_or(pb.data.len(), |(end, _)| end)].to_vec()
        })
    }) else {
        return;
    };

    let mut vis = Vec::new();
    let mut end = 0;
    for i in 0..sy {
        let start = end;
        end = data[start..]
            .iter()
            .position(|&b| b == b'\n')
            .map_or(data.len(), |n| start + n);
        vis.clear();
        utf8_strvis(
            &mut vis,
            &data[start..end],
            vis_flags::VIS_OCTAL | vis_flags::VIS_CSTYLE | vis_flags::VIS_TAB,
        );
        if !vis.is_empty() {
            ctx.cursor_move(cx as i32, (cy + i) as i32);
            ctx.put(sx as isize, &vis);
        }

        if end == data.len() {
            break;
        }
        end += 1;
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

/// The value of a flag as bytes (the last one if it is given more than once), or the default.
fn flag_or_default(args: Option<&args>, flag: u8, default: &str) -> Vec<u8> {
    args.filter(|args| args.has(flag))
        .and_then(|args| args.flag_values(flag).last())
        .map_or_else(
            || default.as_bytes().to_vec(),
            |value| value.as_string().to_bytes().to_vec(),
        )
}

fn window_buffer_init(
    mode: ModeId,
    _item: Option<CmdqItemId>,
    fs: Option<cmd_find_state>,
    args: Option<&args>,
) -> Option<NonNull<screen>> {
    let pane = with_state(|st| st.modes.with_any(mode, |wme| wme.pane))?;
    let mut state = cmd_find_state::default();
    if let Some(fs) = &fs {
        state.copy_from(fs);
    }

    let command = args
        .filter(|args| args.count() != 0)
        .and_then(|args| args.string(0))
        .map_or_else(
            || WINDOW_BUFFER_DEFAULT_COMMAND.as_bytes().to_vec(),
            |command| command.to_bytes().to_vec(),
        );
    let data = BufferMode {
        pane,
        fs: state,
        editor: None,
        command,
        format: flag_or_default(args, b'F', WINDOW_BUFFER_DEFAULT_FORMAT),
        key_format: flag_or_default(args, b'K', WINDOW_BUFFER_DEFAULT_KEY_FORMAT),
        names: Vec::new(),
    };
    with_state(|st| {
        st.modes.with_mut_any(mode, |wme| {
            wme.mode_data = ModeData::Buffer(Box::new(data));
        })
    });

    let s = mode_tree_start_ops(
        mode,
        pane,
        args,
        Rc::new(BufferTree),
        WINDOW_BUFFER_MENU_ITEMS.as_slice(),
    )?;
    mode_tree_zoom_id(mode, args);

    mode_tree_build_id(mode);
    mode_tree_draw_id(mode);

    Some(s)
}

fn window_buffer_free(mode: ModeId) {
    let data = with_state(|st| {
        st.modes.with_mut_any(mode, |wme| {
            std::mem::replace(&mut wme.mode_data, ModeData::None)
        })
    });
    let Some(ModeData::Buffer(data)) = data else {
        return;
    };

    // The editor goes on in its pane, but nobody wants the text any more.
    if let Some(editor) = data.editor {
        editor.cancel();
    }

    mode_tree_free_id(mode);
}

fn window_buffer_resize(mode: ModeId, sx: u32, sy: u32) {
    mode_tree_resize_id(mode, sx, sy);
}

fn window_buffer_update(mode: ModeId) {
    mode_tree_build_id(mode);
    mode_tree_draw_id(mode);
    window_buffer_draw_waiting(mode);
    if let Some(pane) = with_data(mode, |data| data.pane) {
        window_buffer_redraw_pane(pane);
    }
}

/// Delete the buffer of an item. If the item is the current one, the current line moves to the
/// next one, or to the one before if there is none (so that the selection stays valid).
fn window_buffer_do_delete(mode: ModeId, item: ItemData) {
    if mode_tree_current_item(mode) == Some(item) && !mode_tree_down_id(mode, false) {
        // If we were unable to select the item further down we are at
        // the end of the list. Move one element up instead, to make
        // sure that we preserve a valid selection or we risk having
        // the tree build logic reset it to the first item.
        mode_tree_up_id(mode, false);
    }

    if let Some(name) = item_name(mode, item).filter(|name| buffer_exists(name)) {
        paste_free_name(&name);
    }
}

/// Run the command of the mode for the buffer of an item.
fn window_buffer_do_paste(mode: ModeId, client: Option<ClientId>, item: ItemData) {
    let Some(name) = item_name(mode, item).filter(|name| buffer_exists(name)) else {
        return;
    };
    let Some(command) = with_data(mode, |data| data.command.clone()) else {
        return;
    };
    mode_tree_run_command_bytes(client, None, &command, Some(name.as_bytes()));
}

/// While an editor is open, say so in the middle of the screen of the pane.
fn window_buffer_draw_waiting(mode: ModeId) {
    // The editor is copied: the drawing is server code.
    if let Some((pane, Some(editor))) = with_data(mode, |data| (data.pane, data.editor.clone())) {
        editor.draw_waiting(pane);
    }
}

/// The editor of the buffer `name` (its order is `order`) has ended. `text` is the new text, or
/// none if the editor failed.
fn window_buffer_edit_done(mode: ModeId, name: &str, order: u32, text: Option<Vec<u8>>) {
    // The mode does not wait for this editor any more.
    let pane = with_data(mode, |data| {
        data.editor = None;
        data.pane
    });

    let Some(text) = text.filter(|text| !text.is_empty()) else {
        return;
    };
    // The buffer must be the one that was edited, not a new one with the same name.
    let Some(last) = with_paste(|store| {
        store
            .get(name)
            .filter(|pb| pb.order == order)
            .map(|pb| pb.data.last().copied())
    }) else {
        return;
    };

    let mut len = text.len();
    if last.is_some_and(|last| last != b'\n') && text[len - 1] == b'\n' {
        len -= 1;
    }
    if len != 0 {
        paste_replace_bytes(name, &text[..len]);
    }

    if let Some(pane) = pane {
        if window_pane_mode_first_id(pane) == Some(mode) {
            mode_tree_build_id(mode);
            mode_tree_draw_id(mode);
            window_buffer_draw_waiting(mode);
        }
        window_buffer_redraw_pane(pane);
    }
}

fn window_buffer_start_edit(mode: ModeId, item: ItemData, client: Option<ClientId>) {
    if with_data(mode, |data| data.editor.is_some()) != Some(false) {
        return;
    }
    let Some(name) = item_name(mode, item) else {
        return;
    };
    let Some((order, text)) =
        with_paste(|store| store.get(&name).map(|pb| (pb.order, pb.data.clone())))
    else {
        return;
    };

    let editor = ModeEditor::start(client, &text, move |text| {
        window_buffer_edit_done(mode, &name, order, text);
    });
    with_data(mode, |data| data.editor = editor);
}

fn window_buffer_key(
    mode: ModeId,
    client: Option<ClientId>,
    _s: Option<SessionId>,
    _wl: Option<WinlinkId>,
    mut key: key_code,
    mouse: Option<&mouse_event>,
) {
    let Some((pane, editing)) = with_data(mode, |data| (data.pane, data.editor.is_some())) else {
        return;
    };
    let mut finished;

    'out: {
        if paste_is_empty() {
            finished = true;
            break 'out;
        }
        // While an editor is open, only the keys that end the mode are used.
        if editing {
            finished = key == b'q' as u64 || key == b'\x1b' as u64 || key == b'\x03' as u64;
            break 'out;
        }

        finished = mode_tree_key_id(mode, client, &mut key, mouse, None);
        match u8::try_from(key).ok() {
            Some(b'e') => {
                if let Some(item) = mode_tree_current_item(mode) {
                    window_buffer_start_edit(mode, item, client);
                }
            }
            Some(b'd') => {
                if let Some(item) = mode_tree_current_item(mode) {
                    window_buffer_do_delete(mode, item);
                }
                mode_tree_build_id(mode);
            }
            Some(b'D') => {
                mode_tree_each_tagged_id(mode, false, |item| window_buffer_do_delete(mode, item));
                mode_tree_build_id(mode);
            }
            Some(b'P') => {
                mode_tree_each_tagged_id(mode, false, |item| {
                    window_buffer_do_paste(mode, client, item);
                });
                finished = true;
            }
            Some(b'p' | b'\r') => {
                if let Some(item) = mode_tree_current_item(mode) {
                    window_buffer_do_paste(mode, client, item);
                }
                finished = true;
            }
            _ => (),
        }
    }
    // out:
    if finished || paste_is_empty() {
        window_pane_reset_mode_id(pane);
    } else {
        mode_tree_draw_id(mode);
        window_buffer_draw_waiting(mode);
        window_buffer_redraw_pane(pane);
    }
}
