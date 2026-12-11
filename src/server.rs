// Copyright (c) 2007 Nicholas Marriott <nicholas.marriott@gmail.com>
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
//! The server process: its start, its loop, its socket, its signals and its message log. What is
//! still unsafe is marked with `expect(unsafe_code)`: the functions that take or give raw pointers
//! of sessions, windows, panes and clients (the marked pane, the loop, the accept and the exit of
//! a pane), the start of the process (fork, the events and the process of `proc.rs`), the global
//! options, and the path of the socket, which is a C global.
#![deny(unsafe_code)]

use std::cell::{Cell, RefCell};
use std::collections::VecDeque;
use std::os::fd::{AsFd, FromRawFd, IntoRawFd, OwnedFd};

use crate::compat::ACCESSPERMS;
use crate::libc::{
    ECHILD, S_IRGRP, S_IROTH, S_IRUSR, S_IRWXG, S_IRWXO, S_IXGRP, S_IXOTH, S_IXUSR, SIGCONT,
    SIGTTIN, SIGTTOU, WIFEXITED, WIFSIGNALED, WIFSTOPPED, WNOHANG, WSTOPSIG, WUNTRACED, chmod,
    close, gettimeofday, stat, unlink,
};
use crate::options_::*;
use crate::sys::{self, Errno, sigprocmask_block_all, sigprocmask_set};
use crate::*;

/// The process of the server. It is made by `server_start`, before any code that asks for it runs
/// (C reads a null pointer before that and crashes). The state of the server keeps it as a
/// pointer, so this is the one place that makes a reference of it.
#[expect(unsafe_code)]
pub fn server_proc() -> &'static tmuxproc {
    let tp = with_state(|st| st.server.proc.get());
    // SAFETY: the pointer is null, or `server_start` set it from `proc_start`, which leaks the
    // process: it is never freed or moved.
    unsafe { tp.as_ref() }.unwrap_or_else(|| fatalx("the server has no process"))
}

/// True once a signal told the server to exit.
fn server_exit() -> bool {
    with_state(|st| st.server.exit.get())
}

/// Make `new`, which `server_create_socket` or the systemd code gave, the socket of the server. The
/// old socket closes here (C closes it after it made the new one).
fn server_set_socket(new: OwnedFd) {
    let old = with_state(|st| st.server.socket.replace(Some(new)));
    drop(old);
}

/// The message log: the messages in the order that they were added, and the number of the next
/// one. The numbers wrap like the C `u_int` counter.
struct MessageLog {
    next: u32,
    entries: VecDeque<message_entry>,
}

impl MessageLog {
    const fn new() -> Self {
        Self {
            next: 0,
            entries: VecDeque::new(),
        }
    }

    /// Add a message, then drop the old messages: a message stays while its number plus `limit`
    /// is at least the next number (the sum wraps as the C `u_int` sum does).
    fn add(&mut self, msg: Vec<u8>, msg_time: timeval, limit: u32) {
        self.entries.push_back(message_entry {
            msg,
            msg_num: self.next,
            msg_time,
        });
        self.next = self.next.wrapping_add(1);

        let next = self.next;
        let old = |entry: &message_entry| entry.msg_num.wrapping_add(limit) < next;
        let ascending = match (self.entries.front(), self.entries.back()) {
            (Some(front), Some(back)) => {
                front.msg_num <= back.msg_num && back.msg_num.checked_add(limit).is_some()
            }
            _ => false,
        };
        if ascending {
            // The numbers grow and no sum wraps: the old messages are at the front.
            while self.entries.front().is_some_and(old) {
                self.entries.pop_front();
            }
        } else {
            self.entries.retain(|entry| !old(entry));
        }
    }
}

thread_local! {
    static MESSAGE_LOG: RefCell<MessageLog> = const { RefCell::new(MessageLog::new()) };

    /// The time of the start of the last pass of the server loop, in seconds (0 before the
    /// first pass).
    static CURRENT_TIME: Cell<time_t> = const { Cell::new(0) };
}

/// The time of the start of the last pass of the server loop, in seconds (0 before the first
/// pass).
pub fn current_time() -> time_t {
    CURRENT_TIME.get()
}

