// Copyright (c) 2020 Nicholas Marriott <nicholas.marriott@gmail.com>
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

use crate::client_fields::pretty_time_bytes;
use crate::options_::*;
use crate::*;

static WINDOW_CUSTOMIZE_DEFAULT_FORMAT: &str = concat!(
    "#{?is_option,",
    "#{?option_is_global,,#[reverse](#{option_scope})#[default] }",
    "#[fg=themelightgrey]#[ignore]#{option_value}",
    "#{?option_unit, #{option_unit},}",
    ",",
    "#{?is_environment,",
    "#[fg=themelightgrey]#[ignore]#{environment_value}",
    ",",
    "#{key}",
    "}",
    "}"
);

static WINDOW_CUSTOMIZE_MENU_ITEMS: [menu_item; 11] = [
    menu_item::new("Select", '\r' as key_code, null_mut()),
    menu_item::new("Edit", 'e' as key_code, null_mut()),
    menu_item::new("Expand", keyc::KEYC_RIGHT as key_code, null_mut()),
    menu_item::new("", KEYC_NONE, null_mut()),
    menu_item::new("Tag", 't' as key_code, null_mut()),
    menu_item::new("Tag All", '\x14' as key_code, null_mut()),
    menu_item::new("Tag None", 'T' as key_code, null_mut()),
    menu_item::new("", KEYC_NONE, null_mut()),
    menu_item::new("Changed Only", 'C' as key_code, null_mut()),
    menu_item::new("", KEYC_NONE, null_mut()),
    menu_item::new("Cancel", 'q' as key_code, null_mut()),
];

pub static WINDOW_CUSTOMIZE_MODE: window_mode = window_mode {
    name: "options-mode",
    flags: 0,
    default_format: Some(WINDOW_CUSTOMIZE_DEFAULT_FORMAT),

    ops: ModeOps::Safe(SafeModeOps {
        init: window_customize_init,
        free: window_customize_free,
        resize: window_customize_resize,
        key: Some(window_customize_key),
        update: Some(window_customize_update),
        style_changed: None,
        key_table: None,
        command: None,
        formats: None,
        get_screen: None,
    }),
};

#[repr(i32)]
#[derive(Copy, Clone, Eq, PartialEq)]
enum window_customize_scope {
    WINDOW_CUSTOMIZE_KEY,
    WINDOW_CUSTOMIZE_SERVER,
    WINDOW_CUSTOMIZE_GLOBAL_SESSION,
    WINDOW_CUSTOMIZE_SESSION,
    WINDOW_CUSTOMIZE_GLOBAL_WINDOW,
    WINDOW_CUSTOMIZE_WINDOW,
    WINDOW_CUSTOMIZE_PANE,
    WINDOW_CUSTOMIZE_GLOBAL_ENVIRONMENT,
    WINDOW_CUSTOMIZE_SESSION_ENVIRONMENT,
}

#[repr(i32)]
#[derive(Copy, Clone, Eq, PartialEq)]
enum window_customize_change {
    WINDOW_CUSTOMIZE_UNSET,
    WINDOW_CUSTOMIZE_RESET,
}

#[repr(i32)]
#[derive(Copy, Clone, Eq, PartialEq)]
enum window_customize_option_type {
    WINDOW_CUSTOMIZE_OPTIONS,
    WINDOW_CUSTOMIZE_HOOKS,
}

#[repr(i32)]
#[derive(Copy, Clone, Eq, PartialEq)]
enum window_customize_item_type {
    WINDOW_CUSTOMIZE_ITEM_OPTION,
    WINDOW_CUSTOMIZE_ITEM_KEY,
    WINDOW_CUSTOMIZE_ITEM_ENVIRONMENT,
}

#[repr(i32)]
#[derive(Copy, Clone, Eq, PartialEq)]
enum window_customize_edit_type {
    WINDOW_CUSTOMIZE_EDIT_OPTION,
    WINDOW_CUSTOMIZE_EDIT_KEY_COMMAND,
    WINDOW_CUSTOMIZE_EDIT_KEY_NOTE,
    WINDOW_CUSTOMIZE_EDIT_ENVIRONMENT,
}

/// What a line of the tree stands for. The mode keeps the items of its last build in a list, and
/// the data of a line of the tree is the place of its item in the list, plus one (a line that has
/// no item, a title, has the data 0).
#[derive(Clone)]
struct CustomizeItem {
    type_: window_customize_item_type,
    option_type: window_customize_option_type,
    scope: window_customize_scope,
    owner: Option<OptionsOwner>,
    name: Vec<u8>,
    array_key: Option<Vec<u8>>,
    /// The key table and the key of a key binding.
    table: Option<Vec<u8>>,
    key: key_code,
    /// The environment and the flags of a variable.
    environ: Option<EnvOwner>,
    environ_flags: environ_flags,
}

impl CustomizeItem {
    /// An item of a kind and a scope. The build sets the other fields that its kind has.
    fn new(
        type_: window_customize_item_type,
        scope: window_customize_scope,
        name: Vec<u8>,
    ) -> Self {
        Self {
            type_,
            option_type: window_customize_option_type::WINDOW_CUSTOMIZE_OPTIONS,
            scope,
            owner: None,
            name,
            array_key: None,
            table: None,
            key: 0,
            environ: None,
            environ_flags: environ_flags::empty(),
        }
    }
}

/// The owner of an environment: the global one, or the one of a session.
#[derive(Copy, Clone, Eq, PartialEq)]
enum EnvOwner {
    Global,
    Session(SessionId),
}

/// A variable of an environment, copied out of it.
struct EnvRow {
    name: Vec<u8>,
    /// None for a variable that is removed.
    value: Option<Vec<u8>>,
    flags: environ_flags,
}

/// The variables of an environment in order (none if it is gone).
fn window_customize_env_rows(owner: EnvOwner) -> Vec<EnvRow> {
    let rows = |env: &mut Environ| {
        env.iter()
            .map(|entry| EnvRow {
                name: entry.name().to_vec(),
                value: entry.value().map(<[u8]>::to_vec),
                flags: entry.flags,
            })
            .collect()
    };
    match owner {
        EnvOwner::Global => with_global_environ(rows),
        EnvOwner::Session(s) => with_session_environ(s, rows),
    }
    .unwrap_or_default()
}

/// What the customize mode keeps for a pane (`ModeData::Customize`).
pub struct CustomizeMode {
    pane: PaneId,

    /// The editor that is open for an item.
    editor: Option<ModeEditor>,
    format: Vec<u8>,
    hide_global: bool,
    hide_default: bool,
    prompt_flags: prompt_flags,

    /// The items of the last build. The data of a line of the tree is the place of its item in this
    /// list, plus one (zero is the data of a title).
    items: Vec<CustomizeItem>,

    fs: cmd_find_state,
    change: window_customize_change,
}

/// Run a function on the data of a customize mode. It gets no call if the mode is gone. The scope
/// of the table lasts for the function only: it calls no server code.
fn with_data<R>(mode: ModeId, f: impl FnOnce(&mut CustomizeMode) -> R) -> Option<R> {
    with_state(|st| {
        st.modes.with_mut_any(mode, |wme| match &mut wme.mode_data {
            ModeData::Customize(data) => Some(f(data)),
            _ => None,
        })
    })
    .flatten()
}

/// A tag for what has no entry of the options table: a hash of what it is, with bit 62 set (the
/// other tags have bit 63 set, or are addresses of 47 bits or less). The same thing has the same
/// tag in every build, so the tree keeps its state (tagged, expanded) across a build.
fn window_customize_hash_tag(parts: &[&[u8]]) -> u64 {
    use std::hash::{Hash, Hasher};

    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    for part in parts {
        part.hash(&mut hasher);
    }
    (1 << 62) | (hasher.finish() & ((1 << 62) - 1))
}

/// The bytes that tell an owner of options from the others (for a tag).
fn window_customize_owner_bytes(owner: OptionsOwner) -> [u8; 9] {
    let (kind, id) = match owner {
        OptionsOwner::Server => (0, 0),
        OptionsOwner::GlobalSession => (1, 0),
        OptionsOwner::GlobalWindow => (2, 0),
        OptionsOwner::Session(s) => (3, u64::from(s.0)),
        OptionsOwner::Window(w) => (4, u64::from(w.0)),
        OptionsOwner::Pane(wp) => (5, u64::from(wp.0)),
    };
    let mut bytes = [kind; 9];
    bytes[1..].copy_from_slice(&id.to_le_bytes());
    bytes
}

/// The tag of an option, or of an item of an array option. An option of the table has the tag of
/// its place in the table, so the same option has the same tag in every scope. An item of an array
/// is known by its key, which a key change does not keep.
fn window_customize_get_tag(
    owner: OptionsOwner,
    name: &[u8],
    array_key: Option<&[u8]>,
    oe: Option<&'static options_table_entry>,
) -> u64 {
    if let Some(key) = array_key {
        let owner = window_customize_owner_bytes(owner);
        return window_customize_hash_tag(&[b"array", &owner, name, key]);
    }
    match oe {
        Some(oe) => {
            let offset = OPTIONS_TABLE
                .iter()
                .position(|entry| std::ptr::eq(entry, oe))
                .unwrap_or_default() as u64;
            (2u64 << 62) | (offset << 32) | 1
        }
        None => {
            let owner = window_customize_owner_bytes(owner);
            window_customize_hash_tag(&[b"option", &owner, name])
        }
    }
}

/// The owner of the options that a scope has for a target.
fn window_customize_get_owner(
    scope: window_customize_scope,
    fs: &cmd_find_state,
) -> Option<OptionsOwner> {
    match scope {
        window_customize_scope::WINDOW_CUSTOMIZE_KEY
        | window_customize_scope::WINDOW_CUSTOMIZE_GLOBAL_ENVIRONMENT
        | window_customize_scope::WINDOW_CUSTOMIZE_SESSION_ENVIRONMENT => None,
        window_customize_scope::WINDOW_CUSTOMIZE_SERVER => Some(OptionsOwner::Server),
        window_customize_scope::WINDOW_CUSTOMIZE_GLOBAL_SESSION => {
            Some(OptionsOwner::GlobalSession)
        }
        window_customize_scope::WINDOW_CUSTOMIZE_SESSION => fs.s.map(OptionsOwner::Session),
        window_customize_scope::WINDOW_CUSTOMIZE_GLOBAL_WINDOW => Some(OptionsOwner::GlobalWindow),
        window_customize_scope::WINDOW_CUSTOMIZE_WINDOW => fs.w.map(OptionsOwner::Window),
        window_customize_scope::WINDOW_CUSTOMIZE_PANE => fs.wp.map(OptionsOwner::Pane),
    }
}

/// The scopes and the owners of the sets of options that a part of the tree shows for a target.
/// A set that does not exist (an object that is gone) is left out.
fn window_customize_levels(
    fs: &cmd_find_state,
    scopes: &[window_customize_scope],
) -> Vec<(window_customize_scope, OptionsOwner)> {
    scopes
        .iter()
        .filter_map(|&scope| {
            let owner = window_customize_get_owner(scope, fs)?;
            options_owner_ptr(owner)?;
            Some((scope, owner))
        })
        .collect()
}

/// The text that says which pane, session or window a scope is for ("" for a global scope).
fn window_customize_scope_text_of(scope: window_customize_scope, fs: &cmd_find_state) -> String {
    match scope {
        window_customize_scope::WINDOW_CUSTOMIZE_PANE => {
            let idx = fs.wp.map_or(0, |wp| window_pane_index_id(wp).0);
            format!("pane {idx}")
        }
        window_customize_scope::WINDOW_CUSTOMIZE_SESSION
        | window_customize_scope::WINDOW_CUSTOMIZE_SESSION_ENVIRONMENT => {
            let name =
                fs.s.and_then(|s| with_state(|st| st.sessions.with_any(s, |s| s.name.to_string())));
            format!("session {}", name.unwrap_or_default())
        }
        window_customize_scope::WINDOW_CUSTOMIZE_WINDOW => {
            let idx = fs.wl.and_then(winlink_idx).unwrap_or_default();
            format!("window {idx}")
        }
        _ => String::new(),
    }
}

/// The data of a line that has no item (a title).
fn window_customize_title() -> ItemData {
    ItemData::new(0)
}

/// The values of the mode that the build reads (copies).
struct Build {
    mode: ModeId,
    format: Vec<u8>,
    hide_global: bool,
    hide_default: bool,
    fs: cmd_find_state,
}

impl Build {
    /// Add the item of a line to the list of the mode, and give the data of the line. A mode that
    /// is gone keeps no item: the data is then the one of a title.
    fn store(&self, item: CustomizeItem) -> ItemData {
        with_data(self.mode, |data| {
            data.items.push(item);
            ItemData::new(data.items.len() as u64)
        })
        .unwrap_or_else(window_customize_title)
    }
}

/// A key of an item of an array option, with its value and if it differs from the default.
struct ArrayRow {
    key: Vec<u8>,
    value: Vec<u8>,
    changed: bool,
}

/// An option of a build: what the build needs of it, copied out of the options.
struct OptionRow {
    name: Vec<u8>,
    scope: window_customize_scope,
    owner: OptionsOwner,
    oe: Option<&'static options_table_entry>,
    is_monitor: bool,
    monitor: Option<Vec<u8>>,
    /// The value of an option that is not an array.
    value: Vec<u8>,
    changed: bool,
    items: Vec<ArrayRow>,
}

