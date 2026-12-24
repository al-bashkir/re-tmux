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

const WINDOW_TREE_DEFAULT_COMMAND: &str = "switch-client -Zt '%%'";
const WINDOW_TREE_DEFAULT_FORMAT: &str = concat!(
    "#{?pane_format,",
    "#{?pane_marked,#[fg=thememagenta],}#{?pane_floating_flag,#[underscore],}",
    "#{pane_current_command}#[fg=themelightgrey]#{pane_flags}",
    "#{?#{&&:#{pane_title},#{!=:#{pane_title},#{host_short}}},: ",
    "\"#{pane_title}\",}",
    "#{?pane_program_state, [#{q/e:pane_program_name} #{pane_program_state}",
    "#{?pane_program_kind, (#{q/e:pane_program_kind}),}],}",
    ",window_format,",
    "#{?window_marked_flag,#[fg=thememagenta],}",
    "#{window_name}#[fg=themelightgrey]#{window_flags}",
    "#{?#{&&:#{==:#{window_panes},1},#{&&:#{pane_title},#{!=:#{pane_title},#{",
    "host_short}}}},: \"#{pane_title}\",}",
    "#{?pane_program_state, [#{q/e:pane_program_name} #{pane_program_state}",
    "#{?pane_program_kind, (#{q/e:pane_program_kind}),}],}",
    ",",
    "#[fg=themelightgrey]#{session_windows} windows",
    "#{?session_grouped, ",
    "(group #{session_group}: ",
    "#{session_group_list}),",
    "}",
    "#{?session_attached, (attached),}",
    "}"
);

const WINDOW_TREE_DEFAULT_KEY_FORMAT: &str = concat!(
    "#{?#{e|<:#{line},10},",
    "#{line}",
    ",#{e|<:#{line},36},",
    "M-#{a:#{e|+:97,#{e|-:#{line},10}}}",
    "}"
);

static WINDOW_TREE_MENU_ITEMS: [menu_item; 12] = [
    menu_item::new("Select", b'\r' as key_code),
    menu_item::new("Expand", keyc::KEYC_RIGHT as key_code),
    menu_item::new("Mark", 'm' as key_code),
    menu_item::new("", KEYC_NONE),
    menu_item::new("Tag", b't' as key_code),
    menu_item::new("Tag All", b'\x14' as key_code),
    menu_item::new("Tag None", b'T' as key_code),
    menu_item::new("", KEYC_NONE),
    menu_item::new("Kill", b'x' as key_code),
    menu_item::new("Kill Tagged", b'X' as key_code),
    menu_item::new("", KEYC_NONE),
    menu_item::new("Cancel", b'q' as key_code),
];

pub static WINDOW_TREE_MODE: window_mode = window_mode {
    name: "tree-mode",
    flags: 0,
    default_format: Some(WINDOW_TREE_DEFAULT_FORMAT),

    ops: ModeOps {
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
        with_screen: mode_tree_with_screen,
    },
};

static WINDOW_TREE_ORDER_SEQ: [sort_order; 4] = [SORT_INDEX, SORT_NAME, SORT_ACTIVITY, SORT_Z];

/// What an item of the tree stands for.
#[derive(Clone, Copy, PartialEq, Eq)]
enum TreeType {
    None,
    Session,
    Window,
    Pane,
}

/// An item of the tree: the session, the index of the winlink and the pane that it names. The item
/// holds IDs and the index, not the objects: `window_tree_pull_item` looks them up when the item is
/// used, so an item of an object that is gone finds nothing.
#[derive(Clone, Copy)]
struct TreeItem {
    type_: TreeType,
    session: SessionId,
    /// The index of the winlink in its session (-1 for a session).
    winlink: i32,
    pane: Option<PaneId>,
}

/// What the tree mode keeps for a pane (`ModeData::Tree`).
pub struct TreeMode {
    pane: PaneId,

    format: Vec<u8>,
    key_format: Vec<u8>,
    command: Vec<u8>,
    squash_groups: bool,
    hide_preview_this_pane: bool,
    preview_is_info: bool,
    prompt_flags: prompt_flags,

    /// The items of the last build. The data of an item of the tree is its place in this list.
    items: Vec<TreeItem>,

    fs: cmd_find_state,
    /// What the first build makes current (the target of the command): none after it.
    type_: TreeType,

    /// The first of the previews that the row of previews shows, from the one of the current
    /// object, and the columns and the number of previews of the last draw.
    offset: i32,

    left: i32,
    right: i32,
    start: u32,
    end: u32,
    each: u32,

    /// The sessions and windows that s and w make now.
    creations: Vec<Creation>,
}

/// A session or window that s or w make, until its command has run.
struct Creation {
    /// The item of the command: the hooks name it, so a session or window that a hook makes is
    /// not taken for the result.
    command: CmdqItemId,
    window: bool,
    made: Option<(SessionId, Option<WindowId>)>,
}

/// Run a function on the data of a tree mode. It gets no call if the mode is gone. The scope of the
/// table lasts for the function only: it calls no server code.
fn with_data<R>(mode: ModeId, f: impl FnOnce(&mut TreeMode) -> R) -> Option<R> {
    with_state(|st| {
        st.modes.with_mut_any(mode, |wme| match &mut wme.mode_data {
            ModeData::Tree(data) => Some(f(data)),
            _ => None,
        })
    })
    .flatten()
}

/// The item of the tree with this data (none if it is not in the last build).
fn item_of(mode: ModeId, item: ItemData) -> Option<TreeItem> {
    with_data(mode, |data| data.items.get(item.number() as usize).copied()).flatten()
}

// The tag of an item says which object it is, and stays the same when the tree is built again. A
// tag has the kind of the object in the top bits and its ID below (C used the pointer of the object).
// The kind is in the bits 61 and 62, so an ID that fits in 61 bits cannot reach `u64::MAX`, the tag
// that nothing has.
const TAG_SESSION: u64 = 1 << 61;
const TAG_WINDOW: u64 = 2 << 61;
const TAG_PANE: u64 = 3 << 61;

/// The tag of an object of a kind: the IDs are counters, so one of 61 bits or more does not happen.
fn tag_of(kind: u64, id: u64) -> u64 {
    debug_assert!(id < 1 << 61, "an ID that does not fit in a tag");
    kind | id
}

fn session_tag(s: SessionId) -> u64 {
    tag_of(TAG_SESSION, u64::from(s.0))
}

fn window_tag(wl: WinlinkId) -> u64 {
    tag_of(TAG_WINDOW, wl.0)
}

fn pane_tag(wp: PaneId) -> u64 {
    tag_of(TAG_PANE, u64::from(wp.0))
}

/// What an item names now (`window_tree_pull_item`): none of them if the object is gone. The
/// winlink and the pane of a session are its current window and the active pane of it, those of a
/// window are its winlink and its active pane.
#[derive(Clone, Copy, Default)]
struct Pulled {
    s: Option<SessionId>,
    wl: Option<WinlinkId>,
    wp: Option<PaneId>,
}

