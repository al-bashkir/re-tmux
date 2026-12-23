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

const LIST_WINDOWS_TEMPLATE: &[u8] = b"#{window_index}: #{window_name}#{window_raw_flags} (#{window_panes} panes) [#{window_width}x#{window_height}] [layout #{window_layout}] #{window_id}#{?window_active, (active),}";
const LIST_WINDOWS_WITH_SESSION_TEMPLATE: &[u8] = b"#{session_name}:#{window_index}: #{window_name}#{window_raw_flags} (#{window_panes} panes) [#{window_width}x#{window_height}] ";

pub static CMD_LIST_WINDOWS_ENTRY: cmd_entry = cmd_entry {
    name: "list-windows",
    alias: Some("lsw"),

    args: args_parse::new("aF:f:O:rt:", 0, 0, None),
    usage: "[-ar] [-F format] [-f filter] [-O order] [-t target-session]",

    target: cmd_entry_flag::new(
        b't',
        cmd_find_type::CMD_FIND_SESSION,
        cmd_find_flags::empty(),
    ),

    flags: cmd_flag::CMD_AFTERHOOK,
    exec: CmdExec::Safe(cmd_list_windows_exec),
    source: cmd_entry_flag::zeroed(),
};

fn cmd_list_windows_exec(self_: &cmd, item: CmdqItemId) -> cmd_retval {
    let args = &self_.args;
    let target = cmdq_get_target_id(item);
    let c = cmdq_get_client_id(item);

    let template = args.flag_values(b'F').last().and_then(args_value::as_bytes);
    let filter = args.flag_values(b'f').last().and_then(args_value::as_bytes);

    let Some(sort_crit) = sort_criteria_of_args_checked(args, item) else {
        return cmd_retval::CMD_RETURN_ERROR;
    };

    let (template, l) = if args.has(b'a') {
        (
            template.unwrap_or(LIST_WINDOWS_WITH_SESSION_TEMPLATE),
            sort_get_winlink_ids(&sort_crit),
        )
    } else {
        (
            template.unwrap_or(LIST_WINDOWS_TEMPLATE),
            target
                .s
                .map_or_default(|s| sort_get_winlink_ids_session(s, &sort_crit)),
        )
    };

    // tmux 3.8 sets line to the count of the list, not the index.
    let n = l.len();
    for wl in l {
        let mut ft = FormatTree::new(c, Some(item), FORMAT_NONE, format_flags::empty());
        ft.add("line", n);
        ft.defaults(c, winlink_session(wl), Some(wl), None);

        if filter.is_none_or(|filter| format_true_bytes(&ft.expand(filter))) {
            cmdq_print_bytes_id(item, &ft.expand(template));
        }
    }

    cmd_retval::CMD_RETURN_NORMAL
}
