// Copyright (c) 2009 Tiago Cunha <me@tiagocunha.org>
// Copyright (c) 2009 Nicholas Marriott <nicholas.marriott@gmail.com>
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
use std::collections::BTreeMap;
use std::rc::Rc;

use crate::libc::{WEXITSTATUS, WIFEXITED, WIFSIGNALED, WTERMSIG, strtod_prefix};
use crate::*;

pub static CMD_RUN_SHELL_ENTRY: cmd_entry = cmd_entry {
    name: "run-shell",
    alias: Some("run"),

    args: args_parse::new("bc:Cd:En:s:t:", 0, -1, Some(cmd_run_shell_args_parse)),
    usage: "[-bCE] [-c start-directory] [-d delay] [-n name] [-t target-pane] [shell-command [argument ...]]",

    target: cmd_entry_flag::new(
        b't',
        cmd_find_type::CMD_FIND_PANE,
        cmd_find_flags::CMD_FIND_CANFAIL,
    ),

    flags: cmd_flag::CMD_DEFERGUARD,
    exec: CmdExec::Safe(cmd_run_shell_exec),
    source: cmd_entry_flag::zeroed(),
};

/// What run-shell keeps from its exec to the end of its job. The fields drop in the order of the
/// C free: the timer, the reference of the session, the reference of the client, the state of the
/// commands (the text and the directory are plain values).
struct RunShell {
    timer: Timer,
    session: Option<Held<SessionId>>,
    client: Option<Held<ClientId>>,
    /// The state that makes the commands of -C.
    state: RefCell<Option<args_command_state<'static>>>,
    cwd: Vec<u8>,
    /// The shell command, `None` if the command has no text.
    cmd: Option<Vec<u8>>,
    /// The item that waits for the command, `None` if it does not wait.
    item: Option<CmdqItemId>,
    wp: Option<PaneId>,
    flags: job_flag,
    /// The name of -n, while the timer waits.
    name: Option<Vec<u8>>,
}

/// The key of a `RunShell` that waits for its timer.
#[derive(Clone, Copy)]
struct ShellId(u64);

impl IdBits for ShellId {
    fn to_bits(self) -> u64 {
        self.0
    }

    fn from_bits(bits: u64) -> Self {
        Self(bits)
    }
}

/// The commands that wait for their timer. The timer gets the key in the bits of its argument,
/// and a timer that fires takes its entry out.
struct Shells {
    next: u64,
    map: BTreeMap<u64, Rc<RunShell>>,
}

impl Drop for Shells {
    /// The thread ends: the entries hold references that are removed through the server state,
    /// which may be gone, so they are forgotten (as C leaves them at exit).
    fn drop(&mut self) {
        for (_, shell) in std::mem::take(&mut self.map) {
            std::mem::forget(shell);
        }
    }
}

thread_local! {
    static SHELLS: RefCell<Shells> = const {
        RefCell::new(Shells { next: 0, map: BTreeMap::new() })
    };
}

/// The job of run-shell: the data goes with the job, and the drop of the handler is the free
/// callback of C.
struct RunShellHandler {
    data: Rc<RunShell>,
}

impl JobHandler for RunShellHandler {
    fn complete(&self, job: JobId) {
        cmd_run_shell_callback(&self.data, job);
    }
}

pub fn cmd_run_shell_args_parse(args: &args, _idx: u32) -> args_parse_type {
    if args.has(b'C') {
        return args_parse_type::ARGS_PARSE_COMMANDS_OR_STRING;
    }

    args_parse_type::ARGS_PARSE_STRING
}

/// Show a line of the output of the command: in the pane of -t if it is there, else to the client
/// of the item, else in the pane of the client or of the best session, in view mode.
fn cmd_run_shell_print(data: &RunShell, msg: &[u8]) {
    let msg = until_nul(msg);
    let mut wp = data.wp.filter(|&wp| window_pane_find_id(wp.0).is_some());

    if wp.is_none() {
        if let Some(item) = data.item {
            cmdq_print_bytes_id(item, msg);
            return;
        }
        if let Some(c) = data.client.as_ref().map(Held::id)
            && let Some((_, Some(s))) = client_flags_and_session(c)
        {
            wp = session_curw(s)
                .and_then(winlink_window)
                .and_then(window_active_id);
        }
        if wp.is_none() {
            wp = cmd_find_state::from_nothing(cmd_find_flags::empty()).and_then(|fs| fs.wp);
        }
    }
    let Some(wp) = wp else {
        return;
    };
    if !pane_exists_any(wp) {
        return;
    }

    if window_pane_mode_id(wp) != WINDOW_PANE_VIEW_MODE
        && window_pane_set_mode_id(wp, None, &WINDOW_VIEW_MODE, None, None, None) == -1
    {
        return;
    }
    window_copy_add_bytes(wp, msg);
}