/// The row of an option: the entry that the sets give for the name, from the last set that has
/// one (the sets are the global one, the one of the session or window, and the one of the pane).
fn window_customize_option_row(
    sets: &[&options],
    levels: &[(window_customize_scope, OptionsOwner)],
    name: &[u8],
    hide_default: bool,
) -> Option<OptionRow> {
    let level = sets.iter().rposition(|set| set.find_only(name).is_some())?;
    let o = sets[level].find_only(name)?;
    let name = o.name().to_vec();
    let oe = o.table();

    let items = if o.is_array() {
        o.array_keys()
            .into_iter()
            .map(|key| ArrayRow {
                key: key.to_vec(),
                value: o.to_bytes(Some(key), 0),
                changed: hide_default && o.differs_from_default(Some(key)),
            })
            .collect()
    } else {
        Vec::new()
    };
    Some(OptionRow {
        name,
        scope: levels[level].0,
        owner: levels[level].1,
        oe,
        is_monitor: o.has_monitor(),
        monitor: o.monitor_text(),
        value: if o.is_array() {
            Vec::new()
        } else {
            o.to_bytes(None, 0)
        },
        changed: hide_default && o.differs_from_default(None),
        items,
    })
}

/// The rows of the options of some sets: first the user options of all the sets (each name once,
/// in the order that the sets give them), then the options of the first set.
fn window_customize_option_rows(
    levels: &[(window_customize_scope, OptionsOwner)],
    hide_default: bool,
) -> Vec<OptionRow> {
    let owners: Vec<OptionsOwner> = levels.iter().map(|level| level.1).collect();
    options_read(&owners, |sets| {
        // We get the options from the first set, but build it using the values from the other
        // ones. Any set can have user options so we need to build a separate list of them.
        let mut list: Vec<&[u8]> = Vec::new();
        for set in sets {
            for o in set.entries() {
                let name = o.name();
                if name.starts_with(b"@") && !list.contains(&name) {
                    list.push(name);
                }
            }
        }

        let mut rows = Vec::new();
        for name in list {
            rows.extend(window_customize_option_row(
                sets,
                levels,
                name,
                hide_default,
            ));
        }
        for o in sets.iter().take(1).flat_map(|set| set.entries()) {
            if let Ok(name) = std::str::from_utf8(o.name())
                && !name.starts_with('@')
            {
                rows.extend(window_customize_option_row(
                    sets,
                    levels,
                    name.as_bytes(),
                    hide_default,
                ));
            }
        }
        rows
    })
    .unwrap_or_default()
}

/// Add the items of an array option.
fn window_customize_build_array(
    build: &Build,
    ft: &mut FormatTree,
    top: Option<mode_tree_item_id>,
    row: &OptionRow,
) -> u32 {
    let mut count = 0;
    let is_hook = row
        .oe
        .is_some_and(|oe| oe.flags & OPTIONS_TABLE_IS_HOOK != 0);

    for array in &row.items {
        if build.hide_default && !array.changed {
            continue;
        }

        let name = [&row.name[..], b"[", &array.key, b"]"].concat();

        ft.add_bytes("option_name", &name);
        ft.add_bytes("option_value", &array.value);

        let data = build.store(CustomizeItem {
            option_type: if is_hook {
                window_customize_option_type::WINDOW_CUSTOMIZE_HOOKS
            } else {
                window_customize_option_type::WINDOW_CUSTOMIZE_OPTIONS
            },
            owner: Some(row.owner),
            array_key: Some(array.key.clone()),
            ..CustomizeItem::new(
                window_customize_item_type::WINDOW_CUSTOMIZE_ITEM_OPTION,
                row.scope,
                row.name.clone(),
            )
        });

        let text = ft.expand(&build.format);
        let tag = window_customize_get_tag(row.owner, &row.name, Some(&array.key), row.oe);
        mode_tree_add_id(build.mode, top, data, tag, &name, Some(&text), None);

        count += 1;
    }
    count
}

/// Add an option, and the items of it if it is an array. It adds nothing (the result is 0) if the
/// option is not of the kind, the scope or the filter that the mode shows.
fn window_customize_build_option(
    build: &Build,
    ft: &mut FormatTree,
    top: Option<mode_tree_item_id>,
    row: &OptionRow,
    filter: Option<&[u8]>,
    type_: window_customize_option_type,
) -> u32 {
    let name = row.name.as_slice();
    let is_hook = row
        .oe
        .is_some_and(|oe| oe.flags & OPTIONS_TABLE_IS_HOOK != 0);
    let is_user_hook = name.starts_with(b"@") && hooks_is_event(name);
    match type_ {
        window_customize_option_type::WINDOW_CUSTOMIZE_OPTIONS => {
            if is_hook || row.is_monitor || is_user_hook {
                return 0;
            }
        }
        window_customize_option_type::WINDOW_CUSTOMIZE_HOOKS => {
            if !is_hook && !row.is_monitor && !is_user_hook {
                return 0;
            }
        }
    }
    let array = row
        .oe
        .is_some_and(|oe| oe.flags & OPTIONS_TABLE_IS_ARRAY != 0);

    let global = matches!(
        row.scope,
        window_customize_scope::WINDOW_CUSTOMIZE_SERVER
            | window_customize_scope::WINDOW_CUSTOMIZE_GLOBAL_SESSION
            | window_customize_scope::WINDOW_CUSTOMIZE_GLOBAL_WINDOW
    );
    if build.hide_global && global {
        return 0;
    }
    if build.hide_default && !row.changed {
        return 0;
    }

    ft.add_bytes("option_name", name);
    ft.add("option_is_global", global as i32);
    ft.add("option_is_array", array as i32);
    ft.add("option_is_hook", is_hook as i32);
    ft.add("option_is_monitor", row.is_monitor as i32);
    ft.add(
        "option_scope",
        window_customize_scope_text_of(row.scope, &build.fs),
    );
    ft.add("option_unit", row.oe.and_then(|oe| oe.unit).unwrap_or(""));
    ft.add(
        "option_monitor",
        row.monitor.as_deref().map_or_else(String::new, |text| {
            String::from_utf8_lossy(text).into_owned()
        }),
    );
    if !array {
        ft.add_bytes("option_value", &row.value);
    }

    if let Some(filter) = filter
        && !format_true_bytes(&ft.expand(filter))
    {
        return 0;
    }
    let data = build.store(CustomizeItem {
        option_type: type_,
        owner: Some(row.owner),
        ..CustomizeItem::new(
            window_customize_item_type::WINDOW_CUSTOMIZE_ITEM_OPTION,
            row.scope,
            name.to_vec(),
        )
    });

    let text = (!array).then(|| ft.expand(&build.format));
    let tag = window_customize_get_tag(row.owner, name, None, row.oe);
    let top = mode_tree_add_id(
        build.mode,
        top,
        data,
        tag,
        name,
        text.as_deref(),
        Some(false),
    );

    if !array {
        return 1;
    }
    1 + window_customize_build_array(build, ft, top, row)
}

/// A part of the tree that has options: its title and tag, the sets of options that it shows (the
/// global one first, then the sets of the session, the window and the pane that it takes values
/// from) with their scopes, and the kind of the options.
struct OptionsPart {
    title: &'static str,
    tag: u64,
    levels: Vec<(window_customize_scope, OptionsOwner)>,
    type_: window_customize_option_type,
}

fn window_customize_build_options(
    build: &Build,
    ft: &mut FormatTree,
    part: &OptionsPart,
    filter: Option<&[u8]>,
) {
    let top = mode_tree_add_id(
        build.mode,
        None,
        window_customize_title(),
        part.tag,
        part.title.as_bytes(),
        None,
        Some(false),
    );
    if let Some(top) = top {
        mode_tree_no_tag_id(build.mode, top);
    }

    let mut count = 0;
    for row in window_customize_option_rows(&part.levels, build.hide_default) {
        count += window_customize_build_option(build, ft, top, &row, filter, part.type_);
    }
    if build.hide_default
        && count == 0
        && let Some(top) = top
    {
        mode_tree_remove_id(build.mode, top);
    }
}

/// The text of a name or a line for the tree: the bytes up to the first NUL, with U+FFFD for each
/// byte that is not valid UTF-8 (as `cstr_to_str`).
fn window_customize_text(bytes: &[u8]) -> String {
    String::from_utf8_lossy(until_nul(bytes)).into_owned()
}

/// The text of a name or a value in a prompt or a variable: the bytes up to the first NUL, or
/// `%s-invalid-utf8` if they are not valid UTF-8 (as a C string that is printed with `_s`).
fn window_customize_cstr_text(bytes: &[u8]) -> &str {
    std::str::from_utf8(until_nul(bytes)).unwrap_or("%s-invalid-utf8")
}

/// The bytes of the parts one after the other, each up to its first NUL byte (as a C format with
/// `%s` for each part).
fn window_customize_join(parts: &[&[u8]]) -> Vec<u8> {
    parts
        .iter()
        .flat_map(|part| until_nul(part))
        .copied()
        .collect()
}

/// The tag of a key table (`key` is none) or of a key binding and of its parts (numbered 1 to 3).
fn window_customize_key_tag(table: &[u8], key: Option<key_code>, part: u8) -> u64 {
    let bound = [key.is_some().into(), part];
    let key = key.unwrap_or_default().to_le_bytes();
    window_customize_hash_tag(&[b"key", table, &key, &bound])
}

/// Add a line that the tree shows as part of its parent (a part of a key binding).
fn window_customize_add_key_part(
    build: &Build,
    parent: Option<mode_tree_item_id>,
    data: ItemData,
    tag: u64,
    name: &str,
    text: &[u8],
) {
    let mti = mode_tree_add_id(
        build.mode,
        parent,
        data,
        tag,
        name.as_bytes(),
        Some(text),
        None,
    );
    if let Some(mti) = mti {
        mode_tree_draw_as_parent_id(build.mode, mti);
        mode_tree_no_tag_id(build.mode, mti);
    }
}

/// Add the key bindings of a table (the table is shown if it has any binding).
fn window_customize_build_keys(build: &Build, table: KeyTableId, filter: Option<&[u8]>) {
    let rows = key_table_rows(table);
    let Some(table_name) = key_table_name_of(table) else {
        return;
    };
    if rows.is_empty() {
        return;
    }
    let mut count = 0;

    let top = mode_tree_add_id(
        build.mode,
        None,
        window_customize_title(),
        window_customize_key_tag(&table_name, None, 0),
        format!("Key Table - {}", _b(&table_name)).as_bytes(),
        None,
        Some(false),
    );
    if let Some(top) = top {
        mode_tree_no_tag_id(build.mode, top);
    }

    let mut ft = FormatTree::new(None, None, FORMAT_NONE, format_flags::empty());
    ft.defaults(None, build.fs.s, build.fs.wl, build.fs.wp);
    ft.add("is_option", 0);
    ft.add("is_key", 1);
    ft.add("is_environment", 0);

    for row in &rows {
        if build.hide_default && !row.changed {
            continue;
        }

        let key_name = key_string_lookup_key(row.key, 0);
        ft.add("key", _b(&key_name));
        if let Some(note) = &row.note {
            ft.add_bytes("key_note", note);
        }
        if let Some(filter) = filter
            && !format_true_bytes(&ft.expand(filter))
        {
            continue;
        }

        let data = build.store(CustomizeItem {
            table: Some(table_name.clone()),
            key: row.key,
            ..CustomizeItem::new(
                window_customize_item_type::WINDOW_CUSTOMIZE_ITEM_KEY,
                window_customize_scope::WINDOW_CUSTOMIZE_KEY,
                key_name,
            )
        });

        let name = window_customize_text(&ft.expand(&build.format));
        let child = mode_tree_add_id(
            build.mode,
            top,
            data,
            window_customize_key_tag(&table_name, Some(row.key), 0),
            name.as_bytes(),
            None,
            Some(false),
        );

        let part = |part, name, text: Vec<u8>| {
            let tag = window_customize_key_tag(&table_name, Some(row.key), part);
            window_customize_add_key_part(build, child, data, tag, name, &text);
        };
        let grey = |text: &[u8]| [b"#[fg=themelightgrey]#[ignore]", text].concat();
        part(1, "Command", grey(_b(&row.command).to_string().as_bytes()));
        // A binding with no note has an empty text, with no style. The note keeps its bytes.
        part(2, "Note", row.note.as_deref().map_or_else(Vec::new, grey));
        part(
            3,
            "Repeat",
            grey(if row.repeat {
                b"on".as_slice()
            } else {
                b"off".as_slice()
            }),
        );

        count += 1;
    }

    if build.hide_default
        && count == 0
        && let Some(top) = top
    {
        mode_tree_remove_id(build.mode, top);
    }
}

/// The tag of a variable of an environment.
fn window_customize_env_tag(owner: EnvOwner, name: &[u8]) -> u64 {
    let owner: Vec<u8> = match owner {
        EnvOwner::Global => vec![0],
        EnvOwner::Session(s) => [&[1][..], &s.0.to_le_bytes()].concat(),
    };
    window_customize_hash_tag(&[b"environment", &owner, name])
}

