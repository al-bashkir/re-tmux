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

#![deny(clippy::undocumented_unsafe_blocks)]

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use crate::*;

pub static CMD_COMMAND_PROMPT_ENTRY: cmd_entry = cmd_entry {
    name: "command-prompt",
    alias: None,

    args: args_parse::new(
        "1CbeFiklI:NPp:t:T:",
        0,
        1,
        Some(cmd_command_prompt_args_parse),
    ),
    usage: "[-1CbeFiklNP] [-I inputs] [-p prompts] [-t target-client] [-T prompt-type] [template]",

    flags: cmd_flag::CMD_CLIENT_TFLAG,
    exec: CmdExec::Safe(cmd_command_prompt_exec),
    source: cmd_entry_flag::zeroed(),
    target: cmd_entry_flag::zeroed(),
};

/// One prompt of the list: its text and its input (none: no input at all, as C passes a null
/// pointer with -l and no -I). Both end at their first NUL byte.
struct cmd_command_prompt_prompt {
    input: Option<Vec<u8>>,
    prompt: Vec<u8>,
}

/// What the prompt keeps for its callbacks. The prompt owns it (as its handler) until it goes: the
/// drop is the free callback.
struct cmd_command_prompt_cdata {
    /// The item that waits for the answers (none with -b or -i).
    item: Cell<Option<CmdqItemId>>,
    /// The state that makes the commands from the template and the answers.
    state: RefCell<args_command_state<'static>>,

    flags: prompt_flags,
    prompt_type: prompt_type,

    /// The id of the pane that has the prompt (-P): the pane is looked up when it is used.
    wp_id: Option<u32>,

    prompts: Vec<cmd_command_prompt_prompt>,
    current: Cell<usize>,

    /// The answers so far.
    argv: RefCell<Vec<Vec<u8>>>,
}

/// A C string from bytes: the bytes up to the first NUL.
pub(crate) fn c_string(bytes: &[u8]) -> CString {
    CString::new(until_nul(bytes)).unwrap_or_default()
}

fn cmd_command_prompt_args_parse(_args: &args, _idx: u32) -> args_parse_type {
    args_parse_type::ARGS_PARSE_COMMANDS_OR_STRING
}

fn cmd_command_prompt_exec(self_: &cmd, item: CmdqItemId) -> cmd_retval {
    let args = &self_.args;
    let Some(tc) = cmdq_get_target_client_id(item) else {
        return cmd_retval::CMD_RETURN_ERROR;
    };
    let target = cmdq_get_target_id(item);
    let count = args.count();
    let mut wait = !args.has(b'b');
    let mut space = true;
    let wp = target.wp.map_or(null_mut(), pane_ptr_any);
    let pane = args.has(b'P');

    if pane {
        // SAFETY: a pane that the table gave just now is live, and the function reads its prompt.
        if wp.is_null() || unsafe { window_pane_has_prompt(wp) } {
            return cmd_retval::CMD_RETURN_NORMAL;
        }
    } else if status_prompt_has(tc) {
        return cmd_retval::CMD_RETURN_NORMAL;
    }
    if args.has(b'i') {
        wait = false;
    }

    let state = args_command_state::new(self_, item, 0, Some(b"%1"), wait, args.has(b'F'));
    let prompts: Vec<u8> = match args.flag_values(b'p').last().and_then(args_value::as_bytes) {
        Some(prompts) => prompts.to_vec(),
        None if count != 0 => format!("({})", _b(&state.command_name())).into_bytes(),
        None => {
            space = false;
            b":".to_vec()
        }
    };
    let mut cdata = cmd_command_prompt_cdata {
        item: Cell::new(wait.then_some(item)),
        state: RefCell::new(state),
        flags: prompt_flags::empty(),
        prompt_type: prompt_type::PROMPT_TYPE_COMMAND,
        wp_id: pane.then(|| target.wp.map_or(0, |wp| wp.0)),
        prompts: Vec::new(),
        current: Cell::new(0),
        argv: RefCell::new(Vec::new()),
    };

    let inputs = args.flag_values(b'I').last().and_then(args_value::as_bytes);
    if args.has(b'l') {
        // One prompt, which owns the strings: no splitting at commas.
        cdata.prompts.push(cmd_command_prompt_prompt {
            input: inputs.map(|inputs| until_nul(inputs).to_vec()),
            prompt: until_nul(&prompts).to_vec(),
        });
    } else {
        let mut inputs = inputs.map(|inputs| inputs.split(|&b| b == b','));
        for prompt in prompts.split(|&b| b == b',') {
            let prompt = if space {
                until_nul(format!("{} ", _b(prompt)).as_bytes()).to_vec()
            } else {
                until_nul(prompt).to_vec()
            };
            let input = inputs.as_mut().and_then(Iterator::next).unwrap_or_default();
            cdata.prompts.push(cmd_command_prompt_prompt {
                input: Some(until_nul(input).to_vec()),
                prompt,
            });
        }
    }

    if let Some(type_) = args.flag_values(b'T').last().and_then(args_value::as_bytes) {
        cdata.prompt_type = prompt_type(&_b(type_).to_string());
        if cdata.prompt_type == prompt_type::PROMPT_TYPE_INVALID {
            cmdq_error_bytes_id(item, &[b"unknown type: ", type_].concat());
            // The drop of the data lets the command go on (an item that waits).
            return cmd_retval::CMD_RETURN_ERROR;
        }
    }

    if args.has(b'1') {
        cdata.flags |= prompt_flags::PROMPT_SINGLE;
    } else if args.has(b'N') {
        cdata.flags |= prompt_flags::PROMPT_NUMERIC;
    } else if args.has(b'i') {
        cdata.flags |= prompt_flags::PROMPT_INCREMENTAL;
    } else if args.has(b'k') {
        cdata.flags |= prompt_flags::PROMPT_KEY;
    } else if args.has(b'e') {
        cdata.flags |= prompt_flags::PROMPT_BSPACE_EXIT;
    }
    if args.has(b'C') {
        cdata.flags |= prompt_flags::PROMPT_NOFREEZE;
    }

    if pane {
        cdata.flags |= prompt_flags::PROMPT_ISPANE;
    }
    let flags = cdata.flags;
    let prompt_type = cdata.prompt_type;
    // The prompt copies the texts.
    let (prompt, input) = (
        cdata.prompts[0].prompt.clone(),
        cdata.prompts[0].input.clone().unwrap_or_default(),
    );
    let handler = Rc::new(cdata);
    if pane {
        // SAFETY: `wp` is the pointer of a live pane that the table gave above.
        unsafe {
            window_pane_set_prompt(
                wp,
                Some(tc),
                Some(target),
                &prompt,
                &input,
                handler,
                flags,
                prompt_type,
            );
        }
    } else {
        status_prompt_set(
            tc,
            Some(target),
            &prompt,
            &input,
            handler,
            flags,
            prompt_type,
        );
    }

    if !wait {
        return cmd_retval::CMD_RETURN_NORMAL;
    }
    cmd_retval::CMD_RETURN_WAIT
}

