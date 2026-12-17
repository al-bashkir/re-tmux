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

pub static CMD_BIND_KEY_ENTRY: cmd_entry = cmd_entry {
    name: "bind-key",
    alias: Some("bind"),

    args: args_parse::new("nrN:T:", 1, -1, Some(cmd_bind_key_args_parse)),
    usage: "[-nr] [-T key-table] [-N note] key [command [argument ...]]",

    flags: cmd_flag::CMD_AFTERHOOK,
    exec: CmdExec::Safe(cmd_bind_key_exec),
    source: cmd_entry_flag::zeroed(),
    target: cmd_entry_flag::zeroed(),
};

fn cmd_bind_key_args_parse(_args: &args, _idx: u32) -> args_parse_type {
    args_parse_type::ARGS_PARSE_COMMANDS_OR_STRING
}

fn cmd_bind_key_exec(self_: &cmd, item: CmdqItemId) -> cmd_retval {
    let args = &self_.args;
    let note = args.flag_values(b'N').last().and_then(args_value::as_bytes);

    let count = args.count();

    let keystr = args.string(0).map_or(&[][..], CStr::to_bytes);
    let key: key_code = key_string_lookup_string(keystr);
    if key == KEYC_NONE || key == KEYC_UNKNOWN {
        cmdq_error_bytes_id(item, &[b"unknown key: ", keystr].concat());
        return cmd_retval::CMD_RETURN_ERROR;
    }

    let tablename: &[u8] = if args.has(b'T') {
        args.flag_values(b'T')
            .last()
            .and_then(args_value::as_bytes)
            .unwrap_or_default()
    } else if args.has(b'n') {
        b"root"
    } else {
        b"prefix"
    };
    let repeat = args.has(b'r');

    if count == 1 {
        key_bindings_bind(tablename, key, note, repeat, None);
        return cmd_retval::CMD_RETURN_NORMAL;
    }

    if count == 2
        && let Some(ArgsKind::Commands(cmdlist)) = args.value(1).map(args_value::kind)
    {
        key_bindings_bind(tablename, key, note, repeat, Some(Rc::clone(cmdlist)));
        return cmd_retval::CMD_RETURN_NORMAL;
    }

    let pr = if count == 2 {
        let command = args.string(1).map_or(&[][..], CStr::to_bytes);
        cmd_parse_bytes(command, None)
    } else {
        cmd_parse_arguments(args.values().get(1..).unwrap_or_default(), None)
    };

    match pr {
        Err(error) => {
            cmdq_error_bytes_id(item, &error);
            cmd_retval::CMD_RETURN_ERROR
        }
        Ok(cmdlist) => {
            key_bindings_bind(tablename, key, note, repeat, Some(cmdlist));
            cmd_retval::CMD_RETURN_NORMAL
        }
    }
}