pub fn set_current_time(t: time_t) {
    CURRENT_TIME.set(t);
}

/// The marked pane as a find state (a copy). The state is empty if no pane is marked. Its objects
/// can be gone: `server_check_marked` tells if the state is valid.
pub fn marked_state() -> cmd_find_state {
    with_state(|st| st.marked.get())
}

/// Set the marked pane (a copy of the state).
pub fn set_marked_state(fs: cmd_find_state) {
    with_state(|st| st.marked.set(fs));
}

/// The winlink of the marked pane, or null (adapter for old code that reads a pointer).
pub fn marked_wl() -> *mut winlink {
    marked_state().wl_ptr()
}

/// Set the winlink of the marked pane (adapter for old code that has a pointer).
#[expect(unsafe_code)]
pub fn set_marked_wl(wl: *mut winlink) {
    let mut marked = marked_state();
    // SAFETY: the caller gives a live winlink or null.
    unsafe { marked.set_wl_ptr(wl) };
    set_marked_state(marked);
}

/// The marked pane, or null (adapter for old code that reads a pointer).
pub fn marked_wp() -> *mut window_pane {
    marked_state().wp_ptr()
}

/// The session of the marked pane, or null (adapter for old code that reads a pointer).
pub fn marked_s() -> *mut session {
    marked_state().s_ptr()
}

#[expect(unsafe_code)]
pub unsafe fn server_clear_marked() {
    set_marked_state(cmd_find_state {
        idx: -1,
        ..cmd_find_state::default()
    });
}

#[expect(unsafe_code)]
pub unsafe fn server_is_marked(s: *mut session, wl: *mut winlink, wp: *mut window_pane) -> bool {
    if s.is_null() || wl.is_null() || wp.is_null() {
        return false;
    }

    if marked_s() != s || marked_wl() != wl {
        return false;
    }
    if marked_wp() != wp {
        return false;
    }
    // SAFETY: the server is single-threaded.
    unsafe { server_check_marked() }
}

#[expect(unsafe_code)]
pub unsafe fn server_check_marked() -> bool {
    marked_state().is_valid()
}

/// Make the socket of the server at the socket path: remove what is there, make a socket with the
/// umask of the kind of the path (a label, with `DEFAULTSOCKET`, or a path), bind it, and listen
/// with a queue of 128. The result is the open socket, which does not block, or the text for the
/// client with the error of the call that failed (`ENAMETOOLONG` is not for the user: the client
/// cannot connect to such a path, and it stops before the server starts).
#[expect(unsafe_code)]
pub fn server_create_socket(flags: client_flag) -> Result<OwnedFd, Vec<u8>> {
    // SAFETY: SOCKET_PATH is set once by `tmux_main`, before the server starts, and it is never
    // changed or freed after that.
    let path = unsafe { cstr_bytes(SOCKET_PATH) }.unwrap_or_default();
    let made = (|| -> Result<OwnedFd, Errno> {
        let addr = sys::UnixAddr::new(path)?;
        // C ignores the result: there is often nothing to remove.
        if let Ok(old) = CString::new(path) {
            let _ = sys::unlink(&old);
        }

        let fd = sys::socket_unix_stream()?;

        let old_mask = sys::umask(if flags.intersects(client_flag::DEFAULTSOCKET) {
            S_IXUSR | S_IXGRP | S_IRWXO
        } else {
            S_IXUSR | S_IRWXG | S_IRWXO
        });
        let bound = sys::bind(fd.as_fd(), &addr);
        sys::umask(old_mask);
        bound?;

        sys::listen(fd.as_fd(), 128)?;
        // C ignores the result.
        let _ = sys::setblocking(fd.as_fd(), false);
        Ok(fd)
    })();
    made.map_err(|error: Errno| {
        // The path is bytes: they are kept, also when they are not valid UTF-8.
        [
            b"error creating ".as_slice(),
            path,
            format!(" ({error})").as_bytes(),
        ]
        .concat()
    })
}

