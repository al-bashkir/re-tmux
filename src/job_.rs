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
//! Jobs: child processes of the server, with a pipe or a pty to read from and write to.
//!
//! The jobs are in the table `ServerState.jobs`, by `JobId`. The job list of C has the newest job
//! first, so a walk of the IDs in reverse is that order. A job owns its handler (`JobHandler`):
//! the handler is dropped where C calls the free callback, in `job_free_id`.
//!
//! A job owns its `BufferEvent`, whose callbacks get the `JobId`, and its descriptor. The child is
//! made and run through `sys` (`fork`, `forkpty`, `exec`, the descriptors and the signals).
//!
//! What stays unsafe here is the environment of the session: `job_start` gets it from
//! `environ_for_session`, which takes the pointer of a session and gives a raw `Environ`.
#![deny(unsafe_code)]
#![deny(clippy::undocumented_unsafe_blocks)]

use std::ffi::{CStr, CString};
use std::os::fd::{AsFd, AsRawFd, OwnedFd};
use std::os::unix::ffi::OsStrExt;
use std::path::Path;
use std::rc::Rc;

use crate::libc::{
    O_RDWR, SIGCONT, SIGTERM, SIGTTIN, SIGTTOU, STDERR_FILENO, STDIN_FILENO, STDOUT_FILENO,
    WIFSTOPPED, WSTOPSIG, winsize,
};
use crate::options_::{OptionsOwner, options_global_s_string, options_read};
use crate::server_state::{JobId, id_bits, id_from_bits, session_ptr_any, with_state};
use crate::sys::{self, ChildProcess, Fork, ForkPty, SignalMask};
use crate::*;

#[derive(Eq, PartialEq)]
pub enum job_state {
    JOB_RUNNING,
    JOB_DEAD,
    JOB_CLOSED,
}

/// What a job does when its pipe has data, when it ends, and when it is freed (the drop of the
/// handler is the free callback of C). A method gets the ID of the job: the job is in the table
/// while the method runs. If a method frees the job, the free callback runs when the method
/// returns, because the caller of the method holds the handler until then.
pub trait JobHandler {
    /// The pipe has data to read.
    fn update(&self, _job: JobId) {}
    /// The job has ended and its pipe is closed. The job is freed right after.
    fn complete(&self, _job: JobId) {}
}

pub struct job {
    state: job_state,
    flags: job_flag,
    /// The command line, as a user sees it.
    cmd: Vec<u8>,
    pid: pid_t,
    status: i32,
    /// The buffered event of the pipe or pty. The callbacks get the ID of the job. It is before
    /// `fd`, so a drop of the job frees it before the descriptor closes.
    event: BufferEvent,
    /// The parent end of the pipe, or the master side of the pty.
    fd: OwnedFd,
    handler: Rc<dyn JobHandler>,
}

/// What `job_start` runs and how.
pub struct JobSpec<'a> {
    /// The command for the shell (`sh -c`). If it is `None` the job runs `argv` directly.
    pub cmd: Option<&'a [u8]>,
    pub argv: &'a [Vec<u8>],
    /// Variables to add to the environment of the session.
    pub env: Option<&'a Environ>,
    /// The session of the environment and the options, if any.
    pub session: Option<SessionId>,
    pub cwd: Option<&'a [u8]>,
    pub flags: job_flag,
    /// The size of the pty.
    pub sx: c_int,
    pub sy: c_int,
}

/// The IDs of the jobs, the newest first (the order of the job list of C).
fn job_ids_newest_first() -> Vec<JobId> {
    let mut ids = Vec::new();
    let mut after = None;
    while let Some((id, _)) = with_state(|s| s.jobs.next_live(after)) {
        ids.push(id);
        after = Some(id);
    }
    ids.reverse();
    ids
}

/// The address of a job, for the text of the log only (null if the job is gone). Nothing is read
/// through it.
fn job_log_addr(id: JobId) -> *const job {
    with_state(|s| s.jobs.with(id, std::ptr::from_ref)).unwrap_or(std::ptr::null())
}

/// The handler of a job.
fn job_handler(id: JobId) -> Option<Rc<dyn JobHandler>> {
    with_state(|s| s.jobs.with(id, |job| Rc::clone(&job.handler)))
}

/// What a child needs between `fork` and `exec` (all made before the fork).
struct JobChild<'a> {
    flags: job_flag,
    cwd: Option<&'a [u8]>,
    shell: &'a CStr,
    argv0: &'a CStr,
    /// The shell command; if it is `None`, `argv` is run.
    cmd: Option<&'a CStr>,
    argv: &'a [&'a CStr],
}

