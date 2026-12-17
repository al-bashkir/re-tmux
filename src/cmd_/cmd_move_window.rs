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
#![forbid(unsafe_code)]

use crate::*;

pub static CMD_MOVE_WINDOW_ENTRY: cmd_entry = cmd_entry {
    name: "move-window",
    alias: Some("movew"),

    args: args_parse::new("abdkrs:t:", 0, 0, None),
    usage: "[-abdkr] [-s src-window] [-t dst-window]",

    source: cmd_entry_flag::new(
        b's',
        cmd_find_type::CMD_FIND_WINDOW,
        cmd_find_flags::empty(),
    ),

    flags: cmd_flag::empty(),
    exec: CmdExec::Safe(cmd_move_window_exec),
    target: cmd_entry_flag::zeroed(),
};

pub static CMD_LINK_WINDOW_ENTRY: cmd_entry = cmd_entry {
    name: "link-window",
    alias: Some("linkw"),

    args: args_parse::new("abdks:t:", 0, 0, None),
    usage: "[-abdk] [-s src-window] [-t dst-window]",

    source: cmd_entry_flag::new(
        b's',
        cmd_find_type::CMD_FIND_WINDOW,
        cmd_find_flags::empty(),
    ),

    flags: cmd_flag::empty(),
    exec: CmdExec::Safe(cmd_move_window_exec),
    target: cmd_entry_flag::zeroed(),
};

fn cmd_move_window_exec(self_: &cmd, item: CmdqItemId) -> cmd_retval {
    let args = &self_.args;
    let source = cmdq_get_source_id(item);
    let mut target = cmd_find_state::default();
    let tflag = args.flag_values(b't').last().and_then(args_value::as_bytes);

    if args.has(b'r') {
        if target.find_target(
            item,
            tflag,
            cmd_find_type::CMD_FIND_SESSION,
            cmd_find_flags::CMD_FIND_QUIET,
        ) != 0
        {
            return cmd_retval::CMD_RETURN_ERROR;
        }

        if let Some(s) = target.s {
            session_renumber_windows(s);
            recalculate_sizes();
            server_status_session_id(s);
        }

        return cmd_retval::CMD_RETURN_NORMAL;
    }
    if target.find_target(
        item,
        tflag,
        cmd_find_type::CMD_FIND_WINDOW,
        cmd_find_flags::CMD_FIND_WINDOW_INDEX,
    ) != 0
    {
        return cmd_retval::CMD_RETURN_ERROR;
    }
    let (Some(src), Some(wl), Some(dst)) = (source.s, source.wl, target.s) else {
        return cmd_retval::CMD_RETURN_ERROR;
    };
    let mut idx = target.idx;

    let kflag = args.has(b'k');
    let dflag = args.has(b'd');
    let sflag = args.has(b's');

    let before = args.has(b'b');
    if args.has(b'a') || before {
        idx = winlink_shuffle_up_id(dst, target.wl.or_else(|| session_curw(dst)), before);
        if idx == -1 {
            return cmd_retval::CMD_RETURN_ERROR;
        }
    }

    if let Err(cause) = server_link_window_id(src, wl, dst, idx, kflag, !dflag) {
        cmdq_error_bytes_id(item, &cause);
        return cmd_retval::CMD_RETURN_ERROR;
    }
    if std::ptr::eq(self_.entry, &raw const CMD_MOVE_WINDOW_ENTRY) {
        server_unlink_window_id(src, wl);
    }

    // Renumber the winlinks in the src session only, the destination
    // session already has the correct winlink id to us, either
    // automatically or specified by -s. The session can be gone now, if the
    // window was its last one.
    if !sflag && session_number_option(src, "renumber-windows").is_some_and(|n| n != 0) {
        session_renumber_windows(src);
    }

    recalculate_sizes();

    cmd_retval::CMD_RETURN_NORMAL
}
