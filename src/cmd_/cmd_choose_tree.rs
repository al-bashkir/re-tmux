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

#![deny(clippy::undocumented_unsafe_blocks)]

use crate::*;

pub static CMD_CHOOSE_TREE_ENTRY: cmd_entry = cmd_entry {
    name: "choose-tree",
    alias: None,

    args: args_parse::new(
        "F:f:GhK:kNO:rst:wyZ",
        0,
        1,
        Some(cmd_choose_tree_args_parse),
    ),
    usage: "[-GhkNrswZ] [-F format] [-f filter] [-K key-format] [-O sort-order] [-t target-pane] [template]",

    target: cmd_entry_flag::new(b't', cmd_find_type::CMD_FIND_PANE, cmd_find_flags::empty()),
    source: cmd_entry_flag::zeroed(),

    flags: cmd_flag::empty(),
    exec: CmdExec::Safe(cmd_choose_tree_exec),
};

pub static CMD_CHOOSE_CLIENT_ENTRY: cmd_entry = cmd_entry {
    name: "choose-client",
    alias: None,

    args: args_parse::new("F:f:hiK:kNO:rt:yZ", 0, 1, Some(cmd_choose_tree_args_parse)),
    usage: "[-hikNrZ] [-F format] [-f filter] [-K key-format] [-O sort-order] [-t target-pane] [template]",

    target: cmd_entry_flag::new(b't', cmd_find_type::CMD_FIND_PANE, cmd_find_flags::empty()),
    source: cmd_entry_flag::zeroed(),

    flags: cmd_flag::empty(),
    exec: CmdExec::Safe(cmd_choose_tree_exec),
};

pub static CMD_CHOOSE_BUFFER_ENTRY: cmd_entry = cmd_entry {
    name: "choose-buffer",
    alias: None,

    args: args_parse::new("F:f:K:kNO:rt:yZ", 0, 1, Some(cmd_choose_tree_args_parse)),
    usage: "[-kNrZ] [-F format] [-f filter] [-K key-format] [-O sort-order] [-t target-pane] [template]",

    target: cmd_entry_flag::new(b't', cmd_find_type::CMD_FIND_PANE, cmd_find_flags::empty()),
    source: cmd_entry_flag::zeroed(),

    flags: cmd_flag::empty(),
    exec: CmdExec::Safe(cmd_choose_tree_exec),
};

pub static CMD_CUSTOMIZE_MODE_ENTRY: cmd_entry = cmd_entry {
    name: "customize-mode",
    alias: None,

    args: args_parse::new("F:f:kNt:yZ", 0, 0, None),
    usage: "[-kNZ] [-F format] [-f filter] [-t target-pane]",

    target: cmd_entry_flag::new(b't', cmd_find_type::CMD_FIND_PANE, cmd_find_flags::empty()),
    source: cmd_entry_flag::zeroed(),

    flags: cmd_flag::empty(),
    exec: CmdExec::Safe(cmd_choose_tree_exec),
};

pub static CMD_SWITCH_MODE_ENTRY: cmd_entry = cmd_entry {
    name: "switch-mode",
    alias: None,

    args: args_parse::new("F:kst:wZ", 0, 1, Some(cmd_choose_tree_args_parse)),
    usage: "[-kswZ] [-F format] [-t target-pane] [command]",

    target: cmd_entry_flag::new(b't', cmd_find_type::CMD_FIND_PANE, cmd_find_flags::empty()),
    source: cmd_entry_flag::zeroed(),

    flags: cmd_flag::empty(),
    exec: CmdExec::Safe(cmd_choose_tree_exec),
};

pub static CMD_DISPLAY_PANES_ENTRY: cmd_entry = cmd_entry {
    name: "display-panes",
    alias: Some("displayp"),

    args: args_parse::new("d:kNs:t:Z", 0, 1, Some(cmd_choose_tree_args_parse)),
    usage: "[-kNZ] [-d duration] [-s source-window] [-t target-pane] [template]",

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
    let mut target = cmdq_get_target_id(item);
    let Some(wp) = target.wp else {
        return cmd_retval::CMD_RETURN_ERROR;
    };

    if sort_criteria_of_args_checked(args, item).is_none() {
        return cmd_retval::CMD_RETURN_ERROR;
    }

    let entry = self_.entry;
    let mode = if std::ptr::eq(entry, &CMD_CHOOSE_BUFFER_ENTRY) {
        if paste_is_empty() {
            return cmd_retval::CMD_RETURN_NORMAL;
        }
        &raw const WINDOW_BUFFER_MODE
    } else if std::ptr::eq(entry, &CMD_CHOOSE_CLIENT_ENTRY) {
        // SAFETY: the function reads the clients in the table and changes nothing.
        if unsafe { server_client_how_many() } == 0 {
            return cmd_retval::CMD_RETURN_NORMAL;
        }
        &raw const WINDOW_CLIENT_MODE
    } else if std::ptr::eq(entry, &CMD_CUSTOMIZE_MODE_ENTRY) {
        &raw const WINDOW_CUSTOMIZE_MODE
    } else if std::ptr::eq(entry, &CMD_SWITCH_MODE_ENTRY) {
        &raw const WINDOW_SWITCH_MODE
    } else if std::ptr::eq(entry, &CMD_DISPLAY_PANES_ENTRY) {
        &raw const WINDOW_PANES_MODE
    } else {
        &raw const WINDOW_TREE_MODE
    };

    // SAFETY: `wp` is the pointer of a live pane that the table gave just now. `mode` is a mode
    // static. The item pointer is the one of the item that runs, and the state is a local copy.
    // The arguments live for this call, and the mode copies the state and reads the arguments in
    // its `init` (it keeps neither).
    unsafe {
        window_pane_set_mode(
            pane_ptr_any(wp),
            null_mut(),
            mode,
            cmdq_item_ptr(item),
            &raw mut target,
            std::ptr::from_ref(args).cast_mut(),
        );
    }
    cmd_retval::CMD_RETURN_NORMAL
}