fn window_tree_pull_item(item: &TreeItem) -> Pulled {
    let s = item.session;
    if session_find_id(s.0).is_none() {
        return Pulled::default();
    }

    if item.type_ == TreeType::Session {
        let wl = session_curw(s);
        let wp = wl.and_then(winlink_window).and_then(window_active_id);
        return Pulled { s: Some(s), wl, wp };
    }

    let Some(wl) = session_winlink_at(s, item.winlink) else {
        return Pulled::default();
    };
    let w = winlink_window(wl);
    if item.type_ == TreeType::Window {
        return Pulled {
            s: Some(s),
            wl: Some(wl),
            wp: w.and_then(window_active_id),
        };
    }

    match item
        .pane
        .filter(|&wp| w.is_some_and(|w| window_has_pane_id(w, wp)))
    {
        Some(wp) => Pulled {
            s: Some(s),
            wl: Some(wl),
            wp: Some(wp),
        },
        None => Pulled::default(),
    }
}

/// The name of a session.
fn session_name(s: SessionId) -> Option<String> {
    with_state(|st| st.sessions.with_any(s, |s| s.name.to_string()))
}

/// Add an item to the list of the mode: its data is its place in the list.
fn window_tree_add_item(mode: ModeId, item: TreeItem) -> Option<ItemData> {
    with_data(mode, |data| {
        data.items.push(item);
        ItemData::new(data.items.len() as u64 - 1)
    })
}

/// Take the item that was added last out of the list.
fn window_tree_pop_item(mode: ModeId) {
    with_data(mode, |data| data.items.pop());
}

/// Expand the format of the tree for one item. The tag is the pane, so that a job in the format is
/// run once for each pane and not once for all of the items. The tag is none for a window with no
/// active pane (a pane is taken out of it before the window is destroyed): `FORMAT_NONE`, as in C.
fn window_tree_expand(
    fmt: &[u8],
    tag: Option<PaneId>,
    s: SessionId,
    wl: Option<WinlinkId>,
    wp: Option<PaneId>,
) -> Vec<u8> {
    let tag = tag.map_or(FORMAT_NONE, |tag| (FORMAT_PANE | tag.0) as i32);
    let mut ft = FormatTree::new(None, None, tag, format_flags::empty());
    ft.defaults(None, Some(s), wl, wp);
    ft.expand(fmt)
}

fn window_tree_build_pane(
    mode: ModeId,
    s: SessionId,
    wl: WinlinkId,
    wp: PaneId,
    parent: Option<mode_tree_item_id>,
    format: &[u8],
) {
    let (idx, _) = window_pane_index_id(wp);

    let Some(item) = window_tree_add_item(
        mode,
        TreeItem {
            type_: TreeType::Pane,
            session: s,
            winlink: winlink_idx(wl).unwrap_or(-1),
            pane: Some(wp),
        },
    ) else {
        return;
    };

    let text = window_tree_expand(format, Some(wp), s, Some(wl), Some(wp));
    let name = idx.to_string();

    if let Some(mti) = mode_tree_add_id(
        mode,
        parent,
        item,
        pane_tag(wp),
        name.as_bytes(),
        Some(&text),
        None,
    ) {
        mode_tree_align_id(mode, mti, 1);
    }
}

fn window_tree_filter_pane(s: SessionId, wl: WinlinkId, wp: PaneId, filter: Option<&[u8]>) -> bool {
    let Some(filter) = filter else {
        return true;
    };

    format_true_bytes(&FormatTree::single(
        None,
        filter,
        None,
        Some(s),
        Some(wl),
        Some(wp),
    ))
}

/// Add the window of a winlink and its panes. The result is false if the window has no pane that
/// the filter keeps (the window is not added then).
fn window_tree_build_window(
    mode: ModeId,
    s: SessionId,
    wl: WinlinkId,
    crit: &sort_criteria,
    parent: Option<mode_tree_item_id>,
    filter: Option<&[u8]>,
) -> bool {
    let Some((format, type_, hide, pane)) = with_data(mode, |data| {
        (
            data.format.clone(),
            data.type_,
            data.hide_preview_this_pane,
            data.pane,
        )
    }) else {
        return false;
    };
    let w = winlink_window(wl);

    let Some(item) = window_tree_add_item(
        mode,
        TreeItem {
            type_: TreeType::Window,
            session: s,
            winlink: winlink_idx(wl).unwrap_or(-1),
            pane: None,
        },
    ) else {
        return false;
    };

    let text = window_tree_expand(&format, w.and_then(window_active_id), s, Some(wl), None);
    let name = winlink_idx(wl).unwrap_or(-1).to_string();

    let expanded = !matches!(type_, TreeType::Session | TreeType::Window);

    let mti = mode_tree_add_id(
        mode,
        parent,
        item,
        window_tag(wl),
        name.as_bytes(),
        Some(&text),
        Some(expanded),
    );
    if let Some(mti) = mti {
        mode_tree_align_id(mode, mti, 1);
    }

    let panes: Vec<PaneId> = w
        .map_or_else(Vec::new, |w| sort_get_pane_ids_window(w, crit))
        .into_iter()
        .filter(|&wp| window_tree_filter_pane(s, wl, wp, filter))
        .collect();
    if panes.is_empty() {
        // The window has nothing to show.
        window_tree_pop_item(mode);
        if let Some(mti) = mti {
            mode_tree_remove_id(mode, mti);
        }
        return false;
    }

    for wp in panes {
        if hide && wp == pane {
            continue;
        }
        window_tree_build_pane(mode, s, wl, wp, mti, &format);
    }
    true
}

fn window_tree_build_session(
    mode: ModeId,
    s: SessionId,
    crit: &sort_criteria,
    filter: Option<&[u8]>,
) {
    let Some((format, type_)) = with_data(mode, |data| (data.format.clone(), data.type_)) else {
        return;
    };

    let Some(item) = window_tree_add_item(
        mode,
        TreeItem {
            type_: TreeType::Session,
            session: s,
            winlink: -1,
            pane: None,
        },
    ) else {
        return;
    };

    let tag = session_curw(s)
        .and_then(winlink_window)
        .and_then(window_active_id);
    let text = window_tree_expand(&format, tag, s, None, None);

    let expanded = type_ != TreeType::Session;
    let mti = mode_tree_add_id(
        mode,
        None,
        item,
        session_tag(s),
        session_name(s).unwrap_or_default().as_bytes(),
        Some(&text),
        Some(expanded),
    );

    let l = sort_get_winlink_ids_session(s, crit);
    let mut empty = 0;
    for &wl in &l {
        if !window_tree_build_window(mode, s, wl, crit, mti, filter) {
            empty += 1;
        }
    }
    if empty == l.len() {
        window_tree_pop_item(mode);
        if let Some(mti) = mti {
            mode_tree_remove_id(mode, mti);
        }
    }
}

fn window_tree_build(mode: ModeId, crit: &sort_criteria, tag: &mut u64, filter: Option<&[u8]>) {
    let Some((squash, type_, fs)) = with_data(mode, |data| {
        data.items.clear();
        (data.squash_groups, data.type_, data.fs)
    }) else {
        return;
    };

    let current = fs.s.and_then(session_group_of);
    for s in sort_get_session_ids(crit) {
        if squash && let Some(sg) = session_group_of(s) {
            let first = session_group_session_ids(&sg).next();
            let in_current = current.as_ref() == Some(&sg);
            if (in_current && Some(s) != fs.s) || (!in_current && Some(s) != first) {
                continue;
            }
        }
        window_tree_build_session(mode, s, crit, filter);
    }

    match type_ {
        TreeType::None => (),
        TreeType::Session => *tag = fs.s.map_or(0, session_tag),
        TreeType::Window => *tag = fs.wl.map_or(0, window_tag),
        TreeType::Pane => {
            let single = fs
                .wl
                .and_then(winlink_window)
                .is_some_and(|w| window_count_panes_id(w, true) == 1);
            *tag = if single {
                fs.wl.map_or(0, window_tag)
            } else {
                fs.wp.map_or(0, pane_tag)
            };
        }
    }
}

