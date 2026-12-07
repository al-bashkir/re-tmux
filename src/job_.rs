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

use std::cell::Cell;
use std::ffi::CStr;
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
use crate::server_state::{JobId, id_bits, id_from_bits, with_state};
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

/// Print the list of jobs, the newest first, preceded by an empty line if `blank` is not 0.
///
/// # Safety
/// `item` is a valid queue item.
pub unsafe fn job_print_summary(item: *mut cmdq_item, mut blank: i32) {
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
        // SAFETY: as the caller says.
        unsafe {
            if blank != 0 {
                cmdq_print!(item, "");
                blank = 0;
            }
            cmdq_print!(
                item,
                "Job {}: {} [fd={}, pid={}, status={}]",
                n,
                _b(cmd),
                fd,
                pid,
                status,
            );
        }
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
    let __func__ = "job_run";
    unsafe {
        let env: *mut Environ;
        let pid: pid_t;
        let nullfd: i32;
        let mut out: [i32; 2] = [0; 2];
        let mut master: i32 = 0;
        let mut do_close = true;
        let mut shell: *const u8;
        let mut set = MaybeUninit::<sigset_t>::uninit();
        let mut oldset = MaybeUninit::<sigset_t>::uninit();
        let mut ws = MaybeUninit::<winsize>::uninit();
        let argvp: *mut *mut u8;
        let mut tty = [0i8; 64];
        let argv0: *mut u8;
        let oo: *mut options;

        'fail: {
            env = environ_for_session(s, !CFG_FINISHED.load(atomic::Ordering::Acquire) as i32);
            if !e.is_null() {
                environ_copy(e, env);
            }

            if !flags.intersects(job_flag::JOB_DEFAULTSHELL) {
                shell = _PATH_BSHELL;
            } else {
                if !s.is_null() {
                    oo = (*s).options_ptr();
                } else {
                    oo = GLOBAL_S_OPTIONS;
                }
                shell = options_get_string_(oo, "default-shell");
                if !checkshell_(shell) {
                    shell = _PATH_BSHELL;
                }
            }
            argv0 = shell_argv0(shell, 0);

            sigfillset(set.as_mut_ptr());
            sigprocmask(SIG_BLOCK, set.as_mut_ptr(), oldset.as_mut_ptr());

            if flags.intersects(job_flag::JOB_PTY) {
                memset(ws.as_mut_ptr().cast(), 0, size_of::<winsize>());
                (*ws.as_mut_ptr()).ws_col = sx as u16;
                (*ws.as_mut_ptr()).ws_row = sy as u16;
                pid = fdforkpty(
                    PTM_FD,
                    &raw mut master,
                    (&raw mut tty) as *mut u8,
                    null_mut(),
                    ws.as_mut_ptr(),
                );
            } else {
                if socketpair(AF_UNIX, SOCK_STREAM, PF_UNSPEC, &raw mut out as *mut c_int) != 0 {
                    break 'fail;
                }
                pid = fork();
            }

            if cmd.is_null() {
                cmd_log_argv!(argc, argv, "{__func__}");
                log_debug!(
                    "{} cwd={} shell={}",
                    __func__,
                    _s(if cwd.is_null() { c!("") } else { cwd }),
                    _s(shell),
                );
            } else {
                log_debug!(
                    "{} cmd={} cwd={} shell={}",
                    __func__,
                    _s(cmd),
                    _s(if cwd.is_null() { c!("") } else { cwd }),
                    _s(shell),
                );
            }

            match pid {
                -1 => {
                    if !flags.intersects(job_flag::JOB_PTY) {
                        close(out[0]);
                        close(out[1]);
                    }
                    break 'fail;
                }
                0 => {
                    proc_clear_signals(SERVER_PROC, 1);
                    sigprocmask(SIG_SETMASK, oldset.as_mut_ptr(), null_mut());

                    if !cwd.is_null() {
                        if std::env::set_current_dir(cstr_to_os(cwd)).is_ok() {
                            environ_set!(env, c!("PWD"), environ_flags::empty(), "{}", _s(cwd));
                        } else if let Some(home) = find_home()
                            && std::env::set_current_dir(cstr_to_os(home.as_ptr().cast())).is_ok()
                        {
                            environ_set!(
                                env,
                                c!("PWD"),
                                environ_flags::empty(),
                                "{}",
                                home.to_string_lossy()
                            );
                        } else if std::env::set_current_dir(Path::new("/")).is_ok() {
                            environ_set!(env, c!("PWD"), environ_flags::empty(), "/");
                        } else {
                            ::libc::_exit(1);
                        }
                    }

                    environ_push(&*env);
                    environ_free(env);

                    if !flags.intersects(job_flag::JOB_PTY) {
                        if dup2(out[1], STDIN_FILENO) == -1 {
                            ::libc::_exit(1);
                        }
                        do_close = do_close && out[1] != STDIN_FILENO;
                        if dup2(out[1], STDOUT_FILENO) == -1 {
                            ::libc::_exit(1);
                        }
                        do_close = do_close && out[1] != STDOUT_FILENO;
                        if flags.intersects(job_flag::JOB_SHOWSTDERR) {
                            if dup2(out[1], STDERR_FILENO) == -1 {
                                ::libc::_exit(1);
                            }
                            do_close = do_close && out[1] != STDERR_FILENO;
                        } else {
                            nullfd = open(_PATH_DEVNULL, O_RDWR, 0);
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

                    if !cmd.is_null() {
                        if flags.intersects(job_flag::JOB_DEFAULTSHELL) {
                            std::env::set_var("SHELL", cstr_to_os(shell));
                        }
                        execl(
                            shell.cast(),
                            argv0.cast(),
                            c!("-c"),
                            cmd,
                            null_mut::<c_void>(),
                        );
                        ::libc::_exit(1);
                    } else {
                        argvp = cmd_copy_argv(argc, argv);
                        execvp((*argvp).cast(), argvp.cast());
                        ::libc::_exit(1);
                    }
                }
                _ => (),
            }

            sigprocmask(SIG_SETMASK, oldset.as_ptr(), null_mut());
            environ_free(env);
            free_(argv0);

            let cmd_line = if !cmd.is_null() {
                CStr::from_ptr(cmd.cast()).to_bytes().to_vec()
            } else {
                cmd_stringify_argv(argc, argv).into_bytes()
            };
            let fd = if !flags.intersects(job_flag::JOB_PTY) {
                close(out[1]);
                out[0]
            } else {
                master
            };
            let id = with_state(|s| {
                let id = JobId(s.next_job.get());
                s.next_job.set(id.0 + 1);
                id
            });
            let handler = Rc::new(RawJobHandler {
                updatecb,
                completecb,
                freecb: Cell::new(freecb),
                data,
            });
            let job = Box::new(job {
                state: job_state::JOB_RUNNING,
                flags,
                cmd: cmd_line,
                pid,
                status: 0,
                fd,
                event: null_mut(),
                handler,
            });
            let job_ptr = with_state(|s| s.jobs.insert(id, job, 0)).as_ptr();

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
            with_state(|s| s.jobs.with_mut(id, |job| job.event = event));
            bufferevent_enable(event, EV_READ | EV_WRITE);

            log_debug!("run job {:p}: {} pid {}", job_ptr, _b(&(*job_ptr).cmd), pid);
            return job_ptr;
        }

        sigprocmask(SIG_SETMASK, oldset.as_ptr(), null_mut());
        environ_free(env);
        free_(argv0);
        null_mut()
    }
}

/// Free a job (adapter for the callers that have a pointer). Nothing happens if no job is at the
/// pointer.
pub fn job_free(job: *mut job) {
    if let Some(id) = job_id_of(job) {
        job_free_id(id);
    }
}

/// Set the size of the pty of a job (adapter for the callers that have a pointer).
pub fn job_resize(job: *mut job, sx: c_uint, sy: c_uint) {
    if let Some(id) = job_id_of(job) {
        job_resize_id(id, sx, sy);
    }
}

/// The exit status of a job, 0 if no job is at the pointer (adapter for the callers that have a
/// pointer).
pub fn job_get_status(job: *mut job) -> i32 {
    job_id_of(job)
        .and_then(|id| with_state(|s| s.jobs.with(id, |job| job.status)))
        .unwrap_or_default()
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
