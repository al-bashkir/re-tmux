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

#![deny(clippy::undocumented_unsafe_blocks)]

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

/// What the prompt keeps for its callbacks. The prompt owns it until its free callback.
struct cmd_confirm_before_data {
    /// The item that waits for the answer (none with -b).
    item: Option<CmdqItemId>,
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
    let mut target = cmdq_get_target_id(item);
    let wait = !args.has(b'b');

    // SAFETY: the command and the item are the ones that run (the function only reads the
    // command); the list that it gives has one reference, which `Rc::from_raw` takes.
    let cmdlist = unsafe {
        args_make_commands_now(
            std::ptr::from_ref(self_).cast_mut(),
            cmdq_item_ptr(item),
            0,
            true,
        )
    };
    if cmdlist.is_null() {
        return cmd_retval::CMD_RETURN_ERROR;
    }
    // SAFETY: as above: `cmdlist` is a list with one reference that nobody else owns.
    let cmdlist = unsafe { Rc::from_raw(cmdlist.cast_const()) };

    let confirm_key = match args.flag_values(b'c').last().and_then(args_value::as_bytes) {
        Some(&[key]) if (32..127).contains(&key) => key,
        Some(_) => {
            cmdq_error_id!(item, "invalid confirm key");
            return cmd_retval::CMD_RETURN_ERROR;
        }
        None => b'y',
    };

    let prompt = match args.flag_values(b'p').last().and_then(args_value::as_bytes) {
        Some(prompt) => format!("{} ", _b(prompt)),
        None => {
            // tmux 3.8 reads a null pointer here when the command is empty (confirm-before ''),
            // and the server stops: this does too, on purpose.
            // SAFETY: `cmdlist` is a live list (this function holds a reference).
            let first = unsafe { cmd_list_first(Rc::as_ptr(&cmdlist).cast_mut()).as_ref() }.expect(
                "confirm-before with an empty command (tmux 3.8 reads a null pointer here)",
            );
            format!(
                "Confirm '{}'? ({}/n) ",
                first.entry.name, confirm_key as char
            )
        }
    };
    let prompt = CString::new(prompt).unwrap_or_default();

    let cdata = Box::new(cmd_confirm_before_data {
        item: wait.then_some(item),
        cmdlist,
        confirm_key,
        default_yes: args.has(b'y'),
    });
    // SAFETY: `tc` is the pointer of the target client, which the table holds. The prompt copies
    // the text and the target state; the data pointer goes to the callbacks, and the free
    // callback gives it back.
    unsafe {
        status_prompt_set(
            client_ptr_any(tc),
            &raw mut target,
            prompt.as_ptr().cast(),
            null_mut(),
            cmd_confirm_before_callback,
            cmd_confirm_before_free,
            Box::into_raw(cdata),
            prompt_flags::PROMPT_SINGLE,
            prompt_type::PROMPT_TYPE_COMMAND,
        );
    }

    if !wait {
        return cmd_retval::CMD_RETURN_NORMAL;
    }
    cmd_retval::CMD_RETURN_WAIT
}

unsafe fn cmd_confirm_before_callback(
    c: *mut client,
    cdata: NonNull<cmd_confirm_before_data>,
    s: *const u8,
    _key: prompt_key_result,
) -> prompt_result {
    // SAFETY: the prompt gives the data that `cmd_confirm_before_exec` made, which stays until the
    // free callback.
    let cdata = unsafe { cdata.as_ref() };
    // SAFETY: the prompt gives a live client.
    let cid = unsafe { client_id_of(c) };
    // SAFETY: `s` is null or a C string that the prompt owns for this call.
    let answer = (!s.is_null()).then(|| unsafe { CStr::from_ptr(s.cast()) }.to_bytes());
    let item = cdata.item;
    let mut retcode: i32 = 1;

    'out: {
        if client_flags_and_session(cid)
            .is_none_or(|(flags, _)| flags.intersects(client_flag::DEAD))
        {
            break 'out;
        }

        let Some(answer) = answer else {
            break 'out;
        };
        let first = answer.first().copied().unwrap_or(b'\0');
        if first != cdata.confirm_key && (first != b'\r' || !cdata.default_yes) {
            break 'out;
        }
        retcode = 0;

        match item {
            None => {
                let new_item = cmdq_new_commands(&cdata.cmdlist, None);
                cmdq_append_id(Some(cid), new_item);
            }
            Some(item) => {
                let state = cmdq_get_state_id(item);
                let new_item = cmdq_new_commands(&cdata.cmdlist, state.as_ref());
                cmdq_insert_after_id(item, new_item);
            }
        }
    }

    // out:
    if let Some(item) = item {
        // A client that has no session (a command client) gets the status as its exit status.
        if let Some(client) = cmdq_get_client_id(item).map(client_ptr_any)
            && !client.is_null()
        {
            // SAFETY: `client` is the pointer of a client that the table holds; the field is
            // read and written here only.
            unsafe {
                if (*client).session.is_null() {
                    (*client).retval = retcode;
                }
            }
        }
        cmdq_continue_id(item);
    }
    prompt_result::PROMPT_CLOSE
}

unsafe fn cmd_confirm_before_free(cdata: NonNull<cmd_confirm_before_data>) {
    // SAFETY: the data came from `Box::into_raw` in `cmd_confirm_before_exec`, and the prompt
    // frees it once.
    drop(unsafe { Box::from_raw(cdata.as_ptr()) });
}
