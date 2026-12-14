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

const SHOW_MESSAGES_TEMPLATE: &[u8] = b"#{t/p:message_time}: #{message_text}";

pub static CMD_SHOW_MESSAGES_ENTRY: cmd_entry = cmd_entry {
    name: "show-messages",
    alias: Some("showmsgs"),

    args: args_parse::new("JTt:", 0, 0, None),
    usage: "[-JT] [-t target-client]",

    flags: cmd_flag::CMD_AFTERHOOK
        .union(cmd_flag::CMD_CLIENT_TFLAG)
        .union(cmd_flag::CMD_CLIENT_CANFAIL),
    exec: CmdExec::Safe(cmd_show_messages_exec),
    source: cmd_entry_flag::zeroed(),
    target: cmd_entry_flag::zeroed(),
};

/// The lines for the terminals of the clients (all of them, or with -t the one of the target
/// client), the newest terminal first. Nothing is printed inside the walk of the clients.
fn cmd_show_messages_terminal_lines(args: &args, item: CmdqItemId) -> Vec<String> {
    let tc = cmdq_get_target_client_id(item);

    // For each terminal: its number in the order of creation, the end of its first line and the
    // lines of its capabilities. The client has the terminal while its tty is open.
    let mut terms: Vec<(u64, String, Vec<String>)> = Vec::new();
    for c in all_client_ids() {
        if args.has(b't') && tc.is_some_and(|tc| tc != c) {
            continue;
        }
        let term = with_client(c, |client| {
            let term = client.tty.term.as_deref()?;
            let first = format!(
                "{} for {}, flags=0x{:x}:",
                _b(&term.name),
                _b(client_name_of(&client.name)),
                term.flags,
            );
            let codes = (0..tty_term_ncodes())
                .filter_map(|i| tty_code_code::try_from(i).ok())
                .map(|code| format!("{}", _b(&term.describe(code))))
                .collect();
            Some((term.seq, first, codes))
        })
        .flatten();
        terms.extend(term);
    }
    terms.sort_by_key(|term| std::cmp::Reverse(term.0));

    let mut lines = Vec::new();
    for (n, (_, first, codes)) in terms.into_iter().enumerate() {
        lines.push(format!("Terminal {n}: {first}"));
        lines.extend(codes);
    }
    lines
}

fn cmd_show_messages_exec(self_: &cmd, item: CmdqItemId) -> cmd_retval {
    let args = &self_.args;

    let mut done = false;
    let mut blank = false;
    if args.has(b'T') {
        let lines = cmd_show_messages_terminal_lines(args, item);
        // An empty line goes between the terminals and the jobs, if there are terminals.
        blank = !lines.is_empty();
        for line in lines {
            cmdq_print_id!(item, "{}", line);
        }
        done = true;
    }
    if args.has(b'J') {
        job_print_summary(item, blank);
        done = true;
    }
    if done {
        return cmd_retval::CMD_RETURN_NORMAL;
    }

    let mut ft = FormatTree::from_target(item);

    // The messages are copied first: the expand of the format does not run with the log open.
    for msg in crate::server::server_messages() {
        // The text has no NUL byte: the log cuts it there.
        let text = if msg.msg.contains(&0) {
            &[][..]
        } else {
            &msg.msg
        };
        ft.add_bytes("message_text", text);
        ft.add("message_number", msg.msg_num);
        ft.add_tv("message_time", &msg.msg_time);

        cmdq_print_bytes_id(item, &ft.expand(SHOW_MESSAGES_TEMPLATE));
    }

    cmd_retval::CMD_RETURN_NORMAL
}
