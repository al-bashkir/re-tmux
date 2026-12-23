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
#![forbid(unsafe_code)]

use std::rc::Rc;

use crate::*;

// `run -C` expands and parses this text, and the menu expands it again: session names are quoted
// for both (q/s and q/e), and the rename prompt gets its name only when it opens.
macro_rules! DEFAULT_SESSION_MENU {
    () => {
        concat!(
            " #{S/t:#{?#{&&:#{<:#{loop_index},6},#{!:#{session_active}}},'Switch To #[underscore]'#{q/s;q/e:session_name} '' {switch-client -t=#{session_id}#} ,}}",
            " ''",
            " 'Renumber' 'N' {move-window -r}",
            " 'Rename' 'r' {command-prompt -I '####S' {rename-session -n -- '%%'}}",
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
            " 'Rename' 'n' {command-prompt -FI \"##W\" {rename-window -nt '#{window_id}' -- '%%'}}",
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
            " '#{?#{==:#{pane_mode},copy-mode},#{?copy_line_numbers,Line Numbers Off,Line Numbers On},}' 'L' {send -X line-numbers-toggle}",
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
            activity_time: timeval {
                tv_sec: 0,
                tv_usec: 0,
            },
            key_bindings: key_bindings::new(),
            default_key_bindings: key_bindings::new(),
        });
        st.key_tables.insert(id, table, 1);
        st.key_table_names.borrow_mut().insert(name.to_vec(), id);
        id
    }))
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
/// has no next table here.
pub fn key_tables_next(id: KeyTableId) -> Option<KeyTableId> {
    let name = with_state(|st| st.key_tables.with(id, |t| t.name.as_bytes().to_vec()))?;
    key_tables_after(&name)
}

/// Take a reference to a table.
pub fn key_tables_ref(id: KeyTableId) {
    with_state(|st| st.key_tables.add_ref(id));
}

/// The name of a table that is live or closed: a client keeps its table after the table left the
/// index, until the client leaves it.
pub fn key_table_name_any(id: KeyTableId) -> Option<Vec<u8>> {
    with_state(|st| st.key_tables.with_any(id, |t| t.name.as_bytes().to_vec()))
}

/// Is the name of this table (live or closed) `name`?
pub fn key_table_is(id: KeyTableId, name: &[u8]) -> bool {
    with_state(|st| st.key_tables.with_any(id, |t| t.name.as_bytes() == name)) == Some(true)
}

/// Set the time of the last activity of a table to now.
pub fn key_table_touch(id: KeyTableId, now: timeval) {
    with_state(|st| st.key_tables.with_mut_any(id, |t| t.activity_time = now));
}