/// The label in the middle of a preview (the result of `tree-mode-preview-format`), in a box.
fn window_tree_draw_label(
    ctx: &mut TreeCtx<'_>,
    px: u32,
    py: u32,
    sx: u32,
    sy: u32,
    border_gc: &grid_cell,
    label_gc: &grid_cell,
    label: &[u8],
) {
    if sx < 5 || sy < 3 {
        return;
    }
    let orig_label = until_nul(label);
    let mut label = orig_label.to_vec();
    let mut width = format_width(&label);
    if width > sx - 4 {
        label = format_trim_left(orig_label, sx - 4);
        width = format_width(&label);
    }
    if width == 0 || width > sx - 4 {
        return;
    }
    let ox = (sx - width).div_ceil(2);
    let oy = sy.div_ceil(2);

    ctx.cursor_move((px + ox - 2) as i32, (py + oy - 1) as i32);
    ctx.draw_box(width + 4, 3, border_gc);
    ctx.cursor_move((px + ox - 1) as i32, (py + oy) as i32);
    ctx.clear_characters(width + 2, border_gc.bg as u32);
    ctx.cursor_move((px + ox) as i32, (py + oy) as i32);
    ctx.draw_format(label_gc, width, &label, 0);
}

/// The cell of the borders of the preview of the pane of the tree: the style
/// `tree-mode-border-style` of its window.
fn window_tree_border_cell(pane: PaneId) -> grid_cell {
    pane_window_id(pane).map_or(GRID_DEFAULT_CELL, |w| {
        tree_style_cell_of(StyleOwner::Window(w), "tree-mode-border-style", None)
    })
}

/// A string option of a window or of a pane (here or in a parent).
fn window_tree_string_option(owner: StyleOwner, name: &str) -> Vec<u8> {
    with_state(|st| match owner {
        StyleOwner::Window(w) => st
            .windows
            .with_any(w, |w| w.options.as_deref().map(|o| o.string(name))),
        StyleOwner::Pane(wp) => st
            .panes
            .with_any(wp, |wp| wp.options.as_deref().map(|o| o.string(name))),
    })
    .flatten()
    .unwrap_or_default()
}

/// One preview of a row of previews: a window of a session, or a pane of a window.
struct Strip {
    /// The tag of the format tree of the preview.
    tag: i32,
    /// The object whose options give the styles and the format of the label.
    owner: StyleOwner,
    s: SessionId,
    wl: WinlinkId,
    /// The pane for the formats (none for a window).
    wp: Option<PaneId>,
    /// The pane that the preview shows.
    preview: Option<PaneId>,
}

/// Draw a row of previews, `sx` by `sy` cells at the cursor, with the preview of the current one
/// in view and the arrows that scroll the row. The place of the previews goes to the data of the
/// mode, for the mouse.
fn window_tree_draw_strip(
    mode: ModeId,
    ctx: &mut TreeCtx<'_>,
    sx: u32,
    sy: u32,
    strip: &[Strip],
    current: u32,
) {
    let (cx, cy) = ctx.cursor();

    let total = strip.len() as u32;
    if total == 0 {
        return;
    }
    let visible = if sx / total < 24 {
        (sx / 24).max(1)
    } else {
        total
    };

    let (mut start, mut end) = if current < visible {
        (0, visible)
    } else if current >= total - visible {
        (total - visible, total)
    } else {
        let start = current - (visible / 2);
        (start, start + visible)
    };

    let Some((pane, mut offset)) = with_data(mode, |data| (data.pane, data.offset)) else {
        return;
    };
    if offset < -(start as i32) {
        offset = -(start as i32);
    }
    if offset > (total - end) as i32 {
        offset = (total - end) as i32;
    }
    with_data(mode, |data| data.offset = offset);
    // As C: the unsigned sum wraps.
    start = start.wrapping_add_signed(offset);
    end = end.wrapping_add_signed(offset);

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

    let edge_gc = window_tree_border_cell(pane);
    if left {
        ctx.cursor_move((cx + 2) as i32, cy as i32);
        ctx.vline_cell(sy, &edge_gc);
        ctx.cursor_move(cx as i32, (cy + sy / 2) as i32);
        ctx.puts(&edge_gc, "<");
    }
    if right {
        ctx.cursor_move((cx + sx - 3) as i32, cy as i32);
        ctx.vline_cell(sy, &edge_gc);
        ctx.cursor_move((cx + sx - 1) as i32, (cy + sy / 2) as i32);
        ctx.puts(&edge_gc, ">");
    }
    with_data(mode, |data| {
        data.left = if left { (cx + 2) as i32 } else { -1 };
        data.right = if right { (cx + sx - 3) as i32 } else { -1 };
        data.start = start;
        data.end = end;
        data.each = each;
    });

    let shown = strip
        .iter()
        .enumerate()
        .skip(start as usize)
        .take(end.saturating_sub(start) as usize);
    for (loop_, entry) in shown {
        let loop_ = loop_ as u32;
        let i = loop_ - start;

        let mut ft = FormatTree::new(None, None, entry.tag, format_flags::empty());
        ft.defaults(None, Some(entry.s), Some(entry.wl), entry.wp);

        let gc = tree_style_cell_of(entry.owner, "tree-mode-border-style", Some(&mut ft));
        let mut label_gc =
            tree_style_cell_of(entry.owner, "tree-mode-preview-style", Some(&mut ft));
        label_gc.bg = gc.bg;

        let offset = if left { 3 + (i * each) } else { i * each };
        let width = if loop_ == end - 1 {
            each + remaining
        } else {
            each - 1
        };

        ctx.cursor_move((cx + offset) as i32, cy as i32);
        if let Some(preview) = entry.preview {
            ctx.preview(preview, width, sy);
        }

        let format = window_tree_string_option(entry.owner, "tree-mode-preview-format");
        if !until_nul(&format).is_empty() {
            let label = ft.expand(&format);
            if !until_nul(&label).is_empty() {
                window_tree_draw_label(ctx, cx + offset, cy, width, sy, &gc, &label_gc, &label);
            }
        }

        if loop_ != end - 1 {
            ctx.cursor_move((cx + offset + width) as i32, cy as i32);
            ctx.vline_cell(sy, &gc);
        }
    }
}

/// Draw the windows of a session, one preview for each.
fn window_tree_draw_session(mode: ModeId, s: SessionId, ctx: &mut TreeCtx<'_>, sx: u32, sy: u32) {
    let curw = session_curw(s);
    let mut current = 0;
    let mut strip = Vec::new();
    for (n, wl) in session_winlink_ids(s).enumerate() {
        if Some(wl) == curw && current == 0 {
            current = n as u32 + 1;
        }
        let Some(w) = winlink_window(wl) else {
            continue;
        };
        strip.push(Strip {
            tag: (FORMAT_WINDOW | w.0) as i32,
            owner: StyleOwner::Window(w),
            s,
            wl,
            wp: None,
            preview: window_active_id(w),
        });
    }
    // The place of the current window in the row: `current` holds it plus one, or none.
    let current = if current == 0 {
        strip.len() as u32
    } else {
        current - 1
    };
    window_tree_draw_strip(mode, ctx, sx, sy, &strip, current);
}

