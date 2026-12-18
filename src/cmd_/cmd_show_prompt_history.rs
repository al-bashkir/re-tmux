// Copyright (c) 2021 Anindya Mukherjee <anindya49@hotmail.com>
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

pub static CMD_SHOW_PROMPT_HISTORY_ENTRY: cmd_entry = cmd_entry {
    name: "show-prompt-history",
    alias: Some("showphist"),

    args: args_parse::new("T:", 0, 0, None),
    usage: "[-T prompt-type]",

    flags: cmd_flag::CMD_AFTERHOOK,
    exec: CmdExec::Safe(cmd_show_prompt_history_exec),
    source: cmd_entry_flag::zeroed(),
    target: cmd_entry_flag::zeroed(),
};

pub static CMD_CLEAR_PROMPT_HISTORY_ENTRY: cmd_entry = cmd_entry {
    name: "clear-prompt-history",
    alias: Some("clearphist"),

    args: args_parse::new("T:", 0, 0, None),
    usage: "[-T prompt-type]",

    flags: cmd_flag::CMD_AFTERHOOK,
    exec: CmdExec::Safe(cmd_show_prompt_history_exec),
    source: cmd_entry_flag::zeroed(),
    target: cmd_entry_flag::zeroed(),
};

/// Print the history of one type.
fn cmd_show_prompt_history_print(item: CmdqItemId, type_: prompt_type) {
    cmdq_print_id!(item, "History for {}:\n", prompt_type_string(type_));
    for h in 0..prompt_history_size(type_) {
        if let Some(v) = prompt_history_get(type_, h) {
            cmdq_print_bytes_id(item, &[format!("{}: ", h + 1).as_bytes(), &v].concat());
        }
    }
    cmdq_print_id!(item, "");
}

fn cmd_show_prompt_history_exec(self_: &cmd, item: CmdqItemId) -> cmd_retval {
    let typestr = self_
        .args
        .flag_values(b'T')
        .last()
        .and_then(args_value::as_bytes);
    let clear = std::ptr::eq(self_.entry, &raw const CMD_CLEAR_PROMPT_HISTORY_ENTRY);

    let Some(typestr) = typestr else {
        for t in 0..PROMPT_NTYPES {
            let Ok(type_) = prompt_type::try_from(t) else {
                continue;
            };
            if clear {
                prompt_history_clear(type_);
            } else {
                cmd_show_prompt_history_print(item, type_);
            }
        }
        return cmd_retval::CMD_RETURN_NORMAL;
    };

    let type_ = prompt_type(&String::from_utf8_lossy(typestr));
    if type_ == prompt_type::PROMPT_TYPE_INVALID {
        cmdq_error_bytes_id(item, &[b"invalid type: ", typestr].concat());
        return cmd_retval::CMD_RETURN_ERROR;
    }
    if clear {
        prompt_history_clear(type_);
    } else {
        cmd_show_prompt_history_print(item, type_);
    }
    cmd_retval::CMD_RETURN_NORMAL
}
