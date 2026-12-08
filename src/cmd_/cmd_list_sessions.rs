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

pub static CMD_LIST_SESSIONS_ENTRY: cmd_entry = cmd_entry {
    name: "list-sessions",
    alias: Some("ls"),

    args: args_parse::new("F:f:O:r", 0, 0, None),
    usage: "[-r] [-F format] [-f filter] [-O order]",

    flags: cmd_flag::CMD_AFTERHOOK,
    exec: CmdExec::Safe(cmd_list_sessions_exec),
    source: cmd_entry_flag::zeroed(),
    target: cmd_entry_flag::zeroed(),
};

const LIST_SESSIONS_TEMPLATE: &[u8] = b"#{session_name}: #{session_windows} windows (created #{t:session_created})#{?session_grouped, (group ,}#{session_group}#{?session_grouped,),}#{?session_attached, (attached),}";

fn cmd_list_sessions_exec(self_: &cmd, item: CmdqItemId) -> cmd_retval {
    let args = &self_.args;
    let c = cmdq_get_client_id(item);

    let template = args
        .flag_values(b'F')
        .last()
        .and_then(args_value::as_bytes)
        .unwrap_or(LIST_SESSIONS_TEMPLATE);
    let filter = args.flag_values(b'f').last().and_then(args_value::as_bytes);

    let Some(sort_crit) = sort_criteria_of_args_checked(args, item) else {
        return cmd_retval::CMD_RETURN_ERROR;
    };

    for (n, s) in sort_get_session_ids(&sort_crit).into_iter().enumerate() {
        let mut ft = FormatTree::new(c, Some(item), FORMAT_NONE, format_flags::empty());
        ft.add("line", n);
        ft.defaults(c, Some(s), None, None);

        if filter.is_none_or(|filter| format_true_bytes(&ft.expand(filter))) {
            cmdq_print_bytes_id(item, &ft.expand(template));
        }
    }

    cmd_retval::CMD_RETURN_NORMAL
}
