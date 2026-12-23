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

pub static CMD_RENAME_WINDOW_ENTRY: cmd_entry = cmd_entry {
    name: "rename-window",
    alias: Some("renamew"),

    args: args_parse::new("nt:", 1, 1, None),
    usage: "[-n] [-t target-window] new-name",

    target: cmd_entry_flag::new(
        b't',
        cmd_find_type::CMD_FIND_WINDOW,
        cmd_find_flags::empty(),
    ),
    source: cmd_entry_flag::zeroed(),

    flags: cmd_flag::CMD_AFTERHOOK,
    exec: CmdExec::Safe(cmd_rename_window_exec),
};

fn cmd_rename_window_exec(self_: &cmd, item: CmdqItemId) -> cmd_retval {
    let Some(w) = cmdq_get_target_id(item).wl.and_then(winlink_window) else {
        return cmd_retval::CMD_RETURN_NORMAL;
    };

    let template = self_.args.string(0).map_or(&[][..], CStr::to_bytes);
    let name = if self_.args.has(b'n') {
        template.to_vec()
    } else {
        format_single_from_target_bytes(item, template)
    };
    if !check_name_bytes(&name) {
        invalid_name_error_id(item, "window", &name);
        return cmd_retval::CMD_RETURN_ERROR;
    }

    window_set_name_id(w, &name, false);
    window_set_number_option_id(w, "automatic-rename", 0);

    server_redraw_window_borders_id(w);
    server_status_window_id(w);

    cmd_retval::CMD_RETURN_NORMAL
}
