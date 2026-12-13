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
// No forbid: the command makes a pipe with `socketpair` (and reads its error with `strerror`),
// forks and runs the shell in the child (`fork`, `execl`, `_exit`, the signal mask and the
// descriptors of the child), and it owns the raw buffer event of the pipe (`bufferevent_new`,
// `bufferevent_enable`, `bufferevent_free`, and in the callbacks `EVBUFFER_INPUT`,
// `bufferevent_write` and `evbuffer_drain`).
#![deny(clippy::undocumented_unsafe_blocks)]

use crate::compat::closefrom;
use crate::libc::{
    _exit, AF_UNIX, O_WRONLY, PF_UNSPEC, SIG_BLOCK, SIG_SETMASK, STDERR_FILENO, STDIN_FILENO,
    STDOUT_FILENO, close, dup2, execl, open, sigfillset, sigprocmask, sigset_t, socketpair,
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

/// The descriptor and the buffer event of the pipe of a pane, if it has a pipe.
fn cmd_pipe_pane_pipe(wp: PaneId) -> Option<(i32, *mut bufferevent)> {
    with_state(|st| {
        st.panes.with_any(wp, |p| {
            (p.pipe_fd != -1).then_some((p.pipe_fd, p.pipe_event))
        })
    })
    .flatten()
}

/// Close the pipe of a pane: the pane has no pipe afterwards.
fn cmd_pipe_pane_close(wp: PaneId, fd: i32, event: *mut bufferevent) {
    // SAFETY: `event` is the buffer event of the pipe and `fd` its descriptor: the pane code sets
    // both together, and this is the only place (with the error callback) that frees them. The
    // pane forgets both in the next step, before any other code can use them.
    unsafe {
        bufferevent_free(event);
        close(fd);
    }
    with_state(|st| {
        st.panes.with_mut_any(wp, |p| {
            p.pipe_fd = -1;
            p.pipe_event = null_mut();
        })
    });
}

/// The pane ID that the callbacks of the pipe of a pane get in place of a pointer.
fn cmd_pipe_pane_data(wp: PaneId) -> *mut c_void {
    wp.0 as usize as *mut c_void
}

/// The pane of the data of a callback of the pipe.
fn cmd_pipe_pane_from_data(data: *mut c_void) -> PaneId {
    PaneId(data as usize as u32)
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
    let mut pipe_fd: [i32; 2] = [0; 2];

    // Do nothing if pane is dead.
    if window_pane_exited_id(wp) {
        cmdq_error_id!(item, "target pane has exited");
        return cmd_retval::CMD_RETURN_ERROR;
    }

    // Destroy the old pipe.
    let old_pipe = cmd_pipe_pane_pipe(wp);
    let old_fd = old_pipe.map_or(-1, |(fd, _)| fd);
    if let Some((fd, event)) = old_pipe {
        cmd_pipe_pane_close(wp, fd, event);

        if window_pane_destroy_ready_id(wp) {
            server_destroy_pane_id(wp, true);
            return cmd_retval::CMD_RETURN_NORMAL;
        }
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
    if args.has(b'o') && old_fd != -1 {
        return cmd_retval::CMD_RETURN_NORMAL;
    }

    // What do we want to do? Neither -I or -O is -O.
    let (in_, out) = if args.has(b'I') {
        (true, args.has(b'O'))
    } else {
        (false, true)
    };

    // Open the new pipe.
    // SAFETY: `pipe_fd` is an array of two ints, which `socketpair` writes.
    if unsafe { socketpair(AF_UNIX, libc::SOCK_STREAM, PF_UNSPEC, pipe_fd.as_mut_ptr()) } != 0 {
        // SAFETY: `errno` is the error of the call before.
        let cause = unsafe { strerror(errno!()) };
        cmdq_error_id!(item, "socketpair error: {}", cause);
        return cmd_retval::CMD_RETURN_ERROR;
    }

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
        // SAFETY: the signal mask is the one from before the fork, and the descriptors are the
        // socket pair, which nothing else has.
        let cause = unsafe {
            sigprocmask(SIG_SETMASK, &raw const oldset, null_mut());
            let cause = strerror(errno!());
            close(pipe_fd[0]);
            close(pipe_fd[1]);
            cause
        };
        cmdq_error_id!(item, "fork error: {}", cause);
        return cmd_retval::CMD_RETURN_ERROR;
    }

    // Parent process.
    // SAFETY: the signal mask is the one from before the fork, `pipe_fd[1]` is the end of the child,
    // and `pipe_fd[0]` is the end that the pane keeps. The buffer event takes the descriptor and
    // the ID of the pane, which the callbacks look up.
    let event = unsafe {
        sigprocmask(SIG_SETMASK, &raw const oldset, null_mut());
        close(pipe_fd[1]);

        with_state(|st| {
            st.panes.with_mut_any(wp, |p| {
                p.pipe_fd = pipe_fd[0];
                p.pipe_offset = p.offset;
            })
        });

        setblocking(pipe_fd[0], 0);
        let event = bufferevent_new(
            pipe_fd[0],
            Some(cmd_pipe_pane_read_callback),
            Some(cmd_pipe_pane_write_callback),
            Some(cmd_pipe_pane_error_callback),
            cmd_pipe_pane_data(wp),
        );
        if event.is_null() {
            fatalx("out of memory");
        }
        if out {
            bufferevent_enable(event, EV_WRITE);
        }
        if in_ {
            bufferevent_enable(event, EV_READ);
        }
        event
    };
    with_state(|st| st.panes.with_mut_any(wp, |p| p.pipe_event = event));

    cmd_retval::CMD_RETURN_NORMAL
}

/// The pipe has bytes for the pane (pipe-pane -I): write them to the pane as input.
extern "C-unwind" fn cmd_pipe_pane_read_callback(_bufev: *mut bufferevent, data: *mut c_void) {
    let wp = cmd_pipe_pane_from_data(data);
    let Some((pipe_event, event)) =
        with_state(|st| st.panes.with_any(wp, |p| (p.pipe_event, p.event)))
    else {
        return;
    };
    if pipe_event.is_null() {
        return;
    }

    // SAFETY: `pipe_event` is the buffer event of the pipe, which the pane holds until it closes
    // the pipe (the callbacks run while it is open). `event` is the buffer event of the pty, or
    // null: the bytes are not written then.
    unsafe {
        let evb = EVBUFFER_INPUT(pipe_event);
        let available = EVBUFFER_LENGTH(evb);
        log_debug!("%%{} pipe read {}", wp.0, available);

        if !event.is_null() {
            bufferevent_write(event, EVBUFFER_DATA(evb).cast(), available);
        }
        evbuffer_drain(evb, available);
    }

    if window_pane_destroy_ready_id(wp) {
        server_destroy_pane_id(wp, true);
    }
}

/// The bytes for the pipe are written (pipe-pane -O).
extern "C-unwind" fn cmd_pipe_pane_write_callback(_bufev: *mut bufferevent, data: *mut c_void) {
    let wp = cmd_pipe_pane_from_data(data);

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
    let wp = cmd_pipe_pane_from_data(data);

    log_debug!("%%{} pipe error", wp.0);

    if let Some((fd, event)) = cmd_pipe_pane_pipe(wp) {
        cmd_pipe_pane_close(wp, fd, event);
    }

    if window_pane_destroy_ready_id(wp) {
        server_destroy_pane_id(wp, true);
    }
}
