// Copyright (c) 2007 Nicholas Marriott <nicholas.marriott@gmail.com>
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

macro_rules! DEFAULT_SESSION_MENU {
    () => {
        concat!(
            " #{S/t:#{?#{&&:#{<:#{loop_index},6},#{!:#{session_active}}},'Switch To #[underscore]#{session_name}' '' {switch-client -t=#{session_id}#} ,}}",
            " ''",
            " 'Renumber' 'N' {move-window -r}",
            " 'Rename' 'r' {command-prompt -I '#S' {rename-session -- '%%'}}",
            " 'Detach' 'd' {detach-client}",
            " ''",
            " 'New Session' 's' {new-session}",
            " 'New Window' 'w' {new-window}"
        )
    };
}

macro_rules! DEFAULT_WINDOW_MENU {
    () => {
        concat!(
            " '#{?#{>:#{session_windows},1},,-}Swap Left' 'l' {swap-window -t:-1}",
            " '#{?#{>:#{session_windows},1},,-}Swap Right' 'r' {swap-window -t:+1}",
            " '#{?pane_marked_set,,-}Swap Marked' 's' {swap-window}",
            " ''",
            " 'Kill' 'X' {kill-window}",
            " 'Respawn' 'R' {respawn-window -k}",
            " '#{?pane_marked,Unmark,Mark}' 'm' {select-pane -m}",
            " 'Rename' 'n' {command-prompt -FI \"#W\" {rename-window -t '#{window_id}' -- '%%'}}",
            " ''",
            " 'New After' 'w' {new-window -a}",
            " 'New At End' 'W' {new-window}"
        )
    };
}

macro_rules! DEFAULT_MOVE_MENU {
    () => {
        concat!(
            " 'Centre' 'c' {move-pane -P centre}",
            " ''",
            " 'Top Left' '1' {move-pane -P top-left}",
            " 'Top Right' '2' {move-pane -P top-right}",
            " 'Bottom Left' '3' {move-pane -P bottom-left}",
            " 'Bottom Right' '4' {move-pane -P bottom-right}",
            " ''",
            " 'Top' 't' {move-pane -P top-centre}",
            " 'Bottom' 'b' {move-pane -P bottom-centre}",
            " 'Left' 'l' {move-pane -P centre-left}",
            " 'Right' 'r' {move-pane -P centre-right}"
        )
    };
}

macro_rules! DEFAULT_MOVE_RESIZE_MENU {
    () => {
        concat!(
            " 'Fill' '0' {resize-pane -x100% -y100%; move-pane -P top-left}",
            " ''",
            " 'Top Left' '1' {resize-pane -x50% -y50%; move-pane -P top-left}",
            " 'Top Right' '2' {resize-pane -x50% -y50%; move-pane -P top-right}",
            " 'Bottom Left' '3' {resize-pane -x50% -y50%; move-pane -P bottom-left}",
            " 'Bottom Right' '4' {resize-pane -x50% -y50%; move-pane -P bottom-right}",
            " ''",
            " 'Top' 't' {resize-pane -x100% -y50%; move-pane -P top-centre}",
            " 'Bottom' 'b' {resize-pane -x100% -y50%; move-pane -P bottom-centre}",
            " 'Left' 'l' {resize-pane -x50% -y100%; move-pane -P centre-left}",
            " 'Right' 'r' {resize-pane -x50% -y100%; move-pane -P centre-right}"
        )
    };
}

macro_rules! DEFAULT_EMPTY_MENU {
    () => {
        concat!(
            " 'New Pane' 'p' {new-pane; join-pane}",
            " 'New Window' 'w' {new-window}"
        )
    };
}

macro_rules! DEFAULT_PANE_MENU {
    () => {
        concat!(
            " '#{?#{m/r:(copy|view)-mode,#{pane_mode}},Go To Top,}' '<' {send -X history-top}",
            " '#{?#{m/r:(copy|view)-mode,#{pane_mode}},Go To Bottom,}' '>' {send -X history-bottom}",
            " ''",
            " '#{?#{==:#{pane_mode},copy-mode},#{?copy_line_numbers,Hide Line Numbers,Show Line Numbers},}' 'L' {send -X line-numbers-toggle}",
            " '#{?#{==:#{pane_mode},copy-mode},#{?refresh_active,Refresh Off,Refresh On},}' 'r' {send -X refresh-toggle}",
            " ''",
            " '#{?#{&&:#{buffer_size},#{!:#{pane_in_mode}}},Paste #[underscore]#{=/9/...:buffer_sample},}' 'p' {paste-buffer}",
            " ''",
            " '#{?mouse_word,Search For #[underscore]#{=/9/...:mouse_word},}' 'C-r' {if -F '#{?#{m/r:(copy|view)-mode,#{pane_mode}},0,1}' 'copy-mode -t='; send -Xt= search-backward -- \"#{q:mouse_word}\"}",
            " '#{?mouse_word,Type #[underscore]#{=/9/...:mouse_word},}' 'C-y' {copy-mode -q; send-keys -l -- \"#{q:mouse_word}\"}",
            " '#{?mouse_word,Copy #[underscore]#{=/9/...:mouse_word},}' 'c' {copy-mode -q; set-buffer -- \"#{q:mouse_word}\"}",
            " '#{?mouse_line,Copy Line,}' 'l' {copy-mode -q; set-buffer -- \"#{q:mouse_line}\"}",
            " ''",
            " '#{?mouse_hyperlink,Type #[underscore]#{=/9/...:mouse_hyperlink},}' 'C-h' {copy-mode -q; send-keys -l -- \"#{q:mouse_hyperlink}\"}",
            " '#{?mouse_hyperlink,Copy #[underscore]#{=/9/...:mouse_hyperlink},}' 'h' {copy-mode -q; set-buffer -- \"#{q:mouse_hyperlink}\"}",
            " ''",
            " '#{?#{#{pane_floating_flag}},Move,}' '' {display-menu -xL -yL -T '#[align=centre]Move' ",
            DEFAULT_MOVE_MENU!(),
            " }",
            " '#{?#{#{pane_floating_flag}},Move & Resize,}' '' {display-menu -xL -yL -T '#[align=centre]Move & Resize' ",
            DEFAULT_MOVE_RESIZE_MENU!(),
            " }",
            " '#{?#{#{pane_floating_flag}},Tile,}' 't' {join-pane}",
            " '#{?#{!:#{pane_floating_flag}},Float,}' 'f' {break-pane -W}",
            " '#{?#{!:#{pane_floating_flag}},Horizontal Split,}' 'h' {split-window -h}",
            " '#{?#{!:#{pane_floating_flag}},Vertical Split,}' 'v' {split-window -v}",
            " ''",
            " '#{?#{&&:#{!:#{pane_floating_flag}},#{>:#{window_panes},1}},Swap Up,}' 'u' {swap-pane -U}",
            " '#{?#{&&:#{!:#{pane_floating_flag}},#{>:#{window_panes},1}},Swap Down,}' 'd' {swap-pane -D}",
            " '#{?pane_marked_set,,-}Swap Marked' 's' {swap-pane}",
            " ''",
            " 'Kill' 'X' {kill-pane}",
            " 'Respawn' 'R' {respawn-pane -k}",
            " '#{?pane_marked,Unmark,Mark}' 'm' {select-pane -m}",
            " '#{?#{>:#{window_panes},1},,-}#{?window_zoomed_flag,Unzoom,Zoom}' 'z' {resize-pane -Z}",
        )
    };
}

