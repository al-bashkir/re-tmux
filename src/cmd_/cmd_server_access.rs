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
use crate::libc::{getgrnam, getpwnam, getuid, id_t};
use crate::server_acl::server_acl_flags;
use crate::*;

pub static CMD_SERVER_ACCESS_ENTRY: cmd_entry = cmd_entry {
    name: "server-access",
    alias: None,

    args: args_parse::new("adglrw", 0, 1, None),
    usage: "[-adglrw] [-t target-pane] [user|group]",

    flags: cmd_flag::CMD_CLIENT_CANFAIL,
    exec: CmdExec::Raw(cmd_server_access_exec),
    source: cmd_entry_flag::zeroed(),
    target: cmd_entry_flag::zeroed(),
};

unsafe fn cmd_server_access_deny(
    item: *mut cmdq_item,
    id: id_t,
    flags: server_acl_flags,
    type_: &str,
    name: &str,
) -> cmd_retval {
    unsafe {
        if !server_acl_find(id, flags) {
            cmdq_error!(item, "{} {} not found", type_, name);
            return cmd_retval::CMD_RETURN_ERROR;
        }
        server_acl_deny(id, flags);
        cmd_retval::CMD_RETURN_NORMAL
    }
}

unsafe fn cmd_server_access_exec(self_: *mut cmd, item: *mut cmdq_item) -> cmd_retval {
    unsafe {
        let args = cmd_get_args(self_);
        let c = cmdq_get_target_client(item);
        let mut flags = server_acl_flags::empty();

        if args_has(args, 'l') {
            server_acl_display(item);
            return cmd_retval::CMD_RETURN_NORMAL;
        }
        if args_count(args) == 0 {
            cmdq_error!(item, "missing user or group argument");
            return cmd_retval::CMD_RETURN_ERROR;
        }

        let arg = format_single(
            item,
            &cstr_to_str(args_string(args, 0)),
            c,
            null_mut(),
            null_mut(),
            null_mut(),
        );
        // The name is None until the user or group is found (the type is for the errors).
        let mut found: Option<(id_t, String)> = None;
        let type_;
        if args_has(args, 'g') {
            type_ = "group";
            let gr = getgrnam(arg.cast());
            if !gr.is_null() {
                found = Some(((*gr).gr_gid, _s((*gr).gr_name).to_string()));
                flags |= server_acl_flags::SERVER_ACL_IS_GROUP;
            }
        } else {
            type_ = "user";
            let pw = getpwnam(arg.cast());
            if !pw.is_null() {
                found = Some(((*pw).pw_uid, _s((*pw).pw_name).to_string()));
            }
        }
        let Some((id, name)) = found else {
            cmdq_error!(item, "unknown {}: {}", type_, _s(arg));
            free_(arg);
            return cmd_retval::CMD_RETURN_ERROR;
        };
        free_(arg);

        // The owner of the server (and root) is a user: a group with the same number is not.
        if !flags.contains(server_acl_flags::SERVER_ACL_IS_GROUP) && (id == 0 || id == getuid()) {
            cmdq_error!(item, "{} owns the server, can't change access", name);
            return cmd_retval::CMD_RETURN_ERROR;
        }

        if args_has(args, 'a') && args_has(args, 'd') {
            cmdq_error!(item, "-a and -d cannot be used together");
            return cmd_retval::CMD_RETURN_ERROR;
        }
        if args_has(args, 'w') && args_has(args, 'r') {
            cmdq_error!(item, "-r and -w cannot be used together");
            return cmd_retval::CMD_RETURN_ERROR;
        }

        if args_has(args, 'd') {
            return cmd_server_access_deny(item, id, flags, type_, &name);
        }
        if args_has(args, 'a') {
            if server_acl_find(id, flags) {
                cmdq_error!(item, "{} {} is already added", type_, name);
                return cmd_retval::CMD_RETURN_ERROR;
            }
            server_acl_allow(id, flags);
            // Do not return - allow -r or -w with -a.
        } else if (args_has(args, 'r') || args_has(args, 'w')) && !server_acl_find(id, flags) {
            // -r or -w implies -a if the entry does not exist.
            server_acl_allow(id, flags);
        }

        if args_has(args, 'w') {
            if !server_acl_find(id, flags) {
                cmdq_error!(item, "{} {} not found", type_, name);
                return cmd_retval::CMD_RETURN_ERROR;
            }
            server_acl_allow_write(id, flags);
            return cmd_retval::CMD_RETURN_NORMAL;
        }

        if args_has(args, 'r') {
            if !server_acl_find(id, flags) {
                cmdq_error!(item, "{} {} not found", type_, name);
                return cmd_retval::CMD_RETURN_ERROR;
            }
            server_acl_deny_write(id, flags);
            return cmd_retval::CMD_RETURN_NORMAL;
        }

        cmd_retval::CMD_RETURN_NORMAL
    }
}
