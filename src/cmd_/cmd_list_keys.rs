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
#![deny(clippy::undocumented_unsafe_blocks)]

use crate::options_::options_global_s_number;
use crate::*;

/// List key bindings.
const LIST_KEYS_TEMPLATE: &[u8] = concat!(
    "#{?notes_only,",
    "#{key_prefix} ",
    "#{p|#{key_string_width}:key_string} ",
    "#{?key_note,#{key_note},#{key_command}}",
    ",",
    "bind-key #{?key_has_repeat,#{?key_repeat,-r,  },} ",
    "-T #{p|#{key_table_width}:key_table} ",
    "#{p|#{key_string_width}:#{q|a:key_string}} ",
    "#{key_command}}"
)
.as_bytes();

pub static CMD_LIST_KEYS_ENTRY: cmd_entry = cmd_entry {
    name: "list-keys",
    alias: Some("lsk"),

    args: args_parse::new("1aF:NO:P:rT:", 0, 1, None),
    usage: "[-1aNr] [-F format] [-O order] [-P prefix-string][-T key-table] [key]",

    flags: cmd_flag::CMD_STARTSERVER.union(cmd_flag::CMD_AFTERHOOK),
    exec: CmdExec::Safe(cmd_list_keys_exec),
    source: cmd_entry_flag::zeroed(),
    target: cmd_entry_flag::zeroed(),
};

/// The prefix to show: the argument of -P, or else the key of the prefix option.
fn cmd_list_keys_get_prefix(args: &args) -> String {
    if args.has(b'P') {
        let prefix = args.flag_values(b'P').last().and_then(args_value::as_bytes);
        return String::from_utf8_lossy(prefix.unwrap_or_default()).into_owned();
    }

    let prefix = options_global_s_number("prefix") as key_code;
    if prefix == KEYC_NONE {
        return String::new();
    }
    String::from_utf8_lossy(&key_string_lookup_key(prefix, 0)).into_owned()
}

/// The width of the widest key string.
fn cmd_list_keys_get_width(l: &[KeyBindingInfo]) -> u32 {
    l.iter()
        .map(|bd| utf8_cstrwidth(&key_string_lookup_key(bd.key, 0)))
        .max()
        .unwrap_or(0)
}

/// The width of the widest table name.
fn cmd_list_keys_get_table_width(l: &[KeyBindingInfo]) -> u32 {
    l.iter()
        .map(|bd| utf8_cstrwidth(&bd.table))
        .max()
        .unwrap_or(0)
}

/// The bindings of the prefix table and then of the root table, each sorted.
fn cmd_list_keys_get_root_and_prefix(sort_crit: &sort_criteria) -> Vec<(KeyTableId, key_code)> {
    let mut l = Vec::new();
    // A table that does not exist gives no bindings.
    for name in [&b"prefix"[..], b"root"] {
        if let Some(table) = key_tables_find(name) {
            l.extend(sort_get_key_binding_ids_table(table, sort_crit));
        }
    }
    l
}

/// Keep the bindings with a note (if `filter_notes`), and for a key (if `filter_key`).
fn cmd_list_keys_filter_key_list(
    filter_notes: bool,
    filter_key: bool,
    only: key_code,
    l: &mut Vec<KeyBindingInfo>,
) {
    l.retain(|bd| {
        let key = bd.key & (KEYC_MASK_KEY | KEYC_MASK_MODIFIERS);
        !(filter_key && only != key) && !(filter_notes && bd.note.is_none())
    });
}

/// Add the formats for a binding.
fn cmd_list_keys_format_add_key_binding(ft: &mut FormatTree, bd: &KeyBindingInfo, prefix: &str) {
    ft.add("key_repeat", if bd.repeat { "1" } else { "0" });
    ft.add_bytes("key_note", bd.note.as_deref().unwrap_or_default());
    ft.add("key_prefix", prefix);
    ft.add_bytes("key_table", &bd.table);
    ft.add_bytes("key_string", &key_string_lookup_key(bd.key, 0));
    ft.add_bytes("key_command", &bd.command);
}

