// Copyright (c) 2009 Tiago Cunha <me@tiagocunha.org>
// Copyright (c) 2009 Nicholas Marriott <nicm@openbsd.org>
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

use std::cell::RefCell;
use std::rc::Rc;

use crate::cmd_::cmd_run_shell::cmd_run_shell_queue;
use crate::libc::{WEXITSTATUS, WIFEXITED};
use crate::*;

pub static CMD_IF_SHELL_ENTRY: cmd_entry = cmd_entry {
    name: "if-shell",
    alias: Some("if"),

    args: args_parse::new("bFt:", 2, 3, Some(cmd_if_shell_args_parse)),
    usage: "[-bF] [-t target-pane] shell-command command [command]",

    target: cmd_entry_flag::new(
        b't',
        cmd_find_type::CMD_FIND_PANE,
        cmd_find_flags::CMD_FIND_CANFAIL,
    ),

    flags: cmd_flag::empty(),
    exec: CmdExec::Safe(cmd_if_shell_exec),
    source: cmd_entry_flag::zeroed(),
};

/// What if-shell keeps from its exec to the end of its job. The fields drop in the order of the C
/// free: the reference of the client, the else commands, the if commands.
struct IfShell {
    client: Option<Held<ClientId>>,
    cmd_else: Option<RefCell<args_command_state<'static>>>,
    cmd_if: RefCell<args_command_state<'static>>,
    /// The item that waits for the command, `None` if it does not wait.
    item: Option<CmdqItemId>,
}

/// The job of if-shell: the data goes with the job, and the drop of the handler is the free
/// callback of C.
struct IfShellHandler {
    data: Rc<IfShell>,
}

impl JobHandler for IfShellHandler {
    fn complete(&self, job: JobId) {
        cmd_if_shell_callback(&self.data, job);
    }
}

fn cmd_if_shell_args_parse(_: &args, idx: u32) -> args_parse_type {
    if idx == 1 || idx == 2 {
        args_parse_type::ARGS_PARSE_COMMANDS_OR_STRING
    } else {
        args_parse_type::ARGS_PARSE_STRING
    }
}

fn cmd_if_shell_exec(self_: &cmd, item: CmdqItemId) -> cmd_retval {
    let args = &self_.args;
    let target = cmdq_get_target_id(item);
    let tc = cmdq_get_target_client_id(item);
    let s = target.s;
    let count = args.count();
    let wait = !args.has(b'b');

    let shellcmd =
        format_single_from_target_bytes(item, args.string(0).map_or(&[][..], CStr::to_bytes));
    if args.has(b'F') {
        let cmdlist = if shellcmd.first().is_some_and(|&first| first != b'0') {
            args_command_state::make_now(self_, item, 1, false)
        } else if count == 3 {
            args_command_state::make_now(self_, item, 2, false)
        } else {
            return cmd_retval::CMD_RETURN_NORMAL;
        };
        let Some(cmdlist) = cmdlist else {
            return cmd_retval::CMD_RETURN_ERROR;
        };
        let state = cmdq_get_state_id(item);
        let new_item = cmdq_new_commands(&cmdlist, state.as_ref());
        cmdq_insert_after_id(item, new_item);
        return cmd_retval::CMD_RETURN_NORMAL;
    }

    let cmd_if = args_command_state::new(self_, item, 1, None, wait, false);
    let cmd_else = (count == 3).then(|| args_command_state::new(self_, item, 2, None, wait, false));

    let (client, item_wait) = if wait {
        (cmdq_get_client_id(item), Some(item))
    } else {
        (tc, None)
    };
    let data = Rc::new(IfShell {
        client: client.map(|c| Held::new(c, "cmd_if_shell_exec")),
        cmd_else: cmd_else.map(RefCell::new),
        cmd_if: RefCell::new(cmd_if),
        item: item_wait,
    });

    let cwd = client_cwd_id(cmdq_get_client_id(item), s);
    let spec = JobSpec {
        cmd: Some(&shellcmd),
        argv: &[],
        env: None,
        session: s,
        cwd: Some(&cwd),
        flags: job_flag::empty(),
        sx: -1,
        sy: -1,
    };
    let handler = Rc::new(IfShellHandler {
        data: Rc::clone(&data),
    });
    if job_start(&spec, handler).is_none() {
        cmdq_error_bytes_id(
            item,
            &[b"failed to run command: ", shellcmd.as_slice()].concat(),
        );
        return cmd_retval::CMD_RETURN_ERROR;
    }

    if !wait {
        return cmd_retval::CMD_RETURN_NORMAL;
    }
    cmd_retval::CMD_RETURN_WAIT_DEFER
}

/// The job has ended: make the commands of the if or the else, queue them and let the item go on.
fn cmd_if_shell_callback(data: &IfShell, job: JobId) {
    let status = job_status_id(job);

    let state = if !WIFEXITED(status) || WEXITSTATUS(status) != 0 {
        data.cmd_else.as_ref()
    } else {
        Some(&data.cmd_if)
    };
    if let Some(state) = state {
        let made = state.borrow_mut().make_commands(&[]);
        cmd_run_shell_queue(made, data.item, data.client.as_ref().map(Held::id));
    }

    if let Some(item) = data.item {
        cmdq_continue_id(item);
    }
}
