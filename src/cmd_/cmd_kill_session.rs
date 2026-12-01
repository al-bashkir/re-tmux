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
use super::cmd_kill_pane::cmd_kill_filter;
use crate::compat::tree::rb_foreach;
use crate::*;

pub static CMD_KILL_SESSION_ENTRY: cmd_entry = cmd_entry {
    name: "kill-session",
    alias: None,

    args: args_parse::new("aCgf:t:", 0, 0, None),
    usage: "[-aCg] [-f filter] [-t target-session]",

    target: cmd_entry_flag::new(
        b't',
        cmd_find_type::CMD_FIND_SESSION,
        cmd_find_flags::empty(),
    ),
    source: cmd_entry_flag::zeroed(),

    flags: cmd_flag::empty(),
    exec: cmd_kill_session_exec,
};

unsafe fn cmd_kill_session_exec(self_: *mut cmd, item: *mut cmdq_item) -> cmd_retval {
    unsafe {
        let args = cmd_get_args(self_);
        let target = cmdq_get_target(item);
        let s = (*target).s;
        let filter = args_get_(args, 'f');

        if !filter.is_null() && (!args_has(args, 'a') || args_has(args, 'C')) {
            cmdq_error!(item, "-f only valid with -a");
            return cmd_retval::CMD_RETURN_ERROR;
        }

        if args_has(args, 'C') {
            for wl in rb_foreach(&raw mut (*s).windows).map(NonNull::as_ptr) {
                (*(*wl).window).flags &= !WINDOW_ALERTFLAGS;
                (*wl).flags &= !WINLINK_ALERTFLAGS;
            }
            server_redraw_session(s);
        } else if args_has(args, 'a') {
            return cmd_kill_session_all(item, filter);
        } else if let Some(sg) =
            NonNull::new(session_group_contains(s)).filter(|_| args_has(args, 'g'))
        {
            // The iterator has the next session before the current one is destroyed.
            for sloop in tailq_foreach(&raw mut (*sg.as_ptr()).sessions).map(NonNull::as_ptr) {
                server_destroy_session(sloop);
                session_destroy(sloop, 1, c!("cmd_kill_session_exec"));
            }
        } else {
            server_destroy_session(s);
            session_destroy(s, 1, c!("cmd_kill_session_exec"));
        }
        cmd_retval::CMD_RETURN_NORMAL
    }
}

/// Kill all sessions except the target, or those of them for which `filter` is true.
unsafe fn cmd_kill_session_all(item: *mut cmdq_item, filter: *const u8) -> cmd_retval {
    unsafe {
        let s = (*cmdq_get_target(item)).s;

        for sloop in rb_foreach(&raw mut SESSIONS).map(NonNull::as_ptr) {
            if sloop == s {
                continue;
            }
            if !cmd_kill_filter(item, sloop, null_mut(), null_mut(), filter) {
                continue;
            }
            server_destroy_session(sloop);
            session_destroy(sloop, 1, c!("cmd_kill_session_exec"));
        }
        cmd_retval::CMD_RETURN_NORMAL
    }
}
