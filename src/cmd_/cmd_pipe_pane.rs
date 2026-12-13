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
// No forbid: the command expands the format of the command line with `format_expand_time`, which
// takes the format tree as a raw pointer and gives a C string (one `unsafe` block in
// `cmd_pipe_pane_exec`). The fork and the child go through `sys`.
#![deny(unsafe_code)]
#![deny(clippy::undocumented_unsafe_blocks)]

use std::os::fd::{AsFd, AsRawFd, OwnedFd};

use crate::libc::{O_WRONLY, STDERR_FILENO, STDOUT_FILENO};
use crate::sys::{self, Fork, SignalMask, StdFd};
use crate::*;

pub static CMD_PIPE_PANE_ENTRY: cmd_entry = cmd_entry {
    name: "pipe-pane",
    alias: Some("pipep"),

    args: args_parse::new("IOot:", 0, 1, None),
    usage: "[-IOo] [-t target-pane] [shell-command]",

    target: cmd_entry_flag::new(b't', cmd_find_type::CMD_FIND_PANE, cmd_find_flags::empty()),
    source: cmd_entry_flag::zeroed(),

    flags: cmd_flag::CMD_AFTERHOOK,
    exec: CmdExec::Safe(cmd_pipe_pane_exec),
};

/// Close the pipe of a pane, if it has one: the pane has no pipe afterwards. The event goes first
/// and then the descriptor, as in C. The result is true if the pane had a pipe.
fn cmd_pipe_pane_close(wp: PaneId) -> bool {
    let taken = with_state(|st| {
        st.panes
            .with_mut_any(wp, |p| (p.pipe_event.take(), p.pipe_fd.take()))
    });
    let had_pipe = matches!(taken, Some((_, Some(_))));
    drop(taken);
    had_pipe
}

/// The child of pipe-pane: set up the descriptors and run the command with the shell. It never
/// returns. `parent_end` and `child_end` are the two ends of the socket pair, and `oldset` is the
/// mask of signals from before the fork. A call that fails ends the child, as in C.
fn cmd_pipe_pane_child(
    parent_end: OwnedFd,
    child_end: OwnedFd,
    out: bool,
    in_: bool,
    oldset: &SignalMask,
    cmd: &CStr,
) -> ! {
    proc_clear_signals(server_proc(), 1);
    let _ = sys::sigprocmask_set(oldset);
    drop(parent_end);

    if sys::setpgid_self().is_err() {
        sys::exit_now(1);
    }

    // C does not check this call: a failed open fails the dup2 of the standard error below.
    let Ok(null_fd) = sys::open(c"/dev/null", O_WRONLY, 0) else {
        sys::exit_now(1);
    };
    let source = if out { &child_end } else { &null_fd };
    if sys::dup2_std(source.as_fd(), StdFd::In).is_err() {
        sys::exit_now(1);
    }
    if in_ {
        if sys::dup2_std(child_end.as_fd(), StdFd::Out).is_err() {
            sys::exit_now(1);
        }
    } else if sys::dup2_std(null_fd.as_fd(), StdFd::Out).is_err() {
        sys::exit_now(1);
    }
    if sys::dup2_std(null_fd.as_fd(), StdFd::Err).is_err() {
        sys::exit_now(1);
    }
    // The end of the child closes if it is not the standard output; all the other descriptors
    // close in `closefrom`, and a descriptor that is a standard one stays open, as in C.
    if in_ && child_end.as_raw_fd() != STDOUT_FILENO {
        drop(child_end);
    } else {
        std::mem::forget(child_end);
    }
    std::mem::forget(null_fd);
    sys::closefrom(STDERR_FILENO + 1);

    sys::execv(c"/bin/sh", &[c"sh", c"-c", cmd]);
    sys::exit_now(1)
}

