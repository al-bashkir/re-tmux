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

pub static CMD_DETACH_CLIENT_ENTRY: cmd_entry = cmd_entry {
    name: "detach-client",
    alias: Some("detach"),

    args: args_parse::new("aE:s:t:P", 0, 0, None),
    usage: "[-aP] [-E shell-command] [-s target-session] [-t target-client]",

    source: cmd_entry_flag::new(
        b's',
        cmd_find_type::CMD_FIND_SESSION,
        cmd_find_flags::CMD_FIND_CANFAIL,
    ),

    flags: cmd_flag::CMD_READONLY.union(cmd_flag::CMD_CLIENT_TFLAG),
    exec: CmdExec::Safe(cmd_detach_client_exec),
    target: cmd_entry_flag::zeroed(),
};

pub static CMD_SUSPEND_CLIENT_ENTRY: cmd_entry = cmd_entry {
    name: "suspend-client",
    alias: Some("suspendc"),

    args: args_parse::new("t:", 0, 0, None),
    usage: "[-t target-client]",

    flags: cmd_flag::CMD_CLIENT_TFLAG,
    exec: CmdExec::Safe(cmd_detach_client_exec),
    source: cmd_entry_flag::zeroed(),
    target: cmd_entry_flag::zeroed(),
};

fn cmd_detach_client_exec(self_: &cmd, item: CmdqItemId) -> cmd_retval {
    let args = &self_.args;
    let source = cmdq_get_source_id(item);
    let c = cmdq_get_client_id(item);
    let tc = cmdq_get_target_client_id(item);
    let cmd = args.flag_values(b'E').last().and_then(args_value::as_c_str);

    if std::ptr::eq(self_.entry, &raw const CMD_SUSPEND_CLIENT_ENTRY) {
        if let Some(tc) = tc {
            server_client_suspend_id(tc);
        }
        return cmd_retval::CMD_RETURN_NORMAL;
    }

    // A read-only client can only detach itself. (C reads the issuing client without a check
    // for NULL.)
    if let Some(c) = c
        && client_flags_and_session(c)
            .is_some_and(|(flags, _)| flags.intersects(client_flag::READONLY))
        && (args.has(b's') || args.has(b'a') || Some(c) != tc)
    {
        cmdq_error_id!(item, "client is read-only");
        return cmd_retval::CMD_RETURN_ERROR;
    }

    let msgtype = if args.has(b'P') {
        msgtype::MSG_DETACHKILL
    } else {
        msgtype::MSG_DETACH
    };
    let detach = |client| match cmd {
        Some(cmd) => server_client_exec(client, cmd.to_bytes()),
        None => server_client_detach_id(client, msgtype),
    };

    if args.has(b's') {
        let Some(s) = source.s else {
            return cmd_retval::CMD_RETURN_NORMAL;
        };
        for loop_ in all_client_ids() {
            if with_state(|st| st.clients.with_any(loop_, client_session_id)).flatten() == Some(s) {
                detach(loop_);
            }
        }
        return cmd_retval::CMD_RETURN_STOP;
    }

    if args.has(b'a') {
        for loop_ in all_client_ids() {
            let has_session = with_state(|st| st.clients.with_any(loop_, client_session_id))
                .flatten()
                .is_some();
            if has_session && Some(loop_) != tc {
                detach(loop_);
            }
        }
        return cmd_retval::CMD_RETURN_NORMAL;
    }

    if let Some(tc) = tc {
        detach(tc);
    }
    cmd_retval::CMD_RETURN_STOP
}
