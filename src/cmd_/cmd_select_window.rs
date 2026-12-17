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

pub static CMD_SELECT_WINDOW_ENTRY: cmd_entry = cmd_entry {
    name: "select-window",
    alias: Some("selectw"),

    args: args_parse::new("lnpTt:", 0, 0, None),
    usage: "[-lnpT] [-t target-window]",

    target: cmd_entry_flag::new(
        b't',
        cmd_find_type::CMD_FIND_WINDOW,
        cmd_find_flags::empty(),
    ),

    flags: cmd_flag::empty(),
    exec: CmdExec::Safe(cmd_select_window_exec),
    source: cmd_entry_flag::zeroed(),
};

pub static CMD_NEXT_WINDOW_ENTRY: cmd_entry = cmd_entry {
    name: "next-window",
    alias: Some("next"),

    args: args_parse::new("at:", 0, 0, None),
    usage: "[-a] [-t target-session]",

    target: cmd_entry_flag::new(
        b't',
        cmd_find_type::CMD_FIND_SESSION,
        cmd_find_flags::empty(),
    ),

    flags: cmd_flag::empty(),
    exec: CmdExec::Safe(cmd_select_window_exec),
    source: cmd_entry_flag::zeroed(),
};

pub static CMD_PREVIOUS_WINDOW_ENTRY: cmd_entry = cmd_entry {
    name: "previous-window",
    alias: Some("prev"),

    args: args_parse::new("at:", 0, 0, None),
    usage: "[-a] [-t target-session]",

    target: cmd_entry_flag::new(
        b't',
        cmd_find_type::CMD_FIND_SESSION,
        cmd_find_flags::empty(),
    ),

    flags: cmd_flag::empty(),
    exec: CmdExec::Safe(cmd_select_window_exec),
    source: cmd_entry_flag::zeroed(),
};

pub static CMD_LAST_WINDOW_ENTRY: cmd_entry = cmd_entry {
    name: "last-window",
    alias: Some("last"),

    args: args_parse::new("t:", 0, 0, None),
    usage: "[-t target-session]",

    target: cmd_entry_flag::new(
        b't',
        cmd_find_type::CMD_FIND_SESSION,
        cmd_find_flags::empty(),
    ),

    flags: cmd_flag::empty(),
    exec: CmdExec::Safe(cmd_select_window_exec),
    source: cmd_entry_flag::zeroed(),
};

fn cmd_select_window_exec(self_: &cmd, item: CmdqItemId) -> cmd_retval {
    let args = &self_.args;
    let c = cmdq_get_client_id(item);
    let target = cmdq_get_target_id(item);
    let Some(s) = target.s else {
        return cmd_retval::CMD_RETURN_NORMAL;
    };

    let next = std::ptr::eq(self_.entry, &raw const CMD_NEXT_WINDOW_ENTRY) || args.has(b'n');
    let previous =
        std::ptr::eq(self_.entry, &raw const CMD_PREVIOUS_WINDOW_ENTRY) || args.has(b'p');
    let last = std::ptr::eq(self_.entry, &raw const CMD_LAST_WINDOW_ENTRY) || args.has(b'l');

    // The session of the command is the current state for the commands after it, and for the hook.
    let from_session = || {
        let current = cmd_find_state::from_session(s, cmd_find_flags::empty());
        cmdq_set_current_id(item, current);
    };
    let fire_hook = || {
        let current = cmdq_get_current_id(item);
        cmdq_insert_hook_id(item, Some(&current), format_args!("after-select-window"));
    };

    if next || previous || last {
        let activity = args.has(b'a');
        #[expect(clippy::collapsible_else_if)]
        if next {
            if session_next_id(s, activity) != WindowMove::Moved {
                cmdq_error_id!(item, "no next window");
                return cmd_retval::CMD_RETURN_ERROR;
            }
        } else if previous {
            if session_previous_id(s, activity) != WindowMove::Moved {
                cmdq_error_id!(item, "no previous window");
                return cmd_retval::CMD_RETURN_ERROR;
            }
        } else {
            if session_last_id(s) != WindowMove::Moved {
                cmdq_error_id!(item, "no last window");
                return cmd_retval::CMD_RETURN_ERROR;
            }
        }
        from_session();
        server_redraw_session_id(s);
        fire_hook();
    } else {
        // If -T and select-window is invoked on same window as
        // current, switch to previous window.
        let wl = target.wl;
        if args.has(b'T') && wl.is_some() && wl == session_curw(s) {
            if session_last_id(s) != WindowMove::Moved {
                cmdq_error_id!(item, "no last window");
                return cmd_retval::CMD_RETURN_ERROR;
            }
            if cmdq_get_current_id(item).s == Some(s) {
                from_session();
            }
            server_redraw_session_id(s);
        } else if let Some(idx) = wl.and_then(winlink_idx)
            && session_select_id(s, idx) == WindowMove::Moved
        {
            from_session();
            server_redraw_session_id(s);
        }
        fire_hook();
    }
    if let Some(c) = c
        && with_state(|st| st.clients.with_any(c, |c| client_session_id(c).is_some())) == Some(true)
        && let Some(w) = session_curw(s).and_then(winlink_window)
    {
        window_set_latest_id(w, c);
    }
    recalculate_sizes();

    cmd_retval::CMD_RETURN_NORMAL
}