/// The part of a job that runs in the child, between `fork` and `exec`. It never returns. `pipe`
/// has the two ends of the socket pair (the end of the parent and the end of the child) if the job
/// has no pty. A call that fails ends the child, as in C.
fn job_child(
    args: &JobChild,
    child: &ChildProcess,
    env: &mut Environ,
    oldset: &SignalMask,
    pipe: Option<(OwnedFd, OwnedFd)>,
) -> ! {
    proc_clear_signals(server_proc(), 1);
    let _ = sys::sigprocmask_set(oldset);

    if let Some(cwd) = args.cwd {
        if std::env::set_current_dir(std::ffi::OsStr::from_bytes(cwd)).is_ok() {
            // The C format puts the text in a C string, so the bytes that are not UTF-8 print
            // as the old code printed them.
            env.set(
                b"PWD",
                environ_flags::empty(),
                String::from_utf8_lossy(cwd).as_bytes(),
            );
        } else if let Some(home) = find_home()
            && std::env::set_current_dir(std::ffi::OsStr::from_bytes(home.to_bytes())).is_ok()
        {
            env.set(
                b"PWD",
                environ_flags::empty(),
                home.to_string_lossy().as_bytes(),
            );
        } else if std::env::set_current_dir(Path::new("/")).is_ok() {
            env.set(b"PWD", environ_flags::empty(), b"/");
        } else {
            sys::exit_now(1);
        }
    }

    environ_push(child, env);

    if let Some((parent_end, child_end)) = pipe {
        // The end of the child stays open if it is one of the standard descriptors.
        let mut do_close = true;
        if sys::dup2_std(child_end.as_fd(), sys::StdFd::In).is_err() {
            sys::exit_now(1);
        }
        do_close = do_close && child_end.as_raw_fd() != STDIN_FILENO;
        if sys::dup2_std(child_end.as_fd(), sys::StdFd::Out).is_err() {
            sys::exit_now(1);
        }
        do_close = do_close && child_end.as_raw_fd() != STDOUT_FILENO;
        if args.flags.intersects(job_flag::JOB_SHOWSTDERR) {
            if sys::dup2_std(child_end.as_fd(), sys::StdFd::Err).is_err() {
                sys::exit_now(1);
            }
            do_close = do_close && child_end.as_raw_fd() != STDERR_FILENO;
        } else {
            let Ok(nullfd) = sys::open(c"/dev/null", O_RDWR, 0) else {
                sys::exit_now(1);
            };
            if sys::dup2_std(nullfd.as_fd(), sys::StdFd::Err).is_err() {
                sys::exit_now(1);
            }
            if nullfd.as_raw_fd() == STDERR_FILENO {
                std::mem::forget(nullfd);
            }
        }
        if !do_close {
            std::mem::forget(child_end);
        }
        drop(parent_end);
    }
    sys::closefrom(STDERR_FILENO + 1);

    if let Some(cmd) = args.cmd {
        if args.flags.intersects(job_flag::JOB_DEFAULTSHELL) {
            sys::set_variable(child, b"SHELL", args.shell.to_bytes());
        }
        sys::execv(args.shell, &[args.argv0, c"-c", cmd]);
    } else if let Some(first) = args.argv.first() {
        sys::execvp(first, args.argv);
    }
    sys::exit_now(1)
}

