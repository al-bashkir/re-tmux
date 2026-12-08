// Copyright (c) 2021 Dallas Lyons <dallasdlyons@gmail.com>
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

use crate::libc::id_t;
use crate::*;

pub static CMD_SERVER_ACCESS_ENTRY: cmd_entry = cmd_entry {
    name: "server-access",
    alias: None,

    args: args_parse::new("adglrw", 0, 1, None),
    usage: "[-adglrw] [-t target-pane] [user|group]",

    flags: cmd_flag::CMD_CLIENT_CANFAIL,
    exec: CmdExec::Safe(cmd_server_access_exec),
    source: cmd_entry_flag::zeroed(),
    target: cmd_entry_flag::zeroed(),
};

fn cmd_server_access_deny(
    item: CmdqItemId,
    id: id_t,
    flags: server_acl_flags,
    type_: &str,
    name: &[u8],
) -> cmd_retval {
    if !server_acl_find(id, flags) {
        cmdq_error_id!(item, "{} {} not found", type_, _b(name));
        return cmd_retval::CMD_RETURN_ERROR;
    }
    server_acl_deny(id, flags);
    cmd_retval::CMD_RETURN_NORMAL
}

fn cmd_server_access_exec(self_: &cmd, item: CmdqItemId) -> cmd_retval {
    let args = &self_.args;
    let c = cmdq_get_target_client_id(item);
    let mut flags = server_acl_flags::empty();

    if args.has(b'l') {
        server_acl_display(item);
        return cmd_retval::CMD_RETURN_NORMAL;
    }
    let Some(arg) = args.string(0) else {
        cmdq_error_id!(item, "missing user or group argument");
        return cmd_retval::CMD_RETURN_ERROR;
    };

    // The argument is changed to UTF-8 with replacement characters before it is expanded.
    let mut ft = FormatTree::new(
        cmdq_get_client_id(item),
        Some(item),
        FORMAT_NONE,
        format_flags::empty(),
    );
    ft.defaults(c, None, None, None);
    let arg = ft.expand(arg.to_string_lossy().as_bytes());
    let arg_c = CString::new(until_nul(&arg)).unwrap_or_default();

    // The name is None until the user or group is found (the type is for the errors).
    let type_;
    let found = if args.has(b'g') {
        type_ = "group";
        let found = server_acl_group_by_name(&arg_c);
        if found.is_some() {
            flags |= server_acl_flags::SERVER_ACL_IS_GROUP;
        }
        found
    } else {
        type_ = "user";
        server_acl_user_by_name(&arg_c)
    };
    let Some((id, name)) = found else {
        cmdq_error_id!(item, "unknown {}: {}", type_, _b(&arg));
        return cmd_retval::CMD_RETURN_ERROR;
    };

    // The owner of the server (and root) is a user: a group with the same number is not.
    if !flags.contains(server_acl_flags::SERVER_ACL_IS_GROUP) && server_acl_is_owner(id) {
        cmdq_error_id!(item, "{} owns the server, can't change access", _b(&name));
        return cmd_retval::CMD_RETURN_ERROR;
    }

    if args.has(b'a') && args.has(b'd') {
        cmdq_error_id!(item, "-a and -d cannot be used together");
        return cmd_retval::CMD_RETURN_ERROR;
    }
    if args.has(b'w') && args.has(b'r') {
        cmdq_error_id!(item, "-r and -w cannot be used together");
        return cmd_retval::CMD_RETURN_ERROR;
    }

    if args.has(b'd') {
        return cmd_server_access_deny(item, id, flags, type_, &name);
    }
    if args.has(b'a') {
        if server_acl_find(id, flags) {
            cmdq_error_id!(item, "{} {} is already added", type_, _b(&name));
            return cmd_retval::CMD_RETURN_ERROR;
        }
        server_acl_allow(id, flags);
        // Do not return - allow -r or -w with -a.
    } else if (args.has(b'r') || args.has(b'w')) && !server_acl_find(id, flags) {
        // -r or -w implies -a if the entry does not exist.
        server_acl_allow(id, flags);
    }

    if args.has(b'w') {
        if !server_acl_find(id, flags) {
            cmdq_error_id!(item, "{} {} not found", type_, _b(&name));
            return cmd_retval::CMD_RETURN_ERROR;
        }
        server_acl_allow_write(id, flags);
        return cmd_retval::CMD_RETURN_NORMAL;
    }

    if args.has(b'r') {
        if !server_acl_find(id, flags) {
            cmdq_error_id!(item, "{} {} not found", type_, _b(&name));
            return cmd_retval::CMD_RETURN_ERROR;
        }
        server_acl_deny_write(id, flags);
        return cmd_retval::CMD_RETURN_NORMAL;
    }

    cmd_retval::CMD_RETURN_NORMAL
}