/// Draw the panes of a window, one preview for each (but not the pane of the tree, if the
/// previews hide it).
fn window_tree_draw_window(
    mode: ModeId,
    s: SessionId,
    wl: WinlinkId,
    ctx: &mut TreeCtx<'_>,
    sx: u32,
    sy: u32,
) {
    let Some(w) = winlink_window(wl) else {
        return;
    };
    let Some((hide, pane)) = with_data(mode, |data| (data.hide_preview_this_pane, data.pane))
    else {
        return;
    };

    let panes: Vec<PaneId> = window_pane_ids_of(w, PaneList::Panes)
        .into_iter()
        .filter(|&wp| !(hide && wp == pane))
        .collect();
    let active = window_active_id(w);
    let current = panes
        .iter()
        .position(|&wp| Some(wp) == active)
        .unwrap_or(panes.len()) as u32;
    let strip: Vec<Strip> = panes
        .into_iter()
        .map(|wp| Strip {
            tag: (FORMAT_PANE | wp.0) as i32,
            owner: StyleOwner::Pane(wp),
            s,
            wl,
            wp: Some(wp),
            preview: Some(wp),
        })
        .collect();
    window_tree_draw_strip(mode, ctx, sx, sy, &strip, current);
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
    window_tree_info_row!(
        "Program      ",
        "#{?pane_program_state,",
        "#{?pane_program_name,#{q/e:pane_program_name} ,}",
        "[#{pane_program_state}#{?pane_program_kind, (#{q/e:pane_program_kind}),}]",
        "#{?pane_program_message,: #{q/e:pane_program_message},}",
        ",not set}"
    ),
    window_tree_info_row!("Path         ", "#{pane_current_path}"),
    window_tree_info_row!("TTY          ", "#{pane_tty}"),
    window_tree_info_row!(
        "Position     ",
        "#{pane_x},#{pane_y} #{pane_width}x#{pane_height}"
    ),
    window_tree_info_row!("Mode         ", "#{?pane_in_mode,#{pane_mode},none}"),
    window_tree_info_row!(
        "Command Line ",
        "#{?#{!=:#{pane_command_line},},#{q/e:pane_command_line},not set}"
    ),
    window_tree_info_row!(
        "Command Start",
        "#{?#{t:pane_command_start_time},#{t:pane_command_start_time},never}"
    ),
    window_tree_info_row!(
        "Command End  ",
        "#{?#{t:pane_command_end_time},#{t:pane_command_end_time},never}",
        "#{?#{!=:#{pane_command_status},}, ",
        "#[fg=themelightgrey](status #{pane_command_status})#[default],}"
    ),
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
        window_tree_flag!("piped", "pane_pipe"),
        " ",
        window_tree_flag!("running", "pane_command_running")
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
fn window_tree_draw_info(pane: PaneId, item: &TreeItem, ctx: &mut TreeCtx<'_>, sx: u32, sy: u32) {
    let (cx, cy) = ctx.cursor();

    let Pulled {
        s: Some(s),
        wl,
        wp: Some(wp),
    } = window_tree_pull_item(item)
    else {
        return;
    };

    let mut groups: Vec<&[&str]> = Vec::with_capacity(3);
    if item.type_ == TreeType::Pane {
        groups.push(WINDOW_TREE_PANE_INFO_LINES);
    }
    if matches!(item.type_, TreeType::Pane | TreeType::Window) {
        groups.push(WINDOW_TREE_WINDOW_INFO_LINES);
    }
    groups.push(WINDOW_TREE_SESSION_INFO_LINES);

    let mut ft = FormatTree::new(None, None, FORMAT_NONE, format_flags::empty());
    ft.defaults(None, Some(s), wl, Some(wp));

    let mut i: u32 = 0;
    'groups: for (j, lines) in groups.iter().enumerate() {
        if j != 0 {
            if i == sy {
                break;
            }
            let mut gc = window_tree_border_cell(pane);
            ctx.cursor_move(cx as i32, (cy + i) as i32);
            ctx.hline_cell(sx, &gc);
            if sx > 14 {
                gc.attr |= grid_attr::GRID_ATTR_CHARSET;
                ctx.cursor_move((cx + 14) as i32, (cy + i) as i32);
                ctx.putc(&gc, b'n');
            }
            i += 1;
        }
        for line in *lines {
            if i == sy {
                break 'groups;
            }
            let expanded = ft.expand(line.as_bytes());
            ctx.cursor_move(cx as i32, (cy + i) as i32);
            // The bytes go to the screen as they are: it drops a byte that is not UTF-8.
            ctx.draw_format(&GRID_DEFAULT_CELL, sx, until_nul(&expanded), 0);
            i += 1;
        }
        if i == sy {
            break;
        }
    }
    if sx > 14 && i < sy {
        let gc = window_tree_border_cell(pane);
        ctx.cursor_move((cx + 14) as i32, (cy + i) as i32);
        ctx.vline_cell(sy - i, &gc);
    }
}

fn window_tree_draw(mode: ModeId, item: ItemData, ctx: &mut TreeCtx<'_>, sx: u32, sy: u32) {
    let Some(item) = item_of(mode, item) else {
        return;
    };
    let Pulled {
        s,
        wl,
        wp: Some(wp),
    } = window_tree_pull_item(&item)
    else {
        return;
    };
    let Some((pane, hide, info)) = with_data(mode, |data| {
        (data.pane, data.hide_preview_this_pane, data.preview_is_info)
    }) else {
        return;
    };

    if info {
        window_tree_draw_info(pane, &item, ctx, sx, sy);
        return;
    }

    match item.type_ {
        TreeType::None => (),
        TreeType::Session => {
            if let Some(s) = s {
                window_tree_draw_session(mode, s, ctx, sx, sy);
            }
        }
        TreeType::Window => {
            if let (Some(s), Some(wl)) = (s, wl) {
                window_tree_draw_window(mode, s, wl, ctx, sx, sy);
            }
        }
        TreeType::Pane => {
            if !hide || wp != pane {
                ctx.preview(wp, sx, sy);
            }
        }
    }
}

/// The name of the foreground process of the terminal of a pane, as the system gives it (the
/// command line up to its first NUL byte): none if the pane is gone or the system has no name.
fn pane_foreground_name(wp: PaneId) -> Option<Vec<u8>> {
    with_state(|st| {
        st.panes.with_any(wp, |wp| {
            wp.pty()
                .and_then(|fd| crate::osdep::process_name_of(fd, wp.tty))
        })
    })
    .flatten()
}