RB_GENERATE!(
    key_bindings,
    key_binding,
    entry,
    discr_entry,
    key_bindings_cmp
);

pub fn key_bindings_cmp(bd1: &key_binding, bd2: &key_binding) -> cmp::Ordering {
    bd1.key.cmp(&bd2.key)
}

pub unsafe fn key_bindings_free(bd: *mut key_binding) {
    unsafe {
        cmd_list_free((*bd).cmdlist);
        free_((*bd).note);
        free_(bd);
    }
}

/// The name up to the first NUL, as a C string has it.
fn key_table_name(name: &[u8]) -> &[u8] {
    &name[..name.iter().position(|&b| b == 0).unwrap_or(name.len())]
}

/// The ID of the table with this name (in the name index, so a removed table is not found), or
/// none.
pub fn key_tables_find(name: &[u8]) -> Option<KeyTableId> {
    let name = key_table_name(name);
    with_state(|st| st.key_table_names.borrow().get(name).copied())
}

/// The table with this name, or a new one if `create`. A new table has one reference, which the
/// name index holds.
pub fn key_tables_get(name: &[u8], create: bool) -> Option<KeyTableId> {
    if let Some(id) = key_tables_find(name) {
        return Some(id);
    }
    if !create {
        return None;
    }
    let name = key_table_name(name);
    Some(with_state(|st| {
        let id = KeyTableId(st.next_key_table.get());
        st.next_key_table.set(id.0.wrapping_add(1));
        let table = Box::new(key_table {
            // The name has no NUL (see key_table_name), so the CString is made.
            name: CString::new(name).unwrap_or_default(),
            id,
            activity_time: timeval {
                tv_sec: 0,
                tv_usec: 0,
            },
            key_bindings: rb_initializer(),
            default_key_bindings: rb_initializer(),
        });
        st.key_tables.insert(id, table, 1);
        st.key_table_names.borrow_mut().insert(name.to_vec(), id);
        id
    }))
}

/// The ID of a table (adapter for old code that has a table pointer).
///
/// # Safety
/// `table` points to a live or closed table.
pub unsafe fn key_table_id_of(table: *const key_table) -> KeyTableId {
    // SAFETY: the caller gives a valid table.
    unsafe { (*table).id }
}

/// The pointer of a live or closed table, or null (adapter for old code that needs a pointer).
/// It dereferences nothing. The box keeps the address until the table is freed.
pub fn key_table_ptr(id: KeyTableId) -> *mut key_table {
    with_state(|st| st.key_tables.get(id)).map_or(null_mut(), NonNull::as_ptr)
}

/// The table with this name (adapter for old code with a C string), or null. A new table has one
/// reference, which the name index holds.
///
/// # Safety
/// `name` points to a NUL-terminated string.
pub unsafe fn key_bindings_get_table(name: *const u8, create: bool) -> *mut key_table {
    // SAFETY: the caller gives a NUL-terminated string.
    let name = unsafe { CStr::from_ptr(name.cast()) }.to_bytes();
    key_tables_get(name, create).map_or(null_mut(), key_table_ptr)
}

/// The first table in the order of the names. The order is the byte order of the names, as
/// `strcmp`.
pub fn key_tables_first() -> Option<KeyTableId> {
    with_state(|st| st.key_table_names.borrow().values().next().copied())
}

/// The table after the table with this name in the order of the names (`name` need not be in the
/// index).
fn key_tables_after(name: &[u8]) -> Option<KeyTableId> {
    use std::ops::Bound::{Excluded, Unbounded};

    with_state(|st| {
        st.key_table_names
            .borrow()
            .range::<[u8], _>((Excluded(name), Unbounded))
            .next()
            .map(|(_, &id)| id)
    })
}

/// The table after this one in the order of the names, or none. A table that is not in the index
/// has no next table here (the table of the old code, `key_bindings_next_table`, has one).
pub fn key_tables_next(id: KeyTableId) -> Option<KeyTableId> {
    let name = with_state(|st| st.key_tables.with(id, |t| t.name.as_bytes().to_vec()))?;
    key_tables_after(&name)
}

/// The first table in the order of the names (adapter for old code), or null.
pub fn key_bindings_first_table() -> *mut key_table {
    key_tables_first().map_or(null_mut(), key_table_ptr)
}

/// The table after this one in the order of the names (adapter for old code), or null.
///
/// # Safety
/// `table` points to a live or closed table.
pub unsafe fn key_bindings_next_table(table: *mut key_table) -> *mut key_table {
    // SAFETY: the caller gives a valid table, and its name stays valid until the table is freed.
    let name = unsafe { (*table).name.as_bytes() };
    key_tables_after(name).map_or(null_mut(), key_table_ptr)
}

/// Take a reference to a table (adapter for the client and the commands that keep a table).
///
/// # Safety
/// `table` points to a live or closed table.
pub unsafe fn key_bindings_ref_table(table: *mut key_table) {
    // SAFETY: the caller gives a valid table.
    let id = unsafe { key_table_id_of(table) };
    with_state(|st| st.key_tables.add_ref(id));
}

/// Take the table out of the name index: no search finds it, and a table with the same name can be
/// made. The table stays while a reference to it is held. The caller gives up the reference of the
/// index with `key_tables_unref`.
fn key_tables_unindex(id: KeyTableId) {
    with_state(|st| {
        if let Some(name) = st.key_tables.with(id, |t| t.name.as_bytes().to_vec()) {
            let mut names = st.key_table_names.borrow_mut();
            if names.get(&name) == Some(&id) {
                names.remove(&name);
            }
        }
        st.key_tables.close(id);
    });
}

/// Remove one reference of a table. The last one frees the table and its bindings.
fn key_tables_unref(id: KeyTableId) {
    if with_state(|st| st.key_tables.remove_ref(id)) != Some(0) {
        return;
    }
    let Some(mut table) = with_state(|st| st.key_tables.remove(id)) else {
        return;
    };
    // SAFETY: the table is out of every list and no client has it, so no pointer to it or to its
    // bindings is used again.
    unsafe {
        for bd in rb_foreach(&raw mut table.key_bindings).map(NonNull::as_ptr) {
            rb_remove(&raw mut table.key_bindings, bd);
            key_bindings_free(bd);
        }
        for bd in rb_foreach(&raw mut table.default_key_bindings).map(NonNull::as_ptr) {
            rb_remove(&raw mut table.default_key_bindings, bd);
            key_bindings_free(bd);
        }
    }
}

/// Remove one reference of a table (adapter for old code that has a table pointer). The last one
/// frees the table, so the pointer is not used again.
///
/// # Safety
/// `table` points to a live or closed table, and the caller holds a reference to it.
pub unsafe fn key_bindings_unref_table(table: *mut key_table) {
    // SAFETY: the caller gives a valid table.
    key_tables_unref(unsafe { key_table_id_of(table) });
}

pub unsafe fn key_bindings_get(table: NonNull<key_table>, key: key_code) -> *mut key_binding {
    unsafe {
        let mut bd = MaybeUninit::<key_binding>::uninit();
        let bd = bd.as_mut_ptr();

        (*bd).key = key;
        rb_find(&raw mut (*table.as_ptr()).key_bindings, bd)
    }
}

