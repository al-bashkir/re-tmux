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

pub static CMD_SWAP_WINDOW_ENTRY: cmd_entry = cmd_entry {
    name: "swap-window",
    alias: Some("swapw"),

    args: args_parse::new("ds:t:", 0, 0, None),
    usage: "[-d] [-s src-window] [-t dst-window]",

    source: cmd_entry_flag::new(
        b's',
        cmd_find_type::CMD_FIND_WINDOW,
        cmd_find_flags::CMD_FIND_DEFAULT_MARKED,
    ),
    target: cmd_entry_flag::new(
        b't',
        cmd_find_type::CMD_FIND_WINDOW,
        cmd_find_flags::empty(),
    ),

    flags: cmd_flag::CMD_AFTERHOOK,
    exec: CmdExec::Safe(cmd_swap_window_exec),
};

fn cmd_swap_window_exec(self_: &cmd, item: CmdqItemId) -> cmd_retval {
    let source = cmdq_get_source_id(item);
    let target = cmdq_get_target_id(item);
    let (Some(src), Some(dst), Some(wl_src), Some(wl_dst)) =
        (source.s, target.s, source.wl, target.wl)
    else {
        return cmd_retval::CMD_RETURN_NORMAL;
    };

    let sg_src = session_group_of(src);
    let sg_dst = session_group_of(dst);

    if src != dst && sg_src.is_some() && sg_dst.is_some() && sg_src == sg_dst {
        cmdq_error_id!(item, "can't move window, sessions are grouped");
        return cmd_retval::CMD_RETURN_ERROR;
    }

    if winlink_window(wl_dst) == winlink_window(wl_src) {
        return cmd_retval::CMD_RETURN_NORMAL;
    }

    winlink_swap_windows_id(wl_dst, wl_src);

    // The mark goes with the window: it names the winlink that has the window now.
    let mut marked = marked_state();
    if marked.wl == Some(wl_src) {
        marked.wl = Some(wl_dst);
        set_marked_state(marked);
    }
    if self_.args.has(b'd') {
        if let Some(idx) = winlink_idx(wl_dst) {
            session_select_id(dst, idx);
        }
        if src != dst
            && let Some(idx) = winlink_idx(wl_src)
        {
            session_select_id(src, idx);
        }
    }
    session_group_synchronize_from(src);
    server_redraw_session_group_id(src);
    if src != dst {
        session_group_synchronize_from(dst);
        server_redraw_session_group_id(dst);
    }
    recalculate_sizes();
    persist_dirty();

    cmd_retval::CMD_RETURN_NORMAL
}