#[expect(unsafe_code)]
fn cmd_pipe_pane_exec(self_: &cmd, item: CmdqItemId) -> cmd_retval {
    let args = &self_.args;
    let target = cmdq_get_target_id(item);
    let tc = cmdq_get_target_client_id(item);
    let (Some(wp), Some(s), Some(wl)) = (target.wp, target.s, target.wl) else {
        return cmd_retval::CMD_RETURN_NORMAL;
    };

    // Do nothing if pane is dead.
    if window_pane_exited_id(wp) {
        cmdq_error_id!(item, "target pane has exited");
        return cmd_retval::CMD_RETURN_ERROR;
    }

    // Destroy the old pipe.
    let had_pipe = cmd_pipe_pane_close(wp);
    if had_pipe && window_pane_destroy_ready_id(wp) {
        server_destroy_pane_id(wp, true);
        return cmd_retval::CMD_RETURN_NORMAL;
    }

    // If no pipe command, that is enough.
    let Some(command) = args
        .string(0)
        .filter(|command| !command.to_bytes().is_empty())
    else {
        return cmd_retval::CMD_RETURN_NORMAL;
    };

    // With -o, only open the new pipe if there was no previous one. This
    // allows a pipe to be toggled with a single key, for example:
    //
    // 	bind ^p pipep -o 'cat >>~/output'
    if args.has(b'o') && had_pipe {
        return cmd_retval::CMD_RETURN_NORMAL;
    }

    // What do we want to do? Neither -I or -O is -O.
    let (in_, out) = if args.has(b'I') {
        (true, args.has(b'O'))
    } else {
        (false, true)
    };

    // Open the new pipe.
    let (parent_end, child_end) = match sys::socketpair() {
        Ok(pair) => pair,
        Err(error) => {
            cmdq_error_id!(item, "socketpair error: {}", error);
            return cmd_retval::CMD_RETURN_ERROR;
        }
    };

    // Expand the command.
    let mut ft = FormatTree::new(
        cmdq_get_client_id(item),
        Some(item),
        FORMAT_NONE,
        format_flags::empty(),
    );
    ft.defaults(tc, Some(s), Some(wl), Some(wp));
    // SAFETY: the tree is valid until `ft` is dropped, and `command` is a C string. The text that
    // it gives is a C string that is freed here, after it is copied.
    let cmd = unsafe {
        let expanded = format_expand_time(ft.as_ptr(), command.as_ptr().cast());
        let cmd = CStr::from_ptr(expanded.cast()).to_owned();
        free_(expanded);
        cmd
    };
    drop(ft);

    // Fork the child. The order is fixed: block all signals, fork, then the child clears the
    // signals of the server and restores the old mask, and the parent restores it.
    let oldset = sys::sigprocmask_block_all().unwrap_or_default();
    let (pid, error) = match sys::fork() {
        Ok(Fork::Child(_)) => cmd_pipe_pane_child(parent_end, child_end, out, in_, &oldset, &cmd),
        Ok(Fork::Parent(pid)) => (pid, None),
        Err(error) => (-1, Some(error)),
    };
    with_state(|st| st.panes.with_mut_any(wp, |p| p.pipe_pid = pid));
    let _ = sys::sigprocmask_set(&oldset);
    if let Some(error) = error {
        drop(parent_end);
        drop(child_end);
        cmdq_error_id!(item, "fork error: {}", error);
        return cmd_retval::CMD_RETURN_ERROR;
    }

    // Parent process.
    drop(child_end);

    let _ = sys::setblocking(parent_end.as_fd(), false);
    let event = BufferEvent::new(
        parent_end.as_fd(),
        Some(cmd_pipe_pane_read_callback),
        Some(cmd_pipe_pane_write_callback),
        Some(cmd_pipe_pane_error_callback),
        id_bits(wp),
    );
    if out {
        event.enable(EV_WRITE);
    }
    if in_ {
        event.enable(EV_READ);
    }
    with_state(|st| {
        st.panes.with_mut_any(wp, |p| {
            p.pipe_fd = Some(parent_end);
            p.pipe_offset = p.offset;
            p.pipe_event = Some(event);
        })
    });

    cmd_retval::CMD_RETURN_NORMAL
}

/// The pipe has bytes for the pane (pipe-pane -I): write them to the pane as input.
extern "C-unwind" fn cmd_pipe_pane_read_callback(_bufev: *mut bufferevent, data: *mut c_void) {
    let wp: PaneId = id_from_bits(data);
    // The bytes go to the pty of the pane, if it is open: the write adds to the output of that
    // event and runs no callback.
    let done = with_state(|st| {
        st.panes.with_any(wp, |p| {
            let mut input = p.pipe_event.as_ref()?.input();
            let available = input.len();
            log_debug!("%%{} pipe read {}", wp.0, available);

            if let Some(event) = p.event.as_ref() {
                event.write(input.data());
            }
            input.drain(available);
            Some(())
        })
    })
    .flatten();
    if done.is_none() {
        return;
    }

    if window_pane_destroy_ready_id(wp) {
        server_destroy_pane_id(wp, true);
    }
}

/// The bytes for the pipe are written (pipe-pane -O).
extern "C-unwind" fn cmd_pipe_pane_write_callback(_bufev: *mut bufferevent, data: *mut c_void) {
    let wp: PaneId = id_from_bits(data);

    log_debug!("%%{} pipe empty", wp.0);

    if window_pane_destroy_ready_id(wp) {
        server_destroy_pane_id(wp, true);
    }
}

/// The pipe has an error or its end (the command has ended): close it.
extern "C-unwind" fn cmd_pipe_pane_error_callback(
    _bufev: *mut bufferevent,
    _what: i16,
    data: *mut c_void,
) {
    let wp: PaneId = id_from_bits(data);

    log_debug!("%%{} pipe error", wp.0);

    cmd_pipe_pane_close(wp);

    if window_pane_destroy_ready_id(wp) {
        server_destroy_pane_id(wp, true);
    }
}