fn cmd_list_keys_exec(self_: &cmd, item: CmdqItemId) -> cmd_retval {
    let args = &self_.args;
    let tc = cmdq_get_target_client_id(item);
    let mut only: key_code = KEYC_UNKNOWN;

    let keystr = args.string(0).map(CStr::to_bytes);
    if let Some(keystr) = keystr {
        only = key_string_lookup_string(keystr);
        if only == KEYC_UNKNOWN {
            cmdq_error_bytes_id(item, &[b"invalid key: ", keystr].concat());
            return cmd_retval::CMD_RETURN_ERROR;
        }
        only &= KEYC_MASK_KEY | KEYC_MASK_MODIFIERS;
    }

    let Some(sort_crit) = sort_criteria_of_args_checked(args, item) else {
        return cmd_retval::CMD_RETURN_ERROR;
    };

    let mut table = None;
    if let Some(tablename) = args.flag_values(b'T').last().and_then(args_value::as_bytes) {
        let Some(id) = key_tables_find(tablename) else {
            cmdq_error_bytes_id(item, &[b"table ", tablename, b" doesn't exist"].concat());
            return cmd_retval::CMD_RETURN_ERROR;
        };
        table = Some(id);
    }

    let prefix = cmd_list_keys_get_prefix(args);
    let single = args.has(b'1');
    let notes_only = args.has(b'N');

    let template = args
        .flag_values(b'F')
        .last()
        .and_then(args_value::as_bytes)
        .unwrap_or(LIST_KEYS_TEMPLATE);

    let ids = if let Some(table) = table {
        sort_get_key_binding_ids_table(table, &sort_crit)
    } else if notes_only {
        cmd_list_keys_get_root_and_prefix(&sort_crit)
    } else {
        sort_get_key_binding_ids(&sort_crit)
    };
    let mut l: Vec<KeyBindingInfo> = ids
        .into_iter()
        .filter_map(|(table, key)| key_binding_info(table, key))
        .collect();

    let filter_notes = notes_only && !args.has(b'a');
    let filter_key = only != KEYC_UNKNOWN;
    if filter_notes || filter_key {
        cmd_list_keys_filter_key_list(filter_notes, filter_key, only, &mut l);
    }
    if filter_key && l.is_empty() {
        cmdq_error_bytes_id(
            item,
            &[b"unknown key: ", keystr.unwrap_or_default()].concat(),
        );
        return cmd_retval::CMD_RETURN_ERROR;
    }
    if single {
        l.truncate(1);
    }

    // With -1 the line goes to the status line of a client that is not a control client.
    let status_client = tc.filter(|&tc| {
        client_flags_and_session(tc)
            .is_some_and(|(flags, _)| !flags.intersects(client_flag::CONTROL))
    });

    let mut ft = FormatTree::new(
        cmdq_get_client_id(item),
        Some(item),
        FORMAT_NONE,
        format_flags::empty(),
    );
    ft.defaults(tc, None, None, None);
    ft.add("notes_only", i32::from(notes_only));
    ft.add("key_has_repeat", i32::from(l.iter().any(|bd| bd.repeat)));
    ft.add("key_string_width", cmd_list_keys_get_width(&l));
    ft.add("key_table_width", cmd_list_keys_get_table_width(&l));
    for bd in &l {
        cmd_list_keys_format_add_key_binding(&mut ft, bd, &prefix);

        let line = ft.expand(template);
        if single && let Some(tc) = status_client {
            // SAFETY: the pointer is the one of a client that is in the table, and the call is
            // the last use of it here.
            unsafe {
                status_message_set_bytes(client_ptr_any(tc), -1, 1, false, false, &line);
            }
        } else if !line.is_empty() {
            cmdq_print_bytes_id(item, &line);
        }
    }

    cmd_retval::CMD_RETURN_NORMAL
}
