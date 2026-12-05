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
use crate::options_::options_get_number_;
use crate::*;

/// List key bindings.
const LIST_KEYS_TEMPLATE: &CStr = cstring_concat!(
    "#{?notes_only,",
    "#{key_prefix} ",
    "#{p|#{key_string_width}:key_string} ",
    "#{?key_note,#{key_note},#{key_command}}",
    ",",
    "bind-key #{?key_has_repeat,#{?key_repeat,-r,  },} ",
    "-T #{p|#{key_table_width}:key_table} ",
    "#{p|#{key_string_width}:#{q|a:key_string}} ",
    "#{key_command}}"
);

pub static CMD_LIST_KEYS_ENTRY: cmd_entry = cmd_entry {
    name: "list-keys",
    alias: Some("lsk"),

    args: args_parse::new("1aF:NO:P:rT:", 0, 1, None),
    usage: "[-1aNr] [-F format] [-O order] [-P prefix-string][-T key-table] [key]",

    flags: cmd_flag::CMD_STARTSERVER.union(cmd_flag::CMD_AFTERHOOK),
    exec: cmd_list_keys_exec,
    source: cmd_entry_flag::zeroed(),
    target: cmd_entry_flag::zeroed(),
};

/// The prefix to show: the argument of -P, or else the key of the prefix option.
unsafe fn cmd_list_keys_get_prefix(args: *mut args) -> String {
    unsafe {
        if args_has(args, 'P') {
            return cstr_to_str(args_get(args, b'P')).into_owned();
        }

        let prefix = options_get_number_(GLOBAL_S_OPTIONS, "prefix") as key_code;
        if prefix == KEYC_NONE {
            return String::new();
        }
        cstr_to_str(key_string_lookup_key(prefix, 0)).into_owned()
    }
}

/// The width of the widest key string.
unsafe fn cmd_list_keys_get_width(l: &[*mut key_binding]) -> u32 {
    // SAFETY: the bindings in the list are valid.
    unsafe {
        l.iter()
            .map(|&bd| {
                utf8_cstrwidth(
                    CStr::from_ptr(key_string_lookup_key((*bd).key, 0).cast()).to_bytes(),
                )
            })
            .max()
            .unwrap_or(0)
    }
}

/// The width of the widest table name.
unsafe fn cmd_list_keys_get_table_width(l: &[*mut key_binding]) -> u32 {
    // SAFETY: the bindings in the list are valid and so are the names of their tables.
    unsafe {
        l.iter()
            .map(|&bd| utf8_cstrwidth(CStr::from_ptr((*bd).tablename.cast()).to_bytes()))
            .max()
            .unwrap_or(0)
    }
}

/// The bindings of the prefix table and then of the root table, each sorted.
unsafe fn cmd_list_keys_get_root_and_prefix(sort_crit: &sort_criteria) -> Vec<*mut key_binding> {
    // SAFETY: a null table (there is none of that name) gives no bindings.
    unsafe {
        let mut l =
            sort_get_key_bindings_table(key_bindings_get_table(c!("prefix"), false), sort_crit);
        l.extend(sort_get_key_bindings_table(
            key_bindings_get_table(c!("root"), false),
            sort_crit,
        ));
        l
    }
}

/// Keep the bindings with a note (if `filter_notes`), and for a key (if `filter_key`).
unsafe fn cmd_list_keys_filter_key_list(
    filter_notes: bool,
    filter_key: bool,
    only: key_code,
    l: &mut Vec<*mut key_binding>,
) {
    // SAFETY: the bindings in the list are valid.
    unsafe {
        l.retain(|&bd| {
            let key = (*bd).key & (KEYC_MASK_KEY | KEYC_MASK_MODIFIERS);
            !(filter_key && only != key) && !(filter_notes && (*bd).note.is_null())
        });
    }
}

