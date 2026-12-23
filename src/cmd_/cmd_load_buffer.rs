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

use crate::server_state::{ClientId, Held};
use crate::*;

pub static CMD_LOAD_BUFFER_ENTRY: cmd_entry = cmd_entry {
    name: "load-buffer",
    alias: Some("loadb"),

    args: args_parse::new("b:t:w", 1, 1, None),
    usage: "[-w] [-b buffer-name] [-t target-client] path",

    flags: cmd_flag::CMD_AFTERHOOK
        .union(cmd_flag::CMD_CLIENT_TFLAG)
        .union(cmd_flag::CMD_CLIENT_CANFAIL),
    exec: CmdExec::Safe(cmd_load_buffer_exec),
    source: cmd_entry_flag::zeroed(),
    target: cmd_entry_flag::zeroed(),
};

/// Can the selection of the terminal of a client be set? The client has a session and is not
/// dead.
fn cmd_load_buffer_client_ready(c: ClientId) -> bool {
    with_state(|st| {
        st.clients.with_any(c, |c| {
            c.session.is_some() && !c.flags.intersects(client_flag::DEAD)
        })
    }) == Some(true)
}

fn cmd_load_buffer_exec(self_: &cmd, item: CmdqItemId) -> cmd_retval {
    let args = &self_.args;
    let tc = cmdq_get_target_client_id(item);
    let name = args
        .flag_values(b'b')
        .last()
        .and_then(args_value::as_bytes)
        .map(<[u8]>::to_vec);

    // With -w the command holds the client until the file is read.
    let mut held = if args.has(b'w') {
        tc.map(|tc| Held::new(tc, "cmd_load_buffer_exec"))
    } else {
        None
    };

    let template = args.string(0).map_or(&[][..], CStr::to_bytes);
    let path = until_nul(&FormatTree::from_target(item).expand(template)).to_vec();

    let done: FileHandler = Box::new(move |event| {
        let FileEvent::Done(call) = event else {
            return;
        };
        if call.error != 0 {
            cmdq_error_bytes_id(
                item,
                &[strerror_text(call.error).as_bytes(), b": ", call.path].concat(),
            );
        } else if !call.buffer.is_empty() {
            let data = call.buffer.data();
            // The buffer keeps its own copy of the bytes.
            if let Err(cause) = paste_set_bytes(data, name.as_deref()) {
                cmdq_error_bytes_id(item, &cause);
            } else if let Some(tc) = held.as_ref().map(Held::id)
                && cmd_load_buffer_client_ready(tc)
            {
                paste_set_selection(tc, data);
            }
        }
        drop(held.take());
        cmdq_continue_id(item);
    });
    file_read_path(cmdq_get_client_id(item), &path, Some(done));

    cmd_retval::CMD_RETURN_WAIT
}
