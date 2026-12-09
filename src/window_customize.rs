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

    ops: ModeOps::Raw(RawModeOps {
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

#[repr(C)]
pub struct window_customize_itemdata {
    data: *mut window_customize_modedata,
    type_: window_customize_item_type,
    option_type: window_customize_option_type,
    scope: window_customize_scope,

    table: *mut u8,
    key: key_code,

    oo: *mut options,
    environ: *mut Environ,
    environ_flags: environ_flags,
    name: *mut u8,
    /// The key of the array item, null for anything that is not an item of an array.
    array_key: *mut u8,
}

/// What a line of the tree stands for, as a value (the form of `window_customize_itemdata` that
/// the build makes, with no pointers).
struct CustomizeItem {
    type_: window_customize_item_type,
    option_type: window_customize_option_type,
    scope: window_customize_scope,
    owner: Option<OptionsOwner>,
    name: Vec<u8>,
    array_key: Option<String>,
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

/// The pointer of an environment (adapter: the items of the mode still hold pointers), or null if
/// the environment is gone.
fn window_customize_environ_ptr(owner: EnvOwner) -> *mut Environ {
    match owner {
        EnvOwner::Global => with_global_environ(std::ptr::from_mut),
        EnvOwner::Session(s) => with_session_environ(s, std::ptr::from_mut),
    }
    .unwrap_or(null_mut())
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

#[repr(C)]
pub struct window_customize_modedata {
    mode: ModeId,
    wp: *mut window_pane,
    dead: i32,
    references: i32,

    data: *mut mode_tree_data,
    /// The editor that is open for an item, with the data for its callback.
    editor: *mut spawn_editor_state,
    edit: *mut window_customize_editdata,
    format: *mut u8,
    hide_global: bool,
    hide_default: bool,
    prompt_flags: prompt_flags,

    item_list: *mut *mut window_customize_itemdata,
    item_size: u32,

    fs: cmd_find_state,
    change: window_customize_change,
}

pub struct window_customize_editdata {
    wp_id: u32,
    edit_type: window_customize_edit_type,
    item: *mut window_customize_itemdata,
    editor: *mut spawn_editor_state,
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
    array_key: Option<&str>,
    oe: Option<&'static options_table_entry>,
) -> u64 {
    if let Some(key) = array_key {
        let owner = window_customize_owner_bytes(owner);
        return window_customize_hash_tag(&[b"array", &owner, name, key.as_bytes()]);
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

unsafe fn window_customize_get_tree(
    scope: window_customize_scope,
    fs: *mut cmd_find_state,
) -> *mut options {
    unsafe {
        match scope {
            window_customize_scope::WINDOW_CUSTOMIZE_KEY
            | window_customize_scope::WINDOW_CUSTOMIZE_GLOBAL_ENVIRONMENT
            | window_customize_scope::WINDOW_CUSTOMIZE_SESSION_ENVIRONMENT => null_mut(),
            window_customize_scope::WINDOW_CUSTOMIZE_SERVER => GLOBAL_OPTIONS,
            window_customize_scope::WINDOW_CUSTOMIZE_GLOBAL_SESSION => GLOBAL_S_OPTIONS,
            window_customize_scope::WINDOW_CUSTOMIZE_SESSION => (*(*fs).s_ptr()).options_ptr(),
            window_customize_scope::WINDOW_CUSTOMIZE_GLOBAL_WINDOW => GLOBAL_W_OPTIONS,
            window_customize_scope::WINDOW_CUSTOMIZE_WINDOW => (*(*fs).w_ptr()).options_ptr(),
            window_customize_scope::WINDOW_CUSTOMIZE_PANE => (*(*fs).wp_ptr()).options_ptr(),
        }
    }
}

/// The owner of the options that a scope has for a target (the owner of `window_customize_get_tree`).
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

unsafe fn window_customize_get_environment(
    scope: window_customize_scope,
    fs: *mut cmd_find_state,
) -> *mut Environ {
    unsafe {
        match scope {
            window_customize_scope::WINDOW_CUSTOMIZE_GLOBAL_ENVIRONMENT => GLOBAL_ENVIRON,
            window_customize_scope::WINDOW_CUSTOMIZE_SESSION_ENVIRONMENT => {
                (*(*fs).s_ptr()).environ
            }
            _ => null_mut(),
        }
    }
}

unsafe fn window_customize_check_item(
    data: *mut window_customize_modedata,
    item: *mut window_customize_itemdata,
    mut fsp: *mut cmd_find_state,
) -> bool {
    unsafe {
        let mut fs = cmd_find_state::default();

        if fsp.is_null() {
            fsp = &raw mut fs;
        }

        if cmd_find_valid_state(&raw mut (*data).fs) {
            cmd_find_copy_state(fsp, &raw mut (*data).fs);
        } else {
            cmd_find_from_pane(fsp, (*data).wp, cmd_find_flags::empty());
        }
        if (*item).type_ == window_customize_item_type::WINDOW_CUSTOMIZE_ITEM_ENVIRONMENT {
            return (*item).environ == window_customize_get_environment((*item).scope, fsp);
        }

        (*item).oo == window_customize_get_tree((*item).scope, fsp)
    }
}

unsafe fn window_customize_get_key(
    item: *const window_customize_itemdata,
    ktp: *mut *mut key_table,
    bdp: *mut *mut key_binding,
) -> i32 {
    unsafe {
        let Some(kt) = NonNull::new(key_bindings_get_table((*item).table, false)) else {
            return 0;
        };

        let Some(bd) = NonNull::new(key_bindings_get(key_table_id_of(kt.as_ptr()), (*item).key))
        else {
            return 0;
        };

        if !ktp.is_null() {
            *ktp = kt.as_ptr();
        }
        if !bdp.is_null() {
            *bdp = bd.as_ptr();
        }
        1
    }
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

/// The text of `window_customize_scope_text_of` as a C string (adapter for the callers that have
/// a pointer).
unsafe fn window_customize_scope_text(
    scope: window_customize_scope,
    fs: *mut cmd_find_state,
) -> *mut u8 {
    unsafe { xstrdup_bytes(window_customize_scope_text_of(scope, &*fs).as_bytes()).as_ptr() }
}

unsafe fn window_customize_add_item(
    data: *mut window_customize_modedata,
) -> *mut window_customize_itemdata {
    unsafe {
        (*data).item_list =
            xreallocarray_((*data).item_list, (*data).item_size as usize + 1).as_ptr();
        let item = xcalloc1() as *mut window_customize_itemdata;
        *(*data).item_list.add((*data).item_size as usize) = item;
        (*data).item_size += 1;

        item
    }
}

/// Make the item of a line from a value and give its place in the list of the mode (adapter: the
/// mode keeps its items as raw items until its data is safe).
///
/// # Safety
/// `data` is the data of a mode that is alive.
unsafe fn window_customize_store_item(
    data: *mut window_customize_modedata,
    item: &CustomizeItem,
) -> ItemData {
    unsafe {
        let raw = window_customize_add_item(data);
        (*raw).type_ = item.type_;
        (*raw).option_type = item.option_type;
        (*raw).scope = item.scope;
        (*raw).oo = item.owner.and_then(options_owner_ptr).unwrap_or(null_mut());
        (*raw).name = xstrdup_bytes(&item.name).as_ptr();
        if let Some(table) = &item.table {
            (*raw).table = xstrdup_bytes(table).as_ptr();
        }
        (*raw).key = item.key;
        if let Some(owner) = item.environ {
            (*raw).environ = window_customize_environ_ptr(owner);
            (*raw).environ_flags = item.environ_flags;
        }
        if let Some(key) = &item.array_key {
            (*raw).array_key = xstrdup_bytes(key.as_bytes()).as_ptr();
        }
        ItemData::from_ptr(raw.cast())
    }
}

unsafe fn window_customize_free_item(item: *mut window_customize_itemdata) {
    unsafe {
        free_((*item).table);
        free_((*item).name);
        free_((*item).array_key);
        free_(item);
    }
}

/// The values of the mode that the build reads (copies), and the place of its data.
struct Build {
    mode: ModeId,
    /// The data of the mode (adapter: the mode keeps its items as raw items until its data is
    /// safe). It is valid while the build runs.
    data: *mut window_customize_modedata,
    format: Vec<u8>,
    hide_global: bool,
    hide_default: bool,
    fs: cmd_find_state,
}

impl Build {
    /// Make the item of a line from a value.
    fn store(&self, item: &CustomizeItem) -> ItemData {
        // SAFETY: `data` is the data of the mode that builds, which is alive while the build runs,
        // and nothing else holds a reference of it.
        unsafe { window_customize_store_item(self.data, item) }
    }
}

/// A key of an item of an array option, with its value and if it differs from the default.
struct ArrayRow {
    key: String,
    value: Vec<u8>,
    changed: bool,
}

/// An option of a build: what the build needs of it, copied out of the options.
struct OptionRow {
    name: String,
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
    name: &str,
    hide_default: bool,
) -> Option<OptionRow> {
    let level = sets.iter().rposition(|set| set.find_only(name).is_some())?;
    let o = sets[level].find_only(name)?;
    let name = String::from_utf8(o.name().to_vec()).ok()?;
    let oe = o.table();

    let items = if o.is_array() {
        o.array_keys()
            .into_iter()
            .map(|key| ArrayRow {
                key: key.to_string(),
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
        // ones. Any set can have user options so we need to build a separate list of them. A name
        // that is not text is left out: the mode has text names.
        let mut list: Vec<&str> = Vec::new();
        for set in sets {
            for o in set.entries() {
                if let Ok(name) = std::str::from_utf8(o.name())
                    && name.starts_with('@')
                    && !list.contains(&name)
                {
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
                    name,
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

        let name = format!("{}[{}]", row.name, array.key);

        ft.add("option_name", &name);
        ft.add("option_value", _b(&array.value));

        let data = build.store(&CustomizeItem {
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
                row.name.as_bytes().to_vec(),
            )
        });

        let text = ft.expand(&build.format);
        let tag =
            window_customize_get_tag(row.owner, row.name.as_bytes(), Some(&array.key), row.oe);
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
    let name = row.name.as_str();
    let is_hook = row
        .oe
        .is_some_and(|oe| oe.flags & OPTIONS_TABLE_IS_HOOK != 0);
    let is_user_hook = name.starts_with('@') && hooks_is_event(name);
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

    ft.add("option_name", name);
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
        ft.add("option_value", _b(&row.value));
    }

    if let Some(filter) = filter
        && !format_true_bytes(&ft.expand(filter))
    {
        return 0;
    }
    let data = build.store(&CustomizeItem {
        option_type: type_,
        owner: Some(row.owner),
        ..CustomizeItem::new(
            window_customize_item_type::WINDOW_CUSTOMIZE_ITEM_OPTION,
            row.scope,
            name.as_bytes().to_vec(),
        )
    });

    let text = (!array).then(|| ft.expand(&build.format));
    let tag = window_customize_get_tag(row.owner, name.as_bytes(), None, row.oe);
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
        ItemData::from_ptr(null_mut()),
        part.tag,
        part.title,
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
    text: &str,
) {
    let mti = mode_tree_add_id(
        build.mode,
        parent,
        data,
        tag,
        name,
        Some(text.as_bytes()),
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
        ItemData::from_ptr(null_mut()),
        window_customize_key_tag(&table_name, None, 0),
        &format!("Key Table - {}", _b(&table_name)),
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
            ft.add("key_note", _b(note));
        }
        if let Some(filter) = filter
            && !format_true_bytes(&ft.expand(filter))
        {
            continue;
        }

        let data = build.store(&CustomizeItem {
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
            &name,
            None,
            Some(false),
        );

        let part = |part, name, text: String| {
            let tag = window_customize_key_tag(&table_name, Some(row.key), part);
            window_customize_add_key_part(build, child, data, tag, name, &text);
        };
        let grey = |text: &dyn std::fmt::Display| format!("#[fg=themelightgrey]#[ignore]{text}");
        part(1, "Command", grey(&_b(&row.command)));
        // A binding with no note has an empty text, with no style.
        part(
            2,
            "Note",
            row.note
                .as_deref()
                .map_or_else(String::new, |note| grey(&_b(note))),
        );
        part(3, "Repeat", grey(&if row.repeat { "on" } else { "off" }));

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
        ItemData::from_ptr(null_mut()),
        tag,
        title,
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

        let data = build.store(&CustomizeItem {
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
            &name,
            text.as_deref(),
            Some(false),
        );
    }
}

unsafe fn window_customize_build(
    modedata: NonNull<c_void>,
    _: *mut sort_criteria,
    _: *mut u64,
    filter: *const u8,
) {
    unsafe {
        let data: NonNull<window_customize_modedata> = modedata.cast();
        let data = data.as_ptr();
        let mut fs = cmd_find_state::default();

        for i in 0..(*data).item_size {
            window_customize_free_item(*(*data).item_list.add(i as usize));
        }
        free_((*data).item_list);
        (*data).item_list = null_mut();
        (*data).item_size = 0;

        if cmd_find_valid_state(&raw mut (*data).fs) {
            cmd_find_copy_state(&raw mut fs, &raw mut (*data).fs);
        } else {
            cmd_find_from_pane(&raw mut fs, (*data).wp, cmd_find_flags::empty());
        }

        let mut ft = FormatTree::new(None, None, FORMAT_NONE, format_flags::empty());
        ft.defaults(None, fs.s, fs.wl, fs.wp);
        ft.add("is_option", 1);
        ft.add("is_key", 0);
        ft.add("is_environment", 0);

        let build = Build {
            mode: (*data).mode,
            data,
            format: cstr_bytes((*data).format).unwrap_or_default().to_vec(),
            hide_global: (*data).hide_global,
            hide_default: (*data).hide_default,
            fs,
        };
        let filter_bytes = cstr_bytes(filter);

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
            window_customize_build_options(&build, &mut ft, part, filter_bytes);
        }

        window_customize_build_environment(
            &build,
            &mut ft,
            "Global Environment",
            (3u64 << 62) | (2u64 << 8) | 1,
            scope::WINDOW_CUSTOMIZE_GLOBAL_ENVIRONMENT,
            EnvOwner::Global,
            filter_bytes,
        );
        if let Some(s) = fs.s {
            window_customize_build_environment(
                &build,
                &mut ft,
                "Session Environment",
                (3u64 << 62) | (2u64 << 8) | 3,
                scope::WINDOW_CUSTOMIZE_SESSION_ENVIRONMENT,
                EnvOwner::Session(s),
                filter_bytes,
            );
        }

        drop(ft);

        let mut table = key_tables_first();
        while let Some(id) = table {
            window_customize_build_keys(&build, id, filter_bytes);
            table = key_tables_next(id);
        }
    }
}

/// The target of the mode: its state if it is valid, else the pane (a copy).
///
/// # Safety
/// `data` is the data of a mode that is alive.
unsafe fn window_customize_target(data: *mut window_customize_modedata) -> cmd_find_state {
    // SAFETY: as the caller says.
    unsafe {
        let mut fs = cmd_find_state::default();
        if cmd_find_valid_state(&raw mut (*data).fs) {
            cmd_find_copy_state(&raw mut fs, &raw mut (*data).fs);
        } else {
            cmd_find_from_pane(&raw mut fs, (*data).wp, cmd_find_flags::empty());
        }
        fs
    }
}

/// What the draw functions read of a line of the tree: a copy of its item.
struct ItemView {
    type_: window_customize_item_type,
    scope: window_customize_scope,
    table: Vec<u8>,
    key: key_code,
    /// The set of options and the environment that the item was made for. They are only compared
    /// with those that the target has now.
    oo: *mut options,
    environ: *mut Environ,
    name: Vec<u8>,
    array_key: Option<String>,
}

/// Copy an item (adapter: the mode keeps its items as raw items until its data is safe).
///
/// # Safety
/// `item` is an item that a build of the mode made, and the mode has not built again since.
unsafe fn window_customize_view(item: *const window_customize_itemdata) -> ItemView {
    // SAFETY: as the caller says.
    unsafe {
        ItemView {
            type_: (*item).type_,
            scope: (*item).scope,
            table: cstr_bytes((*item).table).unwrap_or_default().to_vec(),
            key: (*item).key,
            oo: (*item).oo,
            environ: (*item).environ,
            name: cstr_bytes((*item).name).unwrap_or_default().to_vec(),
            array_key: cstr_to_str_((*item).array_key).map(Cow::into_owned),
        }
    }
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

/// Does the item belong to the target that the mode has now? (An item of a session or a window
/// that is not the target any more does not.)
fn window_customize_check_view(view: &ItemView, fs: &cmd_find_state) -> bool {
    if view.type_ == window_customize_item_type::WINDOW_CUSTOMIZE_ITEM_ENVIRONMENT {
        let env = window_customize_environ_owner(view.scope, fs)
            .map_or(null_mut(), window_customize_environ_ptr);
        return view.environ == env;
    }
    let oo = window_customize_get_owner(view.scope, fs)
        .and_then(options_owner_ptr)
        .unwrap_or(null_mut());
    view.oo == oo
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

fn window_customize_draw_key(view: &ItemView, ctx: &mut TreeCtx<'_>, sx: u32, sy: u32) {
    let p = Preview::new(ctx, sx, sy);

    let Some(table) = key_tables_find(&view.table) else {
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
        &format!("This key is in the {} table.", _b(&view.table)),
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
    view: &ItemView,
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
    array_key: Option<&str>,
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
    view: &ItemView,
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
                &format!("This is an array option, key {array_key}."),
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
    view: &ItemView,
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
        _ if !window_customize_check_view(view, fs) => {}
        window_customize_item_type::WINDOW_CUSTOMIZE_ITEM_ENVIRONMENT => {
            window_customize_draw_environment(view, fs, ctx, sx, sy);
        }
        window_customize_item_type::WINDOW_CUSTOMIZE_ITEM_OPTION => {
            window_customize_draw_option(view, fs, ctx, sx, sy);
        }
    }
}

/// The functions of the tree of the mode (adapter: the build, the menu and the keys still use the
/// raw data of the mode).
struct CustomizeOps {
    /// The data of the mode. It is valid while the tree is live: the mode frees the tree before it
    /// gives up the data.
    data: *mut window_customize_modedata,
}

impl ModeTreeOps for CustomizeOps {
    fn build(
        &self,
        _mode: ModeId,
        _crit: &mut sort_criteria,
        _tag: &mut u64,
        filter: Option<&[u8]>,
    ) {
        let filter = filter.map(|filter| CString::new(until_nul(filter)).unwrap_or_default());
        // SAFETY: see `data`. The filter is a C string that lives to the end of the call.
        unsafe {
            window_customize_build(
                NonNull::new(self.data).unwrap().cast(),
                null_mut(),
                null_mut(),
                filter.as_ref().map_or(null(), |f| f.as_ptr().cast()),
            );
        }
    }

    fn has_draw(&self) -> bool {
        true
    }

    fn draw(&self, _mode: ModeId, item: ItemData, ctx: &mut TreeCtx<'_>, sx: u32, sy: u32) {
        if item.to_ptr().is_null() {
            return;
        }
        // SAFETY: see `data`. The item is one that the last build made, and the tree draws only
        // between builds.
        let (view, fs) = unsafe {
            (
                window_customize_view(item.to_ptr().cast()),
                window_customize_target(self.data),
            )
        };
        window_customize_draw(&view, &fs, ctx, sx, sy);
    }

    fn menu(&self, _mode: ModeId, client: Option<ClientId>, key: key_code) {
        let c = client.map_or(null_mut(), client_ptr_any);
        // SAFETY: see `data`. The client is a client of the table or null.
        unsafe { window_customize_menu(NonNull::new(self.data).unwrap().cast(), c, key) }
    }

    fn height(&self, _mode: ModeId, _sy: u32) -> Option<u32> {
        Some(12)
    }

    fn help(&self) -> Option<(u32, &'static str, &'static [&'static str])> {
        Some(window_customize_help())
    }
}

unsafe fn window_customize_menu(modedata: NonNull<c_void>, c: *mut client, key: key_code) {
    unsafe {
        let data: NonNull<window_customize_modedata> = modedata.cast();
        let wp: *mut window_pane = (*data.as_ptr()).wp;

        let Some(wme) = NonNull::new(window_pane_mode_first(wp)) else {
            return;
        };

        if (*wme.as_ptr()).data != modedata.as_ptr() {
            return;
        }

        window_customize_key(wme, c, null_mut(), null_mut(), key, null_mut());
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

pub unsafe fn window_customize_init(
    wme: NonNull<window_mode_entry>,
    _item: *mut cmdq_item,
    fs: *mut cmd_find_state,
    args: *mut args,
) -> *mut screen {
    unsafe {
        let wp = (*wme.as_ptr()).wp;
        let mut s: *mut screen = null_mut();

        let data: *mut window_customize_modedata = xcalloc1() as *mut window_customize_modedata;
        (*wme.as_ptr()).data = data.cast();
        (*data).mode = (*wme.as_ptr()).id;
        (*data).wp = wp;
        (*data).references = 1;

        memcpy__(&raw mut (*data).fs, fs);

        if args.is_null() || !args_has(args, 'F') {
            (*data).format = xstrdup__(WINDOW_CUSTOMIZE_DEFAULT_FORMAT);
        } else {
            (*data).format = xstrdup(args_get_(args, 'F')).as_ptr();
        }
        if args_has(args, 'y') {
            (*data).prompt_flags = prompt_flags::PROMPT_ACCEPT;
        }

        (*data).data = mode_tree_start_with_ops(
            (*wme.as_ptr()).id,
            wp,
            args,
            Rc::new(CustomizeOps { data }),
            data.cast(),
            WINDOW_CUSTOMIZE_MENU_ITEMS.as_slice(),
            &raw mut s,
        );
        mode_tree_zoom((*data).data, args);

        mode_tree_build((*data).data);
        mode_tree_draw(&mut *(*data).data);

        s
    }
}

pub unsafe fn window_customize_destroy(data: *mut window_customize_modedata) {
    unsafe {
        (*data).references -= 1;
        if (*data).references != 0 {
            return;
        }

        for i in 0..(*data).item_size {
            window_customize_free_item(*(*data).item_list.add(i as usize));
        }
        free_((*data).item_list);

        free_((*data).format);

        free_(data);
    }
}

pub unsafe fn window_customize_free(wme: NonNull<window_mode_entry>) {
    unsafe {
        let data: *mut window_customize_modedata = (*wme.as_ptr()).data.cast();

        if data.is_null() {
            return;
        }

        (*data).dead = 1;
        // The editor goes on in its pane, but nobody wants the text any more.
        if !(*data).editor.is_null() {
            spawn_cancel_editor((*data).editor);
            window_customize_finish_edit((*data).edit);
        }
        mode_tree_free((*data).data);
        window_customize_destroy(data);
    }
}

pub unsafe fn window_customize_resize(wme: NonNull<window_mode_entry>, sx: u32, sy: u32) {
    unsafe {
        let data: *mut window_customize_modedata = (*wme.as_ptr()).data.cast();

        mode_tree_resize((*data).data, sx, sy);
    }
}

pub unsafe fn window_customize_update(wme: NonNull<window_mode_entry>) {
    unsafe {
        let data: *mut window_customize_modedata = (*wme.as_ptr()).data.cast();

        spawn_editor_draw_waiting((*data).wp, (*data).editor);
    }
}

pub unsafe fn window_customize_free_item_callback(item: NonNull<window_customize_itemdata>) {
    unsafe {
        let data: *mut window_customize_modedata = (*item.as_ptr()).data;

        window_customize_free_item(item.as_ptr());
        window_customize_destroy(data);
    }
}

pub unsafe fn window_customize_set_option_callback(
    c: *mut client,
    item: NonNull<window_customize_itemdata>,
    s: *const u8,
    _key: prompt_key_result,
) -> prompt_result {
    unsafe {
        let item = item.as_ptr();
        let data: *mut window_customize_modedata = (*item).data.cast();

        let oo: *mut options = (*item).oo;
        let name = cstr_to_str((*item).name);

        let array_key = cstr_to_str_((*item).array_key);

        if s.is_null() || *s == b'\0' || (*data).dead != 0 {
            return prompt_result::PROMPT_CLOSE;
        }
        if item.is_null() || !window_customize_check_item(data, item, null_mut()) {
            return prompt_result::PROMPT_CLOSE;
        }
        let o = options_get(&mut *oo, &name);
        if o.is_null() {
            return prompt_result::PROMPT_CLOSE;
        }
        let oe = options_table_entry(o);

        if !oe.is_null() && (*oe).flags & OPTIONS_TABLE_IS_ARRAY != 0 {
            // A new item has the first number that is not a key.
            let array_key = match array_key {
                Some(array_key) => array_key.into_owned(),
                None => (0..i32::MAX)
                    .find(|idx| options_array_get_index(o, *idx as u32).is_null())
                    .unwrap_or(i32::MAX)
                    .to_string(),
            };
            if let Err(err) = options_array_set(o, &array_key, Some(&cstr_to_str(s)), false) {
                let mut err_msg = err.into_string().unwrap();
                err_msg[0..=0].make_ascii_uppercase();
                status_message_set!(c, -1, 1, false, false, "{err_msg}");
            }
        } else if let Err(err) = options_from_string(oo, oe, &name, s, false) {
            // The text has the bytes of the value, which need not be valid UTF-8.
            let mut err_msg = String::from_utf8_lossy(err.to_bytes()).into_owned();
            err_msg[0..=0].make_ascii_uppercase();
            status_message_set!(c, -1, 1, false, false, "{err_msg}");
        }

        if (*item).option_type == window_customize_option_type::WINDOW_CUSTOMIZE_HOOKS
            && name.starts_with('@')
        {
            hooks_add_event(&name);
        }

        options_push_changes(&name);
        mode_tree_build((*data).data);
        mode_tree_draw(&mut *(*data).data);
        (*(*data).wp).flags |= window_pane_flags::PANE_REDRAW;

        prompt_result::PROMPT_CLOSE
    }
}

/// Make a copy of an item that an editor can keep after the mode has built its items again.
unsafe fn window_customize_copy_item(
    item: *mut window_customize_itemdata,
) -> *mut window_customize_itemdata {
    unsafe {
        let copy = |p: *mut u8| {
            if p.is_null() {
                null_mut()
            } else {
                xstrdup(p).as_ptr()
            }
        };

        Box::into_raw(Box::new(window_customize_itemdata {
            data: (*item).data,
            type_: (*item).type_,
            option_type: (*item).option_type,
            scope: (*item).scope,
            table: copy((*item).table),
            key: (*item).key,
            oo: (*item).oo,
            environ: (*item).environ,
            environ_flags: (*item).environ_flags,
            name: copy((*item).name),
            array_key: copy((*item).array_key),
        }))
    }
}

unsafe fn window_customize_finish_edit(ed: *mut window_customize_editdata) {
    unsafe {
        window_customize_free_item((*ed).item);
        drop(Box::from_raw(ed));
    }
}

/// Set an option, or an item of an array option, to a value from the editor.
unsafe fn window_customize_set_option_value(
    item: *mut window_customize_itemdata,
    s: *const u8,
) -> Result<(), ()> {
    unsafe {
        let oo = (*item).oo;
        let name = cstr_to_str((*item).name);

        let o = options_get(&mut *oo, &name);
        if o.is_null() {
            return Err(());
        }
        let oe = options_table_entry(o);

        if !oe.is_null() && (*oe).flags & OPTIONS_TABLE_IS_ARRAY != 0 {
            let array_key = match cstr_to_str_((*item).array_key) {
                Some(array_key) => array_key.into_owned(),
                // A new item has the first number that is not a key.
                None => (0..i32::MAX)
                    .find(|idx| options_array_get_index(o, *idx as u32).is_null())
                    .unwrap_or(i32::MAX)
                    .to_string(),
            };
            options_array_set(o, &array_key, Some(&cstr_to_str(s)), false).map_err(|_| ())?;
        } else {
            options_from_string(oo, oe, &name, s, false).map_err(|_| ())?;
        }
        if (*item).option_type == window_customize_option_type::WINDOW_CUSTOMIZE_HOOKS
            && name.starts_with('@')
        {
            hooks_add_event(&name);
        }

        options_push_changes(&name);
        Ok(())
    }
}

/// Return if the value of the option of an item can be edited as text.
unsafe fn window_customize_option_editable(
    data: *mut window_customize_modedata,
    item: *mut window_customize_itemdata,
) -> bool {
    unsafe {
        if (*item).type_ != window_customize_item_type::WINDOW_CUSTOMIZE_ITEM_OPTION
            || !window_customize_check_item(data, item, null_mut())
        {
            return false;
        }

        let o = options_get(&mut *(*item).oo, &cstr_to_str((*item).name));
        if o.is_null() {
            return false;
        }
        let oe = options_table_entry(o);
        if oe.is_null() {
            return true;
        }
        !matches!(
            (*oe).type_,
            options_table_type::OPTIONS_TABLE_FLAG | options_table_type::OPTIONS_TABLE_CHOICE
        )
    }
}

/// Set the command of a key binding to a value from the editor.
unsafe fn window_customize_set_command_value(
    item: *mut window_customize_itemdata,
    s: *const u8,
) -> Result<(), ()> {
    unsafe {
        let mut bd: *mut key_binding = null_mut();

        if window_customize_get_key(item, null_mut(), &raw mut bd) == 0 {
            return Err(());
        }

        match cmd_parse_from_string(&cstr_to_str(s), None) {
            Err(error) => {
                free_(error);
                Err(())
            }
            Ok(cmdlist) => {
                // The binding takes the reference of the new list and gives up the one of the old.
                (*bd).cmdlist = Rc::from_raw(cmdlist.cast_const());
                Ok(())
            }
        }
    }
}

/// Set the note of a key binding to a value from the editor.
unsafe fn window_customize_set_note_value(
    item: *mut window_customize_itemdata,
    s: *const u8,
) -> Result<(), ()> {
    unsafe {
        let mut bd: *mut key_binding = null_mut();

        if window_customize_get_key(item, null_mut(), &raw mut bd) == 0 {
            return Err(());
        }

        (*bd).note = (*s != b'\0').then(|| CStr::from_ptr(s.cast()).to_bytes().to_vec());
        Ok(())
    }
}

/// Set an environment variable to a value from the editor.
unsafe fn window_customize_set_environment_value(
    item: *mut window_customize_itemdata,
    s: *const u8,
) {
    unsafe {
        let mut flags = (*item).environ_flags;
        let envent = environ_find((*item).environ, (*item).name);
        if !envent.is_null() {
            flags = (*envent).flags;
        }
        environ_set!((*item).environ, (*item).name, flags, "{}", _s(s));
    }
}

/// The editor has exited: set the value of the item that was edited, if it is still there.
unsafe fn window_customize_edit_close_cb(buf: *mut u8, mut len: usize, arg: *mut c_void) {
    unsafe {
        let ed = arg as *mut window_customize_editdata;
        let item = (*ed).item;
        let mut data: *mut window_customize_modedata = null_mut();

        // The mode does not wait for this editor any more.
        let wp = window_pane_find_by_id((*ed).wp_id);
        if !wp.is_null() {
            let wme = window_pane_mode_first_of(wp, &raw const WINDOW_CUSTOMIZE_MODE);
            if !wme.is_null() {
                data = (*wme).data.cast();
                if (*data).editor == (*ed).editor {
                    (*data).editor = null_mut();
                    (*data).edit = null_mut();
                }
            }
        }

        if buf.is_null() || len == 0 || data.is_null() || (*data).dead != 0 {
            free_(buf);
            window_customize_finish_edit(ed);
            return;
        }
        if *buf.add(len - 1) == b'\n' {
            len -= 1;
        }
        // The value is a C string: a NUL in the text ends it.
        let value = xmalloc(len + 1).as_ptr().cast::<u8>();
        std::ptr::copy_nonoverlapping(buf, value, len);
        *value.add(len) = b'\0';
        free_(buf);

        'out: {
            match (*ed).edit_type {
                window_customize_edit_type::WINDOW_CUSTOMIZE_EDIT_OPTION => {
                    if window_customize_option_editable(data, item)
                        && window_customize_set_option_value(item, value).is_err()
                    {
                        break 'out;
                    }
                }
                window_customize_edit_type::WINDOW_CUSTOMIZE_EDIT_KEY_COMMAND => {
                    if window_customize_set_command_value(item, value).is_err() {
                        break 'out;
                    }
                }
                window_customize_edit_type::WINDOW_CUSTOMIZE_EDIT_KEY_NOTE => {
                    if window_customize_set_note_value(item, value).is_err() {
                        break 'out;
                    }
                }
                window_customize_edit_type::WINDOW_CUSTOMIZE_EDIT_ENVIRONMENT => {
                    if !window_customize_check_item(data, item, null_mut()) {
                        break 'out;
                    }
                    window_customize_set_environment_value(item, value);
                }
            }

            mode_tree_build((*data).data);
            mode_tree_draw(&mut *(*data).data);
            (*wp).flags |= window_pane_flags::PANE_REDRAW;
        }
        free_(value);
        window_customize_finish_edit(ed);
    }
}

/// Open the value of an item in the editor.
unsafe fn window_customize_start_edit(
    data: *mut window_customize_modedata,
    item: *mut window_customize_itemdata,
    c: *mut client,
) {
    unsafe {
        let mut bd: *mut key_binding = null_mut();

        if !(*data).editor.is_null() || item.is_null() {
            return;
        }

        let value: *mut u8;
        let edit_type;
        match (*item).type_ {
            window_customize_item_type::WINDOW_CUSTOMIZE_ITEM_OPTION => {
                if !window_customize_option_editable(data, item) {
                    return;
                }
                let o = options_get(&mut *(*item).oo, &cstr_to_str((*item).name));
                if o.is_null() {
                    return;
                }
                value = options_to_string(o, cstr_to_str_((*item).array_key).as_deref(), 0);
                edit_type = window_customize_edit_type::WINDOW_CUSTOMIZE_EDIT_OPTION;
            }
            window_customize_item_type::WINDOW_CUSTOMIZE_ITEM_KEY => {
                let name = mode_tree_get_current_name((*data).data);
                if window_customize_get_key(item, null_mut(), &raw mut bd) == 0 {
                    return;
                }
                if streq_(name, "Command") {
                    value = cmd_list_print_c(&(*bd).cmdlist, 0);
                    edit_type = window_customize_edit_type::WINDOW_CUSTOMIZE_EDIT_KEY_COMMAND;
                } else if streq_(name, "Note") {
                    value = xstrdup_bytes((*bd).note.as_deref().unwrap_or_default()).as_ptr();
                    edit_type = window_customize_edit_type::WINDOW_CUSTOMIZE_EDIT_KEY_NOTE;
                } else {
                    return;
                }
            }
            window_customize_item_type::WINDOW_CUSTOMIZE_ITEM_ENVIRONMENT => {
                if !window_customize_check_item(data, item, null_mut()) {
                    return;
                }
                let envent = environ_find((*item).environ, (*item).name);
                if envent.is_null() || (*envent).value().is_none() {
                    return;
                }
                value = xstrdup((*envent).value_ptr()).as_ptr();
                edit_type = window_customize_edit_type::WINDOW_CUSTOMIZE_EDIT_ENVIRONMENT;
            }
        }

        let ed = Box::into_raw(Box::new(window_customize_editdata {
            wp_id: (*(*data).wp).id,
            edit_type,
            item: window_customize_copy_item(item),
            editor: null_mut(),
        }));

        let mut buf = CStr::from_ptr(value.cast()).to_bytes();
        if buf.is_empty() {
            buf = b"\n";
        }
        (*ed).editor = spawn_editor(c, buf, Some(window_customize_edit_close_cb), ed.cast());
        free_(value);
        if (*ed).editor.is_null() {
            window_customize_finish_edit(ed);
        } else {
            (*data).editor = (*ed).editor;
            (*data).edit = ed;
        }
    }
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

unsafe fn window_customize_add_option_callback(
    c: *mut client,
    item: NonNull<window_customize_itemdata>,
    s: *const u8,
    _key: prompt_key_result,
) -> prompt_result {
    unsafe {
        let item = item.as_ptr();
        let data: *mut window_customize_modedata = (*item).data;

        if s.is_null() || *s == b'\0' || (*data).dead != 0 {
            return prompt_result::PROMPT_CLOSE;
        }
        if !window_customize_check_item(data, item, null_mut()) {
            return prompt_result::PROMPT_CLOSE;
        }

        let Some((word, value)) = window_customize_split_word(CStr::from_ptr(s.cast()).to_bytes())
        else {
            status_message_set!(c, -1, 1, false, false, "User option must be @name value");
            return prompt_result::PROMPT_CLOSE;
        };

        let mut array_key = None;
        let mut ambiguous = 0;
        let name = options_match(
            &String::from_utf8_lossy(word),
            &mut array_key,
            &mut ambiguous,
        );
        let Some(name) = name.filter(|name| name.starts_with('@') && array_key.is_none()) else {
            let what =
                if (*item).option_type == window_customize_option_type::WINDOW_CUSTOMIZE_HOOKS {
                    "hook"
                } else {
                    "option"
                };
            status_message_set!(
                c,
                -1,
                1,
                false,
                false,
                "User {} name must start with @",
                what
            );
            return prompt_result::PROMPT_CLOSE;
        };

        options_set_string!(
            (*item).oo,
            &name,
            false,
            "{}",
            String::from_utf8_lossy(value)
        );
        if (*item).option_type == window_customize_option_type::WINDOW_CUSTOMIZE_HOOKS {
            hooks_add_event(&name);
        }
        options_push_changes(&name);

        mode_tree_build((*data).data);
        mode_tree_draw(&mut *(*data).data);
        (*(*data).wp).flags |= window_pane_flags::PANE_REDRAW;

        prompt_result::PROMPT_CLOSE
    }
}

/// Ask for a new user option or hook in the options `oo`.
unsafe fn window_customize_add_option(
    c: *mut client,
    data: *mut window_customize_modedata,
    scope: window_customize_scope,
    oo: *mut options,
    type_: window_customize_option_type,
) {
    unsafe {
        let what = if type_ == window_customize_option_type::WINDOW_CUSTOMIZE_HOOKS {
            "hook"
        } else {
            "option"
        };
        let prompt = format_nul!("New user {}: ", what);

        // The prompt has its own item, which frees what it holds.
        let new_item = Box::new(window_customize_itemdata {
            data,
            type_: window_customize_item_type::WINDOW_CUSTOMIZE_ITEM_OPTION,
            option_type: type_,
            scope,
            oo,
            environ: null_mut(),
            environ_flags: environ_flags::empty(),
            name: null_mut(),
            array_key: null_mut(),
            table: null_mut(),
            key: 0,
        });

        (*data).references += 1;
        mode_tree_set_prompt(
            (*data).data,
            c,
            prompt,
            c!("@"),
            prompt_type::PROMPT_TYPE_COMMAND,
            prompt_flags::PROMPT_NOFORMAT,
            window_customize_add_option_callback,
            Some(window_customize_free_item_callback),
            Box::into_raw(new_item),
        );

        free_(prompt);
    }
}

unsafe fn window_customize_add_environment_callback(
    c: *mut client,
    item: NonNull<window_customize_itemdata>,
    s: *const u8,
    _key: prompt_key_result,
) -> prompt_result {
    unsafe {
        let item = item.as_ptr();
        let data: *mut window_customize_modedata = (*item).data;

        if s.is_null() || *s == b'\0' || (*data).dead != 0 {
            return prompt_result::PROMPT_CLOSE;
        }
        if !window_customize_check_item(data, item, null_mut()) {
            return prompt_result::PROMPT_CLOSE;
        }

        let bytes = CStr::from_ptr(s.cast()).to_bytes();
        if bytes[0] == b'-' {
            if bytes.len() == 1 || bytes[1..].contains(&b'=') {
                status_message_set!(
                    c,
                    -1,
                    1,
                    false,
                    false,
                    "Bad environment variable: {}",
                    cstr_to_str(s)
                );
                return prompt_result::PROMPT_CLOSE;
            }
            environ_clear((*item).environ, s.add(1));
        } else {
            let Some(eq) = bytes.iter().position(|&b| b == b'=').filter(|&eq| eq != 0) else {
                status_message_set!(
                    c,
                    -1,
                    1,
                    false,
                    false,
                    "Environment variable must be NAME=value"
                );
                return prompt_result::PROMPT_CLOSE;
            };

            let name = xstrndup(s, eq).as_ptr();
            environ_set!(
                (*item).environ,
                name,
                environ_flags::empty(),
                "{}",
                cstr_to_str(s.add(eq + 1))
            );
            free_(name);
        }

        mode_tree_build((*data).data);
        mode_tree_draw(&mut *(*data).data);
        (*(*data).wp).flags |= window_pane_flags::PANE_REDRAW;

        prompt_result::PROMPT_CLOSE
    }
}

/// Ask for a new environment variable in `env`.
unsafe fn window_customize_add_environment(
    c: *mut client,
    data: *mut window_customize_modedata,
    scope: window_customize_scope,
    env: *mut Environ,
) {
    unsafe {
        // The prompt has its own item, which frees what it holds.
        let new_item = Box::new(window_customize_itemdata {
            data,
            type_: window_customize_item_type::WINDOW_CUSTOMIZE_ITEM_ENVIRONMENT,
            option_type: window_customize_option_type::WINDOW_CUSTOMIZE_OPTIONS,
            scope,
            oo: null_mut(),
            environ: env,
            environ_flags: environ_flags::empty(),
            name: null_mut(),
            array_key: null_mut(),
            table: null_mut(),
            key: 0,
        });

        (*data).references += 1;
        mode_tree_set_prompt(
            (*data).data,
            c,
            c!("New environment: "),
            c!(""),
            prompt_type::PROMPT_TYPE_COMMAND,
            prompt_flags::PROMPT_NOFORMAT,
            window_customize_add_environment_callback,
            Some(window_customize_free_item_callback),
            Box::into_raw(new_item),
        );
    }
}

pub unsafe fn window_customize_set_option(
    c: *mut client,
    data: *mut window_customize_modedata,
    item: *mut window_customize_itemdata,
    global: i32,
    mut pane: i32,
) {
    unsafe {
        let array_key = cstr_to_str_((*item).array_key);

        let name_ptr = (*item).name;
        let name = cstr_to_str((*item).name);
        let mut space = c!("");
        let mut fs = cmd_find_state::default();

        if item.is_null() || !window_customize_check_item(data, item, &raw mut fs) {
            return;
        }
        let o = options_get(&mut *(*item).oo, &name);
        if o.is_null() {
            return;
        }

        let oe = options_table_entry(o);
        if !oe.is_null() && !(*oe).scope & OPTIONS_TABLE_PANE != 0 {
            pane = 0;
        }
        let scope: window_customize_scope;
        let oo: *mut options;
        if !oe.is_null() && (*oe).flags & OPTIONS_TABLE_IS_ARRAY != 0 {
            scope = (*item).scope;
            oo = (*item).oo;
        } else {
            if global != 0 {
                match (*item).scope {
                    window_customize_scope::WINDOW_CUSTOMIZE_KEY
                    | window_customize_scope::WINDOW_CUSTOMIZE_SERVER
                    | window_customize_scope::WINDOW_CUSTOMIZE_GLOBAL_SESSION
                    | window_customize_scope::WINDOW_CUSTOMIZE_GLOBAL_WINDOW
                    | window_customize_scope::WINDOW_CUSTOMIZE_GLOBAL_ENVIRONMENT
                    | window_customize_scope::WINDOW_CUSTOMIZE_SESSION_ENVIRONMENT => {
                        scope = (*item).scope;
                    }
                    window_customize_scope::WINDOW_CUSTOMIZE_SESSION => {
                        scope = window_customize_scope::WINDOW_CUSTOMIZE_GLOBAL_SESSION;
                    }
                    window_customize_scope::WINDOW_CUSTOMIZE_WINDOW
                    | window_customize_scope::WINDOW_CUSTOMIZE_PANE => {
                        scope = window_customize_scope::WINDOW_CUSTOMIZE_GLOBAL_WINDOW;
                    }
                }
            } else {
                match (*item).scope {
                    window_customize_scope::WINDOW_CUSTOMIZE_KEY
                    | window_customize_scope::WINDOW_CUSTOMIZE_SERVER
                    | window_customize_scope::WINDOW_CUSTOMIZE_SESSION => scope = (*item).scope,
                    window_customize_scope::WINDOW_CUSTOMIZE_WINDOW
                    | window_customize_scope::WINDOW_CUSTOMIZE_PANE => {
                        if pane != 0 {
                            scope = window_customize_scope::WINDOW_CUSTOMIZE_PANE;
                        } else {
                            scope = window_customize_scope::WINDOW_CUSTOMIZE_WINDOW;
                        }
                    }
                    window_customize_scope::WINDOW_CUSTOMIZE_GLOBAL_SESSION => {
                        scope = window_customize_scope::WINDOW_CUSTOMIZE_SESSION;
                    }
                    window_customize_scope::WINDOW_CUSTOMIZE_GLOBAL_WINDOW => {
                        if pane != 0 {
                            scope = window_customize_scope::WINDOW_CUSTOMIZE_PANE;
                        } else {
                            scope = window_customize_scope::WINDOW_CUSTOMIZE_WINDOW;
                        }
                    }
                    window_customize_scope::WINDOW_CUSTOMIZE_GLOBAL_ENVIRONMENT
                    | window_customize_scope::WINDOW_CUSTOMIZE_SESSION_ENVIRONMENT => {
                        scope = (*item).scope;
                    }
                }
            }

            if scope == (*item).scope {
                oo = (*item).oo;
            } else {
                oo = window_customize_get_tree(scope, &raw mut fs);
            }
        }

        if !oe.is_null() && (*oe).type_ == options_table_type::OPTIONS_TABLE_FLAG {
            let flag: i32 = options_get_number___(&*oo, &name);
            options_set_number(oo, &name, (flag == 0) as i64);
        } else if !oe.is_null() && (*oe).type_ == options_table_type::OPTIONS_TABLE_CHOICE {
            let mut choice: u32 = options_get_number___(&*oo, &name);
            #[expect(clippy::needless_borrow, reason = "false positive")]
            if choice as usize + 1 >= (&(*oe).choices).len() {
                choice = 0;
            } else {
                choice += 1;
            }
            options_set_number(oo, &name, choice as i64);
        } else {
            let text = window_customize_scope_text(scope, &raw mut fs);
            if *text != b'\0' {
                space = c!(", for ");
            } else if scope != window_customize_scope::WINDOW_CUSTOMIZE_SERVER {
                space = c!(", global");
            }
            let prompt = if !oe.is_null() && (*oe).flags & OPTIONS_TABLE_IS_ARRAY != 0 {
                match &array_key {
                    None => format_nul!("({}[+]{}{}) ", name, _s(space), _s(text)),
                    Some(array_key) => {
                        format_nul!("({}[{}]{}{}) ", name, array_key, _s(space), _s(text))
                    }
                }
            } else {
                format_nul!("({}{}{}) ", name, _s(space), _s(text))
            };
            free_(text);

            let value = options_to_string(o, array_key.as_deref(), 0);

            // The prompt has its own item, which frees what it holds.
            let new_item = Box::new(window_customize_itemdata {
                data,
                type_: window_customize_item_type::WINDOW_CUSTOMIZE_ITEM_OPTION,
                option_type: (*item).option_type,
                scope,
                oo,
                environ: null_mut(),
                environ_flags: environ_flags::empty(),
                name: xstrdup(name_ptr).as_ptr(),
                array_key: if array_key.is_some() {
                    xstrdup((*item).array_key).as_ptr()
                } else {
                    null_mut()
                },
                table: null_mut(),
                key: 0,
            });

            (*data).references += 1;
            mode_tree_set_prompt(
                (*data).data,
                c,
                prompt,
                value,
                prompt_type::PROMPT_TYPE_COMMAND,
                prompt_flags::PROMPT_NOFORMAT,
                window_customize_set_option_callback,
                Some(window_customize_free_item_callback),
                Box::into_raw(new_item),
            );

            free_(prompt);
            free_(value);
        }
    }
}

pub unsafe fn window_customize_set_array_key_callback(
    c: *mut client,
    item: NonNull<window_customize_itemdata>,
    s: *const u8,
    _key: prompt_key_result,
) -> prompt_result {
    unsafe {
        let item = item.as_ptr();
        let data: *mut window_customize_modedata = (*item).data;

        if s.is_null() || *s == b'\0' || (*data).dead != 0 {
            return prompt_result::PROMPT_CLOSE;
        }
        let name = cstr_to_str((*item).name);
        let Some(array_key) = cstr_to_str_((*item).array_key) else {
            return prompt_result::PROMPT_CLOSE;
        };
        if !window_customize_check_item(data, item, null_mut()) {
            return prompt_result::PROMPT_CLOSE;
        }

        let o = options_get(&mut *(*item).oo, &name);
        if o.is_null() {
            return prompt_result::PROMPT_CLOSE;
        }
        let new_key = cstr_to_str(s);
        if !options_array_get(o, &new_key).is_null() {
            return prompt_result::PROMPT_CLOSE;
        }

        let value = options_to_string(o, Some(&array_key), 0);
        let result = options_array_set(o, &new_key, Some(&cstr_to_str(value)), false);
        free_(value);
        if let Err(err) = result {
            let mut err_msg = err.to_string_lossy().into_owned();
            if let Some(first) = err_msg.get_mut(0..1) {
                first.make_ascii_uppercase();
            }
            status_message_set!(c, -1, 1, false, false, "{err_msg}");
            return prompt_result::PROMPT_CLOSE;
        }

        _ = options_array_set(o, &array_key, None, false);
        options_push_changes(&name);
        mode_tree_build((*data).data);
        mode_tree_draw(&mut *(*data).data);
        (*(*data).wp).flags |= window_pane_flags::PANE_REDRAW;

        prompt_result::PROMPT_CLOSE
    }
}

/// Ask for a new key for the item of an array option.
pub unsafe fn window_customize_set_array_key(
    c: *mut client,
    data: *mut window_customize_modedata,
    item: *mut window_customize_itemdata,
) {
    unsafe {
        if item.is_null()
            || (*item).array_key.is_null()
            || !window_customize_check_item(data, item, null_mut())
        {
            return;
        }

        let prompt = format_nul!("({}[{}]) ", _s((*item).name), _s((*item).array_key));

        let new_item = Box::new(window_customize_itemdata {
            data,
            type_: window_customize_item_type::WINDOW_CUSTOMIZE_ITEM_OPTION,
            option_type: (*item).option_type,
            scope: (*item).scope,
            oo: (*item).oo,
            environ: null_mut(),
            environ_flags: environ_flags::empty(),
            name: xstrdup((*item).name).as_ptr(),
            array_key: xstrdup((*item).array_key).as_ptr(),
            table: null_mut(),
            key: 0,
        });

        (*data).references += 1;
        mode_tree_set_prompt(
            (*data).data,
            c,
            prompt,
            (*item).array_key,
            prompt_type::PROMPT_TYPE_COMMAND,
            prompt_flags::PROMPT_NOFORMAT,
            window_customize_set_array_key_callback,
            Some(window_customize_free_item_callback),
            Box::into_raw(new_item),
        );

        free_(prompt);
    }
}

pub unsafe fn window_customize_set_environment_callback(
    _c: *mut client,
    item: NonNull<window_customize_itemdata>,
    s: *const u8,
    _key: prompt_key_result,
) -> prompt_result {
    unsafe {
        let item = item.as_ptr();
        let data: *mut window_customize_modedata = (*item).data;

        if s.is_null() || (*data).dead != 0 {
            return prompt_result::PROMPT_CLOSE;
        }
        if !window_customize_check_item(data, item, null_mut()) {
            return prompt_result::PROMPT_CLOSE;
        }

        let mut flags = (*item).environ_flags;
        let envent = environ_find((*item).environ, (*item).name);
        if !envent.is_null() {
            flags = (*envent).flags;
        }
        environ_set!((*item).environ, (*item).name, flags, "{}", _s(s));

        mode_tree_build((*data).data);
        mode_tree_draw(&mut *(*data).data);
        (*(*data).wp).flags |= window_pane_flags::PANE_REDRAW;

        prompt_result::PROMPT_CLOSE
    }
}

pub unsafe fn window_customize_set_environment(
    c: *mut client,
    data: *mut window_customize_modedata,
    item: *mut window_customize_itemdata,
    global: i32,
) {
    unsafe {
        let mut fs = cmd_find_state::default();
        let mut space = c!("");

        if item.is_null() || !window_customize_check_item(data, item, &raw mut fs) {
            return;
        }
        let envent = environ_find((*item).environ, (*item).name);
        if envent.is_null() {
            return;
        }

        let (scope, env) = if global != 0 {
            (
                window_customize_scope::WINDOW_CUSTOMIZE_GLOBAL_ENVIRONMENT,
                GLOBAL_ENVIRON,
            )
        } else {
            ((*item).scope, (*item).environ)
        };

        let text = window_customize_scope_text(scope, &raw mut fs);
        if *text != b'\0' {
            space = c!(", for ");
        } else if scope == window_customize_scope::WINDOW_CUSTOMIZE_GLOBAL_ENVIRONMENT {
            space = c!(", global");
        }
        let prompt = format_nul!("({}{}{}) ", _s((*item).name), _s(space), _s(text));
        free_(text);

        // The prompt has its own item, which frees what it holds.
        let new_item = Box::new(window_customize_itemdata {
            data,
            type_: window_customize_item_type::WINDOW_CUSTOMIZE_ITEM_ENVIRONMENT,
            option_type: window_customize_option_type::WINDOW_CUSTOMIZE_OPTIONS,
            scope,
            oo: null_mut(),
            environ: env,
            environ_flags: (*envent).flags,
            name: xstrdup((*item).name).as_ptr(),
            array_key: null_mut(),
            table: null_mut(),
            key: 0,
        });

        (*data).references += 1;
        mode_tree_set_prompt(
            (*data).data,
            c,
            prompt,
            if (*envent).value().is_none() {
                c!("")
            } else {
                (*envent).value_ptr()
            },
            prompt_type::PROMPT_TYPE_COMMAND,
            prompt_flags::PROMPT_NOFORMAT,
            window_customize_set_environment_callback,
            Some(window_customize_free_item_callback),
            Box::into_raw(new_item),
        );

        free_(prompt);
    }
}

/// The mode that a command of customize-mode works for (adapter: the data of the mode is still
/// raw, with the raw items of its last build). The commands below use only this type and values.
#[derive(Clone, Copy)]
struct Host {
    mode: ModeId,
    /// The data of the mode. It is valid for the life of the host (see `new`).
    data: *mut window_customize_modedata,
}

/// An item of the last build. An item that does not belong to the target that the mode has now has
/// no owner of options and no environment.
struct Located {
    item: CustomizeItem,
}

impl Host {
    /// # Safety
    /// `data` is the data of a mode that has not been destroyed, and it stays valid as long as the
    /// host is used: the host is made in the key function of the mode, or it is held by a prompt (see
    /// `hold`).
    unsafe fn new(data: *mut window_customize_modedata) -> Self {
        // SAFETY: as the caller says.
        Self {
            mode: unsafe { (*data).mode },
            data,
        }
    }

    /// Is the mode still there? The prompts that it opened do nothing when it is not.
    fn alive(&self) -> bool {
        // SAFETY: see `data`.
        unsafe { (*self.data).dead == 0 }
    }

    /// The pane of the mode.
    fn pane(&self) -> Option<PaneId> {
        with_state(|st| st.modes.with_any(self.mode, |wme| wme.pane))
    }

    /// The target of the mode: its state if it is valid, else the pane.
    fn target(&self) -> cmd_find_state {
        // SAFETY: see `data`.
        unsafe { window_customize_target(self.data) }
    }

    fn prompt_flags(&self) -> prompt_flags {
        // SAFETY: see `data`.
        unsafe { (*self.data).prompt_flags }
    }

    fn change(&self) -> window_customize_change {
        // SAFETY: see `data`.
        unsafe { (*self.data).change }
    }

    fn set_change(&self, change: window_customize_change) {
        // SAFETY: see `data`.
        unsafe { (*self.data).change = change }
    }

    /// The data of the current line, or none for a line that is a title (it has no item).
    fn current(&self) -> Option<ItemData> {
        mode_tree_current_item(self.mode).filter(|data| !data.to_ptr().is_null())
    }

    /// The item with this data, from the last build, with the target. It is none for a line that
    /// is a title.
    fn item(&self, data: ItemData) -> Option<Located> {
        let fs = self.target();
        // SAFETY: the data is one that the last build made, and the mode has not built again since
        // (a build gives new data and frees the old).
        let raw = unsafe { data.to_ptr().cast::<window_customize_itemdata>().as_ref()? };
        let mut item = CustomizeItem::new(
            raw.type_,
            raw.scope,
            // SAFETY: the name is a C string that the build made.
            unsafe { cstr_bytes(raw.name) }.unwrap_or_default().to_vec(),
        );
        item.option_type = raw.option_type;
        // SAFETY: the table and the key of an item are C strings, or null.
        item.table = unsafe { cstr_bytes(raw.table) }.map(<[u8]>::to_vec);
        item.key = raw.key;
        // SAFETY: as above.
        item.array_key = unsafe { cstr_to_str_(raw.array_key) }.map(Cow::into_owned);
        item.environ_flags = raw.environ_flags;
        if raw.type_ == window_customize_item_type::WINDOW_CUSTOMIZE_ITEM_ENVIRONMENT {
            let owner = window_customize_environ_owner(raw.scope, &fs);
            let valid = owner.map_or(null_mut(), window_customize_environ_ptr) == raw.environ;
            item.environ = owner.filter(|_| valid);
        } else {
            let owner = window_customize_get_owner(raw.scope, &fs);
            let valid = owner.and_then(options_owner_ptr).unwrap_or(null_mut()) == raw.oo;
            item.owner = owner.filter(|_| valid);
        }
        Some(Located { item })
    }

    /// Build the tree again, draw it and redraw the pane.
    fn refresh(&self) {
        mode_tree_build_id(self.mode);
        mode_tree_draw_id(self.mode);
        if let Some(pane) = self.pane() {
            mode_tree_redraw_pane(pane);
        }
    }

    /// A reference of the data for a prompt: the data stays until the prompt is dropped.
    fn hold(&self) -> PromptHost {
        // SAFETY: see `data`. The count is given back by the drop of the `PromptHost`.
        unsafe { (*self.data).references += 1 };
        PromptHost(*self)
    }
}

/// A host that a prompt keeps. It holds a reference of the data of the mode, which the drop of the
/// handler gives back (the free function of the prompt).
struct PromptHost(Host);

impl std::ops::Deref for PromptHost {
    type Target = Host;

    fn deref(&self) -> &Host {
        &self.0
    }
}

impl Drop for PromptHost {
    fn drop(&mut self) {
        // SAFETY: `hold` took a reference, which keeps the data valid until this call.
        unsafe { window_customize_destroy(self.0.data) };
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

fn window_customize_unset_environment(host: &Host, data: ItemData, loc: &Located) {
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

fn window_customize_unset_option(host: &Host, data: ItemData, loc: &Located) {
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

pub unsafe fn window_customize_set_command_callback(
    c: *mut client,
    item: NonNull<window_customize_itemdata>,
    s: *const u8,
    _key: prompt_key_result,
) -> prompt_result {
    unsafe {
        let item = item.as_ptr();
        let data: *mut window_customize_modedata = (*item).data;
        let mut bd: *mut key_binding = null_mut();
        let error: *mut u8;

        'fail: {
            if s.is_null() || *s == b'\0' || (*data).dead != 0 {
                return prompt_result::PROMPT_CLOSE;
            }
            if item.is_null() || window_customize_get_key(item, null_mut(), &raw mut bd) == 0 {
                return prompt_result::PROMPT_CLOSE;
            }

            let cmdlist = match cmd_parse_from_string(&cstr_to_str(s), None) {
                Ok(cmdlist) => cmdlist,
                Err(pr_error) => {
                    error = pr_error;
                    break 'fail;
                }
            };
            // The binding takes the reference of the new list and gives up the one of the old.
            (*bd).cmdlist = Rc::from_raw(cmdlist.cast_const());

            mode_tree_build((*data).data);
            mode_tree_draw(&mut *(*data).data);
            (*(*data).wp).flags |= window_pane_flags::PANE_REDRAW;

            return prompt_result::PROMPT_CLOSE;
        }
        // 'fail:
        *error = (*error).to_ascii_uppercase();
        status_message_set!(c, -1, 1, false, false, "{}", _s(error));
        free_(error);
        prompt_result::PROMPT_CLOSE
    }
}

pub unsafe fn window_customize_set_note_callback(
    _c: *mut client,
    item: NonNull<window_customize_itemdata>,
    s: *const u8,
    _key: prompt_key_result,
) -> prompt_result {
    unsafe {
        let item = item.as_ptr();
        let data: *mut window_customize_modedata = (*item).data;
        let mut bd = null_mut();

        if s.is_null() || *s == b'\0' || (*data).dead != 0 {
            return prompt_result::PROMPT_CLOSE;
        }
        if item.is_null() || window_customize_get_key(item, null_mut(), &raw mut bd) == 0 {
            return prompt_result::PROMPT_CLOSE;
        }

        (*bd).note = Some(CStr::from_ptr(s.cast()).to_bytes().to_vec());

        mode_tree_build((*data).data);
        mode_tree_draw(&mut *(*data).data);
        (*(*data).wp).flags |= window_pane_flags::PANE_REDRAW;

        prompt_result::PROMPT_CLOSE
    }
}

pub unsafe fn window_customize_set_key(
    c: *mut client,
    data: *mut window_customize_modedata,
    item: *mut window_customize_itemdata,
) {
    unsafe {
        let key = (*item).key;
        let mut bd: *mut key_binding = null_mut();

        if item.is_null() || window_customize_get_key(item, null_mut(), &raw mut bd) == 0 {
            return;
        }

        let prompt: *mut u8;
        let value: *mut u8;
        let s = mode_tree_get_current_name((*data).data);
        if streq_(s, "Repeat") {
            (*bd).flags ^= KEY_BINDING_REPEAT;
        } else if streq_(s, "Command") {
            prompt = format_nul!("({}) ", _b(&key_string_lookup_key(key, 0)));
            value = cmd_list_print_c(&(*bd).cmdlist, 0);

            let new_item = Box::new(window_customize_itemdata {
                data,
                type_: window_customize_item_type::WINDOW_CUSTOMIZE_ITEM_KEY,
                option_type: window_customize_option_type::WINDOW_CUSTOMIZE_OPTIONS,
                scope: (*item).scope,
                table: xstrdup((*item).table).as_ptr(),
                key,
                oo: null_mut(),
                environ: null_mut(),
                environ_flags: environ_flags::empty(),
                name: null_mut(),
                array_key: null_mut(),
            });

            (*data).references += 1;
            mode_tree_set_prompt(
                (*data).data,
                c,
                prompt,
                value,
                prompt_type::PROMPT_TYPE_COMMAND,
                prompt_flags::PROMPT_NOFORMAT,
                window_customize_set_command_callback,
                Some(window_customize_free_item_callback),
                Box::into_raw(new_item),
            );
            free_(prompt);
            free_(value);
        } else if streq_(s, "Note") {
            prompt = format_nul!("({}) ", _b(&key_string_lookup_key(key, 0)));

            let new_item = Box::new(window_customize_itemdata {
                data,
                type_: window_customize_item_type::WINDOW_CUSTOMIZE_ITEM_KEY,
                option_type: window_customize_option_type::WINDOW_CUSTOMIZE_OPTIONS,
                scope: (*item).scope,
                table: xstrdup((*item).table).as_ptr(),
                key,
                oo: null_mut(),
                environ: null_mut(),
                environ_flags: environ_flags::empty(),
                name: null_mut(),
                array_key: null_mut(),
            });

            (*data).references += 1;
            // A note has no NUL, so the C string is made.
            let note = CString::new((*bd).note.clone().unwrap_or_default()).unwrap_or_default();
            mode_tree_set_prompt(
                (*data).data,
                c,
                prompt,
                note.as_ptr().cast(),
                prompt_type::PROMPT_TYPE_COMMAND,
                prompt_flags::PROMPT_NOFORMAT,
                window_customize_set_note_callback,
                Some(window_customize_free_item_callback),
                Box::leak(new_item),
            );
            free_(prompt);
        }
    }
}

unsafe fn window_customize_add_key_callback(
    c: *mut client,
    item: NonNull<window_customize_itemdata>,
    s: *const u8,
    _key: prompt_key_result,
) -> prompt_result {
    unsafe {
        let item = item.as_ptr();
        let data: *mut window_customize_modedata = (*item).data;

        if s.is_null() || *s == b'\0' || (*data).dead != 0 {
            return prompt_result::PROMPT_CLOSE;
        }

        let Some((word, command)) =
            window_customize_split_word(CStr::from_ptr(s.cast()).to_bytes())
        else {
            status_message_set!(c, -1, 1, false, false, "Key binding must be key command");
            return prompt_result::PROMPT_CLOSE;
        };

        let keystr = xstrndup(s, word.len()).as_ptr();
        let key = key_string_lookup_string(cstr_bytes(keystr).unwrap_or_default());
        if key == KEYC_NONE || key == KEYC_UNKNOWN {
            status_message_set!(c, -1, 1, false, false, "Unknown key: {}", _s(keystr));
            free_(keystr);
            return prompt_result::PROMPT_CLOSE;
        }
        free_(keystr);

        match cmd_parse_from_string(&String::from_utf8_lossy(command), None) {
            Err(error) => {
                *error = (*error).to_ascii_uppercase();
                status_message_set!(c, -1, 1, false, false, "{}", _s(error));
                free_(error);
            }
            Ok(cmdlist) => {
                key_bindings_add((*item).table, key, null_mut(), false, cmdlist);

                mode_tree_build((*data).data);
                mode_tree_draw(&mut *(*data).data);
                (*(*data).wp).flags |= window_pane_flags::PANE_REDRAW;
            }
        }

        prompt_result::PROMPT_CLOSE
    }
}

/// Ask for a new key binding in the table `table`.
unsafe fn window_customize_add_key(
    c: *mut client,
    data: *mut window_customize_modedata,
    table: *const u8,
) {
    unsafe {
        let prompt = format_nul!("New key in {}: ", _s(table));

        // The prompt has its own item, which frees what it holds.
        let new_item = Box::new(window_customize_itemdata {
            data,
            type_: window_customize_item_type::WINDOW_CUSTOMIZE_ITEM_KEY,
            option_type: window_customize_option_type::WINDOW_CUSTOMIZE_OPTIONS,
            scope: window_customize_scope::WINDOW_CUSTOMIZE_KEY,
            oo: null_mut(),
            environ: null_mut(),
            environ_flags: environ_flags::empty(),
            name: null_mut(),
            array_key: null_mut(),
            table: xstrdup(table).as_ptr(),
            key: 0,
        });

        (*data).references += 1;
        mode_tree_set_prompt(
            (*data).data,
            c,
            prompt,
            c!(""),
            prompt_type::PROMPT_TYPE_COMMAND,
            prompt_flags::PROMPT_NOFORMAT,
            window_customize_add_key_callback,
            Some(window_customize_free_item_callback),
            Box::into_raw(new_item),
        );

        free_(prompt);
    }
}

fn window_customize_unset_key(host: &Host, data: ItemData, item: &CustomizeItem) {
    let (Some(_), Some(name)) = (window_customize_find_key(item), item.table.as_deref()) else {
        return;
    };
    if host.current() == Some(data) {
        mode_tree_up_id(host.mode, false);
    }
    key_bindings_unbind(name, item.key);
}

fn window_customize_reset_key(host: &Host, data: ItemData, item: &CustomizeItem) {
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
fn window_customize_change_item(host: &Host, data: ItemData) {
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
    host: PromptHost,
    tagged: bool,
}

impl PromptHandler for ChangePrompt {
    fn input(
        &self,
        _client: Option<ClientId>,
        text: Option<&[u8]>,
        _key: prompt_key_result,
    ) -> prompt_result {
        let host = &*self.host;
        let Some(text) = text.filter(|text| !text.is_empty()) else {
            return prompt_result::PROMPT_CLOSE;
        };
        if !host.alive() || !text.eq_ignore_ascii_case(b"y") {
            return prompt_result::PROMPT_CLOSE;
        }

        if self.tagged {
            mode_tree_each_tagged_id(host.mode, false, |data| {
                if !data.to_ptr().is_null() {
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
    host: &Host,
    client: Option<ClientId>,
    prompt: &str,
    change: window_customize_change,
    tagged: bool,
) {
    let handler = Rc::new(ChangePrompt {
        host: host.hold(),
        tagged,
    });
    host.set_change(change);
    mode_tree_set_prompt_id(
        host.mode,
        client,
        prompt.as_bytes(),
        b"",
        prompt_type::PROMPT_TYPE_COMMAND,
        prompt_flags::PROMPT_SINGLE | prompt_flags::PROMPT_NOFORMAT | host.prompt_flags(),
        handler,
    );
}

/// Ask for a new item in the tree that is the current line, if it is a title. Return if it is.
unsafe fn window_customize_add_current(
    c: *mut client,
    data: *mut window_customize_modedata,
) -> bool {
    unsafe {
        let mut fs = cmd_find_state::default();

        // C reads the name of a line of an empty list (a null pointer); there is nothing to add.
        let name = mode_tree_get_current_name((*data).data);
        if name.is_null() {
            return false;
        }
        let name = cstr_to_str(name);
        if cmd_find_valid_state(&raw mut (*data).fs) {
            cmd_find_copy_state(&raw mut fs, &raw mut (*data).fs);
        } else {
            cmd_find_from_pane(&raw mut fs, (*data).wp, cmd_find_flags::empty());
        }

        match &*name {
            "Server Options" => window_customize_add_option(
                c,
                data,
                window_customize_scope::WINDOW_CUSTOMIZE_SERVER,
                GLOBAL_OPTIONS,
                window_customize_option_type::WINDOW_CUSTOMIZE_OPTIONS,
            ),
            "Session Options" => window_customize_add_option(
                c,
                data,
                window_customize_scope::WINDOW_CUSTOMIZE_SESSION,
                (*fs.s_ptr()).options_ptr(),
                window_customize_option_type::WINDOW_CUSTOMIZE_OPTIONS,
            ),
            "Window & Pane Options" => window_customize_add_option(
                c,
                data,
                window_customize_scope::WINDOW_CUSTOMIZE_PANE,
                (*fs.wp_ptr()).options_ptr(),
                window_customize_option_type::WINDOW_CUSTOMIZE_OPTIONS,
            ),
            "Session Hooks" => window_customize_add_option(
                c,
                data,
                window_customize_scope::WINDOW_CUSTOMIZE_SESSION,
                (*fs.s_ptr()).options_ptr(),
                window_customize_option_type::WINDOW_CUSTOMIZE_HOOKS,
            ),
            "Window & Pane Hooks" => window_customize_add_option(
                c,
                data,
                window_customize_scope::WINDOW_CUSTOMIZE_PANE,
                (*fs.wp_ptr()).options_ptr(),
                window_customize_option_type::WINDOW_CUSTOMIZE_HOOKS,
            ),
            "Global Environment" => window_customize_add_environment(
                c,
                data,
                window_customize_scope::WINDOW_CUSTOMIZE_GLOBAL_ENVIRONMENT,
                GLOBAL_ENVIRON,
            ),
            "Session Environment" => window_customize_add_environment(
                c,
                data,
                window_customize_scope::WINDOW_CUSTOMIZE_SESSION_ENVIRONMENT,
                (*fs.s_ptr()).environ,
            ),
            _ => {
                let Some(table) = name.strip_prefix("Key Table - ") else {
                    return false;
                };
                let table = format_nul!("{}", table);
                window_customize_add_key(c, data, table);
                free_(table);
            }
        }
        true
    }
}

pub unsafe fn window_customize_key(
    wme: NonNull<window_mode_entry>,
    c: *mut client,
    __s: *mut session,
    _wl: *mut winlink,
    mut key: key_code,
    m: *mut mouse_event,
) {
    unsafe {
        let wp: *mut window_pane = (*wme.as_ptr()).wp;
        let data: *mut window_customize_modedata = (*wme.as_ptr()).data.cast();
        let mut item: *mut window_customize_itemdata =
            mode_tree_get_current_ptr((*data).data).cast();
        let finished: i32;
        let host = Host::new(data);
        let client = prompt_client(c);

        'out: {
            // While an editor is open, only the keys that end the mode are used.
            if !(*data).editor.is_null() {
                finished =
                    (key == b'q' as u64 || key == b'\x1b' as u64 || key == b'\x03' as u64) as i32;
                break 'out;
            }

            finished = mode_tree_key((*data).data, c, &raw mut key, m, null_mut(), null_mut());

            let new_item: *mut window_customize_itemdata =
                mode_tree_get_current_ptr((*data).data).cast();
            if item != new_item {
                item = new_item;
            }

            match u8::try_from(key).ok() {
                Some(b'e') => window_customize_start_edit(data, item, c),
                Some(b'a') => {
                    if !(item.is_null()
                        || (*item).type_
                            != window_customize_item_type::WINDOW_CUSTOMIZE_ITEM_OPTION)
                    {
                        window_customize_set_array_key(c, data, item);
                    }
                }
                Some(b'\r' | b's') => {
                    if item.is_null() {
                        if window_customize_add_current(c, data) {
                            mode_tree_build((*data).data);
                        }
                    } else {
                        match (*item).type_ {
                            window_customize_item_type::WINDOW_CUSTOMIZE_ITEM_KEY => {
                                window_customize_set_key(c, data, item);
                            }
                            window_customize_item_type::WINDOW_CUSTOMIZE_ITEM_ENVIRONMENT => {
                                window_customize_set_environment(c, data, item, 0);
                            }
                            window_customize_item_type::WINDOW_CUSTOMIZE_ITEM_OPTION => {
                                window_customize_set_option(c, data, item, 0, 1);
                                options_push_changes(&cstr_to_str((*item).name));
                            }
                        }
                        mode_tree_build((*data).data);
                    }
                }
                Some(b'w') => {
                    if !(item.is_null()
                        || (*item).type_
                            != window_customize_item_type::WINDOW_CUSTOMIZE_ITEM_OPTION)
                    {
                        window_customize_set_option(c, data, item, 0, 0);
                        options_push_changes(&cstr_to_str((*item).name));
                        mode_tree_build((*data).data);
                    }
                }
                Some(b'S' | b'W') => {
                    if !(item.is_null()
                        || (*item).type_ == window_customize_item_type::WINDOW_CUSTOMIZE_ITEM_KEY)
                    {
                        if (*item).type_
                            == window_customize_item_type::WINDOW_CUSTOMIZE_ITEM_ENVIRONMENT
                        {
                            window_customize_set_environment(c, data, item, 1);
                        } else {
                            window_customize_set_option(c, data, item, 1, 0);
                            options_push_changes(&cstr_to_str((*item).name));
                        }
                        mode_tree_build((*data).data);
                    }
                }
                Some(b'd') => {
                    if !(item.is_null()
                        || ((*item).type_
                            == window_customize_item_type::WINDOW_CUSTOMIZE_ITEM_OPTION
                            && !(*item).array_key.is_null())
                        || (*item).type_
                            == window_customize_item_type::WINDOW_CUSTOMIZE_ITEM_ENVIRONMENT)
                    {
                        let prompt = format!("Reset {} to default? ", _s((*item).name));
                        window_customize_open_change(
                            &host,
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
                            &host,
                            client,
                            &prompt,
                            window_customize_change::WINDOW_CUSTOMIZE_RESET,
                            true,
                        );
                    }
                }
                Some(b'u') => {
                    if !item.is_null() {
                        let prompt = if !(*item).array_key.is_null() {
                            format!("Unset {}[{}]? ", _s((*item).name), _s((*item).array_key))
                        } else {
                            format!("Unset {}? ", _s((*item).name))
                        };
                        window_customize_open_change(
                            &host,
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
                            &host,
                            client,
                            &prompt,
                            window_customize_change::WINDOW_CUSTOMIZE_UNSET,
                            true,
                        );
                    }
                }
                Some(b'H') => {
                    (*data).hide_global = !(*data).hide_global;
                    mode_tree_build((*data).data);
                }
                Some(b'C') => {
                    (*data).hide_default = !(*data).hide_default;
                    mode_tree_build((*data).data);
                }
                _ => (),
            }
        }
        // out:
        if finished != 0 {
            window_pane_reset_mode(wp);
        } else {
            mode_tree_draw(&mut *(*data).data);
            spawn_editor_draw_waiting(wp, (*data).editor);
            (*wp).flags |= window_pane_flags::PANE_REDRAW;
        }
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
        let item = |key| tag(session, b"status-format", Some(key), None);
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