/// Add the variables of an environment. The variables are shown only if the mode shows the
/// defaults.
fn window_customize_build_environment(
    build: &Build,
    ft: &mut FormatTree,
    title: &str,
    tag: u64,
    scope: window_customize_scope,
    owner: EnvOwner,
    filter: Option<&[u8]>,
) {
    if build.hide_default {
        return;
    }

    let top = mode_tree_add_id(
        build.mode,
        None,
        window_customize_title(),
        tag,
        title.as_bytes(),
        None,
        Some(false),
    );
    if let Some(top) = top {
        mode_tree_no_tag_id(build.mode, top);
    }

    let global = scope == window_customize_scope::WINDOW_CUSTOMIZE_GLOBAL_ENVIRONMENT;
    ft.add("is_option", 0);
    ft.add("is_key", 0);
    ft.add("is_environment", 1);
    ft.add("environment_is_global", global as i32);
    ft.add(
        "environment_scope",
        window_customize_scope_text_of(scope, &build.fs),
    );

    for row in window_customize_env_rows(owner) {
        ft.add("environment_name", _b(&row.name));
        ft.add(
            "environment_hidden",
            row.flags.intersects(ENVIRON_HIDDEN) as i32,
        );
        ft.add("environment_removed", row.value.is_none() as i32);
        ft.add("environment_value", _b(row.value.as_deref().unwrap_or(b"")));

        if let Some(filter) = filter
            && !format_true_bytes(&ft.expand(filter))
        {
            continue;
        }

        let data = build.store(CustomizeItem {
            environ: Some(owner),
            environ_flags: row.flags,
            ..CustomizeItem::new(
                window_customize_item_type::WINDOW_CUSTOMIZE_ITEM_ENVIRONMENT,
                scope,
                row.name.clone(),
            )
        });

        let (name, text) = if row.value.is_none() {
            (format!("-{}", _b(&row.name)), None)
        } else {
            (_b(&row.name).to_string(), Some(ft.expand(&build.format)))
        };
        mode_tree_add_id(
            build.mode,
            top,
            data,
            window_customize_env_tag(owner, &row.name),
            name.as_bytes(),
            text.as_deref(),
            Some(false),
        );
    }
}

fn window_customize_build(mode: ModeId, filter: Option<&[u8]>) {
    let Some((format, hide_global, hide_default)) = with_data(mode, |data| {
        data.items.clear();
        (data.format.clone(), data.hide_global, data.hide_default)
    }) else {
        return;
    };
    let fs = window_customize_target(mode);

    let mut ft = FormatTree::new(None, None, FORMAT_NONE, format_flags::empty());
    ft.defaults(None, fs.s, fs.wl, fs.wp);
    ft.add("is_option", 1);
    ft.add("is_key", 0);
    ft.add("is_environment", 0);

    let build = Build {
        mode,
        format,
        hide_global,
        hide_default,
        fs,
    };

    use window_customize_option_type as kind;
    use window_customize_scope as scope;
    let parts = [
        OptionsPart {
            title: "Server Options",
            tag: (3u64 << 62) | ((OPTIONS_TABLE_SERVER as u64) << 1) | 1,
            levels: window_customize_levels(&fs, &[scope::WINDOW_CUSTOMIZE_SERVER]),
            type_: kind::WINDOW_CUSTOMIZE_OPTIONS,
        },
        OptionsPart {
            title: "Session Options",
            tag: (3u64 << 62) | ((OPTIONS_TABLE_SESSION as u64) << 1) | 1,
            levels: window_customize_levels(
                &fs,
                &[
                    scope::WINDOW_CUSTOMIZE_GLOBAL_SESSION,
                    scope::WINDOW_CUSTOMIZE_SESSION,
                ],
            ),
            type_: kind::WINDOW_CUSTOMIZE_OPTIONS,
        },
        OptionsPart {
            title: "Window & Pane Options",
            tag: (3u64 << 62) | ((OPTIONS_TABLE_WINDOW as u64) << 1) | 1,
            levels: window_customize_levels(
                &fs,
                &[
                    scope::WINDOW_CUSTOMIZE_GLOBAL_WINDOW,
                    scope::WINDOW_CUSTOMIZE_WINDOW,
                    scope::WINDOW_CUSTOMIZE_PANE,
                ],
            ),
            type_: kind::WINDOW_CUSTOMIZE_OPTIONS,
        },
        OptionsPart {
            title: "Session Hooks",
            tag: (3u64 << 62) | (1u64 << 8) | ((OPTIONS_TABLE_SESSION as u64) << 1) | 1,
            levels: window_customize_levels(
                &fs,
                &[
                    scope::WINDOW_CUSTOMIZE_GLOBAL_SESSION,
                    scope::WINDOW_CUSTOMIZE_SESSION,
                ],
            ),
            type_: kind::WINDOW_CUSTOMIZE_HOOKS,
        },
        OptionsPart {
            title: "Window & Pane Hooks",
            tag: (3u64 << 62) | (1u64 << 8) | ((OPTIONS_TABLE_WINDOW as u64) << 1) | 1,
            levels: window_customize_levels(
                &fs,
                &[
                    scope::WINDOW_CUSTOMIZE_GLOBAL_WINDOW,
                    scope::WINDOW_CUSTOMIZE_WINDOW,
                    scope::WINDOW_CUSTOMIZE_PANE,
                ],
            ),
            type_: kind::WINDOW_CUSTOMIZE_HOOKS,
        },
    ];
    for part in &parts {
        window_customize_build_options(&build, &mut ft, part, filter);
    }

    window_customize_build_environment(
        &build,
        &mut ft,
        "Global Environment",
        (3u64 << 62) | (2u64 << 8) | 1,
        scope::WINDOW_CUSTOMIZE_GLOBAL_ENVIRONMENT,
        EnvOwner::Global,
        filter,
    );
    if let Some(s) = fs.s {
        window_customize_build_environment(
            &build,
            &mut ft,
            "Session Environment",
            (3u64 << 62) | (2u64 << 8) | 3,
            scope::WINDOW_CUSTOMIZE_SESSION_ENVIRONMENT,
            EnvOwner::Session(s),
            filter,
        );
    }

    drop(ft);

    let mut table = key_tables_first();
    while let Some(id) = table {
        window_customize_build_keys(&build, id, filter);
        table = key_tables_next(id);
    }
}

/// The target of the mode: its state if it is valid, else the pane (a copy). A mode that is gone
/// has a cleared state.
fn window_customize_target(mode: ModeId) -> cmd_find_state {
    let Some((state, pane)) = with_data(mode, |data| (data.fs, data.pane)) else {
        return cmd_find_state::cleared(cmd_find_flags::empty());
    };
    let mut fs = cmd_find_state::default();
    if state.is_valid() {
        fs.copy_from(&state);
    } else {
        fs = cmd_find_state::from_pane(pane, cmd_find_flags::empty())
            .unwrap_or_else(|| cmd_find_state::cleared(cmd_find_flags::empty()));
    }
    fs
}

/// The environment of an item for a target (none for a scope that has none).
fn window_customize_environ_owner(
    scope: window_customize_scope,
    fs: &cmd_find_state,
) -> Option<EnvOwner> {
    match scope {
        window_customize_scope::WINDOW_CUSTOMIZE_GLOBAL_ENVIRONMENT => Some(EnvOwner::Global),
        window_customize_scope::WINDOW_CUSTOMIZE_SESSION_ENVIRONMENT => fs.s.map(EnvOwner::Session),
        _ => None,
    }
}

/// The area that a preview writes to: the column and the line of its start, and its size. The
/// functions write below what the preview has written, and the area is left when it is full.
#[derive(Clone, Copy)]
struct Preview {
    cx: u32,
    cy: u32,
    sx: u32,
    sy: u32,
}

impl Preview {
    /// The area at the cursor of the context.
    fn new(ctx: &TreeCtx<'_>, sx: u32, sy: u32) -> Self {
        let (cx, cy) = ctx.cursor();
        Self { cx, cy, sx, sy }
    }

    /// The same area, with the column of the cursor.
    fn at_cursor(self, ctx: &TreeCtx<'_>) -> Self {
        Self {
            cx: ctx.cursor().0,
            ..self
        }
    }

    /// The number of lines that are left.
    fn left(self, ctx: &TreeCtx<'_>) -> u32 {
        self.sy - (ctx.cursor().1 - self.cy)
    }

    /// Write text in the default style, in all the area (`all`) or in what is left of it.
    fn text(self, ctx: &mut TreeCtx<'_>, all: bool, more: bool, text: &str) -> bool {
        self.text_with(ctx, all, more, &GRID_DEFAULT_CELL, text)
    }

    /// Write text with a cell.
    fn text_with(
        self,
        ctx: &mut TreeCtx<'_>,
        all: bool,
        more: bool,
        gc: &grid_cell,
        text: &str,
    ) -> bool {
        let lines = if all { self.sy } else { self.left(ctx) };
        ctx.text(self.cx, self.sx, lines, more, gc, text)
    }

    /// Leave an empty line. The result is false if the area is full.
    fn skip_line(self, ctx: &mut TreeCtx<'_>) -> bool {
        let y = ctx.cursor().1;
        ctx.cursor_move(self.cx as i32, y as i32 + 1);
        ctx.cursor().1 < self.cy + self.sy - 1
    }

    /// Write a label in the default style and then its value in light grey.
    fn value(self, ctx: &mut TreeCtx<'_>, more: bool, label: &str, value: &str) -> bool {
        let cy = ctx.cursor().1;
        let mut sy = self.left(ctx);

        if sy == 0 {
            return false;
        }
        if !ctx.text(self.cx, self.sx, sy, true, &GRID_DEFAULT_CELL, label) {
            return false;
        }
        if ctx.cursor().1 - cy >= sy {
            return false;
        }
        sy -= ctx.cursor().1 - cy;

        let mut gc = GRID_DEFAULT_CELL;
        gc.fg = COLOUR_THEME_LIGHT_GREY | COLOUR_FLAG_THEME;

        ctx.text(self.cx, self.sx, sy, more, &gc, value)
    }

    /// Write how often a hook has fired and when it last fired.
    fn hook_fire(self, ctx: &mut TreeCtx<'_>, (fire_count, fire_time): (u32, time_t)) -> bool {
        if fire_time != 0 {
            let fire_time_string = pretty_time_bytes(fire_time);
            return self.text(
                ctx,
                false,
                false,
                &format!(
                    "This hook has been fired {fire_count} times, last {}.",
                    _b(&fire_time_string)
                ),
            );
        }
        self.text(
            ctx,
            false,
            false,
            &format!("This hook has been fired {fire_count} times."),
        )
    }
}

fn window_customize_draw_key(view: &CustomizeItem, ctx: &mut TreeCtx<'_>, sx: u32, sy: u32) {
    let p = Preview::new(ctx, sx, sy);

    let table_name = view.table.as_deref().unwrap_or_default();
    let Some(table) = key_tables_find(table_name) else {
        return;
    };
    let Some(row) = key_table_row(table, view.key) else {
        return;
    };

    let note: &[u8] = row
        .note
        .as_deref()
        .unwrap_or(b"There is no note for this key.");
    let period = if note.last().is_some_and(|&last| last != b'.') {
        "."
    } else {
        ""
    };
    if !p.text(ctx, true, false, &format!("{}{period}", _b(note))) || !p.skip_line(ctx) {
        return;
    }

    if !p.text(
        ctx,
        false,
        false,
        &format!("This key is in the {} table.", _b(table_name)),
    ) {
        return;
    }
    if !p.value(
        ctx,
        false,
        "Repeat: ",
        if row.repeat { "on" } else { "off" },
    ) || !p.skip_line(ctx)
    {
        return;
    }

    if !p.value(ctx, false, "Command: ", &_b(&row.command).to_string()) {
        return;
    }
    if let Some(default_command) = &row.default_command
        && *default_command != row.command
    {
        p.value(
            ctx,
            false,
            "The default is: ",
            &_b(default_command).to_string(),
        );
    }
}

/// The variable of an item in the environment that it belongs to.
fn window_customize_find_variable(owner: EnvOwner, name: &[u8]) -> Option<EnvRow> {
    window_customize_env_rows(owner)
        .into_iter()
        .find(|row| row.name == name)
}

fn window_customize_draw_environment(
    view: &CustomizeItem,
    fs: &cmd_find_state,
    ctx: &mut TreeCtx<'_>,
    sx: u32,
    sy: u32,
) {
    let p = Preview::new(ctx, sx, sy);

    let Some(owner) = window_customize_environ_owner(view.scope, fs) else {
        return;
    };
    let Some(envent) = window_customize_find_variable(owner, &view.name) else {
        return;
    };

    let text = if view.scope == window_customize_scope::WINDOW_CUSTOMIZE_GLOBAL_ENVIRONMENT {
        "global"
    } else {
        "session"
    };
    if !p.text(
        ctx,
        true,
        false,
        &format!("This is a {text} environment variable."),
    ) {
        return;
    }
    if envent.flags.intersects(ENVIRON_HIDDEN)
        && !p.text(ctx, false, false, "This variable is hidden.")
    {
        return;
    }

    if !p.skip_line(ctx) {
        return;
    }

    match &envent.value {
        None => {
            if !p.text(ctx, false, false, "Variable is removed.") {
                return;
            }
        }
        Some(value) => {
            if !p.value(ctx, false, "Variable value: ", &_b(value).to_string()) {
                return;
            }
        }
    }

    if view.scope != window_customize_scope::WINDOW_CUSTOMIZE_SESSION_ENVIRONMENT {
        return;
    }

    let Some(parent) = window_customize_find_variable(EnvOwner::Global, &view.name) else {
        return;
    };
    match &parent.value {
        None => {
            p.text(ctx, false, false, "Global variable is removed.");
        }
        Some(value) => {
            p.value(ctx, false, "Global value: ", &_b(value).to_string());
        }
    }
}

/// What the preview of an option shows of it, copied out of the options.
struct OptionInfo {
    oe: Option<&'static options_table_entry>,
    is_hook: bool,
    is_monitor: bool,
    monitor: Option<Vec<u8>>,
    fired: (u32, time_t),
    /// The value of the option, or of its item (the item with the key of the array).
    value: Vec<u8>,
    /// The value of a colour option.
    number: i64,
    /// The value in the set of the window, for a pane that has its own.
    window_value: Option<Vec<u8>>,
    /// The value in the global set, for a pane, a window or a session that has its own.
    global_value: Option<Vec<u8>>,
}