/// The delay of -d as `strtod` reads it, or `None` if it is not all of the text or not a number of
/// seconds from 0 to `INT_MAX`.
fn cmd_run_shell_delay(text: &[u8]) -> Option<f64> {
    let text = until_nul(text);
    let (d, taken) = strtod_prefix(text);
    let range = 0.0..=f64::from(i32::MAX);
    (!text.is_empty() && taken == text.len() && range.contains(&d)).then_some(d)
}

/// Cancel the timer of this name, if one waits. A command that waits for it goes on.
fn cmd_run_shell_cancel(name: &[u8]) {
    let data = SHELLS.with_borrow_mut(|shells| {
        let key = shells
            .map
            .iter()
            .find(|(_, data)| data.name.as_deref() == Some(name))
            .map(|(&key, _)| key)?;
        shells.map.remove(&key)
    });
    let Some(data) = data else {
        return;
    };
    log_debug!("cmd_run_shell_cancel: cancelling timer {}", _b(name));
    if let Some(item) = data.item {
        cmdq_continue_id(item);
    }
}

fn cmd_run_shell_exec(self_: &cmd, item: CmdqItemId) -> cmd_retval {
    let args = &self_.args;
    let target = cmdq_get_target_id(item);
    let c = cmdq_get_client_id(item);
    let tc = cmdq_get_target_client_id(item);
    let s = target.s;
    let wp = target.wp;
    let mut d: f64 = 0.0;
    let wait = !args.has(b'b');

    let name = args
        .flag_values(b'n')
        .last()
        .and_then(args_value::as_bytes)
        .map(|name| format_single_from_target_bytes(item, name));
    if name
        .as_deref()
        .is_some_and(|name| until_nul(name).is_empty())
    {
        cmdq_error_id!(item, "empty timer name");
        return cmd_retval::CMD_RETURN_ERROR;
    }

    let delay = args.flag_values(b'd').last().and_then(args_value::as_bytes);
    if let Some(delay) = delay {
        match cmd_run_shell_delay(delay) {
            Some(delay) => d = delay,
            None => {
                cmdq_error_bytes_id(item, &[b"invalid delay time: ", delay].concat());
                return cmd_retval::CMD_RETURN_ERROR;
            }
        }
    }

    if let Some(name) = &name {
        cmd_run_shell_cancel(name);
    }
    if delay.is_none() && args.count() == 0 {
        return cmd_retval::CMD_RETURN_NORMAL;
    }

    let mut cmd = None;
    let mut state = None;
    if !args.has(b'C') {
        if let Some(text) = args.string(0) {
            // The arguments after the command are the formats 1, 2 and so on.
            let mut ft = FormatTree::from_target(item);
            for i in 1..args.count() {
                let arg = args.string(i).map_or(&b"(null)"[..], CStr::to_bytes);
                ft.add_bytes(i.to_string(), arg);
            }
            cmd = Some(ft.expand(text.to_bytes()));
        }
    } else if args.count() != 0 {
        state = Some(args_command_state::new(self_, item, 0, None, wait, true));
    }

    let (client, item_wait, flags) = if wait {
        (c, Some(item), job_flag::empty())
    } else {
        (tc, None, job_flag::JOB_NOWAIT)
    };
    let cwd = if args.has(b'c') {
        let text = args.flag_values(b'c').last().and_then(args_value::as_bytes);
        format_single_from_target_bytes(item, text.unwrap_or_default())
    } else {
        client_cwd_id(c, s)
    };
    let flags = if args.has(b'E') {
        flags | job_flag::JOB_SHOWSTDERR
    } else {
        flags
    };

    let key = SHELLS.with_borrow_mut(|shells| {
        shells.next += 1;
        shells.next
    });
    let mut data = RunShell {
        timer: Timer::new(),
        session: s.map(|s| Held::with_drop_from(s, "cmd_run_shell_exec", "cmd_run_shell_free")),
        client: client.map(|c| Held::new(c, "cmd_run_shell_exec")),
        state: RefCell::new(state),
        cwd,
        cmd,
        item: item_wait,
        wp: if args.has(b't') { wp } else { None },
        flags,
        name,
    };
    data.timer.set(cmd_run_shell_timer, id_bits(ShellId(key)));
    let data = Rc::new(data);
    if delay.is_some() {
        let tv = timeval {
            tv_sec: d as time_t,
            tv_usec: ((d - (d as time_t as f64)) * 1000000.0) as libc::suseconds_t,
        };
        data.timer.add(Some(&tv));
    } else {
        data.timer.active(EV_TIMEOUT as i32, 1);
    }
    SHELLS.with_borrow_mut(|shells| shells.map.insert(key, data));

    if !wait {
        return cmd_retval::CMD_RETURN_NORMAL;
    }
    cmd_retval::CMD_RETURN_WAIT_DEFER
}

