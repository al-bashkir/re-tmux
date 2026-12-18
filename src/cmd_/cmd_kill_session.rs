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
    exec: CmdExec::Safe(cmd_kill_session_exec),
};

fn cmd_kill_session_exec(self_: &cmd, item: CmdqItemId) -> cmd_retval {
    let args = &self_.args;
    let Some(s) = cmdq_get_target_id(item).s else {
        return cmd_retval::CMD_RETURN_NORMAL;
    };
    let filter = args.flag_values(b'f').last().and_then(args_value::as_bytes);

    if filter.is_some() && (!args.has(b'a') || args.has(b'C')) {
        cmdq_error_id!(item, "-f only valid with -a");
        return cmd_retval::CMD_RETURN_ERROR;
    }

    if args.has(b'C') {
        for wl in session_winlink_ids(s) {
            if let Some(w) = winlink_window(wl) {
                with_state(|st| {
                    st.windows
                        .with_mut_any(w, |w| w.flags &= !WINDOW_ALERTFLAGS)
                });
            }
            with_state(|st| {
                st.winlinks
                    .with_mut(wl, |wl| wl.flags &= !WINLINK_ALERTFLAGS)
            });
        }
        server_redraw_session_id(s);
    } else if args.has(b'a') {
        return cmd_kill_session_all(item, s, filter);
    } else if let Some(group) = session_group_of(s).filter(|_| args.has(b'g')) {
        // The iterator has the next session before the current one is destroyed.
        for sloop in session_group_session_ids(&group) {
            server_destroy_session_id(sloop);
            session_destroy_id(sloop, true, "cmd_kill_session_exec");
        }
    } else {
        server_destroy_session_id(s);
        session_destroy_id(s, true, "cmd_kill_session_exec");
    }
    cmd_retval::CMD_RETURN_NORMAL
}

/// Kill all sessions except the target, or those of them for which `filter` is true.
fn cmd_kill_session_all(item: CmdqItemId, s: SessionId, filter: Option<&[u8]>) -> cmd_retval {
    for sloop in all_session_ids() {
        if sloop == s {
            continue;
        }
        if !cmd_kill_filter_id(item, Some(sloop), None, None, filter) {
            continue;
        }
        server_destroy_session_id(sloop);
        session_destroy_id(sloop, true, "cmd_kill_session_exec");
    }
    cmd_retval::CMD_RETURN_NORMAL
}
