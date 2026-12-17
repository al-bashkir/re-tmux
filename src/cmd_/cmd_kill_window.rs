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

use super::cmd_kill_pane::cmd_kill_filter_id;
use crate::*;

pub static CMD_KILL_WINDOW_ENTRY: cmd_entry = cmd_entry {
    name: "kill-window",
    alias: Some("killw"),

    args: args_parse::new("af:t:", 0, 0, None),
    usage: "[-a] [-f filter] [-t target-window]",

    target: cmd_entry_flag::new(
        b't',
        cmd_find_type::CMD_FIND_WINDOW,
        cmd_find_flags::empty(),
    ),

    flags: cmd_flag::empty(),
    exec: CmdExec::Safe(cmd_kill_window_exec),
    source: cmd_entry_flag::zeroed(),
};

pub static CMD_UNLINK_WINDOW_ENTRY: cmd_entry = cmd_entry {
    name: "unlink-window",
    alias: Some("unlinkw"),

    args: args_parse::new("kt:", 0, 0, None),
    usage: "[-k] [-t target-window]",

    target: cmd_entry_flag::new(
        b't',
        cmd_find_type::CMD_FIND_WINDOW,
        cmd_find_flags::empty(),
    ),

    flags: cmd_flag::empty(),
    exec: CmdExec::Safe(cmd_kill_window_exec),
    source: cmd_entry_flag::zeroed(),
};

fn cmd_kill_window_exec(self_: &cmd, item: CmdqItemId) -> cmd_retval {
    let args = &self_.args;
    let target = cmdq_get_target_id(item);
    let (Some(wl), Some(s)) = (target.wl, target.s) else {
        return cmd_retval::CMD_RETURN_NORMAL;
    };
    let Some(w) = winlink_window(wl) else {
        return cmd_retval::CMD_RETURN_NORMAL;
    };
    let filter = args.flag_values(b'f').last().and_then(args_value::as_bytes);

    if filter.is_some() && !args.has(b'a') {
        cmdq_error_id!(item, "-f only valid with -a");
        return cmd_retval::CMD_RETURN_ERROR;
    }

    if std::ptr::eq(self_.entry, &raw const CMD_UNLINK_WINDOW_ENTRY) {
        if !args.has(b'k') && !session_is_linked(s, w) {
            cmdq_error_id!(item, "window only linked to one session");
            return cmd_retval::CMD_RETURN_ERROR;
        }
        server_unlink_window_id(s, wl);
        recalculate_sizes();
        return cmd_retval::CMD_RETURN_NORMAL;
    }

    if args.has(b'a') {
        return cmd_kill_window_all(item, s, wl, w, filter);
    }

    server_kill_window_id(w, true);
    cmd_retval::CMD_RETURN_NORMAL
}

/// Kill all windows except the target, or those of them for which `filter` is true.
fn cmd_kill_window_all(
    item: CmdqItemId,
    s: SessionId,
    wl: WinlinkId,
    w: WindowId,
    filter: Option<&[u8]>,
) -> cmd_retval {
    let mut kill_current = false;

    if winlink_previous_id(wl).is_none() && winlink_next_id(wl).is_none() {
        return cmd_retval::CMD_RETURN_NORMAL;
    }

    // Kill all windows except the current one.
    loop {
        let mut found = false;
        for loop_ in session_winlink_ids(s) {
            let Some(loop_w) = winlink_window(loop_) else {
                continue;
            };
            if loop_w != w && cmd_kill_filter_id(item, Some(s), Some(loop_), None, filter) {
                server_kill_window_id(loop_w, false);
                found = true;
                break;
            }
        }

        if !found {
            break;
        }
    }

    // If the current window appears in the session more than once, kill it as well if it
    // matches the filter.
    let mut found = 0;
    for loop_ in session_winlink_ids(s) {
        if winlink_window(loop_) == Some(w) {
            found += 1;
            if cmd_kill_filter_id(item, Some(s), Some(loop_), None, filter) {
                kill_current = true;
            }
        }
    }
    if kill_current && found > 1 {
        server_kill_window_id(w, false);
    }

    server_renumber_all();
    cmd_retval::CMD_RETURN_NORMAL
}