extern "C-unwind" fn cmd_run_shell_timer(_fd: c_int, _events: c_short, arg: *mut c_void) {
    let key: ShellId = id_from_bits(arg);
    let Some(data) = SHELLS.with_borrow_mut(|shells| shells.map.remove(&key.0)) else {
        return;
    };
    cmd_run_shell_fire(&data);
}

/// The timer has fired: start the job, or make the commands of -C. The data is freed when its
/// last owner drops it: here if there is no job, else when the job is freed.
fn cmd_run_shell_fire(data: &Rc<RunShell>) {
    let c = data.client.as_ref().map(Held::id);

    if data.state.borrow().is_none() {
        let Some(cmd) = &data.cmd else {
            if let Some(item) = data.item {
                cmdq_continue_id(item);
            }
            return;
        };
        let spec = JobSpec {
            cmd: Some(cmd),
            argv: &[],
            env: None,
            session: data.session.as_ref().map(Held::id),
            cwd: Some(&data.cwd),
            flags: data.flags,
            sx: -1,
            sy: -1,
        };
        let handler = Rc::new(RunShellHandler {
            data: Rc::clone(data),
        });
        if job_start(&spec, handler).is_none() {
            match data.item {
                None => {
                    let text = [b"failed to run command: ", cmd.as_slice()].concat();
                    status_message_set_id(c, -1, 1, false, false, &text);
                }
                Some(item) => {
                    cmdq_error_bytes_id(
                        item,
                        &[b"failed to run command: ", cmd.as_slice()].concat(),
                    );
                    cmdq_continue_id(item);
                }
            }
        }
        return;
    }

    let made = data
        .state
        .borrow_mut()
        .as_mut()
        .map(|state| state.make_commands(&[]));
    if let Some(made) = made {
        cmd_run_shell_queue(made, data.item, c);
    }

    if let Some(item) = data.item {
        cmdq_continue_id(item);
    }
}

/// Queue the commands that run-shell -C and if-shell made, or show why there are none. A command
/// that waits (`item`) gets the commands after its item and the error as its own error; a command
/// that does not wait puts the commands in the queue of the client `c`, and shows the error in the
/// status line of `c` with its first byte in upper case.
pub fn cmd_run_shell_queue(
    made: Result<Rc<cmd_list>, Vec<u8>>,
    item: Option<CmdqItemId>,
    c: Option<ClientId>,
) {
    match made {
        Err(mut text) => match item {
            None => {
                if let Some(first) = text.first_mut() {
                    first.make_ascii_uppercase();
                }
                status_message_set_id(c, -1, 1, false, false, &text);
            }
            Some(item) => cmdq_error_bytes_id(item, &text),
        },
        Ok(cmdlist) => match item {
            None => {
                let new_item = cmdq_new_commands(&cmdlist, None);
                cmdq_append_id(c, new_item);
            }
            Some(item) => {
                let state = cmdq_get_state_id(item);
                let new_item = cmdq_new_commands(&cmdlist, state.as_ref());
                cmdq_insert_after_id(item, new_item);
            }
        },
    }
}

/// The job has ended: show its output and the way it ended, set the status of the client and let
/// the item go on.
fn cmd_run_shell_callback(data: &RunShell, job: JobId) {
    let output = job_output_id(job);
    let cmd = data.cmd.as_deref().unwrap_or_default();

    // The lines that end with a newline, then what is left.
    if let Some((rest, lines)) = output
        .split(|&b| b == b'\n')
        .collect::<Vec<_>>()
        .split_last()
    {
        for line in lines {
            cmd_run_shell_print(data, line);
        }
        if !rest.is_empty() {
            cmd_run_shell_print(data, rest);
        }
    }

    let status = job_status_id(job);
    let mut msg = None;
    let mut retcode: i32;
    if WIFEXITED(status) {
        retcode = WEXITSTATUS(status);
        if retcode != 0 {
            msg = Some([b"'", cmd, b"' returned ", retcode.to_string().as_bytes()].concat());
        }
    } else if WIFSIGNALED(status) {
        retcode = WTERMSIG(status);
        msg = Some(
            [
                b"'",
                cmd,
                b"' terminated by signal ",
                retcode.to_string().as_bytes(),
            ]
            .concat(),
        );
        retcode += 128;
    } else {
        retcode = 0;
    }
    if let Some(msg) = msg {
        cmd_run_shell_print(data, &msg);
    }

    if let Some(item) = data.item {
        if let Some(c) = cmdq_get_client_id(item)
            && client_flags_and_session(c).is_some_and(|(_, s)| s.is_none())
        {
            with_state(|st| st.clients.with_mut_any(c, |c| c.retval = retcode));
        }
        cmdq_continue_id(item);
    }
}