/// Tidy up every hour.
#[expect(unsafe_code)]
extern "C-unwind" fn server_tidy_event(_fd: i32, _events: i16, _data: *mut c_void) {
    let tv = timeval {
        tv_sec: 3600,
        tv_usec: 0,
    };
    unsafe {
        let t = get_timer();

        format_tidy_jobs();
        plugin_tidy(std::time::Instant::now());

        #[cfg(not(target_os = "macos"))]
        {
            libc::malloc_trim(0);
        }

        log_debug!(
            "{}: took {} milliseconds",
            "server_tidy_event",
            get_timer() - t
        );
    }
    with_state(|st| st.server.tidy.get().map(|tidy| tidy.add(Some(&tv))));
}

/// Make a socket pair and fork. In the parent, the result is the PID of the child and the parent
/// end of the pair; in the child (which then becomes a daemon), it is 0 and the child end.
///
/// # Safety
/// The process has one thread (see `sys::fork`).
#[expect(unsafe_code)]
unsafe fn server_fork_and_daemon() -> (pid_t, OwnedFd) {
    let Ok((parent_end, child_end)) = sys::socketpair() else {
        fatal("socketpair failed")
    };

    // SAFETY: the caller says that the process has one thread.
    match unsafe { sys::fork() } {
        Err(_) => fatal("fork failed"),
        Ok(0) => {
            drop(parent_end);
            // SAFETY: the process has one thread, and daemon takes no pointer.
            if unsafe { crate::compat::daemon(1, 0) } != 0 {
                fatal("daemon failed");
            }
            (0, child_end)
        }
        Ok(pid) => {
            drop(child_end);
            (pid, parent_end)
        }
    }
}

