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
/// pointer with -l and no -I).
struct cmd_command_prompt_prompt {
    input: Option<CString>,
    prompt: CString,
}

/// What the prompt keeps for its callbacks. The prompt owns it until its free callback.
struct cmd_command_prompt_cdata {
    /// The item that waits for the answers (none with -b or -i).
    item: Option<CmdqItemId>,
    /// The state that makes the commands from the template and the answers (see
    /// `args_make_commands_prepare`). It is freed with the data.
    state: *mut args_command_state<'static>,

    flags: prompt_flags,
    prompt_type: prompt_type,

    /// The id of the pane that has the prompt (-P): the pane is looked up when it is used.
    wp_id: Option<u32>,

    prompts: Vec<cmd_command_prompt_prompt>,
    current: usize,

    /// The answers so far.
    argv: Vec<Vec<u8>>,
}

fn cmd_command_prompt_args_parse(_args: &args, _idx: u32) -> args_parse_type {
    args_parse_type::ARGS_PARSE_COMMANDS_OR_STRING
}

/// A C string from bytes: the bytes up to the first NUL.
pub(crate) fn c_string(bytes: &[u8]) -> CString {
    CString::new(until_nul(bytes)).unwrap_or_default()
}

fn cmd_command_prompt_exec(self_: &cmd, item: CmdqItemId) -> cmd_retval {
    let args = &self_.args;
    let Some(tc) = cmdq_get_target_client_id(item) else {
        return cmd_retval::CMD_RETURN_ERROR;
    };
    let mut target = cmdq_get_target_id(item);
    let count = args.count();
    let mut wait = !args.has(b'b');
    let mut space = true;
    let wp = target.wp.map_or(null_mut(), pane_ptr_any);
    let tc_ptr = client_ptr_any(tc);
    let pane = args.has(b'P');

    if pane {
        // SAFETY: a pane that the table gave just now is live, and the function reads its prompt.
        if wp.is_null() || unsafe { window_pane_has_prompt(wp) } {
            return cmd_retval::CMD_RETURN_NORMAL;
        }
    } else {
        // SAFETY: `tc_ptr` is the pointer of the target client, which the table holds.
        if unsafe { !(*tc_ptr).prompt.is_null() } {
            return cmd_retval::CMD_RETURN_NORMAL;
        }
    }
    if args.has(b'i') {
        wait = false;
    }

    // SAFETY: the command and the item are the ones that run, and `args_make_commands_prepare`
    // only reads them; the state it gives is freed with the data (`cmd_command_prompt_free_data`).
    let state = unsafe {
        args_make_commands_prepare(
            std::ptr::from_ref(self_).cast_mut(),
            cmdq_item_ptr(item),
            0,
            c"%1".as_ptr().cast(),
            wait,
            args.has(b'F'),
        )
    };
    let mut cdata = Box::new(cmd_command_prompt_cdata {
        item: wait.then_some(item),
        state,
        flags: prompt_flags::empty(),
        prompt_type: prompt_type::PROMPT_TYPE_COMMAND,
        wp_id: pane.then(|| target.wp.map_or(0, |wp| wp.0)),
        prompts: Vec::new(),
        current: 0,
        argv: Vec::new(),
    });

    let prompts: Vec<u8> = match args.flag_values(b'p').last().and_then(args_value::as_bytes) {
        Some(prompts) => prompts.to_vec(),
        None if count != 0 => {
            // SAFETY: `state` is the state that was made above and is not freed. The text is a C
            // string that this function frees.
            let name = unsafe {
                let name = args_make_commands_get_command(state);
                let bytes = CStr::from_ptr(name.cast()).to_bytes().to_vec();
                free_(name);
                bytes
            };
            format!("({})", _b(&name)).into_bytes()
        }
        None => {
            space = false;
            b":".to_vec()
        }
    };
    let inputs = args.flag_values(b'I').last().and_then(args_value::as_bytes);
    if args.has(b'l') {
        // One prompt, which owns the strings: no splitting at commas.
        cdata.prompts.push(cmd_command_prompt_prompt {
            input: inputs.map(c_string),
            prompt: c_string(&prompts),
        });
    } else {
        let mut inputs = inputs.map(|inputs| inputs.split(|&b| b == b','));
        for prompt in prompts.split(|&b| b == b',') {
            let prompt = if space {
                c_string(format!("{} ", _b(prompt)).as_bytes())
            } else {
                c_string(prompt)
            };
            let input = inputs.as_mut().and_then(Iterator::next).unwrap_or_default();
            cdata.prompts.push(cmd_command_prompt_prompt {
                input: Some(c_string(input)),
                prompt,
            });
        }
    }

    if let Some(type_) = args.flag_values(b'T').last().and_then(args_value::as_bytes) {
        cdata.prompt_type = prompt_type(&_b(type_).to_string());
        if cdata.prompt_type == prompt_type::PROMPT_TYPE_INVALID {
            cmdq_error_bytes_id(item, &[b"unknown type: ", type_].concat());
            cmd_command_prompt_free_data(&cdata);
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
    // The prompt copies the texts: the pointers are only for the call.
    let (prompt, input) = (
        cdata.prompts[0].prompt.as_ptr().cast::<u8>(),
        cdata.prompts[0]
            .input
            .as_ref()
            .map_or(null(), |input| input.as_ptr().cast::<u8>()),
    );
    // SAFETY: `wp` and `tc_ptr` are pointers that the tables hold. `prompt` and `input` are C
    // strings of `cdata`, which is alive for the call. The prompt copies the texts and the
    // target state; the data pointer goes to the callbacks, and the free callback gives it back.
    unsafe {
        if pane {
            window_pane_set_prompt(
                wp,
                tc_ptr,
                &raw mut target,
                prompt,
                input,
                cmd_command_prompt_callback,
                cmd_command_prompt_free,
                Box::into_raw(cdata),
                flags,
                prompt_type,
            );
        } else {
            status_prompt_set(
                tc_ptr,
                &raw mut target,
                prompt,
                input,
                cmd_command_prompt_callback,
                cmd_command_prompt_free,
                Box::into_raw(cdata),
                flags,
                prompt_type,
            );
        }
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

unsafe fn cmd_command_prompt_callback(
    c: *mut client,
    cdata: NonNull<cmd_command_prompt_cdata>,
    s: *const u8,
    key: prompt_key_result,
) -> prompt_result {
    // SAFETY: the prompt gives the data that `cmd_command_prompt_exec` made, which stays until
    // the free callback, and calls only one callback at a time.
    let cdata = unsafe { &mut *cdata.as_ptr() };
    // SAFETY: the prompt gives a live client.
    let cid = unsafe { client_id_of(c) };
    // SAFETY: `s` is null or a C string that the prompt owns for this call.
    let answer = (!s.is_null()).then(|| unsafe { CStr::from_ptr(s.cast()) }.to_bytes());
    let item = cdata.item;

    'out: {
        let Some(answer) = answer else {
            break 'out;
        };
        if key == prompt_key_result::PROMPT_KEY_MOVE {
            break 'out;
        }

        if key == prompt_key_result::PROMPT_KEY_CLOSE {
            if cdata.flags.intersects(prompt_flags::PROMPT_INCREMENTAL) {
                break 'out;
            }
            cdata.argv.push(answer.to_vec());
            cdata.current += 1;
            if cdata.current != cdata.prompts.len() {
                let prompt = &cdata.prompts[cdata.current];
                let text = prompt.prompt.as_ptr().cast::<u8>();
                let input = prompt
                    .input
                    .as_ref()
                    .map_or(null(), |input| input.as_ptr().cast::<u8>());
                // SAFETY: the pointers are C strings of `cdata` (the functions copy them), `c`
                // is the live client of the prompt, and a pane that is found is live.
                unsafe {
                    match cdata.wp_id {
                        Some(wp_id) => {
                            let wp = window_pane_find_by_id(wp_id);
                            if !wp.is_null() {
                                window_pane_update_prompt(wp, text, input);
                            }
                        }
                        None => status_prompt_update(c, text, input),
                    }
                }
                return prompt_result::PROMPT_CONTINUE;
            }
        }

        let mut argv: Vec<CString> = cdata.argv.iter().map(|arg| c_string(arg)).collect();
        if key != prompt_key_result::PROMPT_KEY_CLOSE {
            argv.push(c_string(answer));
        }
        let mut pointers: Vec<*mut u8> = argv
            .iter()
            .map(|arg| arg.as_ptr().cast_mut().cast())
            .collect();

        let mut error: *mut u8 = null_mut();
        // SAFETY: `state` is the state of `cdata`, which is not freed. `pointers` has the C
        // strings of `argv`, which live for the call. The list has one reference, which
        // `Rc::from_raw` takes, and the error is a C string that this function frees.
        let cmdlist = unsafe {
            args_make_commands(
                cdata.state,
                pointers.len() as i32,
                pointers.as_mut_ptr(),
                &raw mut error,
            )
        };
        if cmdlist.is_null() {
            // SAFETY: `args_make_commands` gives a C string when it gives no list.
            let text = unsafe { CStr::from_ptr(error.cast()) }.to_bytes().to_vec();
            // SAFETY: `error` came from `xstrdup` and nothing uses it after this.
            unsafe { free_(error) };
            cmdq_append_id(Some(cid), cmd_command_prompt_error_item(text));
        } else {
            // SAFETY: the list is live and has one reference that nobody else owns.
            let cmdlist = unsafe { Rc::from_raw(cmdlist.cast_const()) };
            match item {
                None => {
                    cmdq_append_id(Some(cid), cmdq_new_commands(&cmdlist, None));
                }
                Some(item) => {
                    let state = cmdq_get_state_id(item);
                    cmdq_insert_after_id(item, cmdq_new_commands(&cmdlist, state.as_ref()));
                }
            }
        }

        // An incremental prompt fires its callback on every edit but must stay open for
        // further typing; only an explicit close (handled above) ends it.
        if cdata.flags.intersects(prompt_flags::PROMPT_INCREMENTAL) {
            return prompt_result::PROMPT_CONTINUE;
        }
    }
    // out:
    if let Some(item) = item {
        cdata.item = None;
        cmdq_continue_id(item);
    }
    prompt_result::PROMPT_CLOSE
}

/// Free the data of a prompt. A prompt that is cleared (not closed by a key) must not leave the
/// command waiting.
fn cmd_command_prompt_free_data(cdata: &cmd_command_prompt_cdata) {
    if let Some(item) = cdata.item {
        cmdq_continue_id(item);
    }
    // SAFETY: the state came from `args_make_commands_prepare` and nothing uses it after this.
    unsafe { args_make_commands_free(cdata.state) };
}

unsafe fn cmd_command_prompt_free(cdata: NonNull<cmd_command_prompt_cdata>) {
    // SAFETY: the data came from `Box::into_raw` in `cmd_command_prompt_exec`, and the prompt
    // frees it once.
    let cdata = unsafe { Box::from_raw(cdata.as_ptr()) };
    cmd_command_prompt_free_data(&cdata);
}
