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

pub static CMD_SET_BUFFER_ENTRY: cmd_entry = cmd_entry {
    name: "set-buffer",
    alias: Some("setb"),

    args: args_parse::new("ab:t:n:w", 0, 1, None),
    usage: "[-aw] [-b buffer-name] [-n new-buffer-name] [-t target-client] [data]",

    flags: cmd_flag::CMD_AFTERHOOK
        .union(cmd_flag::CMD_CLIENT_TFLAG)
        .union(cmd_flag::CMD_CLIENT_CANFAIL),
    exec: CmdExec::Safe(cmd_set_buffer_exec),
    source: cmd_entry_flag::zeroed(),
    target: cmd_entry_flag::zeroed(),
};

pub static CMD_DELETE_BUFFER_ENTRY: cmd_entry = cmd_entry {
    name: "delete-buffer",
    alias: Some("deleteb"),

    args: args_parse::new("b:", 0, 0, None),
    usage: "[-b buffer-name]",

    flags: cmd_flag::CMD_AFTERHOOK,
    exec: CmdExec::Safe(cmd_set_buffer_exec),
    source: cmd_entry_flag::zeroed(),
    target: cmd_entry_flag::zeroed(),
};

fn cmd_set_buffer_exec(self_: &cmd, item: CmdqItemId) -> cmd_retval {
    let args = &self_.args;
    let tc = cmdq_get_target_client_id(item);

    let bufname_bytes = args.flag_values(b'b').last().and_then(args_value::as_bytes);
    // The lookup uses a lossy copy of the name.
    let bufname = bufname_bytes.map(|name| String::from_utf8_lossy(name).into_owned());

    let is_delete = std::ptr::eq(self_.entry, &CMD_DELETE_BUFFER_ENTRY);
    if is_delete || args.has(b'n') {
        // The buffer that -b names, or the newest automatic buffer when there is no -b.
        let name = match bufname.as_deref() {
            Some(name) if paste_has_name(name) => name.to_owned(),
            Some(name) => {
                cmdq_error_id!(item, "unknown buffer: {}", name);
                return cmd_retval::CMD_RETURN_ERROR;
            }
            None => {
                let Some(top) = paste_top_name() else {
                    cmdq_error_id!(item, "no buffer");
                    return cmd_retval::CMD_RETURN_ERROR;
                };
                top
            }
        };
        if is_delete {
            paste_free_name(&name);
            return cmd_retval::CMD_RETURN_NORMAL;
        }
        let newname = args.flag_values(b'n').last().and_then(args_value::as_bytes);
        if let Err(cause) = paste_rename_bytes(Some(&name), newname) {
            cmdq_error_bytes_id(item, &cause);
            return cmd_retval::CMD_RETURN_ERROR;
        }
        return cmd_retval::CMD_RETURN_NORMAL;
    }

    if args.count() != 1 {
        cmdq_error_id!(item, "no data specified");
        return cmd_retval::CMD_RETURN_ERROR;
    }
    let text = args.string(0).map_or(&[][..], CStr::to_bytes);
    if text.is_empty() {
        return cmd_retval::CMD_RETURN_NORMAL;
    }

    let mut data = Vec::new();
    if args.has(b'a')
        && let Some(name) = bufname.as_deref()
    {
        data = paste_data_by_name(name).unwrap_or_default();
    }
    data.extend_from_slice(text);

    // The name of a new buffer is checked on its bytes as they are.
    if let Err(cause) = paste_set_bytes(&data, bufname_bytes) {
        cmdq_error_bytes_id(item, &cause);
        return cmd_retval::CMD_RETURN_ERROR;
    }
    if args.has(b'w')
        && let Some(tc) = tc
    {
        paste_set_selection(tc, &data);
    }

    cmd_retval::CMD_RETURN_NORMAL
}
