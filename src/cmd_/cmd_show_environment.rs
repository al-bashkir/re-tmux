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

pub static CMD_SHOW_ENVIRONMENT_ENTRY: cmd_entry = cmd_entry {
    name: "show-environment",
    alias: Some("showenv"),

    args: args_parse::new("hgst:", 0, 1, None),
    usage: "[-hgs] [-t target-session] [variable]",

    target: cmd_entry_flag::new(
        b't',
        cmd_find_type::CMD_FIND_SESSION,
        cmd_find_flags::CMD_FIND_CANFAIL,
    ),

    flags: cmd_flag::CMD_AFTERHOOK,
    exec: CmdExec::Safe(cmd_show_environment_exec),
    source: cmd_entry_flag::zeroed(),
};

/// The value in double quotes for a POSIX shell: it puts a backslash before `$`, a backtick,
/// `"` and `\`.
fn cmd_show_environment_escape(value: &[u8]) -> Vec<u8> {
    let mut ret = Vec::with_capacity(value.len() * 2);
    for &c in value {
        if matches!(c, b'$' | b'`' | b'"' | b'\\') {
            ret.push(b'\\');
        }
        ret.push(c);
    }
    ret
}

/// The line of a variable, or none if -h does not show it. The name and the value are printed with
/// their bytes as they are.
fn cmd_show_environment_line(args: &args, envent: &EnvironEntry) -> Option<Vec<u8>> {
    let hidden = envent.flags.intersects(ENVIRON_HIDDEN);
    if args.has(b'h') != hidden {
        return None;
    }

    let name = envent.name();
    let mut line = Vec::new();
    if !args.has(b's') {
        if let Some(value) = envent.value() {
            line.extend_from_slice(name);
            line.push(b'=');
            line.extend_from_slice(value);
        } else {
            line.push(b'-');
            line.extend_from_slice(name);
        }
        return Some(line);
    }

    if let Some(value) = envent.value() {
        line.extend_from_slice(name);
        line.extend_from_slice(b"=\"");
        line.extend_from_slice(&cmd_show_environment_escape(value));
        line.extend_from_slice(b"\"; export ");
        line.extend_from_slice(name);
        line.push(b';');
    } else {
        line.extend_from_slice(b"unset ");
        line.extend_from_slice(name);
        line.push(b';');
    }
    Some(line)
}

fn cmd_show_environment_exec(self_: &cmd, item: CmdqItemId) -> cmd_retval {
    let args = &self_.args;
    let target = cmdq_get_target_id(item);
    let name = args.string(0).map(CStr::to_bytes);

    let tflag = args.flag_values(b't').last().and_then(args_value::as_bytes);
    if let Some(tflag) = tflag
        && target.s.is_none()
    {
        cmdq_error_bytes_id(item, &[b"no such session: ", tflag].concat());
        return cmd_retval::CMD_RETURN_ERROR;
    }

    let session = if args.has(b'g') {
        None
    } else {
        let Some(s) = target.s else {
            match tflag {
                Some(tflag) => cmdq_error_bytes_id(item, &[b"no such session: ", tflag].concat()),
                None => cmdq_error_id!(item, "no current session"),
            }
            return cmd_retval::CMD_RETURN_ERROR;
        };
        Some(s)
    };

    // The lines are made inside the environment and printed after it: printing is server code.
    let lines = |env: &mut Environ| match name {
        Some(name) => env.find(name).map(|envent| {
            cmd_show_environment_line(args, envent)
                .into_iter()
                .collect()
        }),
        None => Some(
            env.iter()
                .filter_map(|envent| cmd_show_environment_line(args, envent))
                .collect::<Vec<_>>(),
        ),
    };
    let lines = match session {
        Some(s) => with_session_environ(s, lines),
        None => with_global_environ(lines),
    };
    let Some(lines) = lines.unwrap_or(Some(Vec::new())) else {
        cmdq_error_bytes_id(
            item,
            &[b"unknown variable: ", name.unwrap_or_default()].concat(),
        );
        return cmd_retval::CMD_RETURN_ERROR;
    };

    for line in lines {
        cmdq_print_bytes_id(item, &line);
    }
    cmd_retval::CMD_RETURN_NORMAL
}
