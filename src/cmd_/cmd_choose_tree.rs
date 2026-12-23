// Copyright (c) 2012 Thomas Adam <thomas@xteddy.org>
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

pub static CMD_CHOOSE_TREE_ENTRY: cmd_entry = cmd_entry {
    name: "choose-tree",
    alias: None,

    args: args_parse::new(
        "F:f:GhiK:kNO:rst:wyZ",
        0,
        1,
        Some(cmd_choose_tree_args_parse),
    ),
    usage: "[-GhikNrswyZ] [-F format] [-f filter] [-K key-format] [-O sort-order] [-t target-pane] [template]",

    target: cmd_entry_flag::new(b't', cmd_find_type::CMD_FIND_PANE, cmd_find_flags::empty()),
    source: cmd_entry_flag::zeroed(),

    flags: cmd_flag::empty(),
    exec: CmdExec::Safe(cmd_choose_tree_exec),
};

pub static CMD_CHOOSE_CLIENT_ENTRY: cmd_entry = cmd_entry {
    name: "choose-client",
    alias: None,

    args: args_parse::new("F:f:hiK:kNO:rt:yZ", 0, 1, Some(cmd_choose_tree_args_parse)),
    usage: "[-hikNryZ] [-F format] [-f filter] [-K key-format] [-O sort-order] [-t target-pane] [template]",

    target: cmd_entry_flag::new(b't', cmd_find_type::CMD_FIND_PANE, cmd_find_flags::empty()),
    source: cmd_entry_flag::zeroed(),

    flags: cmd_flag::empty(),
    exec: CmdExec::Safe(cmd_choose_tree_exec),
};

pub static CMD_CHOOSE_BUFFER_ENTRY: cmd_entry = cmd_entry {
    name: "choose-buffer",
    alias: None,

    args: args_parse::new("F:f:K:kNO:rt:yZ", 0, 1, Some(cmd_choose_tree_args_parse)),
    usage: "[-kNryZ] [-F format] [-f filter] [-K key-format] [-O sort-order] [-t target-pane] [template]",

    target: cmd_entry_flag::new(b't', cmd_find_type::CMD_FIND_PANE, cmd_find_flags::empty()),
    source: cmd_entry_flag::zeroed(),

    flags: cmd_flag::empty(),
    exec: CmdExec::Safe(cmd_choose_tree_exec),
};

pub static CMD_CUSTOMIZE_MODE_ENTRY: cmd_entry = cmd_entry {
    name: "customize-mode",
    alias: None,

    args: args_parse::new("F:f:kNt:yZ", 0, 0, None),
    usage: "[-kNyZ] [-F format] [-f filter] [-t target-pane]",

    target: cmd_entry_flag::new(b't', cmd_find_type::CMD_FIND_PANE, cmd_find_flags::empty()),
    source: cmd_entry_flag::zeroed(),

    flags: cmd_flag::empty(),
    exec: CmdExec::Safe(cmd_choose_tree_exec),
};

pub static CMD_SWITCH_MODE_ENTRY: cmd_entry = cmd_entry {
    name: "switch-mode",
    alias: None,

    args: args_parse::new("F:f:kO:rst:wZ", 0, 1, Some(cmd_choose_tree_args_parse)),
    usage: "[-krsZw] [-F format] [-f path] [-O sort-order] [-t target-pane] [command]",

    target: cmd_entry_flag::new(b't', cmd_find_type::CMD_FIND_PANE, cmd_find_flags::empty()),
    source: cmd_entry_flag::zeroed(),

    flags: cmd_flag::empty(),
    exec: CmdExec::Safe(cmd_choose_tree_exec),
};

pub static CMD_DISPLAY_PANES_ENTRY: cmd_entry = cmd_entry {
    name: "display-panes",
    alias: Some("displayp"),

    args: args_parse::new("d:kNPs:t:Z", 0, 1, Some(cmd_choose_tree_args_parse)),
    usage: "[-kNPZ] [-d duration] [-s source-window] [-t target-pane] [template]",

    source: cmd_entry_flag::new(
        b's',
        cmd_find_type::CMD_FIND_WINDOW,
        cmd_find_flags::empty(),
    ),
    target: cmd_entry_flag::new(b't', cmd_find_type::CMD_FIND_PANE, cmd_find_flags::empty()),

    flags: cmd_flag::CMD_AFTERHOOK,
    exec: CmdExec::Safe(cmd_choose_tree_exec),
};