/// Add the formats for a binding.
unsafe fn cmd_list_keys_format_add_key_binding(
    ft: *mut format_tree,
    bd: *mut key_binding,
    prefix: &str,
) {
    unsafe {
        if (*bd).flags & KEY_BINDING_REPEAT != 0 {
            format_add!(ft, "key_repeat", "1");
        } else {
            format_add!(ft, "key_repeat", "0");
        }

        if !(*bd).note.is_null() {
            format_add!(ft, "key_note", "{}", _s((*bd).note));
        } else {
            format_add!(ft, "key_note", "{}", "");
        }

        format_add!(ft, "key_prefix", "{}", prefix);
        format_add!(ft, "key_table", "{}", _s((*bd).tablename));

        format_add!(
            ft,
            "key_string",
            "{}",
            _s(key_string_lookup_key((*bd).key, 0))
        );

        let s = cmd_list_print(
            &*(*bd).cmdlist,
            CMD_LIST_PRINT_ESCAPED | CMD_LIST_PRINT_NO_GROUPS,
        );
        format_add!(ft, "key_command", "{}", _s(s));
        free_(s);
    }
}

unsafe fn cmd_list_keys_exec(self_: *mut cmd, item: *mut cmdq_item) -> cmd_retval {
    unsafe {
        let args = cmd_get_args(self_);
        let tc = cmdq_get_target_client(item);
        let mut only: key_code = KEYC_UNKNOWN;

        let keystr = args_string(args, 0);
        if !keystr.is_null() {
            only = key_string_lookup_string(cstr_bytes(keystr).unwrap_or_default());
            if only == KEYC_UNKNOWN {
                cmdq_error!(item, "invalid key: {}", _s(keystr));
                return cmd_retval::CMD_RETURN_ERROR;
            }
            only &= KEYC_MASK_KEY | KEYC_MASK_MODIFIERS;
        }

        let Some(sort_crit) = sort_criteria_from_args_checked(args, item) else {
            return cmd_retval::CMD_RETURN_ERROR;
        };

        let tablename = args_get(args, b'T');
        let mut table = null_mut();
        if !tablename.is_null() {
            table = key_bindings_get_table(tablename, false);
            if table.is_null() {
                cmdq_error!(item, "table {} doesn't exist", _s(tablename));
                return cmd_retval::CMD_RETURN_ERROR;
            }
        }

        let prefix = cmd_list_keys_get_prefix(args);
        let single = args_has(args, '1');
        let notes_only = args_has(args, 'N');

        let mut template = args_get(args, b'F');
        if template.is_null() {
            template = LIST_KEYS_TEMPLATE.as_ptr().cast();
        }

        let mut l = if !table.is_null() {
            sort_get_key_bindings_table(table, &sort_crit)
        } else if notes_only {
            cmd_list_keys_get_root_and_prefix(&sort_crit)
        } else {
            sort_get_key_bindings(&sort_crit)
        };

        let filter_notes = notes_only && !args_has(args, 'a');
        let filter_key = only != KEYC_UNKNOWN;
        if filter_notes || filter_key {
            cmd_list_keys_filter_key_list(filter_notes, filter_key, only, &mut l);
        }
        if filter_key && l.is_empty() {
            cmdq_error!(item, "unknown key: {}", _s(keystr));
            return cmd_retval::CMD_RETURN_ERROR;
        }
        if single {
            l.truncate(1);
        }

        let ft = format_create(
            cmdq_get_client(item),
            item,
            FORMAT_NONE,
            format_flags::empty(),
        );
        format_defaults(ft, tc, None, None, None);
        format_add!(ft, "notes_only", "{}", notes_only as i32);
        format_add!(
            ft,
            "key_has_repeat",
            "{}",
            key_bindings_has_repeat(&l) as i32
        );
        format_add!(ft, "key_string_width", "{}", cmd_list_keys_get_width(&l));
        format_add!(
            ft,
            "key_table_width",
            "{}",
            cmd_list_keys_get_table_width(&l)
        );
        for &bd in &l {
            cmd_list_keys_format_add_key_binding(ft, bd, &prefix);

            let line = format_expand(ft, template);
            if single && !tc.is_null() && !(*tc).flags.intersects(client_flag::CONTROL) {
                status_message_set!(tc, -1, 1, false, false, "{}", _s(line));
            } else if *line != b'\0' {
                cmdq_print_bytes(item, CStr::from_ptr(line.cast()).to_bytes());
            }
            free_(line);
        }
        format_free(ft);

        cmd_retval::CMD_RETURN_NORMAL
    }
}