/// Start a job. It returns the ID of the job, or `None` if the pipe or the process could not be
/// made: then the handler is dropped.
#[expect(unsafe_code)]
pub fn job_start(spec: &JobSpec, handler: Rc<dyn JobHandler>) -> Option<JobId> {
    let __func__ = "job_run";
    let session = spec.session.map_or(null_mut(), session_ptr_any);
    // SAFETY: `session` is null or the pointer of a session of the table, and nothing here frees
    // a session. The box comes from `Box::into_raw` in `environ_for_session`.
    let mut env = unsafe {
        Box::from_raw(environ_for_session(
            session,
            i32::from(!CFG_FINISHED.load(atomic::Ordering::Acquire)),
        ))
    };
    if let Some(e) = spec.env {
        e.copy_to(&mut env);
    }

    let configured = if spec.flags.intersects(job_flag::JOB_DEFAULTSHELL) {
        // The options of the session, or the global ones if there is no session in the table.
        let of_session = if session.is_null() {
            None
        } else {
            spec.session.and_then(|s| {
                options_read(&[OptionsOwner::Session(s)], |sets| {
                    sets[0].string("default-shell")
                })
            })
        };
        Some(of_session.unwrap_or_else(|| options_global_s_string("default-shell")))
    } else {
        None
    };
    let shell = match configured {
        Some(shell) if checkshell_bytes(&shell) => {
            CString::new(until_nul(&shell)).unwrap_or_default()
        }
        // SAFETY: `_PATH_BSHELL` is a constant C string.
        _ => CString::from(c"/bin/sh"),
    };
    let argv0 = CString::new(shell_argv0_bytes(shell.to_bytes(), false)).unwrap_or_default();

    // Everything the child needs is made before the fork.
    let cmd_c = spec.cmd.and_then(|cmd| CString::new(cmd).ok());
    let argv_c: Vec<CString> = spec
        .argv
        .iter()
        .map_while(|arg| CString::new(arg.as_slice()).ok())
        .collect();
    let argv_refs: Vec<&CStr> = argv_c.iter().map(CString::as_c_str).collect();
    if spec.cmd.is_some() && cmd_c.is_none() {
        // A command with a NUL byte cannot come from a C string.
        return None;
    }

    let pty = spec.flags.intersects(job_flag::JOB_PTY);

    // The order is fixed: block all signals, fork, then the child clears the signals of the server
    // and restores the old mask, and the parent restores it.
    let oldset = sys::sigprocmask_block_all().unwrap_or_default();

    let mut pipe = None;
    let forked = if pty {
        let ws = winsize {
            ws_row: spec.sy as u16,
            ws_col: spec.sx as u16,
            ws_xpixel: 0,
            ws_ypixel: 0,
        };
        sys::forkpty(&ws, None).map(|forked| match forked {
            ForkPty::Parent(pid, master) => (Fork::Parent(pid), Some(master)),
            ForkPty::Child(child) => (Fork::Child(child), None),
        })
    } else {
        match sys::socketpair() {
            Ok(ends) => {
                pipe = Some(ends);
                sys::fork().map(|forked| (forked, None))
            }
            Err(_) => {
                let _ = sys::sigprocmask_set(&oldset);
                return None;
            }
        }
    };

    match spec.cmd {
        None => {
            argv_log(__func__, spec.argv);
            log_debug!(
                "{} cwd={} shell={}",
                __func__,
                _b(spec.cwd.unwrap_or_default()),
                _b(shell.to_bytes()),
            );
        }
        Some(cmd) => log_debug!(
            "{} cmd={} cwd={} shell={}",
            __func__,
            _b(cmd),
            _b(spec.cwd.unwrap_or_default()),
            _b(shell.to_bytes()),
        ),
    }

    let Ok((forked, master)) = forked else {
        drop(pipe);
        let _ = sys::sigprocmask_set(&oldset);
        return None;
    };
    let pid = match forked {
        Fork::Child(child) => {
            let args = JobChild {
                flags: spec.flags,
                cwd: spec.cwd,
                shell: &shell,
                argv0: &argv0,
                cmd: cmd_c.as_deref(),
                argv: &argv_refs,
            };
            job_child(&args, &child, &mut env, &oldset, pipe)
        }
        Fork::Parent(pid) => pid,
    };

    let _ = sys::sigprocmask_set(&oldset);
    drop(env);

    let cmd = match spec.cmd {
        Some(cmd) => cmd.to_vec(),
        None => {
            let line = String::from_utf8_lossy(&argv_stringify(spec.argv)).into_owned();
            line.into_bytes()
        }
    };
    let fd = match master {
        Some(master) => master,
        None => {
            // The parent closes its copy of the end that the child has.
            let (parent_end, child_end) = pipe?;
            drop(child_end);
            parent_end
        }
    };
    let id = with_state(|s| {
        let id = JobId(s.next_job.get());
        s.next_job.set(id.0 + 1);
        id
    });
    // The job owns the descriptor and keeps it open until it has dropped the event.
    let _ = sys::setblocking(fd.as_fd(), false);
    let event = BufferEvent::new(
        fd.as_fd(),
        Some(job_read_callback),
        Some(job_write_callback),
        Some(job_error_callback),
        id_bits(id),
    );
    event.enable(EV_READ | EV_WRITE);
    let job = Box::new(job {
        state: job_state::JOB_RUNNING,
        flags: spec.flags,
        cmd,
        pid,
        status: 0,
        fd,
        event,
        handler,
    });
    let job_addr: *const job = with_state(|s| s.jobs.insert(id, job, 0)).as_ptr();

    with_state(|s| {
        s.jobs.with(id, |job| {
            log_debug!("run job {:p}: {} pid {}", job_addr, _b(&job.cmd), job.pid);
        })
    });
    Some(id)
}

