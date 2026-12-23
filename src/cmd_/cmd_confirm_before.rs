// Copyright (c) 2009 Tiago Cunha <me@tiagocunha.org>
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

use std::cell::Cell;
use std::rc::Rc;

use crate::*;

pub static CMD_CONFIRM_BEFORE_ENTRY: cmd_entry = cmd_entry {
    name: "confirm-before",
    alias: Some("confirm"),

    args: args_parse::new("bc:p:t:y", 1, 1, Some(cmd_confirm_before_args_parse)),
    usage: "[-by] [-c confirm-key] [-p prompt] [-t target-client] command",

    flags: cmd_flag::CMD_CLIENT_TFLAG,
    exec: CmdExec::Safe(cmd_confirm_before_exec),
    source: cmd_entry_flag::zeroed(),
    target: cmd_entry_flag::zeroed(),
};

/// What the prompt keeps for its callbacks. The prompt owns it (as its handler) until it goes.
struct cmd_confirm_before_data {
    /// The item that waits for the answer (none with -b, and none once it went on).
    item: Cell<Option<CmdqItemId>>,
    /// The commands that the answer yes runs.
    cmdlist: Rc<cmd_list>,
    confirm_key: u8,
    default_yes: bool,
}

fn cmd_confirm_before_args_parse(_: &args, _: u32) -> args_parse_type {
    args_parse_type::ARGS_PARSE_COMMANDS_OR_STRING
}

fn cmd_confirm_before_exec(self_: &cmd, item: CmdqItemId) -> cmd_retval {
    let args = &self_.args;
    let Some(tc) = cmdq_get_target_client_id(item) else {
        return cmd_retval::CMD_RETURN_ERROR;
    };
    let target = cmdq_get_target_id(item);
    let wait = !args.has(b'b');

    let Some(cmdlist) = args_command_state::make_now(self_, item, 0, true) else {
        return cmd_retval::CMD_RETURN_ERROR;
    };

    let confirm_key = match args.flag_values(b'c').last().and_then(args_value::as_bytes) {
        Some(&[key]) if (32..127).contains(&key) => key,
        Some(_) => {
            cmdq_error_id!(item, "invalid confirm key");
            return cmd_retval::CMD_RETURN_ERROR;
        }
        None => b'y',
    };

    let prompt = match args.flag_values(b'p').last().and_then(args_value::as_bytes) {
        Some(prompt) => [prompt, b" "].concat(),
        // An empty command (confirm-before '') has no first command: tmux 3.8 reads a null
        // pointer there and the server stops. Later tmux gives the prompt without a name.
        None => match cmdlist.cmds.first() {
            Some(first) => format!(
                "Confirm '{}'? ({}/n) ",
                first.entry.name, confirm_key as char
            )
            .into_bytes(),
            None => format!("Confirm? ({}/n) ", confirm_key as char).into_bytes(),
        },
    };

    let handler = Rc::new(cmd_confirm_before_data {
        item: Cell::new(wait.then_some(item)),
        cmdlist,
        confirm_key,
        default_yes: args.has(b'y'),
    });
    status_prompt_set(
        tc,
        Some(target),
        &prompt,
        b"",
        handler,
        prompt_flags::PROMPT_SINGLE,
        prompt_type::PROMPT_TYPE_COMMAND,
    );

    if !wait {
        return cmd_retval::CMD_RETURN_NORMAL;
    }
    cmdq_set_prompt_id(item);
    cmd_retval::CMD_RETURN_WAIT
}

impl PromptHandler for cmd_confirm_before_data {
    fn input(
        &self,
        client: Option<ClientId>,
        answer: Option<&[u8]>,
        _key: prompt_key_result,
    ) -> prompt_result {
        let item = self.item.get();
        let mut retcode: i32 = 1;

        'out: {
            if client
                .and_then(client_flags_and_session)
                .is_none_or(|(flags, _)| flags.intersects(client_flag::DEAD))
            {
                break 'out;
            }

            let Some(answer) = answer else {
                break 'out;
            };
            let first = answer.first().copied().unwrap_or(b'\0');
            if first != self.confirm_key && (first != b'\r' || !self.default_yes) {
                break 'out;
            }
            retcode = 0;

            match item {
                None => {
                    let new_item = cmdq_new_commands(&self.cmdlist, None);
                    cmdq_append_id(client, new_item);
                }
                Some(item) => {
                    let state = cmdq_get_state_id(item);
                    let new_item = cmdq_new_commands(&self.cmdlist, state.as_ref());
                    cmdq_insert_after_id(item, new_item);
                }
            }
        }

        // out:
        self.finish(retcode);
        prompt_result::PROMPT_CLOSE
    }
}

impl cmd_confirm_before_data {
    /// Let the waiting item go on, once.
    fn finish(&self, retcode: i32) {
        let Some(item) = self.item.take() else {
            return;
        };
        // A client that has no session (a command client) gets the status as its exit status.
        if let Some(owner) = cmdq_get_client_id(item) {
            with_state(|st| {
                st.clients.with_mut_any(owner, |c| {
                    if c.session.is_none() {
                        c.retval = retcode;
                    }
                })
            });
        }
        cmdq_continue_id(item);
    }
}

/// A prompt that is freed with no answer (its client detaches or goes, another prompt replaces it)
/// must not leave the command waiting.
impl Drop for cmd_confirm_before_data {
    fn drop(&mut self) {
        self.finish(1);
    }
}