/// Start the server. Unless `NOFORK` is set, the process forks: the parent (the client) gets its
/// end of the socket pair, and the child (the server) never returns. The order is fixed: block all
/// signals, fork, then in the server child clear the signals of the client process, make the
/// process of the server with its signals, and only then restore the mask.
///
/// # Safety
/// The process has one thread; `base` is the event base of the process of the client; `lockfd` is
/// -1 or a lock file that is open, with `lockfile` its malloc'ed path, which this function frees
/// (the caller does not use them after the call).
#[expect(unsafe_code)]
pub unsafe fn server_start(
    client: &tmuxproc,
    flags: client_flag,
    base: *mut event_base,
    lockfd: c_int,
    lockfile: *mut u8,
) -> c_int {
    let mut cause: *mut u8 = null_mut();
    let tv: timeval = timeval {
        tv_sec: 3600,
        tv_usec: 0,
    };

    // C ignores the results of the calls of the mask; a mask that could not be read is empty,
    // as the zeroed set of C.
    let oldset = sigprocmask_block_all().unwrap_or_default();

    // The end of the socket pair that is the first client of the server (not with NOFORK).
    let mut client_fd = None;
    if !flags.intersects(client_flag::NOFORK) {
        // SAFETY: the caller says that the process has one thread.
        let (pid, fd) = unsafe { server_fork_and_daemon() };
        if pid != 0 {
            // in parent process i.e. client
            let _ = sigprocmask_set(&oldset);
            return fd.into_raw_fd();
        }
        client_fd = Some(fd);
    }

    // The hook writes the panic of the server to a file and to the log.
    std::panic::set_hook(Box::new(|panic_info| {
        use std::fmt::Write;
        let backtrace = std::backtrace::Backtrace::force_capture();
        let location = panic_info.location();

        let mut err_str = String::new();

        if let Some(s) = panic_info.payload().downcast_ref::<&str>() {
            _ = write!(&mut err_str, "panic! {s:?}\n{backtrace:#?}");
            log_debug!(
                "panic{}: {s}",
                location.map_or_default(|loc| format!(" at {}:{}", loc.file(), loc.line()))
            );
        } else if let Some(s) = panic_info.payload().downcast_ref::<String>() {
            _ = write!(&mut err_str, "panic! {s:?}\n{backtrace:#?}");
            log_debug!(
                "panic{}: {s}",
                location.map_or_default(|loc| format!(" at {}:{}", loc.file(), loc.line()))
            );
        }

        log_close();

        if let Err(err) =
            std::fs::write(format!("server-panic-{}.txt", std::process::id()), err_str)
        {
            c_eprintln!("error in panic handler! {err}");
        }
    }));

    // now in child process i.e. server
    proc_clear_signals(client, 0);
    with_state(|st| st.server.client_flags.set(flags));

    // SAFETY: the caller gives the event base of the client process, and the events of the
    // client are not used by the server.
    if unsafe { event_reinit(base) } != 0 {
        fatalx("event_reinit failed");
    }
    let server = proc_start(c"server");
    with_state(|st| st.server.proc.set(std::ptr::from_ref(server).cast_mut()));

    proc_set_signals(server, Some(server_signal));
    let _ = sigprocmask_set(&oldset);

    if log_get_level() > 1 {
        // SAFETY: the server has one thread, and nothing else uses the log descriptor.
        unsafe { tty_create_log() };
    }

    // TODO pledge

    input_key_build();
    utf8_update_width_cache(&options_global_array("codepoint-widths"));
    key_bindings_init();
    control_build_events();
    hooks_build_events();
    agents_init();
    persist_init();
    bar_init();
    // C ignores the result: the time is zero if the call fails.
    set_start_time(now().unwrap_or(timeval {
        tv_sec: 0,
        tv_usec: 0,
    }));

    let socket = if cfg!(feature = "systemd") {
        // TODO we could be truncating important bits
        let fd = crate::compat::systemd::systemd_create_socket(flags.bits() as i32, &raw mut cause);
        // SAFETY: the systemd code gave a new open descriptor that nothing else owns, or -1.
        (fd != -1).then(|| unsafe { OwnedFd::from_raw_fd(fd) })
    } else {
        match server_create_socket(flags) {
            Ok(fd) => Some(fd),
            Err(text) => {
                cause = xstrdup_bytes(&text).as_ptr();
                None
            }
        }
    };
    if let Some(socket) = socket {
        server_set_socket(socket);
        // SAFETY: the server has one thread.
        unsafe { server_update_socket() };
    }
    let mut c: *mut client = null_mut();
    if let Some(fd) = client_fd {
        // SAFETY: the client takes the descriptor and closes it when it is lost.
        c = unsafe { server_client_create(fd.into_raw_fd()) };
    } else {
        // SAFETY: the global options are valid after `options_init`.
        unsafe { options_set_number(GLOBAL_OPTIONS, "exit-empty", 0) };
    }

    if lockfd >= 0 {
        // SAFETY: the caller says that `lockfile` is a malloc'ed path and `lockfd` an open
        // descriptor, and that it does not use them after this call.
        unsafe {
            unlink(lockfile);
            free_(lockfile);
            close(lockfd);
        }
    }

    if !cause.is_null() {
        if !c.is_null() {
            // SAFETY: `c` is the client that was just made, and `cause` is a malloc'ed text
            // that the client gets as a copy.
            unsafe {
                (*c).exit_message = cstr_bytes(cause).map(Box::from);
                free_(cause);
                (*c).retval = 1;
                (*c).flags |= client_flag::EXIT;
            }
        } else {
            // SAFETY: `cause` is a C string that the socket code made.
            let text = [unsafe { cstr_bytes(cause) }.unwrap_or_default(), b"\n"].concat();
            _ = std::io::Write::write_all(&mut std::io::stderr(), &text);
            // SAFETY: exit takes no pointer.
            unsafe { libc::exit(1) };
        }
    }

    let mut tidy = Timer::new();
    tidy.set(server_tidy_event, null_mut());
    with_state(|st| {
        // The timer is set once: server_start runs once in a process.
        if st.server.tidy.set(tidy).is_ok()
            && let Some(tidy) = st.server.tidy.get()
        {
            tidy.add(Some(&tv));
        }
    });

    server_acl_init();

    server_add_accept(0);
    proc_loop(server, Some(server_loop));

    job_kill_all();
    prompt_save_history();

    // SAFETY: exit takes no pointer.
    unsafe { libc::exit(0) }
}

