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
use crate::*;

/// List all commands.
const LIST_COMMANDS_TEMPLATE: &CStr = cstring_concat!(
    "#{command_list_name}",
    "#{?command_list_alias, (#{command_list_alias}),} ",
    "#{command_list_usage}"
);

pub static CMD_LIST_COMMANDS_ENTRY: cmd_entry = cmd_entry {
    name: "list-commands",
    alias: Some("lscm"),

    args: args_parse::new("F:", 0, 1, None),
    usage: "[-F format] [command]",

    flags: cmd_flag::CMD_STARTSERVER.union(cmd_flag::CMD_AFTERHOOK),
    exec: CmdExec::Raw(cmd_list_commands),
    source: cmd_entry_flag::zeroed(),
    target: cmd_entry_flag::zeroed(),
};

unsafe fn cmd_list_single_command(
    entry: &cmd_entry,
    ft: *mut format_tree,
    template: *const u8,
    item: *mut cmdq_item,
) {
    unsafe {
        format_add!(ft, "command_list_name", "{}", entry.name);
        format_add!(
            ft,
            "command_list_alias",
            "{}",
            entry.alias.unwrap_or_default()
        );
        format_add!(ft, "command_list_usage", "{}", entry.usage);

        let line = format_expand(ft, template);
        if *line != b'\0' {
            cmdq_print_bytes(item, CStr::from_ptr(line.cast()).to_bytes());
        }
        free_(line);
    }
}

unsafe fn cmd_list_commands(self_: *mut cmd, item: *mut cmdq_item) -> cmd_retval {
    unsafe {
        let args = cmd_get_args(self_);

        let mut template = args_get_(args, 'F');
        if template.is_null() {
            template = LIST_COMMANDS_TEMPLATE.as_ptr().cast();
        }

        let ft = format_create(
            cmdq_get_client(item),
            item,
            FORMAT_NONE,
            format_flags::empty(),
        );
        format_defaults(ft, null_mut(), None, None, None);

        let command = args_string(args, 0);
        if command.is_null() {
            for entry in CMD_TABLE {
                cmd_list_single_command(entry, ft, template, item);
            }
        } else {
            match cmd_find(&cstr_to_str(command)) {
                Ok(entry) => cmd_list_single_command(entry, ft, template, item),
                Err(cause) => {
                    cmdq_error!(item, "{}", cause);
                    format_free(ft);
                    return cmd_retval::CMD_RETURN_ERROR;
                }
            }
        }

        format_free(ft);
        cmd_retval::CMD_RETURN_NORMAL
    }
}