pub unsafe fn key_bindings_get_default(table: *mut key_table, key: key_code) -> *mut key_binding {
    unsafe {
        let mut bd = MaybeUninit::<key_binding>::uninit();
        let bd = bd.as_mut_ptr();

        (*bd).key = key;
        rb_find(&raw mut (*table).default_key_bindings, bd)
    }
}

pub unsafe fn key_bindings_first(table: *mut key_table) -> *mut key_binding {
    unsafe { rb_min(&raw mut (*table).key_bindings) }
}

pub unsafe fn key_bindings_next(_table: *mut key_table, bd: *mut key_binding) -> *mut key_binding {
    unsafe { rb_next(bd) }
}

/// Does any of the bindings repeat?
pub unsafe fn key_bindings_has_repeat(l: &[*mut key_binding]) -> bool {
    // SAFETY: the bindings in the list are valid.
    l.iter()
        .any(|&bd| unsafe { (*bd).flags } & KEY_BINDING_REPEAT != 0)
}

pub unsafe fn key_bindings_add(
    name: *const u8,
    key: key_code,
    note: *const u8,
    repeat: bool,
    cmdlist: *mut cmd_list,
) {
    unsafe {
        let table = key_bindings_get_table(name, true);

        let mut bd = key_bindings_get(NonNull::new(table).unwrap(), key & !KEYC_MASK_FLAGS);
        if cmdlist.is_null() {
            if !bd.is_null() {
                if !note.is_null() {
                    free_((*bd).note);
                    (*bd).note = xstrdup(note).as_ptr();
                }
                if repeat {
                    (*bd).flags |= KEY_BINDING_REPEAT;
                }
            }
            return;
        }
        if !bd.is_null() {
            rb_remove(&raw mut (*table).key_bindings, bd);
            key_bindings_free(bd);
        }

        bd = xcalloc1::<key_binding>();
        (*bd).key = key & !KEYC_MASK_FLAGS;
        (*bd).tablename = (*table).name_ptr();
        if !note.is_null() {
            (*bd).note = xstrdup(note).as_ptr();
        }
        rb_insert(&raw mut (*table).key_bindings, bd);

        if repeat {
            (*bd).flags |= KEY_BINDING_REPEAT;
        }
        (*bd).cmdlist = cmdlist;

        let s = cmd_list_print(&*(*bd).cmdlist, 0);
        log_debug!(
            "{}: {:#x} {} = {}",
            "key_bindings_add",
            (*bd).key,
            _b(&key_string_lookup_key((*bd).key, 1)),
            _s(s),
        );
        free_(s);
    }
}

pub unsafe fn key_bindings_remove(name: *const u8, key: key_code) {
    unsafe {
        let Some(table) = NonNull::new(key_bindings_get_table(name, false)) else {
            return;
        };

        let bd = key_bindings_get(table, key & !KEYC_MASK_FLAGS);
        if bd.is_null() {
            return;
        }

        log_debug!(
            "{}: {:#x} {}",
            "key_bindings_remove",
            (*bd).key,
            _b(&key_string_lookup_key((*bd).key, 1)),
        );

        rb_remove(&raw mut (*table.as_ptr()).key_bindings, bd);
        key_bindings_free(bd);

        if rb_empty(&raw mut (*table.as_ptr()).key_bindings)
            && rb_empty(&raw mut (*table.as_ptr()).default_key_bindings)
        {
            key_tables_unindex(key_table_id_of(table.as_ptr()));
            key_bindings_unref_table(table.as_ptr());
        }
    }
}

pub unsafe fn key_bindings_reset(name: *const u8, key: key_code) {
    unsafe {
        let Some(table) = NonNull::new(key_bindings_get_table(name, false)) else {
            return;
        };

        let bd = key_bindings_get(table, key & !KEYC_MASK_FLAGS);
        if bd.is_null() {
            return;
        }

        let dd = key_bindings_get_default(table.as_ptr(), (*bd).key);
        if dd.is_null() {
            key_bindings_remove(name, (*bd).key);
            return;
        }

        cmd_list_free((*bd).cmdlist);
        (*bd).cmdlist = (*dd).cmdlist;
        (*(*bd).cmdlist).references += 1;

        free_((*bd).note);
        if !(*dd).note.is_null() {
            (*bd).note = xstrdup((*dd).note).as_ptr();
        } else {
            (*bd).note = null_mut();
        }
        (*bd).flags = (*dd).flags;
    }
}

pub unsafe fn key_bindings_remove_table(name: *const u8) {
    unsafe {
        let table = key_bindings_get_table(name, false);
        if !table.is_null() {
            key_tables_unindex(key_table_id_of(table));
            for c in all_clients().map(NonNull::as_ptr) {
                if (*c).keytable == table {
                    server_client_set_key_table(c, null_mut());
                }
            }
            key_bindings_unref_table(table);
        }
    }
}

unsafe fn key_bindings_init_done(_item: *mut cmdq_item, _data: *mut c_void) -> cmd_retval {
    unsafe {
        let mut id = key_tables_first();
        while let Some(table_id) = id {
            let table = key_table_ptr(table_id);
            for bd in rb_foreach(&raw mut (*table).key_bindings).map(NonNull::as_ptr) {
                let new_bd = xcalloc1::<key_binding>();
                new_bd.key = (*bd).key;
                if !(*bd).note.is_null() {
                    new_bd.note = xstrdup((*bd).note).as_ptr();
                }
                new_bd.flags = (*bd).flags;
                new_bd.cmdlist = (*bd).cmdlist;
                (*new_bd.cmdlist).references += 1;
                rb_insert(&raw mut (*table).default_key_bindings, new_bd);
            }
            id = key_tables_next(table_id);
        }
    }

    cmd_retval::CMD_RETURN_NORMAL
}