/// What the server does after each pass of its event loop: run the queued commands and the checks
/// of the clients. The result is not 0 when the server ends.
#[expect(unsafe_code)]
fn server_loop() -> i32 {
    // SAFETY: only `server_start` runs this, in the loop of the server, after the global options
    // and the tables are made. The pointers that the body reads come from the tables just now.
    unsafe {
        set_current_time(libc::time(null_mut()));

        loop {
            let mut items = cmdq_next(null_mut());
            for c in all_clients().map(NonNull::as_ptr) {
                if (*c).flags.intersects(client_flag::IDENTIFIED) {
                    items += cmdq_next(c);
                }
            }

            if items == 0 {
                break;
            }
        }

        server_client_loop();

        #[cfg(debug_assertions)]
        graph_check();

        if options_get_number_(GLOBAL_OPTIONS, "exit-empty") == 0 && !server_exit() {
            return 0;
        }

        if options_get_number_(GLOBAL_OPTIONS, "exit-unattached") == 0
            && all_sessions().next().is_some()
        {
            return 0;
        }

        for c in all_clients() {
            if !(*c.as_ptr()).session.is_null() {
                return 0;
            }
        }

        // No attached clients therefore want to exit - flush any waiting
        // clients but don't actually exit until they've gone.
        cmd_wait_for_flush();
        if !with_state(|s| s.clients.is_empty_live()) {
            return 0;
        }

        if job_still_running() {
            return 0;
        }

        // The last session is closed (no signal): the saved state must not bring it back.
        persist_exit_empty();

        1
    }
}

fn server_send_exit() {
    cmd_wait_for_flush();

    for id in all_client_ids() {
        let suspended = with_state(|st| {
            st.clients
                .with_any(id, |c| c.flags.intersects(client_flag::SUSPENDED))
        });
        if suspended == Some(true) {
            // The client can go away in this call: the next step looks it up again.
            server_client_lost_id(id);
        } else {
            with_state(|st| {
                st.clients.with_mut_any(id, |c| {
                    c.flags |= client_flag::EXIT;
                    c.exit_type = exit_type::CLIENT_EXIT_SHUTDOWN;
                })
            });
        }
        // C writes the session of the client that server_client_lost can have freed: here a
        // client that is gone is not changed (the same as `client_store_session` with null).
        with_state(|st| {
            st.clients.with_mut_any(id, |c| {
                c.session = null_mut();
                c.session_id = None;
            })
        });
    }

    for id in all_session_ids() {
        session_destroy_id(id, true, "server_send_exit");
    }
}

#[expect(unsafe_code)]
pub unsafe fn server_update_socket() {
    unsafe {
        let mut sb: stat = zeroed(); // TODO remove unecessary init

        let mut n = 0;
        for s in all_sessions().map(std::ptr::NonNull::as_ptr) {
            if (*s).attached != 0 {
                n += 1;
                break;
            }
        }

        if n != with_state(|st| st.server.last_attached.get()) {
            with_state(|st| st.server.last_attached.set(n));

            if stat(SOCKET_PATH.cast(), &raw mut sb) != 0 {
                return;
            }
            let mut mode = sb.st_mode & ACCESSPERMS;
            if n != 0 {
                if mode & S_IRUSR != 0 {
                    mode |= S_IXUSR;
                }
                if mode & S_IRGRP != 0 {
                    mode |= S_IXGRP;
                }
                if mode & S_IROTH != 0 {
                    mode |= S_IXOTH;
                }
            } else {
                mode &= !(S_IXUSR | S_IXGRP | S_IXOTH);
            }
            chmod(SOCKET_PATH.cast(), mode);
        }
    }
}

#[expect(unsafe_code)]
extern "C-unwind" fn server_accept(_fd: i32, events: i16, _data: *mut c_void) {
    server_add_accept(0);
    if events & EV_READ == 0 {
        return;
    }

    // The event waits on the socket of the server (the event is made again for each new socket).
    let accepted = with_state(|st| {
        st.server
            .socket
            .borrow()
            .as_ref()
            .map(|s| sys::accept(s.as_fd()))
    });
    let newfd = match accepted {
        None => return,
        Some(Ok(newfd)) => newfd,
        Some(Err(Errno(libc::EAGAIN | libc::EINTR | libc::ECONNABORTED))) => return,
        Some(Err(Errno(libc::ENFILE | libc::EMFILE))) => {
            // Delete and don't try again for 1 second.
            server_add_accept(1);
            return;
        }
        Some(Err(_)) => fatal("accept failed"),
    };

    if server_exit() {
        // The descriptor closes here.
        drop(newfd);
        return;
    }
    // SAFETY: the client takes the descriptor (it closes it when it is lost) and the new client is
    // live; the server has one thread.
    unsafe {
        let c = server_client_create(newfd.into_raw_fd());
        if server_acl_join(c) == 0 {
            (*c).exit_message = Some(Box::from(*b"access not allowed"));
            (*c).retval = 1;
            (*c).flags |= client_flag::EXIT;
        }
    }
}

