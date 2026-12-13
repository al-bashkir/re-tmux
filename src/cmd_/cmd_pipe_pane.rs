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
// No forbid: the command forks and runs the shell in the child (`fork`, `execl`, `_exit`, the
// signal mask and the descriptors of the child, and `strerror` for the error of the fork).
#![deny(clippy::undocumented_unsafe_blocks)]

use std::os::fd::{AsFd, AsRawFd};

use crate::compat::closefrom;
use crate::libc::{
    _exit, O_WRONLY, SIG_BLOCK, SIG_SETMASK, STDERR_FILENO, STDIN_FILENO, STDOUT_FILENO, close,
    dup2, execl, open, sigfillset, sigprocmask, sigset_t,
};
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
/// returns.
///
/// # Safety
/// It runs in the child that `fork` made, with `pipe_fd` the socket pair, `oldset` the mask of
/// signals from before the fork, and `cmd` the command.
unsafe fn cmd_pipe_pane_child(
    pipe_fd: [i32; 2],
    out: bool,
    in_: bool,
    oldset: &sigset_t,
    cmd: &CStr,
) -> ! {
    // SAFETY: the caller says this is the child. All the calls are on the descriptors that the
    // child owns, and the child ends with `execl` or `_exit`.
    unsafe {
        proc_clear_signals(server_proc(), 1);
        sigprocmask(SIG_SETMASK, oldset, null_mut());
        close(pipe_fd[0]);

        if libc::setpgid(0, 0) == -1 {
            _exit(1);
        }

        let null_fd = open(_PATH_DEVNULL, O_WRONLY, 0);
        #[expect(clippy::collapsible_else_if)]
        if out {
            if dup2(pipe_fd[1], STDIN_FILENO) == -1 {
                _exit(1);
            }
        } else {
            if dup2(null_fd, STDIN_FILENO) == -1 {
                _exit(1);
            }
        }
        #[expect(clippy::collapsible_else_if)]
        if in_ {
            if dup2(pipe_fd[1], STDOUT_FILENO) == -1 {
                _exit(1);
            }
            if pipe_fd[1] != STDOUT_FILENO {
                close(pipe_fd[1]);
            }
        } else {
            if dup2(null_fd, STDOUT_FILENO) == -1 {
                _exit(1);
            }
        }
        if dup2(null_fd, STDERR_FILENO) == -1 {
            _exit(1);
        }
        closefrom(STDERR_FILENO + 1);

        execl(
            _PATH_BSHELL.cast(),
            c"sh".as_ptr(),
            c"-c".as_ptr(),
            cmd.as_ptr(),
            null_mut::<c_void>(),
        );
        _exit(1)
    }
}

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
    let pipe_fd = [parent_end.as_raw_fd(), child_end.as_raw_fd()];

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

    // Fork the child.
    // SAFETY: `set` and `oldset` are sets of signals that the calls write before they read them.
    // The child runs only `cmd_pipe_pane_child`, which ends with `execl` or `_exit`.
    let (pid, oldset) = unsafe {
        let mut set: sigset_t = zeroed();
        let mut oldset: sigset_t = zeroed();
        sigfillset(&raw mut set);
        sigprocmask(SIG_BLOCK, &raw const set, &raw mut oldset);
        let pid = libc::fork();
        if pid == 0 {
            cmd_pipe_pane_child(pipe_fd, out, in_, &oldset, &cmd);
        }
        (pid, oldset)
    };
    with_state(|st| st.panes.with_mut_any(wp, |p| p.pipe_pid = pid));
    if pid == -1 {
        // SAFETY: the signal mask is the one from before the fork.
        let cause = unsafe {
            sigprocmask(SIG_SETMASK, &raw const oldset, null_mut());
            strerror(errno!())
        };
        drop(parent_end);
        drop(child_end);
        cmdq_error_id!(item, "fork error: {}", cause);
        return cmd_retval::CMD_RETURN_ERROR;
    }

    // Parent process.
    // SAFETY: the signal mask is the one from before the fork.
    unsafe { sigprocmask(SIG_SETMASK, &raw const oldset, null_mut()) };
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
