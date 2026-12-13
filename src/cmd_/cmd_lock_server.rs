// Copyright (c) 2008 Nicholas Marriott <nicholas.marriott@gmail.com>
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
// No forbid: `server_lock`, `server_lock_session_id` and `server_lock_client_id` are unsafe
// functions: they stop the raw tty of a client and write to its peer.
#![deny(clippy::undocumented_unsafe_blocks)]

use crate::*;

pub static CMD_LOCK_SERVER_ENTRY: cmd_entry = cmd_entry {
    name: "lock-server",
    alias: Some("lock"),

    args: args_parse::new("", 0, 0, None),
    usage: "",

    flags: cmd_flag::CMD_AFTERHOOK,
    exec: CmdExec::Safe(cmd_lock_server_exec),
    source: cmd_entry_flag::zeroed(),
    target: cmd_entry_flag::zeroed(),
};

pub static CMD_LOCK_SESSION_ENTRY: cmd_entry = cmd_entry {
    name: "lock-session",
    alias: Some("locks"),

    args: args_parse::new("t:", 0, 0, None),
    usage: "[-t target-session]",

    target: cmd_entry_flag::new(
        b't',
        cmd_find_type::CMD_FIND_SESSION,
        cmd_find_flags::empty(),
    ),

    flags: cmd_flag::CMD_AFTERHOOK,
    exec: CmdExec::Safe(cmd_lock_server_exec),
    source: cmd_entry_flag::zeroed(),
};

pub static CMD_LOCK_CLIENT_ENTRY: cmd_entry = cmd_entry {
    name: "lock-client",
    alias: Some("lockc"),

    args: args_parse::new("t:", 0, 0, None),
    usage: "[-t target-client]",

    flags: cmd_flag::CMD_AFTERHOOK.union(cmd_flag::CMD_CLIENT_TFLAG),
    exec: CmdExec::Safe(cmd_lock_server_exec),
    source: cmd_entry_flag::zeroed(),
    target: cmd_entry_flag::zeroed(),
};

fn cmd_lock_server_exec(self_: &cmd, item: CmdqItemId) -> cmd_retval {
    if std::ptr::eq(self_.entry, &CMD_LOCK_SERVER_ENTRY) {
        // SAFETY: the tty and the peer of each client in the table are valid (the client code
        // owns them).
        unsafe { server_lock() };
    } else if std::ptr::eq(self_.entry, &CMD_LOCK_SESSION_ENTRY) {
        if let Some(s) = cmdq_get_target_id(item).s {
            // SAFETY: as above.
            unsafe { server_lock_session_id(s) };
        }
    } else if let Some(tc) = cmdq_get_target_client_id(item) {
        // SAFETY: as above.
        unsafe { server_lock_client_id(tc) };
    }
    recalculate_sizes();

    cmd_retval::CMD_RETURN_NORMAL
}