pub unsafe fn key_bindings_init() {
    #[rustfmt::skip]
    static DEFAULTS: [&str; 308] = [
        // Prefix keys.
        "bind -N 'Send the prefix key' C-b { send-prefix }",
        "bind -N 'Rotate through the panes' C-o { rotate-window }",
        "bind -N 'Suspend the current client' C-z { suspend-client }",
        "bind -N 'Select next layout' Space { next-layout }",
        "bind -N 'Break pane to a new window' ! { break-pane }",
        "bind -N 'Split window vertically' '\"' { split-window }",
        "bind -N 'List all paste buffers' '#' { list-buffers }",
        "bind -N 'Rename current session' '$' { command-prompt -I'#S' { rename-session -- '%%' } }",
        "bind -N 'Split window horizontally' % { split-window -h }",
        "bind -N 'Kill current window' & { confirm-before -p\"kill-window #W? (y/n)\" kill-window }",
        "bind -N 'Prompt for window index to select' \"'\" { command-prompt -pindex { select-window -t ':%%' } }",
        "bind -N 'New floating pane' * { new-pane }",
        "bind -N 'Toggle pane between floating and tiled' @ { if -F '#{pane_floating_flag}' { join-pane } { break-pane -W } }",
        "bind -N 'Switch to previous client' ( { switch-client -p }",
        "bind -N 'Switch to next client' ) { switch-client -n }",
        "bind -N 'Rename current window' , { command-prompt -I'#W' { rename-window -- '%%' } }",
        "bind -N 'Delete the most recent paste buffer' - { delete-buffer }",
        "bind -N 'Move the current window' . { command-prompt { move-window -t '%%' } }",
        "bind -N 'Describe key binding' '/' { command-prompt -kpkey  { list-keys -1N '%%' } }",
        "bind -N 'Select window 0' 0 { select-window -t:=0 }",
        "bind -N 'Select window 1' 1 { select-window -t:=1 }",
        "bind -N 'Select window 2' 2 { select-window -t:=2 }",
        "bind -N 'Select window 3' 3 { select-window -t:=3 }",
        "bind -N 'Select window 4' 4 { select-window -t:=4 }",
        "bind -N 'Select window 5' 5 { select-window -t:=5 }",
        "bind -N 'Select window 6' 6 { select-window -t:=6 }",
        "bind -N 'Select window 7' 7 { select-window -t:=7 }",
        "bind -N 'Select window 8' 8 { select-window -t:=8 }",
        "bind -N 'Select window 9' 9 { select-window -t:=9 }",
        "bind -N 'Prompt for a command' : { command-prompt }",
        "bind -N 'Move to the previously active pane' \\; { last-pane }",
        "bind -N 'Choose a paste buffer from a list' = { choose-buffer -Z }",
        "bind -N 'List key bindings' ? { list-keys -N }",
        "bind -N 'Choose and detach a client from a list' D { choose-client -Z }",
        "bind -N 'Spread panes out evenly' E { select-layout -E }",
        "bind -N 'Switch to the last client' L { switch-client -l }",
        "bind -N 'Clear the marked pane' M { select-pane -M }",
        "bind -N 'Change the pane title' T { command-prompt -I'#T' { select-pane -T '%%' } }",
        "bind -N 'Enter copy mode' [ { copy-mode }",
        "bind -N 'Paste the most recent paste buffer' ] { paste-buffer -p }",
        "bind -N 'Create a new window' c { new-window }",
        "bind -N 'Detach the current client' d { detach-client }",
        "bind -N 'Search for a pane' f { command-prompt { find-window -Z -- '%%' } }",
        "bind -N 'Display window information' i { display-message }",
        "bind -N 'Select the previously current window' l { last-window }",
        "bind -N 'Toggle the marked pane' m { select-pane -m }",
        "bind -N 'Select the next window' n { next-window }",
        "bind -N 'Select the next pane' o { select-pane -t:.+ }",
        "bind -N 'Customize options' C { customize-mode -Z }",
        "bind -N 'Select the previous window' p { previous-window }",
        "bind -N 'Display pane numbers' q { display-panes }",
        "bind -N 'Redraw the current client' r { refresh-client }",
        "bind -N 'Choose a session from a list' s { choose-tree -Zs }",
        "bind -N 'Show a clock' t { clock-mode }",
        "bind -N 'Switch to a window' Tab { new-pane -E -x75% -y30% -X0 -Y0; move-pane -P bottom-centre; switch-mode -wk }",
        "bind -N 'Switch to a session' BTab { new-pane -E -x75% -y30% -X0 -Y0; move-pane -P bottom-centre; switch-mode -sk }",
        "bind -N 'Choose a window from a list' w { choose-tree -Zw }",
        "bind -N 'Kill the active pane' x { confirm-before -p\"kill-pane #P? (y/n)\" kill-pane }",
        "bind -N 'Zoom the active pane' z { resize-pane -Z }",
        "bind -N 'Swap the active pane with the pane above' '{' { swap-pane -U }",
        "bind -N 'Swap the active pane with the pane below' '}' { swap-pane -D }",
        "bind -N 'Show messages' '~' { show-messages }",
        "bind -N 'Enter copy mode and scroll up' PPage { copy-mode -u }",
        "bind -N 'Select the pane above the active pane' -r Up { select-pane -U }",
        "bind -N 'Select the pane below the active pane' -r Down { select-pane -D }",
        "bind -N 'Select the pane to the left of the active pane' -r Left { select-pane -L }",
        "bind -N 'Select the pane to the right of the active pane' -r Right { select-pane -R }",
        "bind -N 'Set the even-horizontal layout' M-1 { select-layout even-horizontal }",
        "bind -N 'Set the even-vertical layout' M-2 { select-layout even-vertical }",
        "bind -N 'Set the main-horizontal layout' M-3 { select-layout main-horizontal }",
        "bind -N 'Set the main-vertical layout' M-4 { select-layout main-vertical }",
        "bind -N 'Select the tiled layout' M-5 { select-layout tiled }",
        "bind -N 'Set the main-horizontal-mirrored layout' M-6 { select-layout main-horizontal-mirrored }",
        "bind -N 'Set the main-vertical-mirrored layout' M-7 { select-layout main-vertical-mirrored }",
        "bind -N 'Select the next window with an alert' M-n { next-window -a }",
        "bind -N 'Rotate through the panes in reverse' M-o { rotate-window -D }",
        "bind -N 'Select the previous window with an alert' M-p { previous-window -a }",
        "bind -N 'Move the visible part of the window up' -r S-Up { refresh-client -U 10 }",
        "bind -N 'Move the visible part of the window down' -r S-Down { refresh-client -D 10 }",
        "bind -N 'Move the visible part of the window left' -r S-Left { refresh-client -L 10 }",
        "bind -N 'Move the visible part of the window right' -r S-Right { refresh-client -R 10 }",
        "bind -N 'Reset so the visible part of the window follows the cursor' -r DC { refresh-client -c }",
        "bind -N 'Resize the pane up by 5' -r M-Up if -F '#{?floating_pane_flag}' { resizep -D-5 } { resize-pane -U 5 }",
        "bind -N 'Resize the pane down by 5' -r M-Down { resize-pane -D 5 }",
        "bind -N 'Resize the pane left by 5' -r M-Left if -F '#{?floating_pane_flag}' { resizep -R-5 } { resize-pane -L 5 }",
        "bind -N 'Resize the pane right by 5' -r M-Right resize-pane -R 5",
        "bind -N 'Resize the pane up' -r C-Up if -F '#{?floating_pane_flag}' { resizep -D-1 } { resize-pane -U }",
        "bind -N 'Resize the pane down' -r C-Down { resize-pane -D }",
        "bind -N 'Resize the pane left' -r C-Left if -F '#{?floating_pane_flag}' { resizep -R-1 } { resize-pane -L }",
        "bind -N 'Resize the pane right' -r C-Right { resize-pane -R }",
        /* Floating pane movement. */
        "bind -N 'Move a floating pane' g { switch-client -Tmove }",
        "bind -Tmove -N 'Move pane to top-left corner' 1 { move-pane -P top-left }",
        "bind -Tmove -N 'Move pane to top-right corner' 2 { move-pane -P top-right }",
        "bind -Tmove -N 'Move pane to bottom-left corner' 3 { move-pane -P bottom-left }",
        "bind -Tmove -N 'Move pane to bottom-right corner' 4 { move-pane -P bottom-right }",
        "bind -Tmove -N 'Move pane to top-left corner and resize' M-1 { resize-pane -x50% -y50%; move-pane -P top-left }",
        "bind -Tmove -N 'Move pane to top-right corner and resize' M-2 { resize-pane -x50% -y50%; move-pane -P top-right }",
        "bind -Tmove -N 'Move pane to bottom-left corner and resize' M-3 { resize-pane -x50% -y50%; move-pane -P bottom-left }",
        "bind -Tmove -N 'Move pane to bottom-right corner and resize' M-4 { resize-pane -x50% -y50%; move-pane -P bottom-right }",
        "bind -Tmove -N 'Move pane to top' 'Up' { move-pane -P top-centre }",
        "bind -Tmove -N 'Move pane to bottom' 'Down' { move-pane -P bottom-centre  }",
        "bind -Tmove -N 'Move pane to left' 'Left' { move-pane -P centre-left }",
        "bind -Tmove -N 'Move pane to right' 'Right' { move-pane -P centre-right }",
        "bind -Tmove -N 'Move pane to top and resize' 'M-Up' { resizep -x100% -y50%; move-pane -P top-centre }",
        "bind -Tmove -N 'Move pane to bottom and resize' 'M-Down' { resizep -x100% -y50%; move-pane -P bottom-centre  }",
        "bind -Tmove -N 'Move pane to left and resize' 'M-Left' { resizep -x50% -y100%; move-pane -P centre-left }",
        "bind -Tmove -N 'Move pane to right and resize' 'M-Right' { resizep -x50% -y100%; move-pane -P centre-right }",
        "bind -Tmove -N 'Move pane to fill the window' 0 { resize-pane -x100% -y100%; move-pane -P top-left }",
        concat!( "bind -Tmove -N 'Display move menu' , { if -F '#{pane_floating_flag}' { display-menu -xP -yP -T '#[align=centre]Move' ", DEFAULT_MOVE_MENU!(), " } }"),
        concat!( "bind -Tmove -N 'Display move and resize menu' . { if -F '#{pane_floating_flag}' { display-menu -xP -yP -T '#[align=centre]Move & Resize' ", DEFAULT_MOVE_RESIZE_MENU!(), " } }"),
        /* Menu keys */
        concat!( "bind -N 'Display window menu' < { display-menu -xW -yW -T '#[align=centre]#{window_index}:#{window_name}' ", DEFAULT_WINDOW_MENU!(), " }"),
        concat!( "bind -N 'Display pane menu' > { display-menu -xP -yP -T '#[align=centre]#{pane_index} ", "(#{pane_id})' ", DEFAULT_PANE_MENU!(), " }"),
        // Mouse button 1 down on pane.
        "bind -n MouseDown1Pane { select-pane -t=; send -M }",
        /* Mouse button 1 drag on pane. */
        "bind -n MouseDrag1Pane { if -F '#{||:#{pane_in_mode},#{mouse_any_flag}}' { send -M } { copy-mode -M } }",
        "bind -n C-MouseDrag1Pane { new-pane -M }",
        "bind -n C-MouseDrag1Empty { new-pane -M }",
        "bind -n M-MouseDrag1Pane { move-pane -M }",
        /* Mouse wheel up on pane. */
        "bind -n WheelUpPane { if -F '#{||:#{alternate_on},#{pane_in_mode},#{mouse_any_flag}}' { send -M } { copy-mode -e } }",
        /* Mouse button 2 down on pane. */
        "bind -n MouseDown2Pane { select-pane -t=; if -F '#{||:#{pane_in_mode},#{mouse_any_flag}}' { send -M } { paste -p } }",
        /* Mouse button 1 double click on pane. */
        "bind -n DoubleClick1Pane { select-pane -t=; if -F '#{||:#{pane_in_mode},#{mouse_any_flag}}' { send -M } { copy-mode -H; send -X select-word; run -d0.3; send -X copy-pipe-and-cancel } }",
        /* Mouse button 1 triple click on pane. */
        "bind -n TripleClick1Pane { select-pane -t=; if -F '#{||:#{pane_in_mode},#{mouse_any_flag}}' { send -M } { copy-mode -H; send -X select-line; run -d0.3; send -X copy-pipe-and-cancel } }",
        /* Mouse button 1 on border. */
        "bind -n MouseDown1Border { select-pane -t= }",
        /* Mouse button 1 drag on border. */
        "bind -n MouseDrag1Border { resize-pane -M }",
        "bind -n M-MouseDrag1Border { move-pane -M }",
        /* Mouse button 1 down on status line. */
        "bind -n MouseDown1Status { switch-client -t= }",
        "bind -n C-MouseDown1Status { swap-window -t@ }",
        /* Mouse button 1 down on default pane-border-format */
        "bind -n MouseDown1Control9 { display-menu -t= -xM -yM -O -T 'Kill pane #{pane_index}?' 'Yes' 'y' { kill-pane -t= } 'No' 'n' {}}",
        "bind -n MouseDown1Control8 { resize-pane -Z }",
        "bind -n MouseDown1Control7 { if -Ft= '#{pane_floating_flag}' { join-pane } { break-pane -W } }",
        /* Mouse wheel down on status line. */
        "bind -n WheelDownStatus { next-window }",
        /* Mouse wheel up on status line. */
        "bind -n WheelUpStatus { previous-window }",
        /* Mouse button 3 down on status left. */
        concat!("bind -n MouseDown3StatusLeft { run -C \"display-menu -t= -xM -yW -T '#[align=centre]#{session_name}' ", DEFAULT_SESSION_MENU!(), "\" }"),
        concat!("bind -n M-MouseDown3StatusLeft { run -C \"display-menu -t= -xM -yW -T '#[align=centre]#{session_name}' ", DEFAULT_SESSION_MENU!(), "\" }"),
        /* Mouse button 3 down on status line. */
        concat!( "bind -n MouseDown3Status { display-menu -t= -xW -yW -T '#[align=centre]#{window_index}:#{window_name}' ", DEFAULT_WINDOW_MENU!(), "}"),
        concat!( "bind -n M-MouseDown3Status { display-menu -t= -xW -yW -T '#[align=centre]#{window_index}:#{window_name}' ", DEFAULT_WINDOW_MENU!(), "}"),
        /* Mouse button 3 down on pane. */
        concat!( "bind -n MouseDown3Pane { if -Ft= '#{||:#{mouse_any_flag},#{&&:#{pane_in_mode},#{?#{m/r:(copy|view)-mode,#{pane_mode}},0,1}}}' { select-pane -t=; send -M } { display-menu -t= -xM -yM -T '#[align=centre]#{pane_index} (#{pane_id})' ", DEFAULT_PANE_MENU!(), " } }"),
        concat!( "bind -n M-MouseDown3Pane { display-menu -t= -xM -yM -T '#[align=centre]#{pane_index} (#{pane_id})' ", DEFAULT_PANE_MENU!(), " }"),
        concat!( "bind -n MouseDown3Empty { display-menu -t= -xM -yM -T '#[align=centre]#{window_index}:#{window_name}' ", DEFAULT_EMPTY_MENU!(), " }"),
        concat!( "bind -n M-MouseDown3Empty { display-menu -t= -xM -yM -T '#[align=centre]#{window_index}:#{window_name}' ", DEFAULT_EMPTY_MENU!(), " }"),
        /* Mouse on scrollbar. */
        "bind -n MouseDown1ScrollbarUp { if -Ft= '#{pane_in_mode}' { send -X page-up } {copy-mode -u } }",
        "bind -n MouseDown1ScrollbarDown { if -Ft= '#{pane_in_mode}' { send -X page-down } {copy-mode -d } }",
        "bind -n MouseDrag1ScrollbarSlider { if -Ft= '#{pane_in_mode}' { send -X scroll-to-mouse } { copy-mode -S } }",

        /* Copy mode (emacs) keys. */
        "bind -Tcopy-mode C-Space { send -X begin-selection }",
        "bind -Tcopy-mode C-a { send -X start-of-line }",
        "bind -Tcopy-mode C-c { send -X cancel }",
        "bind -Tcopy-mode C-e { send -X end-of-line }",
        "bind -Tcopy-mode C-f { send -X cursor-right }",
        "bind -Tcopy-mode C-b { send -X cursor-left }",
        "bind -Tcopy-mode C-g { send -X clear-selection }",
        "bind -Tcopy-mode C-k { send -X copy-pipe-end-of-line-and-cancel }",
        "bind -Tcopy-mode C-l { send -X recentre-top-bottom }",
        "bind -Tcopy-mode M-l { send -X cursor-centre-horizontal }",
        "bind -Tcopy-mode C-n { send -X cursor-down }",
        "bind -Tcopy-mode C-p { send -X cursor-up }",
        "bind -Tcopy-mode C-r { command-prompt -P -T search -ip'(search up)' -I'#{pane_search_string}' { send -X search-backward-incremental -- '%%' } }",
        "bind -Tcopy-mode C-s { command-prompt -P -T search -ip'(search down)' -I'#{pane_search_string}' { send -X search-forward-incremental -- '%%' } }",
        "bind -Tcopy-mode C-v { send -X page-down }",
        "bind -Tcopy-mode C-w { send -X copy-pipe-and-cancel }",
        "bind -Tcopy-mode Escape { send -X cancel }",
        "bind -Tcopy-mode C-[ { send -X cancel }",
        "bind -Tcopy-mode Space { send -X page-down }",
        "bind -Tcopy-mode , { send -X jump-reverse }",
        "bind -Tcopy-mode \\; { send -X jump-again }",
        "bind -Tcopy-mode F { command-prompt -P -1p'(jump backward)' { send -X jump-backward -- '%%' } }",
        "bind -Tcopy-mode L { send -X line-numbers-toggle }",
        "bind -Tcopy-mode N { send -X search-reverse }",
        "bind -Tcopy-mode P { send -X toggle-position }",
        "bind -Tcopy-mode R { send -X rectangle-toggle }",
        "bind -Tcopy-mode T { command-prompt -P -1p'(jump to backward)' { send -X jump-to-backward -- '%%' } }",
        "bind -Tcopy-mode X { send -X set-mark }",
        "bind -Tcopy-mode f { command-prompt -P -1p'(jump forward)' { send -X jump-forward -- '%%' } }",
        "bind -Tcopy-mode g { command-prompt -P -p'(goto line)' { send -X goto-line -- '%%' } }",
        "bind -Tcopy-mode n { send -X search-again }",
        "bind -Tcopy-mode q { send -X cancel }",
        "bind -Tcopy-mode r { send -X refresh-now }",
        "bind -Tcopy-mode t { command-prompt -P -1p'(jump to forward)' { send -X jump-to-forward -- '%%' } }",
        "bind -Tcopy-mode Home { send -X start-of-line }",
        "bind -Tcopy-mode End { send -X end-of-line }",
        "bind -Tcopy-mode MouseDown1Pane select-pane",
        "bind -Tcopy-mode MouseDrag1Pane { select-pane; send -X begin-selection }",
        "bind -Tcopy-mode MouseDragEnd1Pane { send -X copy-pipe-and-cancel }",
        "bind -Tcopy-mode WheelUpPane { select-pane; send -N5 -X scroll-up }",
        "bind -Tcopy-mode WheelDownPane { select-pane; send -N5 -X scroll-down }",
        "bind -Tcopy-mode DoubleClick1Pane { select-pane; send -X select-word; run -d0.3; send -X copy-pipe-and-cancel }",
        "bind -Tcopy-mode TripleClick1Pane { select-pane; send -X select-line; run -d0.3; send -X copy-pipe-and-cancel }",
        "bind -Tcopy-mode NPage { send -X page-down }",
        "bind -Tcopy-mode PPage { send -X page-up }",
        "bind -Tcopy-mode Up { send -X cursor-up }",
        "bind -Tcopy-mode Down { send -X cursor-down }",
        "bind -Tcopy-mode Left { send -X cursor-left }",
        "bind -Tcopy-mode Right { send -X cursor-right }",
        "bind -Tcopy-mode M-1 { command-prompt -P -Np'(repeat)' -I1 { send -N '%%' } }",
        "bind -Tcopy-mode M-2 { command-prompt -P -Np'(repeat)' -I2 { send -N '%%' } }",
        "bind -Tcopy-mode M-3 { command-prompt -P -Np'(repeat)' -I3 { send -N '%%' } }",
        "bind -Tcopy-mode M-4 { command-prompt -P -Np'(repeat)' -I4 { send -N '%%' } }",
        "bind -Tcopy-mode M-5 { command-prompt -P -Np'(repeat)' -I5 { send -N '%%' } }",
        "bind -Tcopy-mode M-6 { command-prompt -P -Np'(repeat)' -I6 { send -N '%%' } }",
        "bind -Tcopy-mode M-7 { command-prompt -P -Np'(repeat)' -I7 { send -N '%%' } }",
        "bind -Tcopy-mode M-8 { command-prompt -P -Np'(repeat)' -I8 { send -N '%%' } }",
        "bind -Tcopy-mode M-9 { command-prompt -P -Np'(repeat)' -I9 { send -N '%%' } }",
        "bind -Tcopy-mode M-< { send -X history-top }",
        "bind -Tcopy-mode M-> { send -X history-bottom }",
        "bind -Tcopy-mode M-R { send -X top-line }",
        "bind -Tcopy-mode M-b { send -X previous-word }",
        "bind -Tcopy-mode C-M-b { send -X previous-matching-bracket }",
        "bind -Tcopy-mode M-f { send -X next-word-end }",
        "bind -Tcopy-mode C-M-f { send -X next-matching-bracket }",
        "bind -Tcopy-mode M-m { send -X back-to-indentation }",
        "bind -Tcopy-mode M-r { send -X middle-line }",
        "bind -Tcopy-mode M-v { send -X page-up }",
        "bind -Tcopy-mode M-w { send -X copy-pipe-and-cancel }",
        "bind -Tcopy-mode M-x { send -X jump-to-mark }",
        "bind -Tcopy-mode 'M-{' { send -X previous-paragraph }",
        "bind -Tcopy-mode 'M-}' { send -X next-paragraph }",
        "bind -Tcopy-mode M-Up { send -X halfpage-up }",
        "bind -Tcopy-mode M-Down { send -X halfpage-down }",
        "bind -Tcopy-mode C-Up { send -X scroll-up }",
        "bind -Tcopy-mode C-Down { send -X scroll-down }",
        "bind -Tcopy-mode M-C-Up { send -X previous-prompt }",
        "bind -Tcopy-mode M-C-Down { send -X next-prompt }",
        /* Copy mode (vi) keys. */
        "bind -Tcopy-mode-vi '#' { send -FX search-backward -- '#{copy_cursor_word}' }",
        "bind -Tcopy-mode-vi * { send -FX search-forward -- '#{copy_cursor_word}' }",
        "bind -Tcopy-mode-vi C-c { send -X cancel }",
        "bind -Tcopy-mode-vi C-d { send -X halfpage-down }",
        "bind -Tcopy-mode-vi C-e { send -X scroll-down }",
        "bind -Tcopy-mode-vi C-b { send -X page-up }",
        "bind -Tcopy-mode-vi C-f { send -X page-down }",
        "bind -Tcopy-mode-vi C-h { send -X cursor-left }",
        "bind -Tcopy-mode-vi C-j { send -X copy-pipe-and-cancel }",
        "bind -Tcopy-mode-vi Enter { send -X copy-pipe-and-cancel }",
        "bind -Tcopy-mode-vi C-u { send -X halfpage-up }",
        "bind -Tcopy-mode-vi C-v { send -X rectangle-toggle }",
        "bind -Tcopy-mode-vi C-y { send -X scroll-up }",
        "bind -Tcopy-mode-vi Escape { send -X clear-selection }",
        "bind -Tcopy-mode-vi C-[ { send -X clear-selection }",
        "bind -Tcopy-mode-vi Space { send -X begin-selection }",
        "bind -Tcopy-mode-vi '$' { send -X end-of-line }",
        "bind -Tcopy-mode-vi , { send -X jump-reverse }",
        "bind -Tcopy-mode-vi / { command-prompt -P -T search -p'(search down)' { send -X search-forward -- '%%' } }",
        "bind -Tcopy-mode-vi 0 { send -X start-of-line }",
        "bind -Tcopy-mode-vi 1 { command-prompt -P -Np'(repeat)' -I1 { send -N '%%' } }",
        "bind -Tcopy-mode-vi 2 { command-prompt -P -Np'(repeat)' -I2 { send -N '%%' } }",
        "bind -Tcopy-mode-vi 3 { command-prompt -P -Np'(repeat)' -I3 { send -N '%%' } }",
        "bind -Tcopy-mode-vi 4 { command-prompt -P -Np'(repeat)' -I4 { send -N '%%' } }",
        "bind -Tcopy-mode-vi 5 { command-prompt -P -Np'(repeat)' -I5 { send -N '%%' } }",
        "bind -Tcopy-mode-vi 6 { command-prompt -P -Np'(repeat)' -I6 { send -N '%%' } }",
        "bind -Tcopy-mode-vi 7 { command-prompt -P -Np'(repeat)' -I7 { send -N '%%' } }",
        "bind -Tcopy-mode-vi 8 { command-prompt -P -Np'(repeat)' -I8 { send -N '%%' } }",
        "bind -Tcopy-mode-vi 9 { command-prompt -P -Np'(repeat)' -I9 { send -N '%%' } }",
        "bind -Tcopy-mode-vi : { command-prompt -P -p'(goto line)' { send -X goto-line -- '%%' } }",
        "bind -Tcopy-mode-vi \\; { send -X jump-again }",
        "bind -Tcopy-mode-vi ? { command-prompt -P -T search -p'(search up)' { send -X search-backward -- '%%' } }",
        "bind -Tcopy-mode-vi A { send -X append-selection-and-cancel }",
        "bind -Tcopy-mode-vi B { send -X previous-space }",
        "bind -Tcopy-mode-vi D { send -X copy-pipe-end-of-line-and-cancel }",
        "bind -Tcopy-mode-vi E { send -X next-space-end }",
        "bind -Tcopy-mode-vi F { command-prompt -P -1p'(jump backward)' { send -X jump-backward -- '%%' } }",
        "bind -Tcopy-mode-vi G { send -X history-bottom }",
        "bind -Tcopy-mode-vi H { send -X top-line }",
        "bind -Tcopy-mode-vi J { send -X scroll-down }",
        "bind -Tcopy-mode-vi K { send -X scroll-up }",
        "bind -Tcopy-mode-vi L { send -X bottom-line }",
        "bind -Tcopy-mode-vi M { send -X middle-line }",
        "bind -Tcopy-mode-vi N { send -X search-reverse }",
        "bind -Tcopy-mode-vi P { send -X toggle-position }",
        "bind -Tcopy-mode-vi T { command-prompt -P -1p'(jump to backward)' { send -X jump-to-backward -- '%%' } }",
        "bind -Tcopy-mode-vi V { send -X select-line }",
        "bind -Tcopy-mode-vi W { send -X next-space }",
        "bind -Tcopy-mode-vi X { send -X set-mark }",
        "bind -Tcopy-mode-vi ^ { send -X back-to-indentation }",
        "bind -Tcopy-mode-vi b { send -X previous-word }",
        "bind -Tcopy-mode-vi e { send -X next-word-end }",
        "bind -Tcopy-mode-vi f { command-prompt -P -1p'(jump forward)' { send -X jump-forward -- '%%' } }",
        "bind -Tcopy-mode-vi g { send -X history-top }",
        "bind -Tcopy-mode-vi h { send -X cursor-left }",
        "bind -Tcopy-mode-vi j { send -X cursor-down }",
        "bind -Tcopy-mode-vi k { send -X cursor-up }",
        "bind -Tcopy-mode-vi z { send -X scroll-middle }",
        "bind -Tcopy-mode-vi l { send -X cursor-right }",
        "bind -Tcopy-mode-vi n { send -X search-again }",
        "bind -Tcopy-mode-vi o { send -X other-end }",
        "bind -Tcopy-mode-vi q { send -X cancel }",
        "bind -Tcopy-mode-vi r { send -X refresh-now }",
        "bind -Tcopy-mode-vi t { command-prompt -P -1p'(jump to forward)' { send -X jump-to-forward -- '%%' } }",
        "bind -Tcopy-mode-vi v { send -X rectangle-toggle }",
        "bind -Tcopy-mode-vi w { send -X next-word }",
        "bind -Tcopy-mode-vi '{' { send -X previous-paragraph }",
        "bind -Tcopy-mode-vi '}' { send -X next-paragraph }",
        "bind -Tcopy-mode-vi % { send -X next-matching-bracket }",
        "bind -Tcopy-mode-vi Home { send -X start-of-line }",
        "bind -Tcopy-mode-vi End { send -X end-of-line }",
        "bind -Tcopy-mode-vi MouseDown1Pane { select-pane }",
        "bind -Tcopy-mode-vi MouseDrag1Pane { select-pane; send -X begin-selection }",
        "bind -Tcopy-mode-vi MouseDragEnd1Pane { send -X copy-pipe-and-cancel }",
        "bind -Tcopy-mode-vi WheelUpPane { select-pane; send -N5 -X scroll-up }",
        "bind -Tcopy-mode-vi WheelDownPane { select-pane; send -N5 -X scroll-down }",
        "bind -Tcopy-mode-vi DoubleClick1Pane { select-pane; send -X select-word; run -d0.3; send -X copy-pipe-and-cancel }",
        "bind -Tcopy-mode-vi TripleClick1Pane { select-pane; send -X select-line; run -d0.3; send -X copy-pipe-and-cancel }",
        "bind -Tcopy-mode-vi BSpace { send -X cursor-left }",
        "bind -Tcopy-mode-vi NPage { send -X page-down }",
        "bind -Tcopy-mode-vi PPage { send -X page-up }",
        "bind -Tcopy-mode-vi Up { send -X cursor-up }",
        "bind -Tcopy-mode-vi Down { send -X cursor-down }",
        "bind -Tcopy-mode-vi Left { send -X cursor-left }",
        "bind -Tcopy-mode-vi Right { send -X cursor-right }",
        "bind -Tcopy-mode-vi M-x { send -X jump-to-mark }",
        "bind -Tcopy-mode-vi C-Up { send -X scroll-up }",
        "bind -Tcopy-mode-vi C-Down { send -X scroll-down }",
    ];

    unsafe {
        for default in DEFAULTS {
            match cmd_parse_from_string(default, None) {
                Err(error) => {
                    log_debug!("{}", _s(error));
                    fatalx_!("bad default key: {}", default);
                }
                Ok(cmdlist) => {
                    cmdq_append(null_mut(), cmdq_get_command(cmdlist, null_mut()));
                    cmd_list_free(cmdlist);
                }
            }
        }
        cmdq_append(
            null_mut(),
            cmdq_get_callback!(key_bindings_init_done, null_mut()).as_ptr(),
        );
    }
}

