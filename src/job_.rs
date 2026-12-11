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
//! What stays FFI here is the libevent `bufferevent` of each job, and the calls that start and
//! stop the child (`fork`, `forkpty`, `exec`, `socketpair`, `ioctl`, `kill`).
#![deny(clippy::undocumented_unsafe_blocks)]

use std::cell::Cell;
use std::ffi::{CStr, CString};
use std::os::unix::ffi::OsStrExt;
use std::path::Path;
use std::rc::Rc;

use crate::compat::{closefrom, fdforkpty::fdforkpty};
use crate::libc::{
    AF_UNIX, O_RDWR, PF_UNSPEC, SHUT_WR, SIG_BLOCK, SIG_SETMASK, SIGCONT, SIGTERM, SIGTTIN,
    SIGTTOU, SOCK_STREAM, STDERR_FILENO, STDIN_FILENO, STDOUT_FILENO, TIOCSWINSZ, WIFSTOPPED,
    WSTOPSIG, close, dup2, execl, execvp, fork, ioctl, kill, killpg, open, shutdown, sigfillset,
    sigprocmask, sigset_t, socketpair, winsize,
};
use crate::options_::options_get_string_;
use crate::server_state::{
    JobId, id_bits, id_from_bits, session_id_of, session_ptr_any, with_state,
};
use crate::*;

pub type job_update_cb = Option<unsafe fn(*mut job)>;
pub type job_complete_cb = Option<unsafe fn(*mut job)>;
pub type job_free_cb = Option<unsafe fn(*mut c_void)>;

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
    /// The data pointer of an old callback (adapter for `job_get_data`), null for other handlers.
    fn data(&self) -> *mut c_void {
        null_mut()
    }
    /// Drop the free callback: the job did not start, and the caller keeps its data.
    fn disarm(&self) {}
}

pub struct job {
    state: job_state,
    flags: job_flag,
    /// The command line, as a user sees it.
    cmd: Vec<u8>,
    pid: pid_t,
    status: i32,
    fd: c_int,
    /// The buffered event of the pipe or pty (FFI).
    event: *mut bufferevent,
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

/// The pointer of a job for an old callback, null if the job is gone (adapter for old callers).
fn job_ptr(id: JobId) -> *mut job {
    with_state(|s| s.jobs.find(id)).map_or(null_mut(), NonNull::as_ptr)
}

/// The ID of the job at this pointer, or `None` if no job is there (adapter for old callers: a
/// pointer that is stale or null is no job, and nothing is read through it).
fn job_id_of(job: *mut job) -> Option<JobId> {
    let mut after = None;
    while let Some((id, p)) = with_state(|s| s.jobs.next_live(after)) {
        if p.as_ptr() == job {
            return Some(id);
        }
        after = Some(id);
    }
    None
}

/// The handler of a job.
fn job_handler(id: JobId) -> Option<Rc<dyn JobHandler>> {
    with_state(|s| s.jobs.with(id, |job| Rc::clone(&job.handler)))
}

/// What a child needs between `fork` and `exec` (all made before the fork).
struct JobChild<'a> {
    flags: job_flag,
    cwd: Option<&'a [u8]>,
    out: [i32; 2],
    shell: &'a CStr,
    argv0: &'a CStr,
    /// The shell command; if it is `None`, `argv` is run (null at the end).
    cmd: Option<&'a CStr>,
    argv: &'a [*const u8],
}