fn cmd_choose_tree_args_parse(_args: &args, _idx: u32) -> args_parse_type {
    args_parse_type::ARGS_PARSE_COMMANDS_OR_STRING
}

fn cmd_choose_tree_exec(self_: &cmd, item: CmdqItemId) -> cmd_retval {
    let args = &self_.args;
    let target = cmdq_get_target_id(item);
    let Some(wp) = target.wp else {
        return cmd_retval::CMD_RETURN_ERROR;
    };

    if sort_criteria_of_args_checked(args, item).is_none() {
        return cmd_retval::CMD_RETURN_ERROR;
    }

    let entry = self_.entry;
    let mode = if std::ptr::eq(entry, &raw const CMD_CHOOSE_BUFFER_ENTRY) {
        if paste_is_empty() {
            return cmd_retval::CMD_RETURN_NORMAL;
        }
        &WINDOW_BUFFER_MODE
    } else if std::ptr::eq(entry, &raw const CMD_CHOOSE_CLIENT_ENTRY) {
        if window_client_how_many() == 0 {
            return cmd_retval::CMD_RETURN_NORMAL;
        }
        &WINDOW_CLIENT_MODE
    } else if std::ptr::eq(entry, &raw const CMD_CUSTOMIZE_MODE_ENTRY) {
        &WINDOW_CUSTOMIZE_MODE
    } else if std::ptr::eq(entry, &raw const CMD_SWITCH_MODE_ENTRY) {
        &WINDOW_SWITCH_MODE
    } else if std::ptr::eq(entry, &raw const CMD_DISPLAY_PANES_ENTRY) {
        &WINDOW_PANES_MODE
    } else {
        &WINDOW_TREE_MODE
    };

    if std::ptr::eq(mode, &raw const WINDOW_SWITCH_MODE)
        && let Some(path) = args.flag_values(b'f').last().and_then(args_value::as_bytes)
    {
        let path = format_single_from_target_bytes(item, path);
        let done: FileHandler = Box::new(move |event| {
            if let FileEvent::Done(call) = event {
                cmd_choose_tree_read_done(item, call);
            }
        });
        file_read_path(cmdq_get_client_id(item), until_nul(&path), Some(done));
        return cmd_retval::CMD_RETURN_WAIT;
    }

    // The mode copies the state and reads the arguments in its `init` (it keeps neither).
    let set = window_pane_set_mode_id(wp, None, mode, Some(item), Some(&target), Some(args));
    // display-panes -P for a client that shows no window waits: the pane goes to its output.
    if set == 0
        && std::ptr::eq(mode, &raw const WINDOW_PANES_MODE)
        && args.has(b'P')
        && window_panes_print_waits(cmdq_get_client_id(item))
    {
        return cmd_retval::CMD_RETURN_WAIT;
    }
    cmd_retval::CMD_RETURN_NORMAL
}

/// The file of switch-mode -f is read: put the pane in the mode with its lines.
fn cmd_choose_tree_read_done(item: CmdqItemId, call: FileCall) {
    let error = |text: &[u8]| cmdq_error_bytes_id(item, &[text, b": ", call.path].concat());
    let target = cmdq_get_target_id(item);
    if call.error != 0 {
        error(strerror_text(call.error).as_bytes());
    } else if call.buffer.data().contains(&0) {
        cmdq_error_bytes_id(item, &[call.path, b": contains binary data"].concat());
    } else if !target.is_valid() {
        cmdq_error_id!(item, "target pane no longer exists");
    } else if let Some(wp) = target.wp {
        let had = window_pane_mode_ids(wp)
            .into_iter()
            .any(window_mode_is_switch);
        let set = cmdq_with_cmd(item, |cmd| {
            window_pane_set_mode_id(
                wp,
                None,
                &WINDOW_SWITCH_MODE,
                Some(item),
                Some(&target),
                Some(&cmd.args),
            )
        });
        // Only a new mode gets the lines.
        if set == Some(0)
            && !had
            && let Some(mode) = window_pane_mode_first_id(wp)
        {
            window_switch_set_input(mode, call.buffer.data());
        }
    }
    cmdq_continue_id(item);
}

fn window_mode_is_switch(mode: ModeId) -> bool {
    with_state(|st| {
        st.modes.with_any(mode, |wme| {
            std::ptr::eq(wme.mode, &raw const WINDOW_SWITCH_MODE)
        })
    }) == Some(true)
}