/// Free a job: the handler is dropped (the free callback), the process gets `SIGTERM` and the pipe
/// is closed. Nothing happens if the job is gone.
pub fn job_free_id(id: JobId) {
    let Some(boxed) = with_state(|s| s.jobs.remove(id)) else {
        return;
    };
    let job = std::cell::RefCell::into_inner(*boxed);
    log_debug!("free job {:p}: {}", &raw const job, _b(&job.cmd));

    drop(job.cmd);
    drop(job.handler);
    if job.pid != -1 {
        let _ = sys::kill(job.pid, SIGTERM);
    }
    // The event goes first, then the descriptor closes.
    drop(job.event);
    drop(job.fd);
}

/// Set the size of the pty of a job. Nothing happens if the job has no pty.
pub fn job_resize_id(id: JobId, sx: c_uint, sy: c_uint) {
    let Some(flags) = with_state(|s| s.jobs.with(id, |job| job.flags)) else {
        return;
    };
    if !flags.intersects(job_flag::JOB_PTY) {
        return;
    }
    log_debug!("resize job {:p}: {}x{}", job_log_addr(id), sx, sy);
    let ws = winsize {
        ws_row: sy as u16,
        ws_col: sx as u16,
        ws_xpixel: 0,
        ws_ypixel: 0,
    };

    let result = with_state(|s| s.jobs.with(id, |job| sys::tiocswinsz(job.fd.as_fd(), &ws)));
    if let Some(Err(_)) = result {
        fatal("ioctl failed");
    }
}

extern "C-unwind" fn job_read_callback(_bufev: *mut bufferevent, data: *mut c_void) {
    let id: JobId = id_from_bits(data);
    if let Some(handler) = job_handler(id) {
        handler.update(id);
    }
}

extern "C-unwind" fn job_write_callback(_bufev: *mut bufferevent, data: *mut c_void) {
    let id: JobId = id_from_bits(data);
    let Some((len, flags, pid, cmd)) = with_state(|s| {
        s.jobs.with(id, |job| {
            (
                job.event.output().len(),
                job.flags,
                job.pid,
                job.cmd.clone(),
            )
        })
    }) else {
        return;
    };

    log_debug!(
        "job write {:p}: {}, pid {}, output left {}",
        job_log_addr(id),
        _b(&cmd),
        pid,
        len,
    );

    if len == 0 && !flags.intersects(job_flag::JOB_KEEPWRITE) {
        with_state(|s| {
            s.jobs.with(id, |job| {
                let _ = sys::shutdown_write(job.fd.as_fd());
                job.event.disable(EV_WRITE);
            })
        });
    }
}

extern "C-unwind" fn job_error_callback(
    _bufev: *mut bufferevent,
    _events: libc::c_short,
    data: *mut c_void,
) {
    let id: JobId = id_from_bits(data);
    let Some((dead, pid, cmd)) = with_state(|s| {
        s.jobs.with(id, |job| {
            (job.state == job_state::JOB_DEAD, job.pid, job.cmd.clone())
        })
    }) else {
        return;
    };
    log_debug!(
        "job error {:p}: {}, pid {}",
        job_log_addr(id),
        _b(&cmd),
        pid
    );
    if dead {
        job_complete(id);
    } else {
        with_state(|s| {
            s.jobs.with_mut(id, |job| {
                job.event.disable(EV_READ);
                job.state = job_state::JOB_CLOSED;
            })
        });
    }
}

/// The job has ended: call its handler, then free it. The handler is not kept while the job is
/// freed, so the free callback runs in `job_free_id`.
fn job_complete(id: JobId) {
    if let Some(handler) = job_handler(id) {
        handler.complete(id);
    }
    job_free_id(id);
}

/// A child process has ended or stopped (called for each `waitpid` result).
pub fn job_check_died(pid: pid_t, status: i32) {
    let Some(id) = job_ids_newest_first()
        .into_iter()
        .find(|&id| with_state(|s| s.jobs.with(id, |job| job.pid == pid)) == Some(true))
    else {
        return;
    };

    if WIFSTOPPED(status) {
        if WSTOPSIG(status) == SIGTTIN || WSTOPSIG(status) == SIGTTOU {
            return;
        }
        let _ = sys::killpg(pid, SIGCONT);
        return;
    }
    let Some(cmd) = with_state(|s| s.jobs.with(id, |job| job.cmd.clone())) else {
        return;
    };
    log_debug!(
        "job died {:p}: {} pid {}",
        job_log_addr(id),
        _b(&cmd),
        pid as c_long
    );

    let closed = with_state(|s| {
        s.jobs.with_mut(id, |job| {
            job.status = status;
            let closed = job.state == job_state::JOB_CLOSED;
            if !closed {
                job.pid = -1;
                job.state = job_state::JOB_DEAD;
            }
            closed
        })
    });
    if closed == Some(true) {
        job_complete(id);
    }
}

