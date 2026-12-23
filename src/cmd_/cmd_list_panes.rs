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
#![forbid(unsafe_code)]

use crate::*;

pub static CMD_LIST_PANES_ENTRY: cmd_entry = cmd_entry {
    name: "list-panes",
    alias: Some("lsp"),

    args: args_parse::new("aF:f:O:rst:", 0, 0, None),
    usage: "[-asr] [-F format] [-f filter] [-O order] [-t target-window]",

    target: cmd_entry_flag::new(
        b't',
        cmd_find_type::CMD_FIND_WINDOW,
        cmd_find_flags::empty(),
    ),

    flags: cmd_flag::CMD_AFTERHOOK,
    exec: CmdExec::Safe(cmd_list_panes_exec),
    source: cmd_entry_flag::zeroed(),
};

/// The default template of a list of panes: the same after its first part, which tells the pane
/// apart in the list of a window, of a session, or of the server.
macro_rules! list_panes_template {
    ($first:literal) => {
        concat!(
            $first,
            "[#{pane_width}x#{pane_height}",
            "#{?pane_floating_flag, ",
            "#{pane_x}#,#{pane_y}#,#{pane_z}}] [history ",
            "#{history_size}/#{history_limit}, ",
            "#{history_bytes} bytes] #{pane_id}",
            "#{?pane_active, (active),}#{?pane_dead, (dead),}"
        )
        .as_bytes()
    };
}

/// What the list shows: the panes of a window, of a session, or of all the sessions.
#[derive(Clone, Copy)]
enum ListPanes {
    Window,
    Session,
    Server,
}

fn cmd_list_panes_exec(self_: &cmd, item: CmdqItemId) -> cmd_retval {
    let args = &self_.args;
    let target = cmdq_get_target_id(item);

    if sort_criteria_of_args_checked(args, item).is_none() {
        return cmd_retval::CMD_RETURN_ERROR;
    }

    if args.has(b'a') {
        cmd_list_panes_server(self_, item);
    } else if args.has(b's') {
        if let Some(s) = target.s {
            cmd_list_panes_session(self_, s, item, ListPanes::Session);
        }
    } else if let (Some(s), Some(wl)) = (target.s, target.wl) {
        cmd_list_panes_window(self_, s, wl, item, ListPanes::Window);
    }

    cmd_retval::CMD_RETURN_NORMAL
}

fn cmd_list_panes_server(self_: &cmd, item: CmdqItemId) {
    for s in all_session_ids() {
        cmd_list_panes_session(self_, s, item, ListPanes::Server);
    }
}

fn cmd_list_panes_session(self_: &cmd, s: SessionId, item: CmdqItemId, kind: ListPanes) {
    for wl in session_winlink_ids(s) {
        cmd_list_panes_window(self_, s, wl, item, kind);
    }
}

fn cmd_list_panes_window(
    self_: &cmd,
    s: SessionId,
    wl: WinlinkId,
    item: CmdqItemId,
    kind: ListPanes,
) {
    let args = &self_.args;
    let c = cmdq_get_client_id(item);

    let template = args
        .flag_values(b'F')
        .last()
        .and_then(args_value::as_bytes)
        .unwrap_or(match kind {
            ListPanes::Window => list_panes_template!("#{pane_index}: "),
            ListPanes::Session => list_panes_template!("#{window_index}.#{pane_index}: "),
            ListPanes::Server => {
                list_panes_template!("#{session_name}:#{window_index}.#{pane_index}: ")
            }
        });
    let filter = args.flag_values(b'f').last().and_then(args_value::as_bytes);

    let sort_crit = sort_criteria_of_args(args);

    let Some(w) = winlink_window(wl) else {
        return;
    };
    let l = sort_get_pane_ids_window(w, &sort_crit);
    // tmux 3.8 sets line to the count of the list, not the index.
    let n = l.len();
    for wp in l {
        let mut ft = FormatTree::new(c, Some(item), FORMAT_NONE, format_flags::empty());
        ft.add("line", n);
        ft.defaults(c, Some(s), Some(wl), Some(wp));

        if filter.is_none_or(|filter| format_true_bytes(&ft.expand(filter))) {
            cmdq_print_bytes_id(item, &ft.expand(template));
        }
    }
}
