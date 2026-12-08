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

use crate::*;

pub static CMD_UNBIND_KEY_ENTRY: cmd_entry = cmd_entry {
    name: "unbind-key",
    alias: Some("unbind"),

    args: args_parse::new("anqT:", 0, 1, None),
    usage: "[-anq] [-T key-table] key",

    flags: cmd_flag::CMD_AFTERHOOK,
    exec: CmdExec::Safe(cmd_unbind_key_exec),
    source: cmd_entry_flag::zeroed(),
    target: cmd_entry_flag::zeroed(),
};

fn cmd_unbind_key_exec(self_: &cmd, item: CmdqItemId) -> cmd_retval {
    let args = &self_.args;
    let keystr = args.string(0).map(CStr::to_bytes);
    let quiet = args.has(b'q');
    let tflag = args.flag_values(b'T').last().and_then(args_value::as_bytes);

    if args.has(b'a') {
        if keystr.is_some() {
            if !quiet {
                cmdq_error_id!(item, "key given with -a");
            }
            return cmd_retval::CMD_RETURN_ERROR;
        }

        let tablename = tflag.unwrap_or(if args.has(b'n') { b"root" } else { b"prefix" });
        if key_tables_find(tablename).is_none() {
            if !quiet {
                cmdq_error_bytes_id(item, &[b"table ", tablename, b" doesn't exist"].concat());
            }
            return cmd_retval::CMD_RETURN_ERROR;
        }

        key_bindings_unbind_table(tablename);
        return cmd_retval::CMD_RETURN_NORMAL;
    }

    let Some(keystr) = keystr else {
        if !quiet {
            cmdq_error_id!(item, "missing key");
        }
        return cmd_retval::CMD_RETURN_ERROR;
    };

    let key = key_string_lookup_string(keystr);
    if key == KEYC_NONE || key == KEYC_UNKNOWN {
        if !quiet {
            cmdq_error_bytes_id(item, &[b"unknown key: ", keystr].concat());
        }
        return cmd_retval::CMD_RETURN_ERROR;
    }

    let tablename: &[u8] = if args.has(b'T') {
        let tablename = tflag.unwrap_or_default();
        if key_tables_find(tablename).is_none() {
            if !quiet {
                cmdq_error_bytes_id(item, &[b"table ", tablename, b" doesn't exist"].concat());
            }
            return cmd_retval::CMD_RETURN_ERROR;
        }
        tablename
    } else if args.has(b'n') {
        b"root"
    } else {
        b"prefix"
    };
    key_bindings_unbind(tablename, key);
    cmd_retval::CMD_RETURN_NORMAL
}