/// Send `SIGTERM` to every job that has a process.
pub fn job_kill_all() {
    for id in job_ids_newest_first() {
        if let Some(pid) = with_state(|s| s.jobs.with(id, |job| job.pid))
            && pid != -1
        {
            let _ = sys::kill(pid, SIGTERM);
        }
    }
}

/// Is a job that the server waits for still running?
pub fn job_still_running() -> bool {
    job_ids_newest_first().into_iter().any(|id| {
        with_state(|s| {
            s.jobs.with(id, |job| {
                !job.flags.intersects(job_flag::JOB_NOWAIT) && job.state == job_state::JOB_RUNNING
            })
        }) == Some(true)
    })
}

/// Print the list of jobs, the newest first, preceded by an empty line if `blank` is set.
pub fn job_print_summary(item: CmdqItemId, mut blank: bool) {
    let jobs: Vec<_> = job_ids_newest_first()
        .into_iter()
        .filter_map(|id| {
            with_state(|s| {
                s.jobs.with(id, |job| {
                    (job.cmd.clone(), job.fd.as_raw_fd(), job.pid, job.status)
                })
            })
        })
        .collect();
    for (n, (cmd, fd, pid, status)) in jobs.iter().enumerate() {
        if blank {
            cmdq_print_id!(item, "");
            blank = false;
        }
        // The line has the bytes of the command, also when they are not UTF-8.
        let mut line = format!("Job {n}: ").into_bytes();
        line.extend_from_slice(cmd);
        line.extend_from_slice(format!(" [fd={fd}, pid={pid}, status={status}]").as_bytes());
        cmdq_print_bytes_id(item, &line);
    }
}

/// The exit status of a job, 0 if the job is gone.
pub fn job_status_id(id: JobId) -> i32 {
    with_state(|s| s.jobs.with(id, |job| job.status)).unwrap_or_default()
}

/// A copy of what the job has written that nobody read yet (the input of its buffered event), or
/// nothing if the job is gone. The buffer is not changed.
pub fn job_output_id(id: JobId) -> Vec<u8> {
    with_state(|s| s.jobs.with(id, |job| job.event.input().data().to_vec())).unwrap_or_default()
}

/// Take what the job has written and nobody read yet: a copy of the input of its buffered event,
/// which is drained. It gives nothing if the job is gone.
pub fn job_take_output_id(id: JobId) -> Vec<u8> {
    with_state(|s| {
        s.jobs.with(id, |job| {
            let mut input = job.event.input();
            let data = input.data().to_vec();
            input.drain(data.len());
            data
        })
    })
    .unwrap_or_default()
}

/// Take `len` bytes off the front of what the job has written and nobody read yet. Nothing happens
/// if the job is gone.
pub fn job_drain_id(id: JobId, len: usize) {
    with_state(|s| s.jobs.with(id, |job| job.event.input().drain(len)));
}

/// Write bytes to the pty or the pipe of a job (`bufferevent_write`). Nothing happens if the job is
/// gone.
pub fn job_write_id(id: JobId, data: &[u8]) {
    with_state(|s| s.jobs.with(id, |job| job.event.write(data)));
}

/// Write a key to a job as the keys of a pane are written (`input_key`): the bytes depend on the
/// mode of the screen `s` that the job draws on. Nothing happens if the job is gone. It reaches
/// the table of jobs only, so a caller may hold a scope of another table.
pub fn job_send_key(id: JobId, s: &screen, key: key_code) {
    with_state(|st| st.jobs.with(id, |job| input_key(s, &job.event, key)));
}

/// Take the first line that the job has written and nobody read yet (`evbuffer_readline`: any run
/// of CR and LF ends a line), without its end, up to its first NUL byte as a C string. It gives
/// nothing if no line is complete, or if the job is gone.
pub fn job_readline_id(id: JobId) -> Option<Vec<u8>> {
    with_state(|s| s.jobs.with(id, |job| job.event.input().readline())).flatten()
}