/// Copy what the preview of an option shows from the set of an owner. It gives none if the option
/// is not there.
fn window_customize_option_info(
    owner: OptionsOwner,
    scope: window_customize_scope,
    name: &str,
    array_key: Option<&[u8]>,
) -> Option<OptionInfo> {
    options_read(&[owner], |sets| {
        let oo = sets[0];
        let o = oo.find(name)?;
        let oe = o.table();
        let array = oe.is_some_and(|oe| oe.flags & OPTIONS_TABLE_IS_ARRAY != 0);

        // The sets that the option takes its value from: the one of the window for a pane, and the
        // global one for the others. A set shows its value only if it has one of its own and the
        // option is not that value.
        let (wo, go) = if array {
            (None, None)
        } else {
            match scope {
                window_customize_scope::WINDOW_CUSTOMIZE_PANE => {
                    let wo = oo.parent();
                    (wo, wo.and_then(options::parent))
                }
                window_customize_scope::WINDOW_CUSTOMIZE_WINDOW
                | window_customize_scope::WINDOW_CUSTOMIZE_SESSION => (None, oo.parent()),
                _ => (None, None),
            }
        };
        let other = |set: Option<&options>| {
            set.and_then(|set| set.find_only(name))
                .filter(|parent| !std::ptr::eq(*parent, o))
                .map(|parent| parent.to_bytes(None, 0))
        };

        Some(OptionInfo {
            oe,
            is_hook: oe.is_some_and(|oe| oe.flags & OPTIONS_TABLE_IS_HOOK != 0),
            is_monitor: o.has_monitor(),
            monitor: o.monitor_text(),
            fired: o.fired(),
            value: o.to_bytes(array_key, 0),
            number: if oe.is_some_and(|oe| oe.type_ == options_table_type::OPTIONS_TABLE_COLOUR) {
                oo.number(name)
            } else {
                0
            },
            window_value: other(wo),
            global_value: other(go),
        })
    })?
}

/// The words that say which kind of option an option is (for "This is a ... option.").
fn window_customize_option_kind(oe: Option<&options_table_entry>) -> &'static str {
    match oe {
        None => "user",
        Some(oe)
            if (oe.scope & (OPTIONS_TABLE_WINDOW | OPTIONS_TABLE_PANE))
                == (OPTIONS_TABLE_WINDOW | OPTIONS_TABLE_PANE) =>
        {
            "window and pane"
        }
        Some(oe) if oe.scope & OPTIONS_TABLE_WINDOW != 0 => "window",
        Some(oe) if oe.scope & OPTIONS_TABLE_SESSION != 0 => "session",
        Some(_) => "server",
    }
}

fn window_customize_draw_option(
    view: &CustomizeItem,
    fs: &cmd_find_state,
    ctx: &mut TreeCtx<'_>,
    sx: u32,
    sy: u32,
) {
    let p = Preview::new(ctx, sx, sy);

    let name = window_customize_text(&view.name);
    let array_key = view.array_key.as_deref();
    let Some(owner) = window_customize_get_owner(view.scope, fs) else {
        return;
    };
    let Some(info) = window_customize_option_info(owner, view.scope, &name, array_key) else {
        return;
    };
    let oe = info.oe;
    let (is_hook, is_monitor) = (info.is_hook, info.is_monitor);
    let is_user_hook = name.starts_with('@') && hooks_is_event(&name);
    let (space, unit) = match oe.and_then(|oe| oe.unit) {
        Some(unit) => (" ", unit),
        None => ("", ""),
    };

    let mut ft = FormatTree::new(None, None, FORMAT_NONE, format_flags::empty());
    ft.defaults(None, fs.s, fs.wl, fs.wp);

    let text = match oe.and_then(|oe| oe.text) {
        Some(text) => text,
        None if is_monitor => "This hook runs when a monitor changes.",
        None if is_user_hook => "This hook doesn't have a description.",
        None => "This option doesn't have a description.",
    };

    if !p.text(ctx, true, false, text) || !p.skip_line(ctx) {
        return;
    }

    let shown = if is_monitor {
        "This is a monitor hook.".to_string()
    } else if is_user_hook {
        "This is a user hook.".to_string()
    } else {
        format!(
            "This is a {} {}.",
            window_customize_option_kind(oe),
            if is_hook { "hook" } else { "option" }
        )
    };
    if !p.text(ctx, false, false, &shown) {
        return;
    }

    if let Some(monitor) = &info.monitor
        && !p.value(ctx, false, "Monitor: ", &_b(monitor).to_string())
    {
        return;
    }
    if oe.is_some_and(|oe| oe.flags & OPTIONS_TABLE_IS_ARRAY != 0) {
        if is_hook {
            if array_key.is_none() {
                if !p.text(ctx, false, false, "This is an array hook.") {
                    return;
                }
                p.hook_fire(ctx, info.fired);
                return;
            }
        } else if let Some(array_key) = array_key {
            if !p.text(
                ctx,
                false,
                false,
                &format!(
                    "This is an array option, key {}.",
                    window_customize_text(array_key)
                ),
            ) {
                return;
            }
        } else if !p.text(ctx, false, false, "This is an array option.") {
            return;
        }
        if array_key.is_none() {
            return;
        }
    }
    if !p.skip_line(ctx) {
        return;
    }

    let value = &info.value;
    let default_value = match oe {
        Some(oe) if array_key.is_none() => {
            Some(options_default_to_string(oe)).filter(|default| default != value)
        }
        _ => None,
    };
    let label = if is_hook || is_monitor || is_user_hook {
        "Hook command: "
    } else {
        "Option value: "
    };
    if !p.value(ctx, false, label, &format!("{}{space}{unit}", _b(value))) {
        return;
    }
    if (is_hook || is_monitor || is_user_hook) && !p.hook_fire(ctx, info.fired) {
        return;
    }
    if oe.is_none_or(|oe| oe.type_ == options_table_type::OPTIONS_TABLE_STRING) {
        let expanded = ft.expand(value);
        if expanded != *value
            && !p.value(ctx, false, "This expands to: ", &_b(&expanded).to_string())
        {
            return;
        }
    }

    if let Some(oe) = oe
        && oe.type_ == options_table_type::OPTIONS_TABLE_CHOICE
        && !p.value(ctx, false, "Available values are: ", &oe.choices.join(", "))
    {
        return;
    }
    if oe.is_some_and(|oe| oe.type_ == options_table_type::OPTIONS_TABLE_COLOUR) {
        if !p.text(ctx, false, true, "This is a colour option: ") {
            return;
        }
        let mut gc = GRID_DEFAULT_CELL;
        gc.fg = info.number as i32;
        if !p.text_with(ctx, false, false, &gc, "EXAMPLE") {
            return;
        }
    }
    let is_colour = oe.is_some_and(|oe| oe.flags & OPTIONS_TABLE_IS_COLOUR != 0);
    let is_style = oe.is_some_and(|oe| oe.flags & OPTIONS_TABLE_IS_STYLE != 0);
    for (shown, kind) in [(is_colour, "colour"), (is_style, "style")] {
        if !shown {
            continue;
        }
        if !p.text(ctx, false, true, &format!("This is a {kind} option: ")) {
            return;
        }
        let gc = options_style_cell(owner, &view.name, Some(&ft));
        if !p.text_with(ctx, false, false, &gc, "EXAMPLE") {
            return;
        }
    }
    if let Some(default_value) = &default_value
        && !p.value(
            ctx,
            false,
            "The default is: ",
            &format!("{}{space}{unit}", _b(default_value)),
        )
    {
        return;
    }

    // This line is left empty even if it is the last one.
    let y = ctx.cursor().1;
    ctx.cursor_move(p.cx as i32, y as i32 + 1);
    if ctx.cursor().1 > p.cy + p.sy - 1 {
        return;
    }
    if let Some(window_value) = &info.window_value {
        let idx = fs
            .wl
            .and_then(|wl| with_state(|st| st.winlinks.with_any(wl, |wl| wl.idx)))
            .unwrap_or_default();
        if !p.at_cursor(ctx).value(
            ctx,
            false,
            &format!("Window value (from window {idx}): "),
            &format!("{}{space}{unit}", _b(window_value)),
        ) {
            return;
        }
    }
    if let Some(global_value) = &info.global_value {
        p.at_cursor(ctx).value(
            ctx,
            false,
            "Global value: ",
            &format!("{}{space}{unit}", _b(global_value)),
        );
    }
}

/// Draw the preview of an item.
fn window_customize_draw(
    view: &CustomizeItem,
    fs: &cmd_find_state,
    ctx: &mut TreeCtx<'_>,
    sx: u32,
    sy: u32,
) {
    match view.type_ {
        window_customize_item_type::WINDOW_CUSTOMIZE_ITEM_KEY => {
            window_customize_draw_key(view, ctx, sx, sy);
        }
        // The item of an environment or an option is for the target that the build had.
        _ if !window_customize_item_is_for(view, fs) => {}
        window_customize_item_type::WINDOW_CUSTOMIZE_ITEM_ENVIRONMENT => {
            window_customize_draw_environment(view, fs, ctx, sx, sy);
        }
        window_customize_item_type::WINDOW_CUSTOMIZE_ITEM_OPTION => {
            window_customize_draw_option(view, fs, ctx, sx, sy);
        }
    }
}

/// The functions of the tree of the mode.
struct CustomizeOps;

impl ModeTreeOps for CustomizeOps {
    fn build(
        &self,
        mode: ModeId,
        _crit: &mut sort_criteria,
        _tag: &mut u64,
        filter: Option<&[u8]>,
    ) {
        // The filter is a C string: a NUL in it ends it.
        window_customize_build(mode, filter.map(until_nul));
    }

    fn has_draw(&self) -> bool {
        true
    }

    fn draw(&self, mode: ModeId, item: ItemData, ctx: &mut TreeCtx<'_>, sx: u32, sy: u32) {
        let host = Host { mode };
        // A title has no item.
        let Some(view) = host.copy(item) else {
            return;
        };
        window_customize_draw(&view, &host.target(), ctx, sx, sy);
    }

    fn menu(&self, mode: ModeId, client: Option<ClientId>, key: key_code) {
        let Some(pane) = with_data(mode, |data| data.pane) else {
            return;
        };
        if window_pane_mode_first_id(pane) == Some(mode) {
            window_customize_key(mode, client, None, None, key, None);
        }
    }

    fn height(&self, _mode: ModeId, _sy: u32) -> Option<u32> {
        Some(12)
    }