pub fn server_add_accept(timeout: c_int) {
    let tv = timeval {
        tv_sec: timeout as i64,
        tv_usec: 0,
    };

    if with_state(|st| st.server.socket.borrow().is_none()) {
        return;
    }

    // C deletes the event if it was set, then sets it again. The drop of the old event
    // deletes it (also when this runs in the callback of that event: libevent does not use
    // an event again after its callback).
    let old = with_state(|st| st.server.accept.take());
    drop(old);

    // The event does not own the socket: the runtime keeps it open while the event is added.
    let flags = if timeout == 0 { EV_READ } else { EV_TIMEOUT };
    let ev = with_state(|st| {
        st.server
            .socket
            .borrow()
            .as_ref()
            .map(|fd| Event::new_fd(fd.as_fd(), flags, server_accept, null_mut()))
    });
    let Some(ev) = ev else {
        return;
    };
    ev.add(if timeout == 0 { None } else { Some(&tv) });
    with_state(|st| st.server.accept.replace(Some(ev)));
}

/// Signal handler.
#[expect(unsafe_code)]
fn server_signal(sig: i32) {
    log_debug!("{}: {}", "server_signal", _b(&sys::strsignal(sig)));
    match sig {
        libc::SIGINT | libc::SIGTERM => {
            // First: the sessions that server_send_exit closes must not be saved as closed.
            persist_stop();
            with_state(|st| st.server.exit.set(true));
            server_send_exit();
        }
        libc::SIGCHLD => server_child_signal(),
        libc::SIGUSR1 => {
            // Delete the accept event: take it out, so that no borrow lasts across the call.
            let ev = with_state(|st| st.server.accept.take());
            if let Some(ev) = &ev {
                ev.del();
            }
            with_state(|st| st.server.accept.replace(ev));
            let flags = with_state(|st| st.server.client_flags.get());
            // The error is not shown: the old socket stays when a new one cannot be made.
            if let Ok(socket) = server_create_socket(flags) {
                // The old socket closes here, as C closes it.
                server_set_socket(socket);
                // SAFETY: the server has one thread.
                unsafe { server_update_socket() };
            }
            server_add_accept(0);
        }
        libc::SIGUSR2 => proc_toggle_log(server_proc()),
        _ => {
            // nop
        }
    }
}

// handle SIGCHLD

fn server_child_signal() {
    loop {
        match sys::waitpid(crate::compat::WAIT_ANY, WNOHANG | WUNTRACED) {
            Err(Errno(ECHILD)) | Ok(None) => return,
            Err(_) => fatal("waitpid failed"),
            Ok(Some((pid, status))) => {
                if WIFSTOPPED(status) {
                    server_child_stopped(pid, status);
                } else if WIFEXITED(status) || WIFSIGNALED(status) {
                    server_child_exited(pid, status);
                }
            }
        }
    }
}

/// The process of a pane (a pane that is gone has none).
fn pane_pid(id: PaneId) -> Option<pid_t> {
    with_state(|st| st.panes.with_any(id, |wp| wp.pid))
}

#[expect(unsafe_code)]
fn server_child_exited(pid: pid_t, status: i32) {
    for w in all_window_ids() {
        for id in window_pane_ids_of(w, PaneList::Panes) {
            if pane_pid(id) != Some(pid) {
                continue;
            }
            with_state(|st| {
                st.panes.with_mut_any(id, |wp| {
                    wp.status = status;
                    wp.flags |= window_pane_flags::PANE_STATUSREADY;
                })
            });

            log_debug!("%%{} exited", id.0);
            with_state(|st| {
                st.panes
                    .with_mut_any(id, |wp| wp.flags |= window_pane_flags::PANE_EXITED)
            });

            // SAFETY: the wait item of a pane is null or valid and not continued yet.
            unsafe { window_pane_wait_finish_id(id) };
            let wp = pane_ptr_any(id);
            if !wp.is_null() {
                // SAFETY: the table gave the pointer of a live or closed pane just now.
                unsafe { spawn_editor_finish(wp) };
            }

            if window_pane_destroy_ready_id(id) {
                server_destroy_pane_id(id, true);
            }
            break;
        }
    }
    job_check_died(pid, status);
}