/// The part of a job that runs in the child, between `fork` and `exec`. It never returns.
///
/// # Safety
/// It runs in the new child of `fork`, so no other thread of the process exists (`set_var`), and
/// `args.out` has the two ends of the socket pair if the job has no pty.
unsafe fn job_child(args: &JobChild, env: &mut Environ, oldset: &sigset_t) -> ! {
    let mut do_close = true;

    // SAFETY: as the caller says; the server process is single-threaded, and the calls take only
    // valid file descriptors, strings and pointers of this function.
    unsafe {
        proc_clear_signals(server_proc(), 1);
        sigprocmask(SIG_SETMASK, oldset, null_mut());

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
                ::libc::_exit(1);
            }
        }

        environ_push(env);

        if !args.flags.intersects(job_flag::JOB_PTY) {
            let out = args.out;
            if dup2(out[1], STDIN_FILENO) == -1 {
                ::libc::_exit(1);
            }
            do_close = do_close && out[1] != STDIN_FILENO;
            if dup2(out[1], STDOUT_FILENO) == -1 {
                ::libc::_exit(1);
            }
            do_close = do_close && out[1] != STDOUT_FILENO;
            if args.flags.intersects(job_flag::JOB_SHOWSTDERR) {
                if dup2(out[1], STDERR_FILENO) == -1 {
                    ::libc::_exit(1);
                }
                do_close = do_close && out[1] != STDERR_FILENO;
            } else {
                let nullfd = open(_PATH_DEVNULL, O_RDWR, 0);
                if nullfd == -1 {
                    ::libc::_exit(1);
                }
                if dup2(nullfd, STDERR_FILENO) == -1 {
                    ::libc::_exit(1);
                }
                if nullfd != STDERR_FILENO {
                    close(nullfd);
                }
            }
            if do_close {
                close(out[1]);
            }
            close(out[0]);
        }
        closefrom(STDERR_FILENO + 1);

        if let Some(cmd) = args.cmd {
            if args.flags.intersects(job_flag::JOB_DEFAULTSHELL) {
                std::env::set_var("SHELL", std::ffi::OsStr::from_bytes(args.shell.to_bytes()));
            }
            execl(
                args.shell.as_ptr().cast(),
                args.argv0.as_ptr().cast(),
                c!("-c"),
                cmd.as_ptr().cast::<u8>(),
                null_mut::<c_void>(),
            );
        } else if let Some(&first) = args.argv.first()
            && !first.is_null()
        {
            execvp(first.cast(), args.argv.as_ptr().cast());
        }
        ::libc::_exit(1);
    }
}