pub unsafe fn key_bindings_read_only(item: *mut cmdq_item, _data: *mut c_void) -> cmd_retval {
    unsafe {
        cmdq_error!(item, "client is read-only");
    }
    cmd_retval::CMD_RETURN_ERROR
}

pub unsafe fn key_bindings_dispatch(
    bd: *mut key_binding,
    item: *mut cmdq_item,
    c: *mut client,
    event: *mut key_event,
    fs: *mut cmd_find_state,
) -> *mut cmdq_item {
    unsafe {
        let mut flags = cmdq_state_flags::empty();

        let readonly = if c.is_null() || !(*c).flags.intersects(client_flag::READONLY) {
            true
        } else {
            cmd_list_all_have((*bd).cmdlist, cmd_flag::CMD_READONLY)
        };

        let mut new_item;
        if !readonly {
            new_item = cmdq_get_callback!(key_bindings_read_only, null_mut()).as_ptr();
        } else {
            if (*bd).flags & KEY_BINDING_REPEAT != 0 {
                flags |= cmdq_state_flags::CMDQ_STATE_REPEAT;
            }
            let new_state = cmdq_new_state(fs, event, flags);
            new_item = cmdq_get_command((*bd).cmdlist, new_state);
            cmdq_free_state(new_state);
        }
        if !item.is_null() {
            new_item = cmdq_insert_after(item, new_item);
        } else {
            new_item = cmdq_append(c, new_item);
        }
        new_item
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn names() -> Vec<Vec<u8>> {
        let mut out = Vec::new();
        // SAFETY: the tables in the index are live.
        unsafe {
            let mut table = key_bindings_first_table();
            while !table.is_null() {
                out.push((*table).name.as_bytes().to_vec());
                table = key_bindings_next_table(table);
            }
        }
        out
    }

    fn refs(id: KeyTableId) -> Option<u32> {
        with_state(|st| st.key_tables.references(id))
    }

    /// A binding with an empty command list, in the table `name`.
    fn bind(name: &CStr, key: key_code) {
        let cmdlist: *mut cmd_list = cmd_list_new();
        // SAFETY: the name is a C string, and the list is a new one that the binding owns.
        unsafe { key_bindings_add(name.as_ptr().cast(), key, null(), false, cmdlist) };
    }

    #[test]
    fn tables_come_in_the_byte_order_of_their_names() {
        for name in [&b"b"[..], b"a", b"ab", b"B", b"copy-mode", b"", b"root"] {
            key_tables_get(name, true);
        }
        assert_eq!(
            names(),
            [&b""[..], b"B", b"a", b"ab", b"b", b"copy-mode", b"root"]
        );
        // A name that is found is the same table, and a name stops at its first NUL.
        let a = key_tables_find(b"a");
        assert!(a.is_some());
        assert_eq!(key_tables_get(b"a\0b", true), a);
        assert_eq!(key_tables_find(b"nope"), None);
        assert_eq!(key_tables_get(b"nope", false), None);
        assert_eq!(names().len(), 7);
        // The walk by ID has the same order.
        let mut ids = Vec::new();
        let mut id = key_tables_first();
        while let Some(i) = id {
            ids.push(key_table_ptr(i));
            id = key_tables_next(i);
        }
        let mut ptrs = Vec::new();
        let mut table = key_bindings_first_table();
        while !table.is_null() {
            ptrs.push(table);
            // SAFETY: the table is live.
            table = unsafe { key_bindings_next_table(table) };
        }
        assert_eq!(ids, ptrs);
        assert_eq!(ids.len(), 7);
    }

    #[test]
    fn a_new_table_has_the_reference_of_the_index() {
        let id = key_tables_get(b"x", true).unwrap();
        assert_eq!(refs(id), Some(1));
        let ptr = key_table_ptr(id);
        // SAFETY: the table is live.
        assert_eq!(unsafe { key_table_id_of(ptr) }, id);
        // SAFETY: the table is live, and its name is a C string.
        assert_eq!(
            unsafe { CStr::from_ptr((*ptr).name_ptr().cast()) }.to_bytes(),
            b"x"
        );
    }

    #[test]
    fn the_last_reference_frees_the_table() {
        let id = key_tables_get(b"x", true).unwrap();
        let ptr = key_table_ptr(id);
        // SAFETY: the table is live and the reference is the one of the caller.
        unsafe {
            key_bindings_ref_table(ptr);
            assert_eq!(refs(id), Some(2));
            key_bindings_unref_table(ptr);
            assert_eq!(refs(id), Some(1));
            key_bindings_unref_table(ptr);
        }
        assert_eq!(refs(id), None);
        assert!(key_table_ptr(id).is_null());
    }

    #[test]
    fn a_table_that_is_removed_stays_while_a_reference_is_held() {
        let id = key_tables_get(b"x", true).unwrap();
        let ptr = key_table_ptr(id);
        // SAFETY: the table is live; the extra reference is the one of a client.
        unsafe { key_bindings_ref_table(ptr) };
        // SAFETY: a NUL-terminated string.
        unsafe { key_bindings_remove_table(c"x".as_ptr().cast()) };
        assert_eq!(key_tables_find(b"x"), None, "out of the index");
        assert_eq!(refs(id), Some(1), "the index gave up its reference");
        assert_eq!(key_table_ptr(id), ptr, "the table is still there");
        // A table with the same name is a new table.
        let new = key_tables_get(b"x", true).unwrap();
        assert_ne!(new, id);
        assert_ne!(key_table_ptr(new), ptr);
        // SAFETY: the reference of the client.
        unsafe { key_bindings_unref_table(ptr) };
        assert_eq!(refs(id), None);
        assert_eq!(key_tables_find(b"x"), Some(new));
    }

    #[test]
    fn the_last_binding_takes_the_table_out_of_the_index_and_the_holder_keeps_it() {
        bind(c"x", 97);
        bind(c"x", 98);
        let id = key_tables_find(b"x").unwrap();
        let ptr = key_table_ptr(id);
        // SAFETY: the table is live; the extra reference is the one of a client.
        unsafe { key_bindings_ref_table(ptr) };
        // SAFETY: a NUL-terminated string.
        unsafe { key_bindings_remove(c"x".as_ptr().cast(), 97) };
        assert_eq!(key_tables_find(b"x"), Some(id), "a binding is left");
        // SAFETY: a NUL-terminated string.
        unsafe { key_bindings_remove(c"x".as_ptr().cast(), 98) };
        assert_eq!(key_tables_find(b"x"), None, "no binding is left");
        assert_eq!(refs(id), Some(1), "the client holds the removed table");
        // SAFETY: the reference of the client.
        unsafe { key_bindings_unref_table(ptr) };
        assert_eq!(refs(id), None);
    }
}