fn window_tree_search(mode: ModeId, item: ItemData, ss: &[u8], icase: bool) -> bool {
    let Some(item) = item_of(mode, item) else {
        return false;
    };
    let p = window_tree_pull_item(&item);

    match item.type_ {
        TreeType::None => false,
        TreeType::Session => p
            .s
            .and_then(|s| with_state(|st| st.sessions.with_any(s, |s| s.name.as_bytes().to_vec())))
            .is_some_and(|name| mode_tree_find(&name, ss, icase)),
        TreeType::Window => {
            let name =
                p.s.and(p.wl).and_then(winlink_window).and_then(|w| {
                    with_state(|st| st.windows.with_any(w, |w| w.name_bytes().to_vec()))
                });
            name.is_some_and(|name| mode_tree_find(&name, ss, icase))
        }
        TreeType::Pane => {
            let (Some(_), Some(_), Some(wp)) = (p.s, p.wl, p.wp) else {
                return false;
            };
            // The command of the foreground process, not the name that the format gives.
            match pane_foreground_name(wp) {
                Some(cmd) if !cmd.is_empty() => mode_tree_find(&cmd, ss, icase),
                _ => false,
            }
        }
    }
}

/// Swap the windows of two winlinks of one session, so they change places in the tree.
fn window_tree_swap(
    mode: ModeId,
    cur_itemdata: ItemData,
    other_itemdata: ItemData,
    crit: &sort_criteria,
) -> bool {
    let (Some(cur), Some(other)) = (item_of(mode, cur_itemdata), item_of(mode, other_itemdata))
    else {
        return false;
    };
    if cur.type_ != other.type_ || cur.type_ != TreeType::Window {
        return false;
    }

    let (cur, other) = (window_tree_pull_item(&cur), window_tree_pull_item(&other));
    let (Some(cur_session), Some(cur_winlink), Some(other_session), Some(other_winlink)) =
        (cur.s, cur.wl, other.s, other.wl)
    else {
        return false;
    };
    if cur_session != other_session {
        return false;
    }

    // Swapping indexes would not swap positions in the tree, so prevent swapping to avoid
    // confusing the user.
    if sort_would_window_tree_swap_ids(crit, cur_winlink, other_winlink) {
        return false;
    }

    winlink_swap_windows_id(other_winlink, cur_winlink);

    let curw = session_curw(cur_session);
    if curw == Some(cur_winlink) {
        session_set_current_id(cur_session, Some(other_winlink));
    } else if curw == Some(other_winlink) {
        session_set_current_id(cur_session, Some(cur_winlink));
    }
    session_group_synchronize_from(cur_session);
    server_redraw_session_group_id(cur_session);
    recalculate_sizes();

    true
}

