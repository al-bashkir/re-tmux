// Copyright (c) 2009 Nicholas Marriott <nicholas.marriott@gmail.com>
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

pub static CMD_SET_ENVIRONMENT_ENTRY: cmd_entry = cmd_entry {
    name: "set-environment",
    alias: Some("setenv"),

    args: args_parse::new("Fhgrt:u", 1, 2, None),
    usage: "[-Fhgru] [-t target-session] variable [value]",

    target: cmd_entry_flag::new(
        b't',
        cmd_find_type::CMD_FIND_SESSION,
        cmd_find_flags::CMD_FIND_CANFAIL,
    ),

    flags: cmd_flag::CMD_AFTERHOOK,
    exec: CmdExec::Safe(cmd_set_environment_exec),
    source: cmd_entry_flag::zeroed(),
};

/// What `set-environment` does to the variable.
enum Change<'a> {
    Unset,
    Clear,
    Set(environ_flags, &'a [u8]),
}

fn cmd_set_environment_exec(self_: &cmd, item: CmdqItemId) -> cmd_retval {
    let args = &self_.args;
    let target = cmdq_get_target_id(item);
    let name = args.string(0).map_or(&[][..], CStr::to_bytes);

    if name.is_empty() {
        cmdq_error_id!(item, "empty variable name");
        return cmd_retval::CMD_RETURN_ERROR;
    }
    if name.contains(&b'=') {
        cmdq_error_id!(item, "variable name contains =");
        return cmd_retval::CMD_RETURN_ERROR;
    }

    let mut value = args.string(1).map(|value| value.to_bytes().to_vec());
    if args.has(b'F')
        && let Some(text) = &value
    {
        value = Some(format_single_from_target_bytes(item, text));
    }

    let session = if args.has(b'g') {
        None
    } else {
        let Some(s) = target.s else {
            match args.flag_values(b't').last().and_then(args_value::as_bytes) {
                Some(tflag) => cmdq_error_bytes_id(item, &[b"no such session: ", tflag].concat()),
                None => cmdq_error_id!(item, "no current session"),
            }
            return cmd_retval::CMD_RETURN_ERROR;
        };
        Some(s)
    };

    let change = if args.has(b'u') {
        if value.is_some() {
            cmdq_error_id!(item, "can't specify a value with -u");
            return cmd_retval::CMD_RETURN_ERROR;
        }
        Change::Unset
    } else if args.has(b'r') {
        if value.is_some() {
            cmdq_error_id!(item, "can't specify a value with -r");
            return cmd_retval::CMD_RETURN_ERROR;
        }
        Change::Clear
    } else {
        let Some(value) = &value else {
            cmdq_error_id!(item, "no value specified");
            return cmd_retval::CMD_RETURN_ERROR;
        };
        let flags = if args.has(b'h') {
            ENVIRON_HIDDEN
        } else {
            environ_flags::empty()
        };
        Change::Set(flags, value)
    };

    let apply = |env: &mut Environ| match change {
        Change::Unset => env.unset(name),
        Change::Clear => env.clear(name),
        Change::Set(flags, value) => env.set(name, flags, value),
    };
    match session {
        Some(s) => with_session_environ(s, apply),
        None => with_global_environ(apply),
    };

    cmd_retval::CMD_RETURN_NORMAL
}