    fn help(&self) -> Option<(u32, &'static str, &'static [&'static str])> {
        Some(window_customize_help())
    }
}

const WINDOW_CUSTOMIZE_HELP_LINES: [&str; 12] = [
    "#[fg=themelightgrey]   Enter, s #[#{E:tree-mode-border-style},acs]x#[default] Set %1 value",
    "#[fg=themelightgrey]          S #[#{E:tree-mode-border-style},acs]x#[default] Set global %1 value",
    "#[fg=themelightgrey]          w #[#{E:tree-mode-border-style},acs]x#[default] Set window %1 value",
    "#[fg=themelightgrey]          d #[#{E:tree-mode-border-style},acs]x#[default] Set to default value",
    "#[fg=themelightgrey]          D #[#{E:tree-mode-border-style},acs]x#[default] Set tagged %1s to default value",
    "#[fg=themelightgrey]          u #[#{E:tree-mode-border-style},acs]x#[default] Unset an %1",
    "#[fg=themelightgrey]          U #[#{E:tree-mode-border-style},acs]x#[default] Unset tagged %1s",
    "#[fg=themelightgrey]          a #[#{E:tree-mode-border-style},acs]x#[default] Change array key",
    "#[fg=themelightgrey]          e #[#{E:tree-mode-border-style},acs]x#[default] Open %1 value in editor",
    "#[fg=themelightgrey]          f #[#{E:tree-mode-border-style},acs]x#[default] Enter a filter",
    "#[fg=themelightgrey]          C #[#{E:tree-mode-border-style},acs]x#[default] Toggle only changed items",
    "#[fg=themelightgrey]          v #[#{E:tree-mode-border-style},acs]x#[default] Toggle information",
];

fn window_customize_help() -> (u32, &'static str, &'static [&'static str]) {
    (52, "item", &WINDOW_CUSTOMIZE_HELP_LINES)
}

fn window_customize_init(
    mode: ModeId,
    _item: Option<CmdqItemId>,
    fs: Option<cmd_find_state>,
    args: Option<&args>,
) -> Option<NonNull<screen>> {
    let pane = with_state(|st| st.modes.with_any(mode, |wme| wme.pane))?;

    let data = CustomizeMode {
        pane,
        editor: None,
        format: mode_tree_flag_or_default(args, b'F', WINDOW_CUSTOMIZE_DEFAULT_FORMAT),
        hide_global: false,
        hide_default: false,
        prompt_flags: if args.is_some_and(|args| args.has(b'y')) {
            prompt_flags::PROMPT_ACCEPT
        } else {
            prompt_flags::empty()
        },
        items: Vec::new(),
        fs: fs.unwrap_or_default(),
        change: window_customize_change::WINDOW_CUSTOMIZE_UNSET,
    };
    with_state(|st| {
        st.modes.with_mut_any(mode, |wme| {
            wme.mode_data = ModeData::Customize(Box::new(data));
        })
    });

    let s = mode_tree_start_ops(
        mode,
        pane,
        args,
        Rc::new(CustomizeOps),
        WINDOW_CUSTOMIZE_MENU_ITEMS.as_slice(),
    )?;
    mode_tree_zoom_id(mode, args);

    mode_tree_build_id(mode);
    mode_tree_draw_id(mode);

    Some(s)
}

fn window_customize_free(mode: ModeId) {
    let data = with_state(|st| {
        st.modes.with_mut_any(mode, |wme| {
            std::mem::replace(&mut wme.mode_data, ModeData::None)
        })
    });
    let Some(ModeData::Customize(mut data)) = data else {
        return;
    };

    // The editor goes on in its pane, but nobody wants the text any more.
    if let Some(editor) = data.editor.take() {
        editor.cancel();
    }
    drop(data);
    mode_tree_free_id(mode);
}

fn window_customize_resize(mode: ModeId, sx: u32, sy: u32) {
    mode_tree_resize_id(mode, sx, sy);
}

fn window_customize_update(mode: ModeId) {
    Host { mode }.draw_waiting();
}

/// Return if the value of the option of an item can be edited as text. The editor looks the option
/// up by the text of its name.
fn window_customize_option_editable(item: &CustomizeItem, fs: &cmd_find_state) -> bool {
    if item.type_ != window_customize_item_type::WINDOW_CUSTOMIZE_ITEM_OPTION
        || !window_customize_item_is_for(item, fs)
    {
        return false;
    }
    let Some(owner) = item.owner else {
        return false;
    };

    let name = window_customize_text(&item.name).into_bytes();
    let Some(oe) = options_read(&[owner], |sets| {
        sets[0].find(&name).map(options_entry::table)
    })
    .flatten() else {
        return false;
    };
    oe.is_none_or(|oe| {
        !matches!(
            oe.type_,
            options_table_type::OPTIONS_TABLE_FLAG | options_table_type::OPTIONS_TABLE_CHOICE
        )
    })
}

/// Set an option, or an item of an array option, to a value from the editor. The result is an error
/// if the option is not there or the value is not right.
fn window_customize_set_option_value(item: &CustomizeItem, value: &[u8]) -> Result<(), ()> {
    let owner = item.owner.ok_or(())?;
    let name = window_customize_text(&item.name).into_bytes();
    let oe = options_read(&[owner], |sets| {
        sets[0].find(&name).map(options_entry::table)
    })
    .flatten()
    .ok_or(())?;

    window_customize_set_option_text(item, &name, oe, value)
        .ok_or(())?
        .map_err(|_| ())?;
    if item.option_type == window_customize_option_type::WINDOW_CUSTOMIZE_HOOKS
        && name.starts_with(b"@")
    {
        hooks_add_event(&name);
    }

    options_changed(&name);
    Ok(())
}

/// Set the command of a key binding to a value from the editor. The text of the commands is text:
/// the bytes that are not valid UTF-8 become U+FFFD.
fn window_customize_set_command_value(item: &CustomizeItem, value: &[u8]) -> Result<(), ()> {
    let table = window_customize_find_key(item).ok_or(())?;
    let cmdlist = cmd_parse_bytes(window_customize_text(value).as_bytes(), None).map_err(|_| ())?;
    key_bindings_set_command(table, item.key, cmdlist);
    Ok(())
}

/// Set the note of a key binding to a value from the editor.
fn window_customize_set_note_value(item: &CustomizeItem, value: &[u8]) -> Result<(), ()> {
    let table = window_customize_find_key(item).ok_or(())?;
    key_bindings_set_note(table, item.key, (!value.is_empty()).then(|| value.to_vec()));
    Ok(())
}

/// Set an environment variable to a value from the editor. The value is text: a value that is not
/// valid UTF-8 is shown as `%s-invalid-utf8`.
fn window_customize_set_environment_value(item: &CustomizeItem, value: &[u8]) {
    let Some(env) = item.environ else {
        return;
    };
    let value = window_customize_cstr_text(value);
    window_customize_with_environ(env, |env| {
        let flags = env.find(&item.name).map_or(item.environ_flags, |e| e.flags);
        env.set(&item.name, flags, value.as_bytes());
    });
}

/// The editor has ended: set the value of the item that was edited, if it is still there. `text` is
/// the new text, or none if the editor failed.
fn window_customize_edit_done(
    mode: ModeId,
    edit_type: window_customize_edit_type,
    item: CustomizeItem,
    text: Option<Vec<u8>>,
) {
    // The mode does not wait for this editor any more, if it is the first mode of its pane.
    let Some(host) = Host::find(mode).filter(|host| {
        host.pane()
            .is_some_and(|pane| window_pane_mode_first_id(pane) == Some(mode))
    }) else {
        return;
    };
    host.set_editor(None);

    // An editor that failed, or an empty file, changes nothing.
    let Some(mut text) = text.filter(|text| !text.is_empty()) else {
        return;
    };
    if text.last() == Some(&b'\n') {
        text.pop();
    }
    // The value is a C string: a NUL in the text ends it.
    let value = until_nul(&text);
    let fs = host.target();

    let set = match edit_type {
        window_customize_edit_type::WINDOW_CUSTOMIZE_EDIT_OPTION => {
            !window_customize_option_editable(&item, &fs)
                || window_customize_set_option_value(&item, value).is_ok()
        }
        window_customize_edit_type::WINDOW_CUSTOMIZE_EDIT_KEY_COMMAND => {
            window_customize_set_command_value(&item, value).is_ok()
        }
        window_customize_edit_type::WINDOW_CUSTOMIZE_EDIT_KEY_NOTE => {
            window_customize_set_note_value(&item, value).is_ok()
        }
        window_customize_edit_type::WINDOW_CUSTOMIZE_EDIT_ENVIRONMENT => {
            window_customize_item_is_for(&item, &fs) && {
                window_customize_set_environment_value(&item, value);
                true
            }
        }
    };
    if set {
        host.refresh();
    }
}

/// Open the value of an item in the editor.
fn window_customize_start_edit(host: Host, data: ItemData, client: Option<ClientId>) {
    if host.editing() {
        return;
    }
    let Some(loc) = host.item(data) else {
        return;
    };
    let item = &loc.item;

    let (edit_type, value) = match item.type_ {
        window_customize_item_type::WINDOW_CUSTOMIZE_ITEM_OPTION => {
            if !window_customize_option_editable(item, &loc.fs) {
                return;
            }
            let name = window_customize_text(&item.name).into_bytes();
            let Some(value) = item
                .owner
                .and_then(|owner| {
                    options_read(&[owner], |sets| {
                        sets[0]
                            .find(&name)
                            .map(|o| o.to_bytes(item.array_key.as_deref(), 0))
                    })
                })
                .flatten()
            else {
                return;
            };
            (
                window_customize_edit_type::WINDOW_CUSTOMIZE_EDIT_OPTION,
                value,
            )
        }
        window_customize_item_type::WINDOW_CUSTOMIZE_ITEM_KEY => {
            let name = mode_tree_current_name_id(host.mode);
            let Some(table) = window_customize_find_key(item) else {
                return;
            };
            let (edit_type, value) = match name.as_deref() {
                Some(b"Command") => (
                    window_customize_edit_type::WINDOW_CUSTOMIZE_EDIT_KEY_COMMAND,
                    key_table_row(table, item.key).map(|row| row.command),
                ),
                Some(b"Note") => (
                    window_customize_edit_type::WINDOW_CUSTOMIZE_EDIT_KEY_NOTE,
                    key_table_row(table, item.key).map(|row| row.note.unwrap_or_default()),
                ),
                _ => return,
            };
            let Some(value) = value else {
                return;
            };
            (edit_type, value)
        }
        window_customize_item_type::WINDOW_CUSTOMIZE_ITEM_ENVIRONMENT => {
            if !window_customize_item_is_for(item, &loc.fs) {
                return;
            }
            let Some(value) = item
                .environ
                .and_then(|env| {
                    window_customize_with_environ(env, |env| {
                        env.find(&item.name)
                            .and_then(|e| e.value().map(<[u8]>::to_vec))
                    })
                })
                .flatten()
            else {
                return;
            };
            (
                window_customize_edit_type::WINDOW_CUSTOMIZE_EDIT_ENVIRONMENT,
                value,
            )
        }
    };

    let mode = host.mode;
    let mut buf = until_nul(&value);
    if buf.is_empty() {
        buf = b"\n";
    }
    let item = loc.item;
    let editor = ModeEditor::start(client, buf, move |text| {
        window_customize_edit_done(mode, edit_type, item, text);
    });
    host.set_editor(editor);
}

/// Split the answer of an add prompt into the first word and what follows the blanks after it.
/// None if there is no first word or nothing after it.
fn window_customize_split_word(bytes: &[u8]) -> Option<(&[u8], &[u8])> {
    let end = bytes
        .iter()
        .position(|&b| b == b' ' || b == b'\t')
        .unwrap_or(bytes.len());
    if end == 0 || end == bytes.len() {
        return None;
    }
    let rest = &bytes[end..];
    let skip = rest.iter().position(|&b| b != b' ' && b != b'\t')?;
    Some((&bytes[..end], &rest[skip..]))
}

/// The prompt for a new user option or hook.
struct AddOptionPrompt {
    host: Host,
    item: CustomizeItem,
}

impl PromptHandler for AddOptionPrompt {
    fn input(
        &self,
        client: Option<ClientId>,
        text: Option<&[u8]>,
        _key: prompt_key_result,
    ) -> prompt_result {
        let (host, item) = (self.host, &self.item);
        let Some(text) = text.filter(|text| !text.is_empty()) else {
            return prompt_result::PROMPT_CLOSE;
        };
        let (true, Some(owner)) = (host.alive(), item.owner) else {
            return prompt_result::PROMPT_CLOSE;
        };
        if !window_customize_item_is_for(item, &host.target()) {
            return prompt_result::PROMPT_CLOSE;
        }

        let Some((word, value)) = window_customize_split_word(until_nul(text)) else {
            mode_tree_message(client, b"User option must be @name value");
            return prompt_result::PROMPT_CLOSE;
        };

        let hook = item.option_type == window_customize_option_type::WINDOW_CUSTOMIZE_HOOKS;
        // The name is text: the bytes that are not valid UTF-8 become U+FFFD.
        let name = options_match_name(String::from_utf8_lossy(word).as_ref())
            .ok()
            .filter(|(name, key)| name.starts_with(b"@") && key.is_none());
        let Some((name, _)) = name else {
            let what = if hook { "hook" } else { "option" };
            mode_tree_message(
                client,
                format!("User {what} name must start with @").as_bytes(),
            );
            return prompt_result::PROMPT_CLOSE;
        };

        let value = String::from_utf8_lossy(value);
        options_write(owner, |set| {
            set.set_string(&name, false, value.as_bytes());
        });
        if hook {
            hooks_add_event(&name);
        }
        options_changed(&name);

        host.refresh();

        prompt_result::PROMPT_CLOSE
    }
}

/// Ask for a new user option or hook in the options of an owner.
fn window_customize_add_option(
    host: Host,
    client: Option<ClientId>,
    scope: window_customize_scope,
    owner: Option<OptionsOwner>,
    type_: window_customize_option_type,
) {
    let what = if type_ == window_customize_option_type::WINDOW_CUSTOMIZE_HOOKS {
        "hook"
    } else {
        "option"
    };
    let prompt = format!("New user {what}: ");

    // The prompt has its own item.
    let new_item = CustomizeItem {
        option_type: type_,
        owner,
        ..CustomizeItem::new(
            window_customize_item_type::WINDOW_CUSTOMIZE_ITEM_OPTION,
            scope,
            Vec::new(),
        )
    };
    mode_tree_set_prompt_id(
        host.mode,
        client,
        prompt.as_bytes(),
        b"@",
        prompt_type::PROMPT_TYPE_COMMAND,
        prompt_flags::PROMPT_NOFORMAT,
        Rc::new(AddOptionPrompt {
            host,
            item: new_item,
        }),
    );
}

/// The prompt for a new variable of the environment, or a variable to clear (`-NAME`).
struct AddEnvironmentPrompt {
    host: Host,
    item: CustomizeItem,
}

impl PromptHandler for AddEnvironmentPrompt {
    fn input(
        &self,
        client: Option<ClientId>,
        text: Option<&[u8]>,
        _key: prompt_key_result,
    ) -> prompt_result {
        let (host, item) = (self.host, &self.item);
        let Some(text) = text.filter(|text| !text.is_empty()) else {
            return prompt_result::PROMPT_CLOSE;
        };
        let (true, Some(env)) = (host.alive(), item.environ) else {
            return prompt_result::PROMPT_CLOSE;
        };
        if !window_customize_item_is_for(item, &host.target()) {
            return prompt_result::PROMPT_CLOSE;
        }

        let bytes = until_nul(text);
        if bytes.first() == Some(&b'-') {
            if bytes.len() == 1 || bytes[1..].contains(&b'=') {
                let text = format!("Bad environment variable: {}", window_customize_text(bytes));
                mode_tree_message(client, text.as_bytes());
                return prompt_result::PROMPT_CLOSE;
            }
            window_customize_with_environ(env, |env| env.clear(&bytes[1..]));
        } else {
            let Some(eq) = bytes.iter().position(|&b| b == b'=').filter(|&eq| eq != 0) else {
                mode_tree_message(client, b"Environment variable must be NAME=value");
                return prompt_result::PROMPT_CLOSE;
            };

            // The value is text: the bytes that are not valid UTF-8 become U+FFFD.
            let value = window_customize_text(&bytes[eq + 1..]);
            window_customize_with_environ(env, |env| {
                env.set(&bytes[..eq], environ_flags::empty(), value.as_bytes());
            });
        }

        host.refresh();

        prompt_result::PROMPT_CLOSE
    }
}

/// Ask for a new environment variable in the environment of an owner.
fn window_customize_add_environment(
    host: Host,
    client: Option<ClientId>,
    scope: window_customize_scope,
    env: EnvOwner,
) {
    // The prompt has its own item.
    let new_item = CustomizeItem {
        environ: Some(env),
        ..CustomizeItem::new(
            window_customize_item_type::WINDOW_CUSTOMIZE_ITEM_ENVIRONMENT,
            scope,
            Vec::new(),
        )
    };
    mode_tree_set_prompt_id(
        host.mode,
        client,
        b"New environment: ",
        b"",
        prompt_type::PROMPT_TYPE_COMMAND,
        prompt_flags::PROMPT_NOFORMAT,
        Rc::new(AddEnvironmentPrompt {
            host,
            item: new_item,
        }),
    );
}

/// Does the item of a prompt or an editor still belong to the target that the mode has now?
fn window_customize_item_is_for(item: &CustomizeItem, fs: &cmd_find_state) -> bool {
    if item.type_ == window_customize_item_type::WINDOW_CUSTOMIZE_ITEM_ENVIRONMENT {
        item.environ == window_customize_environ_owner(item.scope, fs)
    } else {
        item.owner == window_customize_get_owner(item.scope, fs)
    }
}

/// Change the option of an item: a flag or a choice changes at once, and any other kind asks for a
/// new value in a prompt. `global` sets the global option, and `pane` sets the option of the pane
/// in place of the one of the window.
fn window_customize_set_option(
    host: Host,
    client: Option<ClientId>,
    data: ItemData,
    global: bool,
    mut pane: bool,
) {
    let Some(loc) = host.item(data) else {
        return;
    };
    let (item, fs) = (&loc.item, &loc.fs);
    let (true, Some(owner)) = (loc.valid, item.owner) else {
        return;
    };
    let name = &item.name;
    let Some(oe) = options_read(&[owner], |sets| {
        sets[0].find(name).map(options_entry::table)
    })
    .flatten() else {
        return;
    };

    if oe.is_some_and(|oe| oe.scope & OPTIONS_TABLE_PANE == 0) {
        pane = false;
    }
    let is_array = oe.is_some_and(|oe| oe.flags & OPTIONS_TABLE_IS_ARRAY != 0);
    use window_customize_scope as scope_;
    let (scope, target) = if is_array {
        (item.scope, owner)
    } else {
        let scope = if global {
            match item.scope {
                scope_::WINDOW_CUSTOMIZE_SESSION => scope_::WINDOW_CUSTOMIZE_GLOBAL_SESSION,
                scope_::WINDOW_CUSTOMIZE_WINDOW | scope_::WINDOW_CUSTOMIZE_PANE => {
                    scope_::WINDOW_CUSTOMIZE_GLOBAL_WINDOW
                }
                scope => scope,
            }
        } else {
            match item.scope {
                scope_::WINDOW_CUSTOMIZE_WINDOW
                | scope_::WINDOW_CUSTOMIZE_PANE
                | scope_::WINDOW_CUSTOMIZE_GLOBAL_WINDOW => {
                    if pane {
                        scope_::WINDOW_CUSTOMIZE_PANE
                    } else {
                        scope_::WINDOW_CUSTOMIZE_WINDOW
                    }
                }
                scope_::WINDOW_CUSTOMIZE_GLOBAL_SESSION => scope_::WINDOW_CUSTOMIZE_SESSION,
                scope => scope,
            }
        };
        let target = if scope == item.scope {
            owner
        } else {
            match window_customize_get_owner(scope, fs) {
                Some(target) => target,
                None => return,
            }
        };
        (scope, target)
    };

    if let Some(oe) = oe.filter(|oe| oe.type_ == options_table_type::OPTIONS_TABLE_FLAG) {
        let _ = oe;
        let Some(flag) = options_read(&[target], |sets| sets[0].number(name)) else {
            return;
        };
        options_write(target, |set| set.set_number(name, i64::from(flag == 0)));
    } else if let Some(oe) = oe.filter(|oe| oe.type_ == options_table_type::OPTIONS_TABLE_CHOICE) {
        let Some(choice) = options_read(&[target], |sets| sets[0].number(name)) else {
            return;
        };
        let choice = if choice as usize + 1 >= oe.choices.len() {
            0
        } else {
            choice + 1
        };
        options_write(target, |set| set.set_number(name, choice));
    } else {
        let text = window_customize_scope_text_of(scope, fs);
        let space = if !text.is_empty() {
            ", for "
        } else if scope != scope_::WINDOW_CUSTOMIZE_SERVER {
            ", global"
        } else {
            ""
        };
        let scope_text = [space.as_bytes(), text.as_bytes(), b") "].concat();
        let prompt = if is_array {
            match &item.array_key {
                None => window_customize_join(&[b"(", name, b"[+]", &scope_text]),
                Some(key) => window_customize_join(&[b"(", name, b"[", key, b"]", &scope_text]),
            }
        } else {
            window_customize_join(&[b"(", name, &scope_text])
        };
        let Some(value) = options_read(&[owner], |sets| {
            sets[0]
                .find(name)
                .map(|o| o.to_bytes(item.array_key.as_deref(), 0))
        })
        .flatten() else {
            return;
        };

        // The prompt has its own item.
        let new_item = CustomizeItem {
            option_type: item.option_type,
            owner: Some(target),
            array_key: item.array_key.clone(),
            ..CustomizeItem::new(
                window_customize_item_type::WINDOW_CUSTOMIZE_ITEM_OPTION,
                scope,
                name.clone(),
            )
        };
        mode_tree_set_prompt_id(
            host.mode,
            client,
            &prompt,
            until_nul(&value),
            prompt_type::PROMPT_TYPE_COMMAND,
            prompt_flags::PROMPT_NOFORMAT,
            Rc::new(SetOptionPrompt {
                host,
                item: new_item,
            }),
        );
    }
}

/// The key of a new item of an array option: the first number that no item has (in the set that
/// has the option).
fn window_customize_new_array_key(set: &options, name: &[u8]) -> Vec<u8> {
    let holder = set.holder(name);
    (0..i32::MAX)
        .find(|idx| !holder.is_some_and(|set| set.has_array_key(name, idx.to_string().as_bytes())))
        .unwrap_or(i32::MAX)
        .to_string()
        .into_bytes()
}

/// The message for an error of an option: the text of the cause, with a capital letter.
fn window_customize_error_text(cause: &[u8]) -> Vec<u8> {
    let mut text = String::from_utf8_lossy(cause).into_owned();
    if let Some(first) = text.get_mut(0..1) {
        first.make_ascii_uppercase();
    }
    text.into_bytes()
}

/// Set the option of an item to a value, or the item of an array option (a new item if the item
/// has no key). The result is the text of the cause if the value is not right.
fn window_customize_set_option_text(
    item: &CustomizeItem,
    name: &[u8],
    oe: Option<&'static options_table_entry>,
    value: &[u8],
) -> Option<Result<(), Vec<u8>>> {
    let owner = item.owner?;
    if oe.is_some_and(|oe| oe.flags & OPTIONS_TABLE_IS_ARRAY != 0) {
        // The text of an array item is text: the bytes that are not valid UTF-8 become U+FFFD.
        let value = String::from_utf8_lossy(value);
        options_write(owner, |set| {
            let key = item
                .array_key
                .clone()
                .unwrap_or_else(|| window_customize_new_array_key(set, name));
            match set.holder_mut(name) {
                Some(holder) => holder
                    .set_array(name, Some(key.as_slice()), value.as_bytes(), false)
                    .map_err(CString::into_bytes),
                None => Ok(()),
            }
        })
    } else {
        options_write(owner, |set| {
            options_from_string_bytes(set, oe, name, Some(value), false)
        })
    }
}

/// The prompt for the new value of an option, or of an item of an array option.
struct SetOptionPrompt {
    host: Host,
    item: CustomizeItem,
}

impl PromptHandler for SetOptionPrompt {
    fn input(
        &self,
        client: Option<ClientId>,
        text: Option<&[u8]>,
        _key: prompt_key_result,
    ) -> prompt_result {
        let (host, item) = (self.host, &self.item);
        let Some(text) = text.filter(|text| !text.is_empty()) else {
            return prompt_result::PROMPT_CLOSE;
        };
        let (true, Some(owner)) = (host.alive(), item.owner) else {
            return prompt_result::PROMPT_CLOSE;
        };
        if !window_customize_item_is_for(item, &host.target()) {
            return prompt_result::PROMPT_CLOSE;
        }
        let name = &item.name;
        let Some(oe) = options_read(&[owner], |sets| {
            sets[0].find(name).map(options_entry::table)
        })
        .flatten() else {
            return prompt_result::PROMPT_CLOSE;
        };

        if let Some(Err(cause)) = window_customize_set_option_text(item, name, oe, text) {
            mode_tree_message(client, &window_customize_error_text(&cause));
        }

        if item.option_type == window_customize_option_type::WINDOW_CUSTOMIZE_HOOKS
            && name.starts_with(b"@")
        {
            hooks_add_event(name);
        }

        options_changed(name);
        host.refresh();

        prompt_result::PROMPT_CLOSE
    }
}

/// The prompt for a new key of an item of an array option.
struct SetArrayKeyPrompt {
    host: Host,
    item: CustomizeItem,
}

impl PromptHandler for SetArrayKeyPrompt {
    fn input(
        &self,
        client: Option<ClientId>,
        text: Option<&[u8]>,
        _key: prompt_key_result,
    ) -> prompt_result {
        let (host, item) = (self.host, &self.item);
        let Some(text) = text.filter(|text| !text.is_empty()) else {
            return prompt_result::PROMPT_CLOSE;
        };
        let (true, Some(owner), Some(array_key)) = (host.alive(), item.owner, &item.array_key)
        else {
            return prompt_result::PROMPT_CLOSE;
        };
        if !window_customize_item_is_for(item, &host.target()) {
            return prompt_result::PROMPT_CLOSE;
        }

        let name = &item.name;
        let new_key = window_customize_text(text).into_bytes();
        let moved = options_write(owner, |set| {
            let holder = set.holder_mut(name)?;
            if holder.has_array_key(name, &new_key) {
                return None;
            }
            let value = holder.find(name)?.to_bytes(Some(array_key), 0);
            let value = window_customize_text(&value);
            Some(
                holder
                    .set_array(name, Some(new_key.as_slice()), value.as_bytes(), false)
                    .map_err(CString::into_bytes),
            )
        })
        .flatten();
        match moved {
            None => return prompt_result::PROMPT_CLOSE,
            Some(Err(cause)) => {
                mode_tree_message(client, &window_customize_error_text(&cause));
                return prompt_result::PROMPT_CLOSE;
            }
            Some(Ok(())) => (),
        }

        options_write(owner, |set| {
            _ = options_unset_found(set, name, Some(array_key));
        });
        options_changed(name);
        host.refresh();

        prompt_result::PROMPT_CLOSE
    }
}

/// Ask for a new key for the item of an array option.
fn window_customize_set_array_key(host: Host, client: Option<ClientId>, data: ItemData) {
    let Some(loc) = host.item(data) else {
        return;
    };
    let item = &loc.item;
    let (true, Some(owner), Some(array_key)) = (loc.valid, item.owner, &item.array_key) else {
        return;
    };

    let prompt = window_customize_join(&[b"(", &item.name, b"[", array_key, b"]) "]);
    let new_item = CustomizeItem {
        option_type: item.option_type,
        owner: Some(owner),
        array_key: item.array_key.clone(),
        ..CustomizeItem::new(
            window_customize_item_type::WINDOW_CUSTOMIZE_ITEM_OPTION,
            item.scope,
            item.name.clone(),
        )
    };
    mode_tree_set_prompt_id(
        host.mode,
        client,
        &prompt,
        array_key,
        prompt_type::PROMPT_TYPE_COMMAND,
        prompt_flags::PROMPT_NOFORMAT,
        Rc::new(SetArrayKeyPrompt {
            host,
            item: new_item,
        }),
    );
}

/// The prompt for the new value of a variable of the environment.
struct SetEnvironmentPrompt {
    host: Host,
    item: CustomizeItem,
}

impl PromptHandler for SetEnvironmentPrompt {
    fn input(
        &self,
        _client: Option<ClientId>,
        text: Option<&[u8]>,
        _key: prompt_key_result,
    ) -> prompt_result {
        let (host, item) = (self.host, &self.item);
        // An empty text is a value here.
        let (Some(text), true, Some(env)) = (text, host.alive(), item.environ) else {
            return prompt_result::PROMPT_CLOSE;
        };
        if !window_customize_item_is_for(item, &host.target()) {
            return prompt_result::PROMPT_CLOSE;
        }

        // The value is text: a value that is not valid UTF-8 is shown as `%s-invalid-utf8`.
        let value = window_customize_cstr_text(text);
        window_customize_with_environ(env, |env| {
            let flags = env.find(&item.name).map_or(item.environ_flags, |e| e.flags);
            env.set(&item.name, flags, value.as_bytes());
        });
        host.refresh();

        prompt_result::PROMPT_CLOSE
    }
}

fn window_customize_set_environment(
    host: Host,
    client: Option<ClientId>,
    data: ItemData,
    global: bool,
) {
    let Some(loc) = host.item(data) else {
        return;
    };
    let item = &loc.item;
    let (true, Some(owner)) = (loc.valid, item.environ) else {
        return;
    };
    let Some((flags, value)) = window_customize_with_environ(owner, |env| {
        env.find(&item.name)
            .map(|e| (e.flags, e.value().unwrap_or_default().to_vec()))
    })
    .flatten() else {
        return;
    };

    let (scope, env) = if global {
        (
            window_customize_scope::WINDOW_CUSTOMIZE_GLOBAL_ENVIRONMENT,
            EnvOwner::Global,
        )
    } else {
        (item.scope, owner)
    };

    let text = window_customize_scope_text_of(scope, &loc.fs);
    let space = if !text.is_empty() {
        ", for "
    } else if scope == window_customize_scope::WINDOW_CUSTOMIZE_GLOBAL_ENVIRONMENT {
        ", global"
    } else {
        ""
    };
    let prompt = format!("({}{space}{text}) ", _b(&item.name));

    // The prompt has its own item.
    let new_item = CustomizeItem {
        environ: Some(env),
        environ_flags: flags,
        ..CustomizeItem::new(
            window_customize_item_type::WINDOW_CUSTOMIZE_ITEM_ENVIRONMENT,
            scope,
            item.name.clone(),
        )
    };
    mode_tree_set_prompt_id(
        host.mode,
        client,
        prompt.as_bytes(),
        until_nul(&value),
        prompt_type::PROMPT_TYPE_COMMAND,
        prompt_flags::PROMPT_NOFORMAT,
        Rc::new(SetEnvironmentPrompt {
            host,
            item: new_item,
        }),
    );
}

/// The mode that a command of customize-mode works for. A prompt keeps it: the mode can be gone
/// when the prompt ends (see `alive`).
#[derive(Clone, Copy)]
struct Host {
    mode: ModeId,
}

/// An item of the last build, with the target that it was checked against. An item that does not
/// belong to the target has no owner of options and no environment.
struct Located {
    item: CustomizeItem,
    fs: cmd_find_state,
    /// Does the item belong to the target that the mode has now?
    valid: bool,
}

impl Host {
    /// The host of a mode, or none if the mode is gone.
    fn find(mode: ModeId) -> Option<Self> {
        with_data(mode, |_| Self { mode })
    }

    /// Is the mode still there? The prompts that it opened do nothing when it is not.
    fn alive(self) -> bool {
        with_data(self.mode, |_| ()).is_some()
    }

    /// The pane of the mode.
    fn pane(self) -> Option<PaneId> {
        with_data(self.mode, |data| data.pane)
    }

    /// The target of the mode: its state if it is valid, else the pane.
    fn target(self) -> cmd_find_state {
        window_customize_target(self.mode)
    }

    fn prompt_flags(self) -> prompt_flags {
        with_data(self.mode, |data| data.prompt_flags).unwrap_or_else(prompt_flags::empty)
    }

    fn change(self) -> window_customize_change {
        with_data(self.mode, |data| data.change)
            .unwrap_or(window_customize_change::WINDOW_CUSTOMIZE_UNSET)
    }

    fn set_change(self, change: window_customize_change) {
        with_data(self.mode, |data| data.change = change);
    }

    /// Is an editor open for an item?
    fn editing(self) -> bool {
        with_data(self.mode, |data| data.editor.is_some()).unwrap_or(false)
    }

    /// Keep the editor that is open (none for none).
    fn set_editor(self, editor: Option<ModeEditor>) {
        // The old editor is dropped in the scope, and its drop calls no mode code.
        with_data(self.mode, |data| data.editor = editor);
    }

    /// While an editor is open, say so in the middle of the screen of the pane.
    fn draw_waiting(self) {
        // The editor is copied: the drawing is server code.
        let editor = with_data(self.mode, |data| data.editor.clone()).flatten();
        if let (Some(editor), Some(pane)) = (editor, self.pane()) {
            editor.draw_waiting(pane);
        }
    }

    /// The data of the current line, or none for a line that is a title (it has no item).
    fn current(self) -> Option<ItemData> {
        mode_tree_current_item(self.mode).filter(|data| data.number() != 0)
    }

    /// A copy of the item with this data, from the last build. It is none for a line that is a
    /// title.
    fn copy(self, data: ItemData) -> Option<CustomizeItem> {
        let place = usize::try_from(data.number().checked_sub(1)?).ok()?;
        // The data is one that the last build made (a build gives new data to all the lines), and
        // `get` finds nothing for one that is not in the list.
        with_data(self.mode, |data| data.items.get(place).cloned()).flatten()
    }

    /// The item with this data, from the last build, with the target. It is none for a line that
    /// is a title. An item that does not belong to the target has no owner of options and no
    /// environment.
    fn item(self, data: ItemData) -> Option<Located> {
        let fs = self.target();
        let mut item = self.copy(data)?;
        let valid = window_customize_item_is_for(&item, &fs);
        if !valid {
            item.owner = None;
            item.environ = None;
        }
        Some(Located { item, fs, valid })
    }

    /// Build the tree again, draw it and redraw the pane.
    fn refresh(self) {
        mode_tree_build_id(self.mode);
        mode_tree_draw_id(self.mode);
        if let Some(pane) = self.pane() {
            mode_tree_redraw_pane(pane);
        }
    }
}

/// Run a function on the environment of an owner (none if the session is gone).
fn window_customize_with_environ<R>(
    owner: EnvOwner,
    f: impl FnOnce(&mut Environ) -> R,
) -> Option<R> {
    match owner {
        EnvOwner::Global => with_global_environ(f),
        EnvOwner::Session(s) => with_session_environ(s, f),
    }
}

/// The table of the key binding of an item, if the table and the binding are there.
fn window_customize_find_key(item: &CustomizeItem) -> Option<KeyTableId> {
    let table = key_tables_find(item.table.as_deref()?)?;
    (!key_bindings_get(table, item.key).is_null()).then_some(table)
}

fn window_customize_unset_environment(host: Host, data: ItemData, loc: &Located) {
    let (item, Some(owner)) = (&loc.item, loc.item.environ) else {
        return;
    };
    if window_customize_with_environ(owner, |env| env.find(&item.name).is_none()) != Some(false) {
        return;
    }
    if host.current() == Some(data) {
        mode_tree_up_id(host.mode, false);
    }
    window_customize_with_environ(owner, |env| env.unset(&item.name));
}

fn window_customize_unset_option(host: Host, data: ItemData, loc: &Located) {
    let (item, Some(owner)) = (&loc.item, loc.item.owner) else {
        return;
    };
    if options_read(&[owner], |sets| sets[0].find(&item.name).is_some()) != Some(true) {
        return;
    }
    if item.array_key.is_some() && host.current() == Some(data) {
        mode_tree_up_id(host.mode, false);
    }
    options_write(owner, |set| {
        _ = options_unset_found(set, &item.name, item.array_key.as_deref());
    });
}

fn window_customize_reset_option(loc: &Located) {
    let (item, Some(owner)) = (&loc.item, loc.item.owner) else {
        return;
    };
    if item.array_key.is_some() {
        return;
    }
    options_write(owner, |set| options_unset_chain(set, &item.name));
}

/// What a prompt of a key binding changes.
#[derive(Copy, Clone)]
enum KeyEdit {
    Command,
    Note,
}

/// The prompt for the new commands, or the new note, of a key binding.
struct SetKeyPrompt {
    host: Host,
    item: CustomizeItem,
    edit: KeyEdit,
}

impl PromptHandler for SetKeyPrompt {
    fn input(
        &self,
        client: Option<ClientId>,
        text: Option<&[u8]>,
        _key: prompt_key_result,
    ) -> prompt_result {
        let (host, item) = (self.host, &self.item);
        let Some(text) = text.filter(|text| !text.is_empty()) else {
            return prompt_result::PROMPT_CLOSE;
        };
        if !host.alive() {
            return prompt_result::PROMPT_CLOSE;
        }
        let Some(table) = window_customize_find_key(item) else {
            return prompt_result::PROMPT_CLOSE;
        };

        match self.edit {
            KeyEdit::Command => {
                // The text of the commands is text: bytes that are not valid UTF-8 become U+FFFD.
                let command = window_customize_text(text);
                match cmd_parse_bytes(command.as_bytes(), None) {
                    Ok(cmdlist) => {
                        key_bindings_set_command(table, item.key, cmdlist);
                    }
                    Err(mut cause) => {
                        if let Some(first) = cause.first_mut() {
                            first.make_ascii_uppercase();
                        }
                        mode_tree_message(client, &cause);
                        return prompt_result::PROMPT_CLOSE;
                    }
                }
            }
            KeyEdit::Note => {
                key_bindings_set_note(table, item.key, Some(until_nul(text).to_vec()));
            }
        }
        host.refresh();

        prompt_result::PROMPT_CLOSE
    }
}

fn window_customize_set_key(host: Host, client: Option<ClientId>, data: ItemData) {
    let Some(loc) = host.item(data) else {
        return;
    };
    let item = &loc.item;
    let Some(table) = window_customize_find_key(item) else {
        return;
    };
    let key = item.key;

    let (edit, value) = match mode_tree_current_name_id(host.mode).as_deref() {
        Some(b"Repeat") => {
            key_bindings_toggle_repeat(table, key);
            return;
        }
        Some(b"Command") => (
            KeyEdit::Command,
            key_table_row(table, key).map(|row| row.command),
        ),
        Some(b"Note") => (
            KeyEdit::Note,
            key_table_row(table, key).map(|row| row.note.unwrap_or_default()),
        ),
        _ => return,
    };
    let Some(value) = value else {
        return;
    };

    let prompt = format!("({}) ", _b(&key_string_lookup_key(key, 0)));
    let new_item = CustomizeItem {
        table: item.table.clone(),
        key,
        ..CustomizeItem::new(
            window_customize_item_type::WINDOW_CUSTOMIZE_ITEM_KEY,
            item.scope,
            Vec::new(),
        )
    };
    mode_tree_set_prompt_id(
        host.mode,
        client,
        prompt.as_bytes(),
        until_nul(&value),
        prompt_type::PROMPT_TYPE_COMMAND,
        prompt_flags::PROMPT_NOFORMAT,
        Rc::new(SetKeyPrompt {
            host,
            item: new_item,
            edit,
        }),
    );
}

/// The prompt for a new key binding: the key and the commands.
struct AddKeyPrompt {
    host: Host,
    item: CustomizeItem,
}

impl PromptHandler for AddKeyPrompt {
    fn input(
        &self,
        client: Option<ClientId>,
        text: Option<&[u8]>,
        _key: prompt_key_result,
    ) -> prompt_result {
        let (host, item) = (self.host, &self.item);
        let Some(text) = text.filter(|text| !text.is_empty()) else {
            return prompt_result::PROMPT_CLOSE;
        };
        if !host.alive() {
            return prompt_result::PROMPT_CLOSE;
        }

        let Some((word, command)) = window_customize_split_word(until_nul(text)) else {
            mode_tree_message(client, b"Key binding must be key command");
            return prompt_result::PROMPT_CLOSE;
        };

        let key = key_string_lookup_string(word);
        if key == KEYC_NONE || key == KEYC_UNKNOWN {
            mode_tree_message(client, format!("Unknown key: {}", _b(word)).as_bytes());
            return prompt_result::PROMPT_CLOSE;
        }

        // The text of the commands is text: bytes that are not valid UTF-8 become U+FFFD.
        let command = String::from_utf8_lossy(command);
        match cmd_parse_bytes(command.as_bytes(), None) {
            Err(mut cause) => {
                if let Some(first) = cause.first_mut() {
                    first.make_ascii_uppercase();
                }
                mode_tree_message(client, &cause);
            }
            Ok(cmdlist) => {
                key_bindings_bind(
                    item.table.as_deref().unwrap_or_default(),
                    key,
                    None,
                    false,
                    Some(cmdlist),
                );
                host.refresh();
            }
        }

        prompt_result::PROMPT_CLOSE
    }
}

/// Ask for a new key binding in a table.
fn window_customize_add_key(host: Host, client: Option<ClientId>, table: Vec<u8>) {
    let prompt = format!("New key in {}: ", _b(&table));

    // The prompt has its own item.
    let new_item = CustomizeItem {
        table: Some(table),
        ..CustomizeItem::new(
            window_customize_item_type::WINDOW_CUSTOMIZE_ITEM_KEY,
            window_customize_scope::WINDOW_CUSTOMIZE_KEY,
            Vec::new(),
        )
    };
    mode_tree_set_prompt_id(
        host.mode,
        client,
        prompt.as_bytes(),
        b"",
        prompt_type::PROMPT_TYPE_COMMAND,
        prompt_flags::PROMPT_NOFORMAT,
        Rc::new(AddKeyPrompt {
            host,
            item: new_item,
        }),
    );
}

fn window_customize_unset_key(host: Host, data: ItemData, item: &CustomizeItem) {
    let (Some(_), Some(name)) = (window_customize_find_key(item), item.table.as_deref()) else {
        return;
    };
    if host.current() == Some(data) {
        mode_tree_up_id(host.mode, false);
    }
    key_bindings_unbind(name, item.key);
}

fn window_customize_reset_key(host: Host, data: ItemData, item: &CustomizeItem) {
    let (Some(table), Some(name)) = (window_customize_find_key(item), item.table.as_deref()) else {
        return;
    };
    let Some((has_default, same_list)) = key_binding_default_state(table, item.key) else {
        return;
    };
    if has_default && same_list {
        return;
    }
    if !has_default && host.current() == Some(data) {
        mode_tree_up_id(host.mode, false);
    }
    key_bindings_restore(name, item.key);
}

/// Unset or reset the item with this data, as the mode says (`change`): one of the tagged items,
/// or the current one.
fn window_customize_change_item(host: Host, data: ItemData) {
    let Some(loc) = host.item(data) else {
        return;
    };
    let item = &loc.item;
    let name = (item.type_ == window_customize_item_type::WINDOW_CUSTOMIZE_ITEM_OPTION)
        .then(|| item.name.clone());

    match host.change() {
        window_customize_change::WINDOW_CUSTOMIZE_UNSET => match item.type_ {
            window_customize_item_type::WINDOW_CUSTOMIZE_ITEM_KEY => {
                window_customize_unset_key(host, data, item);
            }
            window_customize_item_type::WINDOW_CUSTOMIZE_ITEM_ENVIRONMENT => {
                window_customize_unset_environment(host, data, &loc);
            }
            window_customize_item_type::WINDOW_CUSTOMIZE_ITEM_OPTION => {
                window_customize_unset_option(host, data, &loc);
            }
        },
        window_customize_change::WINDOW_CUSTOMIZE_RESET => match item.type_ {
            window_customize_item_type::WINDOW_CUSTOMIZE_ITEM_KEY => {
                window_customize_reset_key(host, data, item);
            }
            window_customize_item_type::WINDOW_CUSTOMIZE_ITEM_OPTION => {
                window_customize_reset_option(&loc);
            }
            window_customize_item_type::WINDOW_CUSTOMIZE_ITEM_ENVIRONMENT => (),
        },
    }
    if let Some(name) = name {
        options_changed(&name);
    }
}

/// The prompt that asks if the current item (or the tagged items) should be unset or reset: the
/// answer is `y` and nothing else. The mode says which change it is (`change`).
struct ChangePrompt {
    host: Host,
    tagged: bool,
}

impl PromptHandler for ChangePrompt {
    fn input(
        &self,
        _client: Option<ClientId>,
        text: Option<&[u8]>,
        _key: prompt_key_result,
    ) -> prompt_result {
        let host = self.host;
        let Some(text) = text.filter(|text| !text.is_empty()) else {
            return prompt_result::PROMPT_CLOSE;
        };
        if !host.alive() || !text.eq_ignore_ascii_case(b"y") {
            return prompt_result::PROMPT_CLOSE;
        }

        if self.tagged {
            mode_tree_each_tagged_id(host.mode, false, |data| {
                if data.number() != 0 {
                    window_customize_change_item(host, data);
                }
            });
        } else {
            let Some(data) = host.current() else {
                return prompt_result::PROMPT_CLOSE;
            };
            window_customize_change_item(host, data);
        }
        host.refresh();

        prompt_result::PROMPT_CLOSE
    }
}

/// Open the prompt of a change: one key answers it, and `-y` of the command accepts it.
fn window_customize_open_change(
    host: Host,
    client: Option<ClientId>,
    prompt: &[u8],
    change: window_customize_change,
    tagged: bool,
) {
    let handler = Rc::new(ChangePrompt { host, tagged });
    host.set_change(change);
    mode_tree_set_prompt_id(
        host.mode,
        client,
        prompt,
        b"",
        prompt_type::PROMPT_TYPE_COMMAND,
        prompt_flags::PROMPT_SINGLE | prompt_flags::PROMPT_NOFORMAT | host.prompt_flags(),
        handler,
    );
}

/// Ask for a new item in the tree that is the current line, if it is a title. Return if it is.
fn window_customize_add_current(host: Host, client: Option<ClientId>) -> bool {
    use window_customize_option_type as kind;
    use window_customize_scope as scope_;

    // C reads the name of a line of an empty list (a null pointer); there is nothing to add.
    let Some(name) = mode_tree_current_name_id(host.mode) else {
        return false;
    };
    // The name is text: the bytes that are not valid UTF-8 become U+FFFD.
    let name = window_customize_text(&name);
    let fs = host.target();

    let option = |scope, type_| {
        window_customize_add_option(
            host,
            client,
            scope,
            window_customize_get_owner(scope, &fs),
            type_,
        );
    };
    match &*name {
        "Server Options" => option(
            scope_::WINDOW_CUSTOMIZE_SERVER,
            kind::WINDOW_CUSTOMIZE_OPTIONS,
        ),
        "Session Options" => option(
            scope_::WINDOW_CUSTOMIZE_SESSION,
            kind::WINDOW_CUSTOMIZE_OPTIONS,
        ),
        "Window & Pane Options" => {
            option(
                scope_::WINDOW_CUSTOMIZE_PANE,
                kind::WINDOW_CUSTOMIZE_OPTIONS,
            );
        }
        "Session Hooks" => option(
            scope_::WINDOW_CUSTOMIZE_SESSION,
            kind::WINDOW_CUSTOMIZE_HOOKS,
        ),
        "Window & Pane Hooks" => {
            option(scope_::WINDOW_CUSTOMIZE_PANE, kind::WINDOW_CUSTOMIZE_HOOKS);
        }
        "Global Environment" => window_customize_add_environment(
            host,
            client,
            scope_::WINDOW_CUSTOMIZE_GLOBAL_ENVIRONMENT,
            EnvOwner::Global,
        ),
        "Session Environment" => {
            if let Some(s) = fs.s {
                window_customize_add_environment(
                    host,
                    client,
                    scope_::WINDOW_CUSTOMIZE_SESSION_ENVIRONMENT,
                    EnvOwner::Session(s),
                );
            }
        }
        _ => {
            let Some(table) = name.strip_prefix("Key Table - ") else {
                return false;
            };
            window_customize_add_key(host, client, table.as_bytes().to_vec());
        }
    }
    true
}

fn window_customize_key(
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
    let finished: bool;
    let host = Host { mode };

    'out: {
        // While an editor is open, only the keys that end the mode are used.
        if host.editing() {
            finished = key == b'q' as u64 || key == b'\x1b' as u64 || key == b'\x03' as u64;
            break 'out;
        }

        finished = mode_tree_key_id(mode, client, &mut key, mouse, None);

        // The line that is current now: its data and its item (none for a title).
        let current = host
            .current()
            .and_then(|data| Some((data, host.copy(data)?)));
        // The option of an item changed.
        let changed = |item: &CustomizeItem| {
            options_changed(window_customize_text(&item.name).as_bytes());
        };

        match u8::try_from(key).ok() {
            Some(b'e') => {
                if let Some((data, _)) = &current {
                    window_customize_start_edit(host, *data, client);
                }
            }
            Some(b'a') => {
                if let Some((data, item)) = &current
                    && item.type_ == window_customize_item_type::WINDOW_CUSTOMIZE_ITEM_OPTION
                {
                    window_customize_set_array_key(host, client, *data);
                }
            }
            Some(b'\r' | b's') => match &current {
                None => {
                    if window_customize_add_current(host, client) {
                        mode_tree_build_id(host.mode);
                    }
                }
                Some((data, item)) => {
                    match item.type_ {
                        window_customize_item_type::WINDOW_CUSTOMIZE_ITEM_KEY => {
                            window_customize_set_key(host, client, *data);
                        }
                        window_customize_item_type::WINDOW_CUSTOMIZE_ITEM_ENVIRONMENT => {
                            window_customize_set_environment(host, client, *data, false);
                        }
                        window_customize_item_type::WINDOW_CUSTOMIZE_ITEM_OPTION => {
                            window_customize_set_option(host, client, *data, false, true);
                            changed(item);
                        }
                    }
                    mode_tree_build_id(host.mode);
                }
            },
            Some(b'w') => {
                if let Some((data, item)) = &current
                    && item.type_ == window_customize_item_type::WINDOW_CUSTOMIZE_ITEM_OPTION
                {
                    window_customize_set_option(host, client, *data, false, false);
                    changed(item);
                    mode_tree_build_id(host.mode);
                }
            }
            Some(b'S' | b'W') => {
                if let Some((data, item)) = &current
                    && item.type_ != window_customize_item_type::WINDOW_CUSTOMIZE_ITEM_KEY
                {
                    if item.type_ == window_customize_item_type::WINDOW_CUSTOMIZE_ITEM_ENVIRONMENT {
                        window_customize_set_environment(host, client, *data, true);
                    } else {
                        window_customize_set_option(host, client, *data, true, false);
                        changed(item);
                    }
                    mode_tree_build_id(host.mode);
                }
            }
            Some(b'd') => {
                if let Some((_, item)) = &current
                    && !(item.type_ == window_customize_item_type::WINDOW_CUSTOMIZE_ITEM_OPTION
                        && item.array_key.is_some())
                    && item.type_ != window_customize_item_type::WINDOW_CUSTOMIZE_ITEM_ENVIRONMENT
                {
                    let prompt = window_customize_join(&[b"Reset ", &item.name, b" to default? "]);
                    window_customize_open_change(
                        host,
                        client,
                        &prompt,
                        window_customize_change::WINDOW_CUSTOMIZE_RESET,
                        false,
                    );
                }
            }
            Some(b'D') => {
                let tagged = mode_tree_count_tagged_id(host.mode);
                if tagged != 0 {
                    let prompt = format!("Reset {tagged} tagged to default? ");
                    window_customize_open_change(
                        host,
                        client,
                        prompt.as_bytes(),
                        window_customize_change::WINDOW_CUSTOMIZE_RESET,
                        true,
                    );
                }
            }
            Some(b'u') => {
                if let Some((_, item)) = &current {
                    let prompt = match &item.array_key {
                        Some(key) => {
                            window_customize_join(&[b"Unset ", &item.name, b"[", key, b"]? "])
                        }
                        None => window_customize_join(&[b"Unset ", &item.name, b"? "]),
                    };
                    window_customize_open_change(
                        host,
                        client,
                        &prompt,
                        window_customize_change::WINDOW_CUSTOMIZE_UNSET,
                        false,
                    );
                }
            }
            Some(b'U') => {
                let tagged = mode_tree_count_tagged_id(host.mode);
                if tagged != 0 {
                    let prompt = format!("Unset {tagged} tagged? ");
                    window_customize_open_change(
                        host,
                        client,
                        prompt.as_bytes(),
                        window_customize_change::WINDOW_CUSTOMIZE_UNSET,
                        true,
                    );
                }
            }
            Some(b'H') => {
                with_data(mode, |data| data.hide_global = !data.hide_global);
                mode_tree_build_id(host.mode);
            }
            Some(b'C') => {
                with_data(mode, |data| data.hide_default = !data.hide_default);
                mode_tree_build_id(host.mode);
            }
            _ => (),
        }
    }
    // out:
    if finished {
        window_pane_reset_mode_id(pane);
    } else {
        mode_tree_draw_id(host.mode);
        host.draw_waiting();
        mode_tree_redraw_pane(pane);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_tag_of_a_key_or_a_variable_follows_its_place_and_name() {
        let key = |table: &[u8], key, part| window_customize_key_tag(table, key, part);
        assert_eq!(key(b"t", Some(97), 1), key(b"t", Some(97), 1));
        assert_ne!(key(b"t", Some(97), 1), key(b"t", Some(97), 2));
        assert_ne!(key(b"t", Some(97), 0), key(b"t", Some(98), 0));
        assert_ne!(key(b"t", Some(97), 0), key(b"u", Some(97), 0));
        assert_ne!(
            key(b"t", None, 0),
            key(b"t", Some(0), 0),
            "a key 0 is a key"
        );

        let env = window_customize_env_tag;
        let session = EnvOwner::Session(SessionId(1));
        assert_eq!(env(session, b"A"), env(session, b"A"));
        assert_ne!(env(session, b"A"), env(session, b"B"));
        assert_ne!(env(session, b"A"), env(EnvOwner::Global, b"A"));
        assert_ne!(
            env(session, b"A"),
            env(EnvOwner::Session(SessionId(2)), b"A")
        );
    }

    #[test]
    fn a_tag_follows_what_an_item_is() {
        let tag = window_customize_get_tag;
        let session = OptionsOwner::Session(SessionId(1));
        let pane = OptionsOwner::Pane(PaneId(1));

        // A user option and an item of an array have the same tag in every build.
        assert_eq!(
            tag(session, b"@a", None, None),
            tag(session, b"@a", None, None)
        );
        assert_ne!(
            tag(session, b"@a", None, None),
            tag(pane, b"@a", None, None)
        );
        assert_ne!(
            tag(session, b"@a", None, None),
            tag(session, b"@b", None, None)
        );
        let item = |key: &str| tag(session, b"status-format", Some(key.as_bytes()), None);
        assert_eq!(item("0"), item("0"));
        assert_ne!(item("0"), item("1"));
        assert_ne!(item("0"), tag(session, b"status-format", None, None));

        // An option of the table has the tag of its place in the table, in every scope.
        let oe = options_search("escape-time");
        assert_eq!(tag(session, b"x", None, oe), tag(pane, b"y", None, oe));
        assert_ne!(
            tag(session, b"x", None, oe),
            tag(session, b"x", None, options_search("status"))
        );
        // A tag of a hash has bit 62 and no bit 63, so it is not one of the other tags.
        assert_eq!(tag(session, b"@a", None, None) >> 62, 1);
        assert_eq!(tag(session, b"x", None, oe) >> 62, 2);
    }

    #[test]
    fn an_add_answer_is_a_word_and_a_value() {
        let split = window_customize_split_word;

        assert_eq!(split(b"@name value"), Some((&b"@name"[..], &b"value"[..])));
        assert_eq!(split(b"a \t  b c "), Some((&b"a"[..], &b"b c "[..])));
        assert_eq!(split(b"name"), None);
        assert_eq!(split(b"name  \t"), None);
        assert_eq!(split(b" name value"), None);
        assert_eq!(split(b""), None);
    }
}