const WINDOW_TREE_HELP_LINES: [&str; 16] = [
    "#[fg=themelightgrey]          s #[#{E:tree-mode-border-style},acs]x#[default] Create a new session",
    "#[fg=themelightgrey]          w #[#{E:tree-mode-border-style},acs]x#[default] Create a new window",
    "#[fg=themelightgrey]          R #[#{E:tree-mode-border-style},acs]x#[default] Rename selected item or pane title",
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

/// The set of functions that the tree of the tree mode calls.
struct TreeOps;

impl ModeTreeOps for TreeOps {
    fn build(&self, mode: ModeId, crit: &mut sort_criteria, tag: &mut u64, filter: Option<&[u8]>) {
        window_tree_build(mode, crit, tag, filter);
    }

    fn has_draw(&self) -> bool {
        true
    }

    fn draw(&self, mode: ModeId, item: ItemData, ctx: &mut TreeCtx<'_>, sx: u32, sy: u32) {
        window_tree_draw(mode, item, ctx, sx, sy);
    }

    fn search(&self, mode: ModeId, item: ItemData, text: &[u8], icase: bool) -> Option<bool> {
        Some(window_tree_search(mode, item, text, icase))
    }

    fn menu(&self, mode: ModeId, client: Option<ClientId>, key: key_code) {
        let Some(pane) = with_data(mode, |data| data.pane) else {
            return;
        };
        if window_pane_mode_first_id(pane) == Some(mode) {
            window_tree_key(mode, client, None, None, key, None);
        }
    }

    fn key(&self, mode: ModeId, item: ItemData, line: u32) -> Option<key_code> {
        let Some(key_format) = with_data(mode, |data| data.key_format.clone()) else {
            return Some(KEYC_NONE);
        };
        let item = item_of(mode, item);

        let mut ft = FormatTree::new(None, None, FORMAT_NONE, format_flags::empty());
        let p = item.map_or_else(Pulled::default, |item| window_tree_pull_item(&item));
        match item.map(|item| item.type_) {
            Some(TreeType::Session) => ft.defaults(None, p.s, None, None),
            Some(TreeType::Window) => ft.defaults(None, p.s, p.wl, None),
            _ => ft.defaults(None, p.s, p.wl, p.wp),
        }
        ft.add("line", line);

        Some(key_string_lookup_string(&ft.expand(&key_format)))
    }

    fn swap(
        &self,
        mode: ModeId,
        a: ItemData,
        b: ItemData,
        crit: &mut sort_criteria,
    ) -> Option<bool> {
        Some(window_tree_swap(mode, a, b, crit))
    }

    fn sort(&self, crit: &mut sort_criteria) {
        sort_use_order_seq(crit, &WINDOW_TREE_ORDER_SEQ);
    }

    fn help(&self) -> Option<(u32, &'static str, &'static [&'static str])> {
        Some((51, "item", &WINDOW_TREE_HELP_LINES))
    }
}

fn window_tree_init(
    mode: ModeId,
    _item: Option<CmdqItemId>,
    fs: Option<cmd_find_state>,
    args: Option<&args>,
) -> bool {
    let Some(pane) = with_state(|st| st.modes.with_any(mode, |wme| wme.pane)) else {
        return false;
    };

    let has = |flag: u8| args.is_some_and(|args| args.has(flag));
    let type_ = if has(b's') {
        TreeType::Session
    } else if has(b'w') {
        TreeType::Window
    } else {
        TreeType::Pane
    };
    let command = args
        .filter(|args| args.count() != 0)
        .and_then(|args| args.string(0))
        .map_or_else(
            || WINDOW_TREE_DEFAULT_COMMAND.as_bytes().to_vec(),
            |command| command.to_bytes().to_vec(),
        );
    let data = TreeMode {
        pane,
        format: mode_tree_flag_or_default(args, b'F', WINDOW_TREE_DEFAULT_FORMAT),
        key_format: mode_tree_flag_or_default(args, b'K', WINDOW_TREE_DEFAULT_KEY_FORMAT),
        command,
        squash_groups: !has(b'G'),
        hide_preview_this_pane: has(b'h'),
        preview_is_info: has(b'i'),
        prompt_flags: if has(b'y') {
            prompt_flags::PROMPT_ACCEPT
        } else {
            prompt_flags::empty()
        },
        items: Vec::new(),
        fs: fs.unwrap_or_default(),
        type_,
        offset: 0,
        left: 0,
        right: 0,
        start: 0,
        end: 0,
        each: 0,
        creations: Vec::new(),
    };
    with_state(|st| {
        st.modes.with_mut_any(mode, |wme| {
            wme.mode_data = ModeData::Tree(Box::new(data));
        })
    });

    if !mode_tree_start_ops(
        mode,
        pane,
        args,
        Rc::new(TreeOps),
        WINDOW_TREE_MENU_ITEMS.as_slice(),
    ) {
        return false;
    }
    mode_tree_zoom_id(mode, args);
    mode_tree_view_name_id(mode, if has(b'i') { "info" } else { "preview" });

    mode_tree_build_id(mode);
    mode_tree_draw_id(mode);

    with_data(mode, |data| data.type_ = TreeType::None);

    true
}

fn window_tree_free(mode: ModeId) {
    let data = with_state(|st| {
        st.modes.with_mut_any(mode, |wme| {
            std::mem::replace(&mut wme.mode_data, ModeData::None)
        })
    });
    if !matches!(data, Some(ModeData::Tree(_))) {
        return;
    }

    mode_tree_free_id(mode);
}

fn window_tree_resize(mode: ModeId, sx: u32, sy: u32) {
    mode_tree_resize_id(mode, sx, sy);
}

fn window_tree_update(mode: ModeId) {
    mode_tree_build_id(mode);
    mode_tree_draw_id(mode);
    if let Some(pane) = with_data(mode, |data| data.pane) {
        mode_tree_redraw_pane(pane);
    }
}

/// The target of the command for an item (the name that replaces `%%`) and the find state that
/// the command starts with (`window_tree_get_target`). It is none if the object is gone.
fn window_tree_get_target(item: &TreeItem) -> Option<(Vec<u8>, cmd_find_state)> {
    let p = window_tree_pull_item(item);

    // The session ID, not the name: a name can be empty or have a ':' or a '.'.
    let target = match item.type_ {
        TreeType::None => None,
        TreeType::Session => p.s.map(|s| format!("${}:", s.0)),
        TreeType::Window => match (p.s, p.wl.and_then(winlink_idx)) {
            (Some(s), Some(idx)) => Some(format!("${}:{idx}.", s.0)),
            _ => None,
        },
        TreeType::Pane => match (p.s, p.wl.and_then(winlink_idx), p.wp) {
            (Some(s), Some(idx), Some(wp)) => Some(format!("${}:{idx}.%{}", s.0, wp.0)),
            _ => None,
        },
    }?;

    let fs = match (p.wl, p.wp) {
        (Some(wl), Some(wp)) => cmd_find_state::from_winlink_pane(wl, wp, cmd_find_flags::empty()),
        _ => cmd_find_state::cleared(cmd_find_flags::empty()),
    };
    Some((target.into_bytes(), fs))
}

/// Run the command that was typed for the item, behind the commands of the items before it
/// (`after` is the last of them).
fn window_tree_command_each(
    mode: ModeId,
    item: ItemData,
    client: Option<ClientId>,
    entered: &[u8],
    after: &mut Option<CmdqItemId>,
) {
    let Some(item) = item_of(mode, item) else {
        return;
    };
    if let Some((name, fs)) = window_tree_get_target(&item)
        && let Some(last) = mode_tree_run_command_after(client, Some(&fs), entered, &name, *after)
    {
        *after = Some(last);
    }
}

/// Build the tree again after the queued commands have run, if the mode is still there. The
/// callback goes behind `after`, or at the end of the queue of the client.
fn window_tree_queue_done(client: Option<ClientId>, mode: ModeId, after: Option<CmdqItemId>) {
    let item = cmdq_new_callback("window_tree_command_done", move |_| {
        if let Some(pane) = with_data(mode, |data| data.pane) {
            mode_tree_build_id(mode);
            mode_tree_draw_id(mode);
            mode_tree_redraw_pane(pane);
        }
        cmd_retval::CMD_RETURN_NORMAL
    });
    match after {
        Some(after) => cmdq_insert_after_id(after, item),
        None => cmdq_append_id(client, item),
    };
}

/// s and w: make a session, or a window after the window of the item, and select it. The command
/// goes right after the running item of the queue, so it is done before the next key.
fn window_tree_create(mode: ModeId, client: Option<ClientId>, item: &TreeItem, window: bool) {
    let (command, fs, event) = if window {
        let p = window_tree_pull_item(item);
        let (Some(s), Some(wl), Some(wp)) = (p.s, p.wl, p.wp) else {
            return;
        };
        let Some(idx) = winlink_idx(wl) else {
            return;
        };
        let fs = cmd_find_state::from_winlink_pane(wl, wp, cmd_find_flags::empty());
        let command = format!("new-window -ad -t ${}:{idx}", s.0);
        (command, Some(fs), "after-new-window")
    } else {
        ("new-session -d".to_string(), None, "after-new-session")
    };
    // The text has only numbers, so it parses.
    let Ok(cmdlist) = cmd_parse_bytes(command.as_bytes(), None) else {
        return;
    };
    let state = cmdq_state::new(fs.as_ref(), None, cmdq_state_flags::empty());
    let command = cmdq_new_commands(&cmdlist, Some(&Rc::new(state)));

    let sink = events_add_sink(event, window_tree_created, id_bits(mode));
    with_data(mode, |data| {
        data.creations.push(Creation {
            command,
            window,
            made: None,
        });
    });

    let last = match cmdq_running_in(client) {
        Some(running) => cmdq_insert_after_id(running, command),
        None => cmdq_append_id(client, command),
    };
    // A callback of its own, so that it runs also if the command fails.
    let done = cmdq_new_callback("window_tree_create_done", move |_| {
        events_remove_sink(sink);
        window_tree_create_done(mode, command);
        cmd_retval::CMD_RETURN_NORMAL
    });
    if let Some(last) = last {
        cmdq_insert_after_id(last, done);
    }
}

/// The hook of new-session or new-window: keep what the command of a creation made.
fn window_tree_created(_name: &str, ep: &event_payload, data: *mut c_void) {
    let mode: ModeId = id_from_bits(data);
    let Some(item) = event_payload_get_cmdq_item_id(ep, "_cmdq_item") else {
        return;
    };
    let Some(fs) = event_payload_get_target(ep, cmd_find_flags::empty()) else {
        return;
    };
    let Some(s) = fs.s else {
        return;
    };
    with_data(mode, |data| {
        if let Some(c) = data.creations.iter_mut().find(|c| c.command == item) {
            c.made = Some((s, fs.w.filter(|_| c.window)));
        }
    });
}

/// The command of a creation has run: build the tree again and select what it made, closed. A
/// mode that is gone does nothing.
fn window_tree_create_done(mode: ModeId, command: CmdqItemId) {
    let Some((pane, creation)) = with_data(mode, |data| {
        let i = data.creations.iter().position(|c| c.command == command);
        (data.pane, i.map(|i| data.creations.remove(i)))
    }) else {
        return;
    };
    mode_tree_build_id(mode);
    if let Some(creation) = creation
        && let Some((s, w)) = creation.made
        && session_exists(s)
    {
        if !creation.window {
            if mode_tree_set_current_id(mode, session_tag(s)) {
                mode_tree_collapse_current_id(mode);
            }
        } else {
            mode_tree_expand_id(mode, session_tag(s));
            mode_tree_set_current_id(mode, session_tag(s));
            let wl = w
                .and_then(|w| cmd_find_state::from_session_window(s, w, cmd_find_flags::empty()))
                .and_then(|fs| fs.wl);
            if let Some(wl) = wl
                && mode_tree_set_current_id(mode, window_tag(wl))
            {
                mode_tree_collapse_current_id(mode);
            }
        }
    }
    mode_tree_draw_id(mode);
    mode_tree_redraw_pane(pane);
}

/// The prompt that asks for a command to run for each tagged item.
struct CommandPrompt {
    mode: ModeId,
}

impl PromptHandler for CommandPrompt {
    fn input(
        &self,
        client: Option<ClientId>,
        text: Option<&[u8]>,
        _key: prompt_key_result,
    ) -> prompt_result {
        let Some(text) = text.filter(|text| !text.is_empty()) else {
            return prompt_result::PROMPT_CLOSE;
        };
        if with_data(self.mode, |_| ()).is_none() {
            return prompt_result::PROMPT_CLOSE;
        }

        let mut after = None;
        mode_tree_each_tagged_id(self.mode, true, |item| {
            window_tree_command_each(self.mode, item, client, text, &mut after);
        });
        window_tree_queue_done(client, self.mode, after);

        prompt_result::PROMPT_CLOSE
    }
}

/// The prompt that asks for the new name of a session or window, or the new title of a pane.
struct RenamePrompt {
    mode: ModeId,
    /// The command without its last argument, which is the text of the prompt.
    command: String,
    /// A title can be empty, a name cannot.
    accept_empty: bool,
}

impl PromptHandler for RenamePrompt {
    fn input(
        &self,
        client: Option<ClientId>,
        text: Option<&[u8]>,
        _key: prompt_key_result,
    ) -> prompt_result {
        let Some(text) = text.filter(|text| self.accept_empty || !text.is_empty()) else {
            return prompt_result::PROMPT_CLOSE;
        };
        if with_data(self.mode, |_| ()).is_none() {
            return prompt_result::PROMPT_CLOSE;
        }

        let mut line = format!("{} ", self.command).into_bytes();
        line.extend_from_slice(&args_escape_bytes(text));
        // The text is one escaped argument, so the line always parses.
        let mut after = None;
        if let Ok(cmdlist) = cmd_parse_bytes(&line, None) {
            let state = cmdq_state::new(None, None, cmdq_state_flags::empty());
            after = cmdq_append_list(client, &cmdlist, &Rc::new(state));
        }
        window_tree_queue_done(client, self.mode, after);

        prompt_result::PROMPT_CLOSE
    }
}

/// Open the prompt that renames the item. It is not opened if the item names nothing now.
fn window_tree_rename(mode: ModeId, client: Option<ClientId>, item: &TreeItem) {
    let p = window_tree_pull_item(item);
    let Some(wp) = p.wp else {
        return;
    };
    let (prompt, input, command) = match item.type_ {
        TreeType::None => return,
        TreeType::Session => {
            let Some((s, name)) = p.s.and_then(|s| Some((s, session_name(s)?))) else {
                return;
            };
            (
                "(session name) ",
                name.into_bytes(),
                format!("rename-session -nt ${} --", s.0),
            )
        }
        TreeType::Window => {
            let Some((w, name)) = p.wl.and_then(winlink_window).and_then(|w| {
                let name = with_state(|st| st.windows.with_any(w, |w| w.name_bytes().to_vec()))?;
                Some((w, name))
            }) else {
                return;
            };
            (
                "(window name) ",
                name,
                format!("rename-window -nt @{} --", w.0),
            )
        }
        TreeType::Pane => {
            let Some(title) = with_state(|st| st.panes.with_any(wp, |p| p.base.title().to_vec()))
            else {
                return;
            };
            (
                "(pane title) ",
                title,
                format!("select-pane -nt %{} -T", wp.0),
            )
        }
    };
    mode_tree_set_prompt_id(
        mode,
        client,
        prompt.as_bytes(),
        &input,
        prompt_type::PROMPT_TYPE_COMMAND,
        prompt_flags::PROMPT_NOFORMAT,
        Rc::new(RenamePrompt {
            mode,
            command,
            accept_empty: item.type_ == TreeType::Pane,
        }),
    );
}

/// Kill the object of an item.
fn window_tree_kill_each(mode: ModeId, item: ItemData) {
    let Some(item) = item_of(mode, item) else {
        return;
    };
    let p = window_tree_pull_item(&item);

    match item.type_ {
        TreeType::None => (),
        TreeType::Session => {
            if let Some(s) = p.s {
                server_destroy_session_id(s);
                session_destroy_id(s, true, "window_tree_kill_each");
            }
        }
        TreeType::Window => {
            if let Some(w) = p.wl.and_then(winlink_window) {
                server_kill_window_id(w, false);
            }
        }
        TreeType::Pane => {
            if let Some(wp) = p.wp {
                server_kill_pane_id(wp);
            }
        }
    }
}

/// The prompt that asks if the current item (or the tagged ones) should be killed: the answer is
/// `y` and nothing else.
struct KillPrompt {
    mode: ModeId,
    tagged: bool,
}

impl PromptHandler for KillPrompt {
    fn input(
        &self,
        client: Option<ClientId>,
        text: Option<&[u8]>,
        _key: prompt_key_result,
    ) -> prompt_result {
        if with_data(self.mode, |_| ()).is_none() || !matches!(text, Some(b"y" | b"Y")) {
            return prompt_result::PROMPT_CLOSE;
        }

        if self.tagged {
            mode_tree_each_tagged_id(self.mode, true, |item| {
                window_tree_kill_each(self.mode, item);
            });
        } else if let Some(item) = mode_tree_current_item(self.mode) {
            window_tree_kill_each(self.mode, item);
        }
        server_renumber_all();

        window_tree_queue_done(client, self.mode, None);

        prompt_result::PROMPT_CLOSE
    }
}

/// A click on the preview: the key that it stands for.
fn window_tree_mouse(mode: ModeId, key: key_code, mut x: u32, item: Option<ItemData>) -> key_code {
    if key != KEYC_MOUSEDOWN1_PANE {
        return KEYC_NONE;
    }
    let Some((left, right, start, end, each)) = with_data(mode, |data| {
        (data.left, data.right, data.start, data.end, data.each)
    }) else {
        return KEYC_NONE;
    };

    if left != -1 && x <= left as u32 {
        return '<' as key_code;
    }
    if right != -1 && x >= right as u32 {
        return '>' as key_code;
    }

    if left != -1 {
        x -= left as u32;
    } else {
        x = x.saturating_sub(1);
    }
    if x == 0 || end == 0 {
        x = 0;
    } else {
        x /= each;
        if start.wrapping_add(x) >= end {
            x = end - 1;
        }
    }

    let Some(item) = item.and_then(|item| item_of(mode, item)) else {
        return KEYC_NONE;
    };
    let p = window_tree_pull_item(&item);
    if item.type_ == TreeType::Session {
        let Some(s) = p.s else {
            return KEYC_NONE;
        };
        mode_tree_expand_current_id(mode);

        let mut wl = p.wl;
        for (loop_, wl_) in session_winlink_ids(s).enumerate() {
            wl = Some(wl_);
            if loop_ as u32 == start.wrapping_add(x) {
                break;
            }
        }
        if let Some(wl) = wl {
            mode_tree_set_current_id(mode, window_tag(wl));
        }
        return '\r' as key_code;
    }
    if item.type_ == TreeType::Window {
        let Some(w) = p.wl.and_then(winlink_window) else {
            return KEYC_NONE;
        };
        mode_tree_expand_current_id(mode);

        let mut wp = p.wp;
        for (loop_, wp_) in window_pane_ids_of(w, PaneList::Panes)
            .into_iter()
            .enumerate()
        {
            wp = Some(wp_);
            if loop_ as u32 == start.wrapping_add(x) {
                break;
            }
        }
        if let Some(wp) = wp {
            mode_tree_set_current_id(mode, pane_tag(wp));
        }
        return '\r' as key_code;
    }
    KEYC_NONE
}

/// Open the prompt that asks if the current item should be killed. It is not opened if the item
/// names nothing now.
fn window_tree_prompt_kill(mode: ModeId, client: Option<ClientId>, item: &TreeItem) {
    let p = window_tree_pull_item(item);
    let prompt = match item.type_ {
        TreeType::None => None,
        TreeType::Session => {
            p.s.and_then(session_name)
                .map(|name| format!("Kill session {name}? "))
        }
        TreeType::Window => {
            p.wl.and_then(winlink_idx)
                .map(|idx| format!("Kill window {idx}? "))
        }
        TreeType::Pane => {
            p.wp.map(window_pane_index_id)
                .filter(|&(_, found)| found)
                .map(|(idx, _)| format!("Kill pane {idx}? "))
        }
    };
    let Some(prompt) = prompt else {
        return;
    };
    window_tree_open_kill_prompt(mode, client, &prompt, false);
}

/// Open the prompt of a kill: one key answers it, and `-y` of the command accepts it.
fn window_tree_open_kill_prompt(
    mode: ModeId,
    client: Option<ClientId>,
    prompt: &str,
    tagged: bool,
) {
    let Some(accept) = with_data(mode, |data| data.prompt_flags) else {
        return;
    };
    window_tree_open_prompt(
        mode,
        client,
        prompt,
        prompt_flags::PROMPT_SINGLE | prompt_flags::PROMPT_NOFORMAT | accept,
        Rc::new(KillPrompt { mode, tagged }),
    );
}

/// Open a prompt of the tree for a command, with no text typed yet.
fn window_tree_open_prompt(
    mode: ModeId,
    client: Option<ClientId>,
    prompt: &str,
    flags: prompt_flags,
    handler: Rc<dyn PromptHandler>,
) {
    mode_tree_set_prompt_id(
        mode,
        client,
        prompt.as_bytes(),
        b"",
        prompt_type::PROMPT_TYPE_COMMAND,
        flags,
        handler,
    );
}

fn window_tree_key(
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

    let mut item = mode_tree_current_item(mode);
    let mut position = (0, 0);

    // A prompt callback in the tree can end this mode (a kill of the own window): leave if the
    // mode is gone.
    let mut finished = mode_tree_key_id(mode, client, &mut key, mouse, Some(&mut position));
    if with_data(mode, |_| ()).is_none() {
        return;
    }

    loop {
        let new_item = mode_tree_current_item(mode);
        if item != new_item {
            item = new_item;
            with_data(mode, |data| data.offset = 0);
        }
        if KEYC_IS_MOUSE(key) && mouse.is_some() {
            key = window_tree_mouse(mode, key, position.0, item);
            continue;
        }
        let current = item.and_then(|item| item_of(mode, item));

        match u8::try_from(key).ok() {
            Some(b'<') => {
                with_data(mode, |data| data.offset -= 1);
            }
            Some(b'>') => {
                with_data(mode, |data| data.offset += 1);
            }
            Some(b'H') => {
                if let Some(fs) = with_data(mode, |data| data.fs) {
                    if let Some(s) = fs.s {
                        mode_tree_expand_id(mode, session_tag(s));
                    }
                    if let Some(wl) = fs.wl {
                        mode_tree_expand_id(mode, window_tag(wl));
                    }
                    if !mode_tree_set_current_id(mode, pane_tag(pane))
                        && let Some(wl) = fs.wl
                    {
                        mode_tree_set_current_id(mode, window_tag(wl));
                    }
                }
            }
            Some(b'm') => {
                if let Some(current) = current {
                    let p = window_tree_pull_item(&current);
                    set_marked_state(cmd_find_state {
                        idx: -1,
                        s: p.s,
                        wl: p.wl,
                        w: p.wl.and_then(winlink_window),
                        wp: p.wp,
                        ..cmd_find_state::default()
                    });
                }
                mode_tree_build_id(mode);
            }
            Some(b'M') => {
                set_marked_state(cmd_find_state {
                    idx: -1,
                    ..cmd_find_state::default()
                });
                mode_tree_build_id(mode);
            }
            Some(b'i') => {
                let info = with_data(mode, |data| {
                    data.preview_is_info = !data.preview_is_info;
                    data.preview_is_info
                });
                if let Some(info) = info {
                    mode_tree_view_name_id(mode, if info { "info" } else { "preview" });
                }
            }
            Some(key @ (b's' | b'w')) => {
                if let Some(current) = current.as_ref() {
                    window_tree_create(mode, client, current, key == b'w');
                }
            }
            Some(b'R') => {
                if let Some(current) = current.as_ref() {
                    window_tree_rename(mode, client, current);
                }
            }
            Some(b'x') => {
                // A key that opens no prompt still draws, as C does.
                if let Some(current) = current.as_ref() {
                    window_tree_prompt_kill(mode, client, current);
                }
            }
            Some(b'X') => {
                let tagged = mode_tree_count_tagged_id(mode);
                if tagged != 0 {
                    window_tree_open_kill_prompt(
                        mode,
                        client,
                        &format!("Kill {tagged} tagged? "),
                        true,
                    );
                }
            }
            Some(b':') => {
                let tagged = mode_tree_count_tagged_id(mode);
                let prompt = if tagged != 0 {
                    format!("({tagged} tagged) ")
                } else {
                    "(current) ".to_string()
                };
                window_tree_open_prompt(
                    mode,
                    client,
                    &prompt,
                    prompt_flags::PROMPT_NOFORMAT,
                    Rc::new(CommandPrompt { mode }),
                );
            }
            Some(b'\r') => {
                if let Some((name, _)) = current.as_ref().and_then(window_tree_get_target)
                    && let Some(command) = with_data(mode, |data| data.command.clone())
                {
                    mode_tree_run_command_bytes(client, None, &command, Some(&name));
                }
                finished = true;
            }
            _ => (),
        }

        if finished {
            window_pane_reset_mode_id(pane);
        } else {
            mode_tree_draw_id(mode);
            mode_tree_redraw_pane(pane);
        }
        break;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tags_of_different_objects_differ() {
        assert_ne!(session_tag(SessionId(7)), pane_tag(PaneId(7)));
        assert_ne!(session_tag(SessionId(7)), window_tag(WinlinkId(7)));
        assert_ne!(pane_tag(PaneId(7)), window_tag(WinlinkId(7)));
    }

    #[test]
    fn a_tag_keeps_its_object() {
        assert_eq!(pane_tag(PaneId(9)), pane_tag(PaneId(9)));
        assert_ne!(pane_tag(PaneId(9)), pane_tag(PaneId(10)));
        // The tag that nothing has stays free, also for the biggest IDs that fit.
        assert_ne!(pane_tag(PaneId(u32::MAX)), u64::MAX);
        assert_ne!(window_tag(WinlinkId((1 << 61) - 1)), u64::MAX);
    }
}