/// Make an item from an error text (as `cmdq_get_error` does for a C string).
fn cmd_command_prompt_error_item(error: Vec<u8>) -> CmdqItemId {
    cmdq_new_callback("cmdq_error_callback", move |item| {
        cmdq_error_bytes_id(item, &error);
        cmd_retval::CMD_RETURN_NORMAL
    })
}

impl cmd_command_prompt_cdata {
    /// Show the next prompt of the list, in the status line or in the pane.
    fn next_prompt(&self, client: Option<ClientId>) {
        let prompt = &self.prompts[self.current.get()];
        let input = prompt.input.as_deref().unwrap_or_default();
        match self.wp_id {
            Some(wp_id) => {
                let wp = window_pane_find_by_id(wp_id);
                if !wp.is_null() {
                    // SAFETY: `wp` is the pointer of a live pane that the table gave just now.
                    unsafe { window_pane_update_prompt(wp, &prompt.prompt, input) };
                }
            }
            None => {
                if let Some(client) = client {
                    status_prompt_update(client, &prompt.prompt, input);
                }
            }
        }
    }
}

impl PromptHandler for cmd_command_prompt_cdata {
    fn input(
        &self,
        client: Option<ClientId>,
        answer: Option<&[u8]>,
        key: prompt_key_result,
    ) -> prompt_result {
        let item = self.item.get();

        'out: {
            let Some(answer) = answer else {
                break 'out;
            };
            if key == prompt_key_result::PROMPT_KEY_MOVE {
                break 'out;
            }

            if key == prompt_key_result::PROMPT_KEY_CLOSE {
                if self.flags.intersects(prompt_flags::PROMPT_INCREMENTAL) {
                    break 'out;
                }
                self.argv.borrow_mut().push(answer.to_vec());
                self.current.set(self.current.get() + 1);
                if self.current.get() != self.prompts.len() {
                    self.next_prompt(client);
                    return prompt_result::PROMPT_CONTINUE;
                }
            }

            let mut argv = self.argv.borrow().clone();
            if key != prompt_key_result::PROMPT_KEY_CLOSE {
                argv.push(answer.to_vec());
            }
            let argv: Vec<&[u8]> = argv.iter().map(|arg| until_nul(arg)).collect();

            // The borrow of the state ends here: the queue code below must not meet it.
            let made = self.state.borrow_mut().make_commands(&argv);
            match made {
                Err(text) => {
                    cmdq_append_id(client, cmd_command_prompt_error_item(text));
                }
                Ok(cmdlist) => match item {
                    None => {
                        cmdq_append_id(client, cmdq_new_commands(&cmdlist, None));
                    }
                    Some(item) => {
                        let state = cmdq_get_state_id(item);
                        cmdq_insert_after_id(item, cmdq_new_commands(&cmdlist, state.as_ref()));
                    }
                },
            }

            // An incremental prompt fires its callback on every edit but must stay open for
            // further typing; only an explicit close (handled above) ends it.
            if self.flags.intersects(prompt_flags::PROMPT_INCREMENTAL) {
                return prompt_result::PROMPT_CONTINUE;
            }
        }
        // out:
        if let Some(item) = item {
            self.item.set(None);
            cmdq_continue_id(item);
        }
        prompt_result::PROMPT_CLOSE
    }
}

/// A prompt that is cleared (not closed by a key) must not leave the command waiting.
impl Drop for cmd_command_prompt_cdata {
    fn drop(&mut self) {
        if let Some(item) = self.item.get() {
            cmdq_continue_id(item);
        }
    }
}