fn server_child_stopped(pid: pid_t, status: i32) {
    if WSTOPSIG(status) == SIGTTIN || WSTOPSIG(status) == SIGTTOU {
        return;
    }

    for w in all_window_ids() {
        for id in window_pane_ids_of(w, PaneList::Panes) {
            if pane_pid(id) == Some(pid) && sys::killpg(pid, SIGCONT).is_err() {
                let _ = sys::kill(pid, SIGCONT);
            }
        }
    }
    job_check_died(pid, status);
}

macro_rules! server_add_message {
   ($fmt:literal $(, $args:expr)* $(,)?) => {
        crate::server::server_add_message_(format_args!($fmt $(, $args)*))
    };
}
pub(crate) use server_add_message;
/// Add a message to the log (adapter for the callers that have text).
#[expect(unsafe_code)]
pub unsafe fn server_add_message_(args: std::fmt::Arguments) {
    unsafe { server_add_message_bytes(args.to_string().as_bytes()) }
}

/// Add a message to the log. The bytes that are not valid UTF-8 stay as they are.
///
/// # Safety
/// The global options are valid.
#[expect(unsafe_code)]
pub unsafe fn server_add_message_bytes(text: &[u8]) {
    // A C string ends at the first NUL byte.
    let msg = text.split(|&b| b == 0).next().unwrap_or_default().to_vec();
    log_debug!("message: {}", _b(&msg));

    let mut msg_time: timeval = timeval {
        tv_sec: 0,
        tv_usec: 0,
    };
    // SAFETY: `msg_time` is a valid timeval, and the time zone is not asked for.
    unsafe { gettimeofday(&raw mut msg_time, null_mut()) };
    // SAFETY: the caller says that the global options are valid.
    let limit = unsafe { options_get_number_(GLOBAL_OPTIONS, "message-limit") } as u32;
    MESSAGE_LOG.with_borrow_mut(|log| log.add(msg, msg_time, limit));
}

/// The messages of the log, the newest first (show-messages).
pub fn server_messages() -> Vec<message_entry> {
    MESSAGE_LOG.with_borrow(|log| log.entries.iter().rev().cloned().collect())
}

#[cfg(test)]
mod message_log_tests {
    use super::*;

    /// The log as the C loop made it: add at the tail, then walk all and drop each message
    /// whose number plus the limit (a wrapping sum) is less than the next number.
    fn model(log: &mut Vec<u32>, next: &mut u32, limit: u32) {
        log.push(*next);
        *next = next.wrapping_add(1);
        log.retain(|n| n.wrapping_add(limit) >= *next);
    }

    fn numbers(log: &MessageLog) -> Vec<u32> {
        log.entries.iter().map(|e| e.msg_num).collect()
    }

    #[test]
    fn keeps_limit_messages_like_the_c_walk() {
        let time = timeval {
            tv_sec: 0,
            tv_usec: 0,
        };
        // From 0, and from a counter that wraps while the log runs (the walk of all messages).
        for start in [0, 7, u32::MAX - 6, u32::MAX - 1, u32::MAX] {
            for limit in [0, 1, 3, 1000, u32::MAX - 4, u32::MAX] {
                let mut log = MessageLog::new();
                log.next = start;
                let (mut want, mut next) = (Vec::new(), start);
                for i in 0..20u32 {
                    log.add(vec![b'a' + i as u8], time, limit);
                    model(&mut want, &mut next, limit);
                    assert_eq!(numbers(&log), want, "start {start} limit {limit} step {i}");
                }
            }
        }
    }

    #[test]
    fn limit_three_keeps_three() {
        let time = timeval {
            tv_sec: 0,
            tv_usec: 0,
        };
        let mut log = MessageLog::new();
        for _ in 0..10 {
            log.add(b"x".to_vec(), time, 3);
        }
        assert_eq!(numbers(&log), [7, 8, 9]);
    }
}