/// The time of the last activity of a table (live or closed).
pub fn key_table_activity_time(id: KeyTableId) -> Option<timeval> {
    with_state(|st| st.key_tables.with_any(id, |t| t.activity_time))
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

/// Remove one reference of a table. The last one frees the table and its bindings (in key order,
/// the bindings and then the defaults). If this is the last reference, no pointer to the table or
/// to its bindings is used again.
pub fn key_tables_unref(id: KeyTableId) {
    if with_state(|st| st.key_tables.remove_ref(id)) != Some(0) {
        return;
    }
    // The table is dropped here, outside the scope of the state.
    let table = with_state(|st| st.key_tables.remove(id));
    drop(table);
}

/// Run `f` on the bindings of a table (the default ones if `default`) and give the pointer of the
/// binding that it finds, or null. A pointer is to the heap memory of the `Box` of the binding, so
/// it stays valid until the binding is removed from the table. A table that is out of the index
/// (closed) finds nothing: `key_bindings_remove` takes out only an empty table, and
/// `key_bindings_remove_table` gives up the last reference of what it takes out, with no lookup
/// between the two.
fn key_bindings_with(
    table: KeyTableId,
    default: bool,
    f: impl FnOnce(&mut key_bindings) -> Option<*mut key_binding>,
) -> *mut key_binding {
    with_state(|st| {
        st.key_tables.with_mut(table, |t| {
            f(if default {
                &mut t.default_key_bindings
            } else {
                &mut t.key_bindings
            })
        })
    })
    .flatten()
    .unwrap_or(null_mut())
}

/// The binding of a key in a table, or null. The pointer stays valid until the binding is
/// removed from the table.
pub fn key_bindings_get(table: KeyTableId, key: key_code) -> *mut key_binding {
    key_bindings_with(table, false, |b| b.get_mut(&key).map(|bd| &raw mut **bd))
}

/// A copy of the binding of a key in a table, or none if there is no such binding. The commands
/// are shared with the binding, not copied.
pub fn key_bindings_get_copy(table: KeyTableId, key: key_code) -> Option<key_binding> {
    with_state(|st| {
        st.key_tables.with(table, |t| {
            t.key_bindings.get(&key).map(|bd| key_binding {
                key: bd.key,
                cmdlist: Rc::clone(&bd.cmdlist),
                note: bd.note.clone(),
                flags: bd.flags,
            })
        })
    })
    .flatten()
}

/// What list-keys shows of a key binding, copied out of the table.
pub struct KeyBindingInfo {
    pub key: key_code,
    pub note: Option<Vec<u8>>,
    pub table: Vec<u8>,
    pub repeat: bool,
    /// The commands as bind-key prints them (escaped, with no groups).
    pub command: Vec<u8>,
}

/// The values of the binding of a key in a table, or none if there is no such binding.
pub fn key_binding_info(table: KeyTableId, key: key_code) -> Option<KeyBindingInfo> {
    // The values are copied out, and the list is printed after the scope of the state.
    let (key, cmdlist, note, table, flags) = with_state(|st| {
        st.key_tables.with(table, |t| {
            t.key_bindings.get(&key).map(|bd| {
                (
                    bd.key,
                    Rc::clone(&bd.cmdlist),
                    bd.note.clone(),
                    t.name.as_bytes().to_vec(),
                    bd.flags,
                )
            })
        })
    })??;
    Some(KeyBindingInfo {
        key,
        note,
        table,
        repeat: flags & KEY_BINDING_REPEAT != 0,
        command: cmdlist.print(CMD_LIST_PRINT_ESCAPED | CMD_LIST_PRINT_ONESEQUENCE),
    })
}

/// What the binding of a key says about its default binding: if there is one, and if the list of
/// commands of the binding is the same list (not an equal one) as the one of the default. It is
/// none if the key has no binding.
pub fn key_binding_default_state(table: KeyTableId, key: key_code) -> Option<(bool, bool)> {
    with_state(|st| {
        st.key_tables.with(table, |t| {
            let bd = t.key_bindings.get(&key)?;
            let dd = t.default_key_bindings.get(&bd.key);
            Some((
                dd.is_some(),
                dd.is_some_and(|dd| Rc::ptr_eq(&bd.cmdlist, &dd.cmdlist)),
            ))
        })
    })
    .flatten()
}

/// Give the binding of a key a new list of commands. The old list is dropped here, outside the
/// scope of the state. The result is false if the key has no binding.
pub fn key_bindings_set_command(table: KeyTableId, key: key_code, cmdlist: Rc<cmd_list>) -> bool {
    let old = with_state(|st| {
        st.key_tables.with_mut(table, |t| {
            t.key_bindings
                .get_mut(&key)
                .map(|bd| std::mem::replace(&mut bd.cmdlist, cmdlist))
        })
    })
    .flatten();
    old.is_some()
}

/// Give the binding of a key a note (none for no note). The result is false if the key has no
/// binding.
pub fn key_bindings_set_note(table: KeyTableId, key: key_code, note: Option<Vec<u8>>) -> bool {
    with_state(|st| {
        st.key_tables.with_mut(table, |t| {
            t.key_bindings.get_mut(&key).map(|bd| bd.note = note)
        })
    })
    .flatten()
    .is_some()
}

/// Flip the repeat flag of the binding of a key. The result is false if the key has no binding.
pub fn key_bindings_toggle_repeat(table: KeyTableId, key: key_code) -> bool {
    with_state(|st| {
        st.key_tables.with_mut(table, |t| {
            t.key_bindings
                .get_mut(&key)
                .map(|bd| bd.flags ^= KEY_BINDING_REPEAT)
        })
    })
    .flatten()
    .is_some()
}

/// What customize-mode shows of a key binding, copied out of the table.
pub struct KeyRow {
    pub key: key_code,
    pub note: Option<Vec<u8>>,
    pub repeat: bool,
    /// The commands as the mode shows them (not escaped, no flags).
    pub command: Vec<u8>,
    /// The commands of the default binding of the key, if it has one.
    pub default_command: Option<Vec<u8>>,
    /// True if the binding has no default, or differs from it in the flags, the note or the commands.
    pub changed: bool,
}

/// The name of a table, or none if the table is gone.
pub fn key_table_name_of(table: KeyTableId) -> Option<Vec<u8>> {
    with_state(|st| st.key_tables.with(table, |t| t.name.as_bytes().to_vec()))
}

/// The bindings of a table in key order (none if the table is gone).
pub fn key_table_rows(table: KeyTableId) -> Vec<KeyRow> {
    key_table_rows_of(table, None)
}

/// The binding of a key in a table, or none.
pub fn key_table_row(table: KeyTableId, key: key_code) -> Option<KeyRow> {
    key_table_rows_of(table, Some(key)).pop()
}

/// The bindings of a table in key order, or only the one of a key.
fn key_table_rows_of(table: KeyTableId, only: Option<key_code>) -> Vec<KeyRow> {
    // The values are copied out, and the lists are printed after the scope of the state.
    let rows = with_state(|st| {
        st.key_tables.with(table, |t| {
            t.key_bindings
                .values()
                .filter(|bd| only.is_none_or(|key| key == bd.key))
                .map(|bd| {
                    let default = t.default_key_bindings.get(&bd.key);
                    (
                        bd.key,
                        bd.note.clone(),
                        bd.flags,
                        Rc::clone(&bd.cmdlist),
                        default.map(|d| (d.flags, d.note.clone(), Rc::clone(&d.cmdlist))),
                    )
                })
                .collect::<Vec<_>>()
        })
    })
    .unwrap_or_default();
    rows.into_iter()
        .map(|(key, note, flags, cmdlist, default)| {
            let command = cmdlist.print(0);
            let (changed, default_command) = match default {
                None => (true, None),
                Some((dflags, dnote, dcmdlist)) => {
                    let default_command = dcmdlist.print(0);
                    let changed = flags != dflags || note != dnote || command != default_command;
                    (changed, Some(default_command))
                }
            };
            KeyRow {
                key,
                note,
                repeat: flags & KEY_BINDING_REPEAT != 0,
                command,
                default_command,
                changed,
            }
        })
        .collect()
}

/// Take the binding of a key out of a table (not freed), or none.
fn key_bindings_take(table: KeyTableId, key: key_code) -> Option<Box<key_binding>> {
    with_state(|st| {
        st.key_tables
            .with_mut(table, |t| t.key_bindings.remove(&key))
    })
    .flatten()
}

/// Put a binding in a table (the default ones if `default`). A binding of the same key that was
/// there is given back, not freed.
fn key_bindings_put(
    table: KeyTableId,
    default: bool,
    bd: Box<key_binding>,
) -> Option<Box<key_binding>> {
    with_state(|st| {
        st.key_tables.with_mut(table, |t| {
            let bindings = if default {
                &mut t.default_key_bindings
            } else {
                &mut t.key_bindings
            };
            bindings.insert(bd.key, bd)
        })
    })
    .flatten()
}

/// True if the table has no binding and no default binding.
fn key_table_is_empty(table: KeyTableId) -> bool {
    with_state(|st| {
        st.key_tables
            .with(table, |t| {
                t.key_bindings.is_empty() && t.default_key_bindings.is_empty()
            })
            .unwrap_or(true)
    })
}

/// Bind a key in a table. The table is made if it does not exist. With no command list, the
/// binding of the key (if there is one) only gets the note and the repeat flag.
pub fn key_bindings_bind(
    name: &[u8],
    key: key_code,
    note: Option<&[u8]>,
    repeat: bool,
    cmdlist: Option<Rc<cmd_list>>,
) {
    // A table that is not there is made, so there is a table.
    let Some(table) = key_tables_get(name, true) else {
        return;
    };
    let key = key & !KEYC_MASK_FLAGS;

    // A note stops at its first NUL, as a C string does.
    let note = note.map(until_nul);
    let Some(cmdlist) = cmdlist else {
        with_state(|st| {
            st.key_tables.with_mut(table, |t| {
                if let Some(bd) = t.key_bindings.get_mut(&key) {
                    if let Some(note) = note {
                        bd.note = Some(note.to_vec());
                    }
                    if repeat {
                        bd.flags |= KEY_BINDING_REPEAT;
                    }
                }
            })
        });
        return;
    };

    let s = cmdlist.print(0);
    let bd = Box::new(key_binding {
        key,
        cmdlist,
        note: note.map(<[u8]>::to_vec),
        flags: if repeat { KEY_BINDING_REPEAT } else { 0 },
    });
    // The binding that was there is dropped here, outside the scope of the state.
    drop(key_bindings_put(table, false, bd));

    log_debug!(
        "{}: {:#x} {} = {}",
        "key_bindings_add",
        key,
        _b(&key_string_lookup_key(key, 1)),
        _b(&s),
    );
}

/// Remove a binding. A table with no binding and no default binding is taken out of the index
/// and its reference is given up (a client that uses it keeps it).
pub fn key_bindings_unbind(name: &[u8], key: key_code) {
    let Some(table) = key_tables_get(name, false) else {
        return;
    };

    let Some(bd) = key_bindings_take(table, key & !KEYC_MASK_FLAGS) else {
        return;
    };

    log_debug!(
        "{}: {:#x} {}",
        "key_bindings_remove",
        bd.key,
        _b(&key_string_lookup_key(bd.key, 1)),
    );

    drop(bd);

    if key_table_is_empty(table) {
        key_tables_unindex(table);
        // The reference is the one of the index.
        key_tables_unref(table);
    }
}

/// Set a binding back to its default, or remove it if it has none.
pub fn key_bindings_restore(name: &[u8], key: key_code) {
    let Some(table) = key_tables_get(name, false) else {
        return;
    };
    let key = key & !KEYC_MASK_FLAGS;

    // The binding takes the list, the note and the flags of its default. The values that it had
    // are given back, so they are dropped outside the scope of the state. Without a default, the
    // result is the key to remove.
    let done = with_state(|st| {
        st.key_tables.with_mut(table, |t| {
            let bd = t.key_bindings.get_mut(&key)?;
            Some(match t.default_key_bindings.get(&bd.key) {
                None => Err(bd.key),
                Some(dd) => {
                    let old = (
                        std::mem::replace(&mut bd.cmdlist, Rc::clone(&dd.cmdlist)),
                        std::mem::replace(&mut bd.note, dd.note.clone()),
                    );
                    bd.flags = dd.flags;
                    Ok(old)
                }
            })
        })
    })
    .flatten();
    match done {
        None => {}
        Some(Err(key)) => key_bindings_unbind(name, key),
        Some(Ok(old)) => drop(old),
    }
}

/// Remove a table and all its bindings: it leaves the index, the clients that use it go to the
/// default table, and the reference of the index is given up.
pub fn key_bindings_unbind_table(name: &[u8]) {
    let Some(table) = key_tables_get(name, false) else {
        return;
    };
    key_tables_unindex(table);
    for c in all_client_ids() {
        if with_client(c, |c| c.keytable) == Some(Some(table)) {
            server_client_set_key_table(c, None);
        }
    }
    // The reference is the one of the index.
    key_tables_unref(table);
}

/// Make the default bindings from the bindings of the start: each table gets a copy of its
/// bindings (they share the command lists) as its defaults.
fn key_bindings_init_done() {
    let mut id = key_tables_first();
    while let Some(table) = id {
        let copies: Vec<Box<key_binding>> = with_state(|st| {
            st.key_tables.with(table, |t| {
                t.key_bindings
                    .values()
                    .map(|bd| {
                        Box::new(key_binding {
                            key: bd.key,
                            cmdlist: Rc::clone(&bd.cmdlist),
                            note: bd.note.clone(),
                            flags: bd.flags,
                        })
                    })
                    .collect()
            })
        })
        .unwrap_or_default();
        for new_bd in copies {
            drop(key_bindings_put(table, true, new_bd));
        }
        id = key_tables_next(table);
    }
}

pub fn key_bindings_init() {
    #[rustfmt::skip]
    static DEFAULTS: [&str; 327] = [
        // Prefix keys.
        "bind -N 'Send the prefix key' C-b { send-prefix }",
        "bind -N 'Rotate through the panes' C-o { rotate-window }",
        "bind -N 'Suspend the current client' C-z { suspend-client }",
        "bind -N 'Select next layout' Space { next-layout }",
        "bind -N 'Break pane to a new window' ! { break-pane }",
        "bind -N 'Split window vertically' '\"' { split-window }",
        "bind -N 'List all paste buffers' '#' { list-buffers }",
        "bind -N 'Rename current session' '$' { command-prompt -I'#S' { rename-session -n -- '%%' } }",
        "bind -N 'Split window horizontally' % { split-window -h }",
        "bind -N 'Kill current window' & { confirm-before -p\"kill-window #W? (y/n)\" kill-window }",
        "bind -N 'Prompt for window index to select' \"'\" { command-prompt -pindex { select-window -t ':%%' } }",
        "bind -N 'New floating pane' * { new-pane }",
        "bind -N 'Toggle pane between floating and tiled' @ { if -F '#{pane_floating_flag}' { join-pane } { break-pane -W } }",
        "bind -N 'Switch client to previous session' ( { switch-client -p }",
        "bind -N 'Switch client to next session' ) { switch-client -n }",
        "bind -N 'Rename current window' , { command-prompt -I'#W' { rename-window -n -- '%%' } }",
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
        "bind -N 'Change the pane title' T { command-prompt -I'#T' { select-pane -nT '%%' } }",
        "bind -N 'Enter copy mode' [ { copy-mode }",
        "bind -N 'Paste the most recent paste buffer' ] { paste-buffer -p }",
        "bind -N 'Show or hide the agents sidebar' a { toggle-agents }",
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
        "bind -n MouseDown1SideStatus { switch-client -t= }",
        "bind -n C-MouseDown1Status { swap-window -t@ }",
        "bind -n C-MouseDown1SideStatus { swap-window -t@ }",
        /* Mouse button 1 drag on side status border. */
        "bind -n MouseDrag1SideStatusBorder { if -F '#{e|>=:#{client_width},3}' { run -C \"set -t '#{session_id}' side-status-width #{?#{==:#{side-status},left},#{e|+:#{?#{e|<:#{mouse_absolute_x},1},1,#{?#{e|>:#{mouse_absolute_x},#{e|-:#{client_width},2}},#{e|-:#{client_width},2},#{mouse_absolute_x}}},1},#{e|-:#{client_width},#{?#{e|<:#{mouse_absolute_x},1},1,#{?#{e|>:#{mouse_absolute_x},#{e|-:#{client_width},2}},#{e|-:#{client_width},2},#{mouse_absolute_x}}}}}\" } }",
        "bind -n DoubleClick1SideStatusBorder { set -u side-status-width }",
        /* Mouse button 1 down on default pane-border-format */
        "bind -n MouseDown1Control9 { display-menu -t= -xM -yM -O -T 'Kill pane #{pane_index}?' 'Yes' 'y' { kill-pane -t= } 'No' 'n' {}}",
        "bind -n MouseDown1Control8 { resize-pane -Z }",
        "bind -n MouseDown1Control7 { if -Ft= '#{pane_floating_flag}' { join-pane } { break-pane -W } }",
        /* Mouse wheel down on status line. */
        "bind -n WheelDownStatus { next-window }",
        "bind -n WheelDownSideStatus { next-window }",
        /* Mouse wheel up on status line. */
        "bind -n WheelUpStatus { previous-window }",
        "bind -n WheelUpSideStatus { previous-window }",
        /* Mouse button 3 down on status left. */
        concat!("bind -n MouseDown3StatusLeft { run -C \"display-menu -t= -xM -yW -T '#[align=centre]'#{q/s;q/e:session_name} ", DEFAULT_SESSION_MENU!(), "\" }"),
        concat!("bind -n MouseDown3SideStatusLeft { run -C \"display-menu -t= -xM -yW -T '#[align=centre]'#{q/s;q/e:session_name} ", DEFAULT_SESSION_MENU!(), "\" }"),
        concat!("bind -n M-MouseDown3StatusLeft { run -C \"display-menu -t= -xM -yW -T '#[align=centre]'#{q/s;q/e:session_name} ", DEFAULT_SESSION_MENU!(), "\" }"),
        concat!("bind -n M-MouseDown3SideStatusLeft { run -C \"display-menu -t= -xM -yW -T '#[align=centre]'#{q/s;q/e:session_name} ", DEFAULT_SESSION_MENU!(), "\" }"),
        /* Mouse button 3 down on status line. */
        concat!( "bind -n MouseDown3Status { display-menu -t= -xW -yW -T '#[align=centre]#{window_index}:#{window_name}' ", DEFAULT_WINDOW_MENU!(), "}"),
        concat!( "bind -n MouseDown3SideStatus { display-menu -t= -xW -yW -T '#[align=centre]#{window_index}:#{window_name}' ", DEFAULT_WINDOW_MENU!(), "}"),
        concat!( "bind -n M-MouseDown3Status { display-menu -t= -xW -yW -T '#[align=centre]#{window_index}:#{window_name}' ", DEFAULT_WINDOW_MENU!(), "}"),
        concat!( "bind -n M-MouseDown3SideStatus { display-menu -t= -xW -yW -T '#[align=centre]#{window_index}:#{window_name}' ", DEFAULT_WINDOW_MENU!(), "}"),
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
        "bind -Tcopy-mode C-o { send -X select-output }",
        "bind -Tcopy-mode C-p { send -X cursor-up }",
        "bind -Tcopy-mode C-r { send -X search-reset; command-prompt -P -T search -ip'(search up)' -I'#{pane_search_string}' { send -X search-backward-incremental -- '%%' } }",
        "bind -Tcopy-mode C-M-r { send -X search-reset; command-prompt -P -T search -ip'(regex search up)' -I'#{pane_search_string}' { send -X search-backward-incremental-regex -- '%%' } }",
        "bind -Tcopy-mode C-s { send -X search-reset; command-prompt -P -T search -ip'(search down)' -I'#{pane_search_string}' { send -X search-forward-incremental -- '%%' } }",
        "bind -Tcopy-mode C-M-s { send -X search-reset; command-prompt -P -T search -ip'(regex search down)' -I'#{pane_search_string}' { send -X search-forward-incremental-regex -- '%%' } }",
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
        "bind -Tcopy-mode e { if -F '#{selection_present}' { send -X open-selection } { send -X open-output } }",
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
        "bind -Tcopy-mode-vi M-e { if -F '#{selection_present}' { send -X open-selection } { send -X open-output } }",
        "bind -Tcopy-mode-vi M-o { send -X select-output }",
        "bind -Tcopy-mode-vi N { send -X search-reverse }",
        "bind -Tcopy-mode-vi P { send -X toggle-position }",
        "bind -Tcopy-mode-vi T { command-prompt -P -1p'(jump to backward)' { send -X jump-to-backward -- '%%' } }",
        "bind -Tcopy-mode-vi V { send -X select-line }",
        "bind -Tcopy-mode-vi W { send -X next-space }",
        "bind -Tcopy-mode-vi X { send -X set-mark }",
        "bind -Tcopy-mode-vi [ { send -X previous-prompt }",
        "bind -Tcopy-mode-vi ] { send -X next-prompt }",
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

    // The commands run in the global queue, with no client and no item.
    for default in DEFAULTS {
        match cmd_parse_bytes(default.as_bytes(), None) {
            Err(error) => {
                log_debug!("{}", _b(&error));
                fatalx_!("bad default key: {}", default);
            }
            Ok(cmdlist) => {
                cmdq_append_id(None, cmdq_new_commands(&cmdlist, None));
            }
        }
    }
    let done = cmdq_new_callback("key_bindings_init_done", |_| {
        key_bindings_init_done();
        cmd_retval::CMD_RETURN_NORMAL
    });
    cmdq_append_id(None, done);
}

/// Queue the commands of a binding after `item` (or at the end of the queue of `c` if there is no
/// item). A client that is read-only gets an error in place of the commands, if the list has a
/// command that a read-only client cannot run. It gives the last item that it queued.
pub fn key_bindings_dispatch(
    bd: &key_binding,
    item: Option<CmdqItemId>,
    c: Option<ClientId>,
    event: Option<&key_event>,
    fs: Option<&cmd_find_state>,
) -> Option<CmdqItemId> {
    let can_write = c
        .and_then(client_flags_and_session)
        .is_none_or(|(flags, _)| !flags.intersects(client_flag::READONLY));
    let allowed = can_write || bd.cmdlist.all_have(cmd_flag::CMD_READONLY);

    let new_item = if allowed {
        let mut flags = cmdq_state_flags::empty();
        if bd.flags & KEY_BINDING_REPEAT != 0 {
            flags |= cmdq_state_flags::CMDQ_STATE_REPEAT;
        }
        let state = Rc::new(cmdq_state::new(fs, event, flags));
        cmdq_new_commands(&bd.cmdlist, Some(&state))
    } else {
        cmdq_new_callback("key_bindings_read_only", |item| {
            cmdq_error_id!(item, "client is read-only");
            cmd_retval::CMD_RETURN_ERROR
        })
    };
    match item {
        Some(item) => cmdq_insert_after_id(item, new_item),
        None => cmdq_append_id(c, new_item),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn names() -> Vec<Vec<u8>> {
        let mut out = Vec::new();
        let mut table = key_tables_first();
        while let Some(id) = table {
            out.extend(key_table_name_of(id));
            table = key_tables_next(id);
        }
        out
    }

    fn refs(id: KeyTableId) -> Option<u32> {
        with_state(|st| st.key_tables.references(id))
    }

    /// A binding with an empty command list, in the table `name`. The list is given back.
    fn bind(name: &CStr, key: key_code) -> Rc<cmd_list> {
        bind_with(name, key, None, false)
    }

    fn bind_with(name: &CStr, key: key_code, note: Option<&[u8]>, repeat: bool) -> Rc<cmd_list> {
        let cmdlist = Rc::new(cmd_list_new());
        key_bindings_bind(
            name.to_bytes(),
            key,
            note,
            repeat,
            Some(Rc::clone(&cmdlist)),
        );
        cmdlist
    }

    fn keys(table: KeyTableId) -> Vec<key_code> {
        with_state(|st| {
            st.key_tables
                .with(table, |t| t.key_bindings.keys().copied().collect())
        })
        .unwrap_or_default()
    }

    /// The number of holders of a list that the test made, not counting the test.
    fn references_of(cmdlist: &Rc<cmd_list>) -> usize {
        Rc::strong_count(cmdlist) - 1
    }

    fn note_of(table: KeyTableId, key: key_code) -> Option<Vec<u8>> {
        with_state(|st| {
            st.key_tables.with(table, |t| {
                t.key_bindings.get(&key).map(|bd| bd.note.clone())
            })
        })
        .flatten()
        .flatten()
    }

    fn flags_of(table: KeyTableId, key: key_code) -> Option<i32> {
        with_state(|st| {
            st.key_tables
                .with(table, |t| t.key_bindings.get(&key).map(|bd| bd.flags))
        })
        .flatten()
    }

    fn list_of(table: KeyTableId, key: key_code, default: bool) -> Option<Rc<cmd_list>> {
        with_state(|st| {
            st.key_tables.with(table, |t| {
                let bindings = if default {
                    &t.default_key_bindings
                } else {
                    &t.key_bindings
                };
                bindings.get(&key).map(|bd| Rc::clone(&bd.cmdlist))
            })
        })
        .flatten()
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
    }

    #[test]
    fn a_new_table_has_the_reference_of_the_index() {
        let id = key_tables_get(b"x", true).unwrap();
        assert_eq!(refs(id), Some(1));
        assert_eq!(key_table_name_any(id).as_deref(), Some(&b"x"[..]));
    }

    #[test]
    fn the_last_reference_frees_the_table() {
        let id = key_tables_get(b"x", true).unwrap();
        key_tables_ref(id);
        assert_eq!(refs(id), Some(2));
        key_tables_unref(id);
        assert_eq!(refs(id), Some(1));
        key_tables_unref(id);
        assert_eq!(refs(id), None);
        assert_eq!(key_table_name_any(id), None);
    }

    #[test]
    fn a_table_that_is_removed_stays_while_a_reference_is_held() {
        let id = key_tables_get(b"x", true).unwrap();
        // The extra reference is the one of a client.
        key_tables_ref(id);
        key_bindings_unbind_table(b"x");
        assert_eq!(key_tables_find(b"x"), None, "out of the index");
        assert_eq!(refs(id), Some(1), "the index gave up its reference");
        assert!(key_table_name_any(id).is_some(), "the table is still there");
        // A table with the same name is a new table.
        let new = key_tables_get(b"x", true).unwrap();
        assert_ne!(new, id);
        // The reference of the client.
        key_tables_unref(id);
        assert_eq!(refs(id), None);
        assert_eq!(key_tables_find(b"x"), Some(new));
    }

    #[test]
    fn the_last_binding_takes_the_table_out_of_the_index_and_the_holder_keeps_it() {
        bind(c"x", 97);
        bind(c"x", 98);
        let id = key_tables_find(b"x").unwrap();
        // The extra reference is the one of a client.
        key_tables_ref(id);
        key_bindings_unbind(b"x", 97);
        assert_eq!(key_tables_find(b"x"), Some(id), "a binding is left");
        key_bindings_unbind(b"x", 98);
        assert_eq!(key_tables_find(b"x"), None, "no binding is left");
        assert_eq!(refs(id), Some(1), "the client holds the removed table");
        // The reference of the client.
        key_tables_unref(id);
        assert_eq!(refs(id), None);
    }

    /// The address of the binding of a key in a table, as the table holds it.
    fn binding_addr(table: KeyTableId, key: key_code) -> *mut key_binding {
        with_state(|st| {
            st.key_tables.with(table, |t| {
                t.key_bindings.get(&key).map_or(null_mut(), |bd| {
                    std::ptr::from_ref::<key_binding>(bd).cast_mut()
                })
            })
        })
        .unwrap_or(null_mut())
    }

    /// The key that a binding holds.
    fn key_of(table: KeyTableId, key: key_code) -> Option<key_code> {
        with_state(|st| {
            st.key_tables
                .with(table, |t| t.key_bindings.get(&key).map(|bd| bd.key))
        })
        .flatten()
    }

    #[test]
    fn bindings_are_in_key_order_and_their_pointers_stay() {
        bind(c"x", 99);
        bind(c"x", 97);
        bind(c"x", 98);
        let table = key_tables_find(b"x").unwrap();
        assert_eq!(keys(table), [97, 98, 99]);
        // The pointer is the address of the binding of the table.
        let first = key_bindings_get(table, 97);
        assert_eq!(first, binding_addr(table, 97));
        assert_eq!(key_of(table, 97), Some(97));
        let second = key_bindings_get(table, 98);
        assert_eq!(second, binding_addr(table, 98));
        assert_eq!(key_of(table, 98), Some(98));
        assert!(key_bindings_get(table, 100).is_null());
        assert!(key_binding_default_state(table, 97).is_some_and(|(has_default, _)| !has_default));

        // Other bindings come and go, and the pointers of the ones that stay do not change.
        for key in 100..160 {
            bind(c"x", key);
        }
        for key in 100..160 {
            key_bindings_unbind(b"x", key);
        }
        assert_eq!(key_bindings_get(table, 97), first);
        assert_eq!(key_bindings_get(table, 98), second);
        assert_eq!(keys(table), [97, 98, 99]);
        // The flags of a key are not a part of it.
        key_bindings_unbind(b"x", 98 | KEYC_MASK_FLAGS);
        assert_eq!(keys(table), [97, 99]);
    }

    #[test]
    fn a_second_bind_replaces_the_binding() {
        let first = bind(c"x", 97);
        let table = key_tables_find(b"x").unwrap();
        assert!(Rc::ptr_eq(&list_of(table, 97, false).unwrap(), &first));
        assert_eq!(flags_of(table, 97), Some(0));
        assert_eq!(note_of(table, 97), None);
        assert_eq!(references_of(&first), 1);

        // A new bind of the key replaces the binding, with the repeat flag and the note, and the
        // old command list is freed.
        let second = bind_with(c"x", 97, Some(b"a note"), true);
        assert_eq!(keys(table), [97]);
        assert!(Rc::ptr_eq(&list_of(table, 97, false).unwrap(), &second));
        assert_eq!(flags_of(table, 97), Some(KEY_BINDING_REPEAT));
        assert_eq!(note_of(table, 97), Some(b"a note".to_vec()));
        assert_eq!(references_of(&first), 0, "the old list is given up");
    }

    #[test]
    fn a_note_stops_at_its_first_nul() {
        bind_with(c"x", 97, Some(b"a\0b"), false);
        let table = key_tables_find(b"x").unwrap();
        assert_eq!(note_of(table, 97), Some(b"a".to_vec()));
    }

    #[test]
    fn the_setters_of_a_binding_change_one_part_and_say_if_the_key_is_bound() {
        bind(c"x", 97);
        let table = key_tables_find(b"x").unwrap();
        assert!(key_bindings_set_note(table, 97, Some(b"n".to_vec())));
        assert!(key_bindings_toggle_repeat(table, 97));
        let new = Rc::new(cmd_list_new());
        assert!(key_bindings_set_command(table, 97, Rc::clone(&new)));
        let row = key_table_row(table, 97).unwrap();
        assert_eq!(row.note, Some(b"n".to_vec()));
        assert!(row.repeat);
        assert!(Rc::ptr_eq(&list_of(table, 97, false).unwrap(), &new));
        assert!(key_bindings_toggle_repeat(table, 97));
        assert!(!key_table_row(table, 97).unwrap().repeat);
        assert!(!key_bindings_set_note(table, 98, None));
        assert!(!key_bindings_toggle_repeat(table, 98));
        assert!(!key_bindings_set_command(table, 98, new));
    }

    #[test]
    fn a_bind_with_no_command_list_changes_only_the_note_and_the_repeat_flag() {
        // A key that is not bound, and a table that is not there: the table is made, and has no
        // binding.
        key_bindings_bind(b"y", 97, Some(b"n"), true, None);
        let y = key_tables_find(b"y").expect("the table is made");
        assert!(keys(y).is_empty());
        assert_eq!(refs(y), Some(1));

        let cmdlist = bind(c"x", 97);
        let table = key_tables_find(b"x").unwrap();
        key_bindings_bind(b"x", 97, Some(b"n"), true, None);
        key_bindings_bind(b"x", 97, None, false, None);
        assert_eq!(keys(table), [97], "the binding stays");
        assert!(Rc::ptr_eq(&list_of(table, 97, false).unwrap(), &cmdlist));
        assert_eq!(
            flags_of(table, 97),
            Some(KEY_BINDING_REPEAT),
            "the flag is not cleared"
        );
        assert_eq!(note_of(table, 97), Some(b"n".to_vec()));
    }

    #[test]
    fn reset_gives_back_the_default_or_removes_the_binding() {
        let default_cmdlist = bind_with(c"x", 97, Some(b"default"), true);
        bind(c"x", 98);
        let table = key_tables_find(b"x").unwrap();
        key_bindings_init_done();
        assert_eq!(
            references_of(&default_cmdlist),
            2,
            "the default has a reference"
        );
        assert!(key_binding_default_state(table, 97).is_some_and(|(has_default, _)| has_default));

        // Change both (the list of the old binding is freed), then reset.
        bind_with(c"x", 97, None, false);
        bind_with(c"x", 98, None, false);
        assert_eq!(
            references_of(&default_cmdlist),
            1,
            "only the default is left"
        );
        key_bindings_restore(b"x", 97);
        assert!(Rc::ptr_eq(
            &list_of(table, 97, false).unwrap(),
            &default_cmdlist
        ));
        assert_eq!(flags_of(table, 97), Some(KEY_BINDING_REPEAT));
        assert_eq!(note_of(table, 97), Some(b"default".to_vec()));
        assert_eq!(
            references_of(&default_cmdlist),
            2,
            "the binding has a reference again"
        );
        // A binding with a default stays in the table after a reset, and so does the default.
        assert_eq!(keys(table), [97, 98]);
        assert!(key_binding_default_state(table, 98).is_some_and(|(has_default, _)| has_default));
    }

    #[test]
    fn the_rows_of_a_table_say_which_bindings_differ_from_their_defaults() {
        bind_with(c"x", 97, Some(b"n"), true);
        bind(c"x", 98);
        bind(c"x", 99);
        let table = key_tables_find(b"x").unwrap();
        key_bindings_init_done();
        // 97 is changed in its note, 98 in its flags, and 99 is not changed. 100 has no default.
        bind_with(c"x", 97, Some(b"other"), true);
        bind_with(c"x", 98, None, true);
        bind(c"x", 99);
        bind(c"x", 100);

        let rows = key_table_rows(table);
        let seen: Vec<_> = rows.iter().map(|r| (r.key, r.changed, r.repeat)).collect();
        assert_eq!(
            seen,
            [
                (97, true, true),
                (98, true, true),
                (99, false, false),
                (100, true, false)
            ]
        );
        assert_eq!(rows[0].note.as_deref(), Some(&b"other"[..]));
        assert_eq!(rows[3].note, None);
        assert_eq!(key_table_name_of(table), Some(b"x".to_vec()));
    }

    #[test]
    fn reset_of_a_key_that_has_no_default_removes_it_and_an_empty_table_goes() {
        bind(c"z", 97);
        let table = key_tables_find(b"z").unwrap();
        key_bindings_restore(b"z", 97);
        assert_eq!(key_tables_find(b"z"), None);
        assert_eq!(refs(table), None, "no client held it");
    }

    #[test]
    fn a_table_that_is_removed_gives_up_the_command_lists_of_its_bindings() {
        let a = bind(c"x", 97);
        bind(c"x", 98);
        assert_eq!(references_of(&a), 1);
        key_bindings_unbind_table(b"x");
        assert_eq!(key_tables_find(b"x"), None);
        assert_eq!(references_of(&a), 0, "the binding gave up its reference");
    }
}