/// Start a job. It returns the ID of the job, or `None` if the pipe or the process could not be
/// made: then the handler is dropped, but see `JobHandler::disarm`.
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

    let shell: *const u8 = if !spec.flags.intersects(job_flag::JOB_DEFAULTSHELL) {
        _PATH_BSHELL
    } else {
        // SAFETY: a live session has its options, and the global options live until the server
        // ends. `checkshell_` reads a C string or null.
        unsafe {
            let oo = if session.is_null() {
                GLOBAL_S_OPTIONS
            } else {
                (*session).options_ptr()
            };
            let shell = options_get_string_(oo, "default-shell");
            if checkshell_(shell) {
                shell
            } else {
                _PATH_BSHELL
            }
        }
    };
    // SAFETY: `shell` is a C string (a constant or an option value) that nothing changes here.
    let shell = unsafe { CStr::from_ptr(shell.cast()) }.to_owned();
    // SAFETY: `shell` is a C string. The result is a new C string that `argv0` copies and frees.
    let argv0 = unsafe {
        let argv0 = shell_argv0(shell.as_ptr().cast(), 0);
        let copy = CStr::from_ptr(argv0.cast()).to_owned();
        free_(argv0);
        copy
    };

    // Everything the child needs is made before the fork.
    let cmd_c = spec.cmd.and_then(|cmd| CString::new(cmd).ok());
    let argv_c: Vec<CString> = spec
        .argv
        .iter()
        .map_while(|arg| CString::new(arg.as_slice()).ok())
        .collect();
    let mut argv_ptrs: Vec<*const u8> = argv_c.iter().map(|arg| arg.as_ptr().cast()).collect();
    argv_ptrs.push(std::ptr::null());
    if spec.cmd.is_some() && cmd_c.is_none() {
        // A command with a NUL byte cannot come from a C string.
        return None;
    }

    let mut set = MaybeUninit::<sigset_t>::uninit();
    let mut oldset = MaybeUninit::<sigset_t>::uninit();
    let mut out: [i32; 2] = [0; 2];
    let mut master: i32 = 0;
    let pty = spec.flags.intersects(job_flag::JOB_PTY);

    // SAFETY: the signal set and the pointers are valid for the calls. `fork` makes a copy of the
    // single-threaded server.
    let pid = unsafe {
        sigfillset(set.as_mut_ptr());
        sigprocmask(SIG_BLOCK, set.as_ptr(), oldset.as_mut_ptr());
        // The mask is saved now, so `oldset` is set from here on.

        if pty {
            let mut ws: winsize = std::mem::zeroed();
            ws.ws_col = spec.sx as u16;
            ws.ws_row = spec.sy as u16;
            fdforkpty(PTM_FD, &raw mut master, null_mut(), null_mut(), &raw mut ws)
        } else if socketpair(AF_UNIX, SOCK_STREAM, PF_UNSPEC, out.as_mut_ptr()) != 0 {
            sigprocmask(SIG_SETMASK, oldset.as_ptr(), null_mut());
            return None;
        } else {
            fork()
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

    if pid == -1 {
        if !pty {
            // SAFETY: both are the open ends of the socket pair.
            unsafe {
                close(out[0]);
                close(out[1]);
            }
        }
        // SAFETY: `oldset` was set by the `sigprocmask` above.
        unsafe { sigprocmask(SIG_SETMASK, oldset.as_ptr(), null_mut()) };
        return None;
    }
    if pid == 0 {
        let args = JobChild {
            flags: spec.flags,
            cwd: spec.cwd,
            out,
            shell: &shell,
            argv0: &argv0,
            cmd: cmd_c.as_deref(),
            argv: &argv_ptrs,
        };
        // SAFETY: this is the child of the `fork`; `oldset` was set by the `sigprocmask` above,
        // and `out` has the socket pair if the job has no pty.
        unsafe { job_child(&args, &mut env, oldset.assume_init_ref()) }
    }

    // SAFETY: `oldset` was set by the `sigprocmask` above.
    unsafe { sigprocmask(SIG_SETMASK, oldset.as_ptr(), null_mut()) };
    drop(env);

    let cmd = match spec.cmd {
        Some(cmd) => cmd.to_vec(),
        None => {
            let line = String::from_utf8_lossy(&argv_stringify(spec.argv)).into_owned();
            line.into_bytes()
        }
    };
    let fd = if pty {
        master
    } else {
        // SAFETY: the parent closes its copy of the end that the child has.
        unsafe { close(out[1]) };
        out[0]
    };
    let id = with_state(|s| {
        let id = JobId(s.next_job.get());
        s.next_job.set(id.0 + 1);
        id
    });
    let job = Box::new(job {
        state: job_state::JOB_RUNNING,
        flags: spec.flags,
        cmd,
        pid,
        status: 0,
        fd,
        event: null_mut(),
        handler,
    });
    let job_ptr = with_state(|s| s.jobs.insert(id, job, 0)).as_ptr();
    // SAFETY: `fd` is the open end of the pipe or the pty; the callbacks get the ID of the job.
    let event = unsafe {
        setblocking(fd, 0);
        let event = bufferevent_new(
            fd,
            Some(job_read_callback),
            Some(job_write_callback),
            Some(job_error_callback),
            id_bits(id),
        );
        if event.is_null() {
            fatalx("out of memory");
        }
        bufferevent_enable(event, EV_READ | EV_WRITE);
        event
    };
    with_state(|s| s.jobs.with_mut(id, |job| job.event = event));

    with_state(|s| {
        s.jobs.with(id, |job| {
            log_debug!("run job {:p}: {} pid {}", job_ptr, _b(&job.cmd), job.pid);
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
    let job = *boxed;
    log_debug!("free job {:p}: {}", &raw const job, _b(&job.cmd));

    drop(job.cmd);
    drop(job.handler);
    // SAFETY: the pid is of a process that the job made, the event came from `bufferevent_new`, and
    // the job owns the file descriptor. The job is out of the table, so each is used once, here.
    unsafe {
        if job.pid != -1 {
            kill(job.pid, SIGTERM);
        }
        if !job.event.is_null() {
            bufferevent_free(job.event);
        }
        if job.fd != -1 {
            close(job.fd);
        }
    }
}

/// Set the size of the pty of a job. Nothing happens if the job has no pty.
pub fn job_resize_id(id: JobId, sx: c_uint, sy: c_uint) {
    let Some((fd, flags)) = with_state(|s| s.jobs.with(id, |job| (job.fd, job.flags))) else {
        return;
    };
    if fd == -1 || !flags.intersects(job_flag::JOB_PTY) {
        return;
    }
    log_debug!("resize job {:p}: {}x{}", job_ptr(id), sx, sy);
    // SAFETY: `winsize` is made of integers, so zero is valid.
    let mut ws: winsize = unsafe { std::mem::zeroed() };
    ws.ws_col = sx as u16;
    ws.ws_row = sy as u16;

    // SAFETY: `fd` is the pty of the job, and `ws` is a valid `winsize`.
    if unsafe { ioctl(fd, TIOCSWINSZ, &raw const ws) } == -1 {
        fatal("ioctl failed");
    }
}

unsafe extern "C-unwind" fn job_read_callback(_bufev: *mut bufferevent, data: *mut c_void) {
    let id: JobId = id_from_bits(data);
    if let Some(handler) = job_handler(id) {
        handler.update(id);
    }
}

unsafe extern "C-unwind" fn job_write_callback(_bufev: *mut bufferevent, data: *mut c_void) {
    let id: JobId = id_from_bits(data);
    let Some((event, fd, flags, pid, cmd)) = with_state(|s| {
        s.jobs.with(id, |job| {
            (job.event, job.fd, job.flags, job.pid, job.cmd.clone())
        })
    }) else {
        return;
    };
    // SAFETY: `event` is the buffered event of the job, which is alive: its callback runs.
    let len = unsafe { EVBUFFER_LENGTH(EVBUFFER_OUTPUT(event)) };

    log_debug!(
        "job write {:p}: {}, pid {}, output left {}",
        job_ptr(id),
        _b(&cmd),
        pid,
        len,
    );

    if len == 0 && !flags.intersects(job_flag::JOB_KEEPWRITE) {
        // SAFETY: `fd` and `event` are those of the live job.
        unsafe {
            shutdown(fd, SHUT_WR);
            bufferevent_disable(event, EV_WRITE);
        }
    }
}

unsafe extern "C-unwind" fn job_error_callback(
    _bufev: *mut bufferevent,
    _events: libc::c_short,
    data: *mut c_void,
) {
    let id: JobId = id_from_bits(data);
    let Some((event, dead, pid, cmd)) = with_state(|s| {
        s.jobs.with(id, |job| {
            (
                job.event,
                job.state == job_state::JOB_DEAD,
                job.pid,
                job.cmd.clone(),
            )
        })
    }) else {
        return;
    };
    log_debug!("job error {:p}: {}, pid {}", job_ptr(id), _b(&cmd), pid);
    if dead {
        job_complete(id);
    } else {
        // SAFETY: `event` is the buffered event of the live job.
        unsafe { bufferevent_disable(event, EV_READ) };
        with_state(|s| s.jobs.with_mut(id, |job| job.state = job_state::JOB_CLOSED));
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
        // SAFETY: a signal to the process group of the child.
        unsafe { killpg(pid, SIGCONT) };
        return;
    }
    let Some(cmd) = with_state(|s| s.jobs.with(id, |job| job.cmd.clone())) else {
        return;
    };
    log_debug!(
        "job died {:p}: {} pid {}",
        job_ptr(id),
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
            // SAFETY: a signal to a process id that a job made.
            unsafe { kill(pid, SIGTERM) };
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
                s.jobs
                    .with(id, |job| (job.cmd.clone(), job.fd, job.pid, job.status))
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
    let event = with_state(|s| s.jobs.with(id, |job| job.event)).unwrap_or(null_mut());
    if event.is_null() {
        return Vec::new();
    }
    // SAFETY: `event` is the buffered event of a job that is in the table, so it is alive, and its
    // input is an evbuffer. `evbuffer_pullup` makes the data one block of `size` bytes, which is
    // valid until the next change of the buffer, and the copy is made before that.
    unsafe {
        let input = EVBUFFER_INPUT(event);
        let size = EVBUFFER_LENGTH(input);
        if size == 0 {
            return Vec::new();
        }
        std::slice::from_raw_parts(EVBUFFER_DATA(input), size).to_vec()
    }
}

/// Take what the job has written and nobody read yet: a copy of the input of its buffered event,
/// which is drained. It gives nothing if the job is gone.
pub fn job_take_output_id(id: JobId) -> Vec<u8> {
    let event = with_state(|s| s.jobs.with(id, |job| job.event)).unwrap_or(null_mut());
    if event.is_null() {
        return Vec::new();
    }
    // SAFETY: `event` is the buffered event of a job that is in the table, so it is alive, and its
    // input is an evbuffer. `evbuffer_pullup` makes the data one block of `size` bytes, which is
    // valid until the next change of the buffer: the copy is made before the drain.
    unsafe {
        let input = EVBUFFER_INPUT(event);
        let size = EVBUFFER_LENGTH(input);
        if size == 0 {
            return Vec::new();
        }
        let data = std::slice::from_raw_parts(EVBUFFER_DATA(input), size).to_vec();
        evbuffer_drain(input, size);
        data
    }
}

/// Write bytes to the pty or the pipe of a job (`bufferevent_write`). Nothing happens if the job is
/// gone.
pub fn job_write_id(id: JobId, data: &[u8]) {
    let event = with_state(|s| s.jobs.with(id, |job| job.event)).unwrap_or(null_mut());
    if event.is_null() {
        return;
    }
    // SAFETY: `event` is the buffered event of a job that is in the table, so it is alive, and the
    // data is valid for its length (libevent copies it).
    unsafe { bufferevent_write(event, data.as_ptr().cast(), data.len()) };
}

/// Write a key to a job as the keys of a pane are written (`input_key`): the bytes depend on the
/// mode of the screen `s` that the job draws on. Nothing happens if the job is gone. It reaches
/// the table of jobs only, so a caller may hold a scope of another table.
pub fn job_send_key(id: JobId, s: &mut screen, key: key_code) {
    let event = with_state(|st| st.jobs.with(id, |job| job.event)).unwrap_or(null_mut());
    if event.is_null() {
        return;
    }
    // SAFETY: `event` is the buffered event of a job that is in the table, so it is alive, and `s`
    // is a screen. `input_key` reads the mode of the screen and writes to the event.
    unsafe { input_key(s, event, key) };
}

/// The buffered event of a job, null if the job is gone (adapter for the input context of a popup,
/// which holds the event to write its replies to the job). The event is valid until the job is
/// freed.
pub fn job_event_ptr(id: JobId) -> *mut bufferevent {
    with_state(|s| s.jobs.with(id, |job| job.event)).unwrap_or(null_mut())
}

/// Take the first line that the job has written and nobody read yet (`evbuffer_readline`: any run
/// of CR and LF ends a line), without its end, up to its first NUL byte as a C string. It gives
/// nothing if no line is complete, or if the job is gone.
pub fn job_readline_id(id: JobId) -> Option<Vec<u8>> {
    let event = with_state(|s| s.jobs.with(id, |job| job.event))?;
    if event.is_null() {
        return None;
    }
    // SAFETY: `event` is the buffered event of a job that is in the table, so it is alive, and its
    // input is an evbuffer. The line is a new C string: it is copied, then freed with `free`.
    unsafe {
        let line = NonNull::new(evbuffer_readline(EVBUFFER_INPUT(event)))?;
        let bytes = CStr::from_ptr(line.as_ptr().cast()).to_bytes().to_vec();
        free(line.as_ptr().cast());
        Some(bytes)
    }
}

// The adapters for the code that holds a pointer to a job.

struct RawJobHandler {
    updatecb: job_update_cb,
    completecb: job_complete_cb,
    freecb: Cell<job_free_cb>,
    data: *mut c_void,
}

impl JobHandler for RawJobHandler {
    fn update(&self, id: JobId) {
        if let Some(cb) = self.updatecb {
            // SAFETY: the callback and its data come from `job_run`, whose caller promises that
            // they go together; `job_ptr` is the job, which is in the table.
            unsafe { cb(job_ptr(id)) };
        }
    }

    fn complete(&self, id: JobId) {
        if let Some(cb) = self.completecb {
            // SAFETY: as `update`.
            unsafe { cb(job_ptr(id)) };
        }
    }

    fn data(&self) -> *mut c_void {
        self.data
    }

    fn disarm(&self) {
        self.freecb.set(None);
    }
}

impl Drop for RawJobHandler {
    fn drop(&mut self) {
        if let Some(cb) = self.freecb.get()
            && !self.data.is_null()
        {
            // SAFETY: the callback and its data come from `job_run`, whose caller promises that
            // they go together.
            unsafe { cb(self.data) };
        }
    }
}

/// Start a job (adapter for the callers that have C strings and callbacks with a data pointer).
/// It returns null if the job did not start: the free callback is not called then.
///
/// # Safety
/// `cmd` is null or a C string; `argv` has `argc` C strings; `e` is null or a valid environment;
/// `s` is null or a valid session; `cwd` is null or a C string. The callbacks are valid with
/// `data`, which stays valid until `freecb` is called with it.
pub unsafe fn job_run(
    cmd: *const u8,
    argc: c_int,
    argv: *mut *mut u8,
    e: *mut Environ,
    s: *mut session,
    cwd: *const u8,
    updatecb: job_update_cb,
    completecb: job_complete_cb,
    freecb: job_free_cb,
    data: *mut c_void,
    flags: job_flag,
    sx: c_int,
    sy: c_int,
) -> *mut job {
    // SAFETY: as the caller says.
    let (argv, cmd, env, session, cwd) = unsafe {
        let argv: Vec<Vec<u8>> = (0..argc.max(0) as usize)
            .map(|i| cstr_bytes(*argv.add(i)).unwrap_or_default().to_vec())
            .collect();
        let session = (!s.is_null()).then(|| session_id_of(s));
        (argv, cstr_bytes(cmd), e.as_ref(), session, cstr_bytes(cwd))
    };
    let spec = JobSpec {
        cmd,
        argv: &argv,
        env,
        session,
        cwd,
        flags,
        sx,
        sy,
    };
    let handler = Rc::new(RawJobHandler {
        updatecb,
        completecb,
        freecb: Cell::new(freecb),
        data,
    });
    match job_start(&spec, Rc::clone(&handler) as Rc<dyn JobHandler>) {
        Some(id) => job_ptr(id),
        None => {
            handler.disarm();
            null_mut()
        }
    }
}

/// Free a job (adapter for the callers that have a pointer). Nothing happens if no job is at the
/// pointer.
pub fn job_free(job: *mut job) {
    if let Some(id) = job_id_of(job) {
        job_free_id(id);
    }
}

/// The exit status of a job, 0 if no job is at the pointer (adapter for the callers that have a
/// pointer).
pub fn job_get_status(job: *mut job) -> i32 {
    job_id_of(job).map_or(0, job_status_id)
}

/// The data pointer of the callbacks of a job, null if no job is at the pointer (adapter for the
/// callers that have a pointer).
pub fn job_get_data(job: *mut job) -> *mut c_void {
    job_id_of(job)
        .and_then(|id| with_state(|s| s.jobs.with(id, |job| job.handler.data())))
        .unwrap_or(null_mut())
}

/// The buffered event of a job, null if no job is at the pointer (adapter for the callers that
/// have a pointer).
pub fn job_get_event(job: *mut job) -> *mut bufferevent {
    job_id_of(job)
        .and_then(|id| with_state(|s| s.jobs.with(id, |job| job.event)))
        .unwrap_or(null_mut())
}
