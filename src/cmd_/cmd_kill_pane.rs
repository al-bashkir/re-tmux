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

use crate::*;

pub static CMD_KILL_PANE_ENTRY: cmd_entry = cmd_entry {
    name: "kill-pane",
    alias: Some("killp"),

    args: args_parse::new("af:t:", 0, 0, None),
    usage: "[-a] [-f filter] [-t target-pane]",

    target: cmd_entry_flag::new(b't', cmd_find_type::CMD_FIND_PANE, cmd_find_flags::empty()),

    flags: cmd_flag::CMD_AFTERHOOK,
    exec: CmdExec::Safe(cmd_kill_pane_exec),
    source: cmd_entry_flag::zeroed(),
};

fn cmd_kill_pane_exec(self_: &cmd, item: CmdqItemId) -> cmd_retval {
    let args = &self_.args;
    let target = cmdq_get_target_id(item);
    let filter = args.flag_values(b'f').last().and_then(args_value::as_bytes);

    if filter.is_some() && !args.has(b'a') {
        cmdq_error_id!(item, "-f only valid with -a");
        return cmd_retval::CMD_RETURN_ERROR;
    }

    if args.has(b'a') {
        let (Some(s), Some(wl)) = (target.s, target.wl) else {
            return cmd_retval::CMD_RETURN_NORMAL;
        };
        return cmd_kill_pane_all(item, s, wl, target.wp, filter);
    }

    let Some(wp) = target.wp else {
        cmdq_error_id!(item, "no active pane to kill");
        return cmd_retval::CMD_RETURN_ERROR;
    };
    server_kill_pane_id(wp);
    cmd_retval::CMD_RETURN_NORMAL
}

/// Kill all panes except the target, or those of them for which `filter` is true.
fn cmd_kill_pane_all(
    item: CmdqItemId,
    s: SessionId,
    wl: WinlinkId,
    wp: Option<PaneId>,
    filter: Option<&[u8]>,
) -> cmd_retval {
    let Some(w) = winlink_window(wl) else {
        return cmd_retval::CMD_RETURN_NORMAL;
    };

    server_unzoom_window_id(w);
    for loopwp in window_pane_ids_of(w, PaneList::Panes) {
        if Some(loopwp) == wp {
            continue;
        }
        if !cmd_kill_filter_id(item, Some(s), Some(wl), Some(loopwp), filter) {
            continue;
        }
        server_client_remove_pane_id(loopwp);
        layout_close_pane(loopwp);
        window_remove_pane_id(w, loopwp);
    }
    server_redraw_window_id(w);
    cmd_retval::CMD_RETURN_NORMAL
}

/// True if there is no filter or the filter format is true for the session, window and pane (the
/// window and pane may be none). C has one copy of this per kill command.
pub fn cmd_kill_filter_id(
    item: CmdqItemId,
    s: Option<SessionId>,
    wl: Option<WinlinkId>,
    wp: Option<PaneId>,
    filter: Option<&[u8]>,
) -> bool {
    let Some(filter) = filter else {
        return true;
    };

    let mut ft = FormatTree::new(
        cmdq_get_client_id(item),
        Some(item),
        FORMAT_NONE,
        format_flags::empty(),
    );
    ft.defaults(None, s, wl, wp);

    // The result is true if it is not empty and not "0" (`format_true`).
    let expanded = ft.expand(filter);
    !expanded.is_empty() && expanded != b"0"
}

/// `cmd_kill_filter_id` (adapter for the commands that have pointers).
///
/// # Safety
/// `item` points to an item in the table, `s`, `wl` and `wp` are null or point to live objects,
/// and `filter` is null or a C string.
pub unsafe fn cmd_kill_filter(
    item: *mut cmdq_item,
    s: *mut session,
    wl: *mut winlink,
    wp: *mut window_pane,
    filter: *const u8,
) -> bool {
    // SAFETY: as the caller says.
    unsafe {
        cmd_kill_filter_id(
            cmdq_item_id_of(item),
            (!s.is_null()).then(|| session_id_of(s)),
            (!wl.is_null()).then(|| winlink_id_of(wl)),
            (!wp.is_null()).then(|| pane_id_of(wp)),
            (!filter.is_null()).then(|| CStr::from_ptr(filter.cast()).to_bytes()),
        )
    }
}
