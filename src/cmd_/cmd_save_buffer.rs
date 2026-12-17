// Copyright (c) 2009 Tiago Cunha <me@tiagocunha.org>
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

use crate::libc::{O_APPEND, O_TRUNC};
use crate::*;

pub static CMD_SAVE_BUFFER_ENTRY: cmd_entry = cmd_entry {
    name: "save-buffer",
    alias: Some("saveb"),

    args: args_parse::new("ab:", 1, 1, None),
    usage: "[-a] [-b buffer-name] path",

    flags: cmd_flag::CMD_AFTERHOOK,
    exec: CmdExec::Safe(cmd_save_buffer_exec),
    source: cmd_entry_flag::zeroed(),
    target: cmd_entry_flag::zeroed(),
};

pub static CMD_SHOW_BUFFER_ENTRY: cmd_entry = cmd_entry {
    name: "show-buffer",
    alias: Some("showb"),

    args: args_parse::new("b:", 0, 0, None),
    usage: "[-b buffer-name]",

    flags: cmd_flag::CMD_AFTERHOOK,
    exec: CmdExec::Safe(cmd_save_buffer_exec),
    source: cmd_entry_flag::zeroed(),
    target: cmd_entry_flag::zeroed(),
};

fn cmd_save_buffer_exec(self_: &cmd, item: CmdqItemId) -> cmd_retval {
    let args = &self_.args;
    let c = cmdq_get_client_id(item);

    let bufname = args.flag_values(b'b').last().and_then(args_value::as_bytes);
    let name = match bufname {
        Some(name) => {
            let Some(found) = paste_find_name(name) else {
                cmdq_error_bytes_id(item, &[b"no buffer ", name].concat());
                return cmd_retval::CMD_RETURN_ERROR;
            };
            found
        }
        None => {
            let Some(top) = paste_top_name() else {
                cmdq_error_id!(item, "no buffers");
                return cmd_retval::CMD_RETURN_ERROR;
            };
            top
        }
    };
    let data = paste_data_by_name(&name).unwrap_or_default();

    let path = if std::ptr::eq(self_.entry, &raw const CMD_SHOW_BUFFER_ENTRY) {
        let Some(c) = c else {
            return cmd_retval::CMD_RETURN_NORMAL;
        };
        let to_client = with_state(|st| {
            st.clients.with_any(c, |c| {
                c.session.is_some() || c.flags.intersects(client_flag::CONTROL)
            })
        });
        if to_client == Some(true) {
            cmdq_print_bytes_id(item, &data);
            return cmd_retval::CMD_RETURN_NORMAL;
        }
        b"-".to_vec()
    } else {
        let template = args.string(0).map_or(&[][..], CStr::to_bytes);
        until_nul(&FormatTree::from_target(item).expand(template)).to_vec()
    };
    let flags = if args.has(b'a') { O_APPEND } else { O_TRUNC };

    let done: FileHandler = Box::new(move |event| {
        let FileEvent::Done(call) = event else {
            return;
        };
        if call.error != 0 {
            cmdq_error_bytes_id(
                item,
                &[strerror_text(call.error).as_bytes(), b": ", call.path].concat(),
            );
        }
        cmdq_continue_id(item);
    });
    file_write_path(c, &path, flags, &data, Some(done));

    cmd_retval::CMD_RETURN_WAIT
}
