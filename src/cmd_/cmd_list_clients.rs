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

const LIST_CLIENTS_TEMPLATE: &[u8] = b"#{client_name}: #{session_name} [#{client_width}x#{client_height} #{client_termname}] #{?#{!=:#{client_uid},#{uid}},[user #{?client_user,#{client_user},#{client_uid},}] ,}#{?client_flags,(,}#{client_flags}#{?client_flags,),}";

pub static CMD_LIST_CLIENTS_ENTRY: cmd_entry = cmd_entry {
    name: "list-clients",
    alias: Some("lsc"),

    args: args_parse::new("F:f:O:rt:", 0, 0, None),
    usage: "[-r] [-F format] [-f filter] [-O order] [-t target-session]",

    target: cmd_entry_flag::new(
        b't',
        cmd_find_type::CMD_FIND_SESSION,
        cmd_find_flags::empty(),
    ),

    flags: cmd_flag::CMD_READONLY.union(cmd_flag::CMD_AFTERHOOK),
    exec: CmdExec::Safe(cmd_list_clients_exec),
    source: cmd_entry_flag::zeroed(),
};

fn cmd_list_clients_exec(self_: &cmd, item: CmdqItemId) -> cmd_retval {
    let args = &self_.args;
    let s = if args.has(b't') {
        cmdq_get_target_id(item).s
    } else {
        None
    };
    let c = cmdq_get_client_id(item);

    let template = args
        .flag_values(b'F')
        .last()
        .and_then(args_value::as_bytes)
        .unwrap_or(LIST_CLIENTS_TEMPLATE);
    let filter = args.flag_values(b'f').last().and_then(args_value::as_bytes);

    let Some(sort_crit) = sort_criteria_of_args_checked(args, item) else {
        return cmd_retval::CMD_RETURN_ERROR;
    };

    // tmux 3.8 sets line to the place in the list of all the clients, also for the clients that
    // are not listed.
    for (idx, tc) in sort_get_client_ids(&sort_crit).into_iter().enumerate() {
        let session = client_flags_and_session(tc).and_then(|(_, session)| session);
        if session.is_none() || (s.is_some() && s != session) {
            continue;
        }

        let mut ft = FormatTree::new(c, Some(item), FORMAT_NONE, format_flags::empty());
        ft.add("line", idx);
        ft.defaults(Some(tc), None, None, None);

        if filter.is_none_or(|filter| format_true_bytes(&ft.expand(filter))) {
            cmdq_print_bytes_id(item, &ft.expand(template));
        }
    }

    cmd_retval::CMD_RETURN_NORMAL
}
