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
//! The server process: its start, its loop, its socket, its signals and its message log.
#![forbid(unsafe_code)]

use std::cell::{Cell, RefCell};
use std::collections::VecDeque;
use std::ffi::OsString;
use std::ops::ControlFlow;
use std::os::fd::{AsFd, OwnedFd};
use std::os::unix::ffi::OsStringExt as _;
use std::os::unix::fs::{MetadataExt as _, PermissionsExt as _};

use crate::libc::{
    ECHILD, S_IRWXG, S_IRWXO, S_IXGRP, S_IXUSR, SIGCONT, SIGTTIN, SIGTTOU, WIFEXITED, WIFSIGNALED,
    WIFSTOPPED, WNOHANG, WSTOPSIG, WUNTRACED,
};
use crate::options_::*;
use crate::sys::{self, Errno, sigprocmask_block_all, sigprocmask_set};
use crate::*;

/// The process of the server. It is made by `server_start`, before any code that asks for it runs
/// (C reads a null pointer before that and crashes).
pub fn server_proc() -> &'static tmuxproc {
    with_state(|st| st.server.proc.get()).unwrap_or_else(|| fatalx("the server has no process"))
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

/// The ID of the winlink of the marked pane, or none. The winlink can be gone.
pub fn marked_winlink() -> Option<WinlinkId> {
    marked_state().wl
}

/// Set the winlink of the marked pane.
pub fn set_marked_winlink(wl: Option<WinlinkId>) {
    let mut marked = marked_state();
    marked.wl = wl;
    set_marked_state(marked);
}

/// The ID of the marked pane, or none. The pane can be gone.
pub fn marked_pane() -> Option<PaneId> {
    marked_state().wp
}

/// Clear the marked pane.
pub fn server_clear_marked() {
    set_marked_state(cmd_find_state {
        idx: -1,
        ..cmd_find_state::default()
    });
}

pub fn server_check_marked() -> bool {
    marked_state().is_valid()
}

/// Make the socket of the server at the socket path: remove what is there, make a socket with the
/// umask of the kind of the path (a label, with `DEFAULTSOCKET`, or a path), bind it, and listen
/// with a queue of 128. The result is the open socket, which does not block, or the text for the
/// client with the error of the call that failed (`ENAMETOOLONG` is not for the user: the client
/// cannot connect to such a path, and it stops before the server starts).
pub fn server_create_socket(flags: client_flag) -> Result<OwnedFd, Vec<u8>> {
    let path = socket_path_bytes().unwrap_or_default();
    let made = (|| -> Result<OwnedFd, Errno> {
        let addr = sys::UnixAddr::new(&path)?;
        // C ignores the result: there is often nothing to remove.
        if let Ok(old) = CString::new(path.as_slice()) {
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
            &path,
            format!(" ({error})").as_bytes(),
        ]
        .concat()
    })
}

/// Nothing to do: the event only makes the loop run once more.
extern "C-unwind" fn server_visibility_event(_fd: i32, _events: i16, _data: *mut c_void) {}

/// The milliseconds with no input and no output before the server is idle.
const SERVER_IDLE_DELAY: i64 = 1000;
/// The milliseconds between two passes of the work of an idle server.
const SERVER_IDLE_NEXT: i64 = 100;

/// The time of the clock in whole seconds; it is zero if the clock fails.
fn time_now() -> time_t {
    now().map_or(0, |time| time.tv_sec)
}

/// Note input or output: the server is not idle.
pub fn server_set_busy() {
    with_state(|st| st.server.busy.set(true));
}

/// Run once an hour when the server is idle.
fn server_each_hour() {
    let t = get_timer();

    format_tidy_jobs();
    plugin_tidy(std::time::Instant::now());
    sys::malloc_trim();
    with_state(|st| st.server.last_hour.set(time_now()));

    log_debug!("server_each_hour: {} milliseconds", get_timer() - t);
}

/// Compact the history lines that wait, for a few milliseconds. The grids of the panes and of
/// their copy modes are the only ones with a history that stay after the call that made them.
pub fn server_compact_grids() {
    let mut pass = CompactPass::new();
    with_state(|st| {
        st.panes
            .for_each_live_mut(|wp| pass.compact(wp.base.grid_mut()));
        st.modes.for_each_live_mut(|wme| {
            window_copy_backing_grid(wme).map_or(ControlFlow::Continue(()), |gd| pass.compact(gd))
        });
    });
    pass.finish();
}

/// Wait for the server to be idle. A timer that is added starts again.
fn server_idle_start(ms: i64) {
    let tv = timeval {
        tv_sec: ms / 1000,
        tv_usec: ((ms % 1000) * 1000) as libc::suseconds_t,
    };
    with_state(|st| st.server.idle.get().map(|idle| idle.add(Some(&tv))));
}

/// Do anything that needs to happen when idle.
extern "C-unwind" fn server_idle_event(_fd: i32, _events: i16, _data: *mut c_void) {
    if with_state(|st| st.server.busy.get()) {
        return;
    }

    if grid_needs_compact() {
        server_compact_grids();
    }
    if server_hour_over(time_now()) {
        server_each_hour();
    }
    if grid_needs_compact() {
        server_idle_start(SERVER_IDLE_NEXT);
    }
}

/// True if the hourly work did not run in the hour before `t`.
fn server_hour_over(t: time_t) -> bool {
    t - with_state(|st| st.server.last_hour.get()) >= 3600
}

/// Start the idle timer if there is work for an idle server. Input or output since the last call
/// starts it again.
fn server_idle_check() {
    let (busy, pending) = with_state(|st| {
        let pending = st.server.idle.get().is_some_and(Timer::pending);
        (st.server.busy.replace(false), pending)
    });
    if (grid_needs_compact() || server_hour_over(current_time())) && (busy || !pending) {
        server_idle_start(SERVER_IDLE_DELAY);
    }
}

/// Make a socket pair and fork. In the parent, the result is the PID of the child and the parent
/// end of the pair; in the child (which then becomes a daemon), it is 0 and the child end.
fn server_fork_and_daemon() -> (pid_t, OwnedFd) {
    let Ok((parent_end, child_end)) = sys::socketpair() else {
        fatal("socketpair failed")
    };

    match sys::fork() {
        Err(_) => fatal("fork failed"),
        Ok(sys::Fork::Child(_)) => {
            drop(parent_end);
            if sys::daemon(true, false).is_err() {
                fatal("daemon failed");
            }
            (0, child_end)
        }
        Ok(sys::Fork::Parent(pid)) => {
            drop(child_end);
            (pid, parent_end)
        }
    }
}

/// What the server drops when its socket is made.
pub enum ServerLock {
    /// The lock file that guards the start, open, with its path: the server removes the file and
    /// closes it, and the parent closes it when `server_start` returns.
    File(OwnedFd, CString),
}

/// Start the server. Unless `NOFORK` is set, the process forks: the parent (the client) gets its
/// end of the socket pair, and the child (the server) never returns. The order is fixed: block all
/// signals, fork, then in the server child clear the signals of the client process, make the
/// process of the server with its signals, and only then restore the mask.
///
/// `base` is the event base of the process of the client. `lock` is what the server drops when its
/// socket is made (see `ServerLock`). Like the other calls that fork, the function stops with a
/// panic if a thread was started.
pub fn server_start(
    client: &tmuxproc,
    flags: client_flag,
    base: &EventBase,
    lock: Option<ServerLock>,
) -> OwnedFd {
    crate::sys::assert_one_thread("server_start");

    // C ignores the results of the calls of the mask; a mask that could not be read is empty,
    // as the zeroed set of C.
    let oldset = sigprocmask_block_all().unwrap_or_default();

    // The end of the socket pair that is the first client of the server (not with NOFORK).
    let mut client_fd = None;
    if !flags.intersects(client_flag::NOFORK) {
        let (pid, fd) = server_fork_and_daemon();
        if pid != 0 {
            // in parent process i.e. client
            let _ = sigprocmask_set(&oldset);
            return fd;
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

    if !base.reinit() {
        fatalx("event_reinit failed");
    }
    let server = proc_start(c"server");
    with_state(|st| st.server.proc.set(Some(server)));

    proc_set_signals(server, Some(server_signal));
    let _ = sigprocmask_set(&oldset);

    if log_get_level() > 1 {
        tty_create_log();
    }

    // TODO pledge

    input_key_build();
    utf8_update_width_cache(
        &options_global_array("codepoint-widths"),
        options_global_number("ambiguous-width") == 2,
        unicode_cluster_width::from_option(options_global_number("unicode-cluster-width")),
    );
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

    #[cfg(all(feature = "keyring", target_os = "linux"))]
    crate::compat::keyring::fork_session_keyring();

    // The text of the error for the client, if the socket could not be made. A C string ends at
    // its first NUL byte.
    let mut cause: Option<Vec<u8>> = None;
    #[cfg(systemd)]
    let made = crate::compat::systemd::systemd_create_socket(flags);
    #[cfg(not(systemd))]
    let made = server_create_socket(flags);
    let socket = match made {
        Ok(fd) => Some(fd),
        Err(text) => {
            cause = Some(text);
            None
        }
    };
    if let Some(socket) = socket {
        server_set_socket(socket);
        server_update_socket_mode();
    }
    let mut c = None;
    if let Some(fd) = client_fd {
        c = Some(server_client_create(fd));
    } else {
        options_write(OptionsOwner::Server, |set| set.set_number("exit-empty", 0));
    }

    match lock {
        Some(ServerLock::File(lockfd, lockfile)) => {
            // C ignores the result: the file can be gone.
            let _ = sys::unlink(&lockfile);
            drop(lockfd);
        }
        None => {}
    }

    if let Some(text) = cause {
        let text = until_nul(&text);
        if let Some(c) = c {
            with_state(|st| {
                st.clients.with_mut_any(c, |c| {
                    c.exit_message = Some(Box::from(text));
                    c.retval = 1;
                    c.flags |= client_flag::EXIT;
                })
            });
        } else {
            _ = std::io::Write::write_all(&mut std::io::stderr(), &[text, b"\n"].concat());
            std::process::exit(1);
        }
    }

    let mut idle = Timer::new();
    idle.set(server_idle_event, null_mut());
    with_state(|st| {
        st.server.last_hour.set(start_time().tv_sec);
        // The timer is set once: server_start runs once in a process.
        st.server.idle.set(idle).is_ok()
    });

    let mut visibility = Timer::new();
    visibility.set(server_visibility_event, null_mut());
    with_state(|st| st.server.visibility.set(visibility).is_ok());

    server_acl_init();

    server_add_accept(0);
    proc_loop(server, Some(server_loop));

    job_kill_all();
    prompt_save_history();

    std::process::exit(0)
}

/// What the server does after each pass of its event loop: run the queued commands and the checks
/// of the clients. The result is not 0 when the server ends.
fn server_loop() -> i32 {
    set_current_time(time_now());

    loop {
        let mut items = cmdq_next_in(None);
        for c in all_client_ids() {
            let flags = with_state(|st| st.clients.with_any(c, |c| c.flags));
            if flags.is_some_and(|flags| flags.intersects(client_flag::IDENTIFIED)) {
                items += cmdq_next_in(Some(c));
            }
        }
        for c in cmdq_dead_clients() {
            items += cmdq_next_in(Some(c));
        }

        if items == 0 {
            break;
        }
    }

    if server_client_loop() {
        with_state(|st| {
            if let Some(visibility) = st.server.visibility.get() {
                visibility.active(EV_TIMEOUT.into(), 1);
            }
        });
    }

    server_idle_check();

    #[cfg(debug_assertions)]
    graph_check();

    if options_global_number("exit-empty") == 0 && !server_exit() {
        return 0;
    }

    if options_global_number("exit-unattached") == 0 && all_session_ids().next().is_some() {
        return 0;
    }

    for c in all_client_ids() {
        if with_state(|st| st.clients.with_any(c, |c| c.session.is_some())) == Some(true) {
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
        // client that is gone is not changed (the same as `client_store_session` with none).
        client_store_session(id, None);
    }

    for id in all_session_ids() {
        session_destroy_id(id, true, "server_send_exit");
    }
}

/// Give the socket the execute bits of its read bits while a session is attached, and take them
/// away when none is: a shell prompt can show that the server has a client by that mode. It does
/// the work only when the state (attached or not) changed since the last call.
pub fn server_update_socket_mode() {
    let n = i32::from(
        all_session_ids()
            .any(|s| with_state(|st| st.sessions.with_any(s, |s| s.attached != 0)) == Some(true)),
    );

    if n != with_state(|st| st.server.last_attached.get()) {
        with_state(|st| st.server.last_attached.set(n));

        // A path with a NUL byte or no path is no file: `metadata` fails, as `stat` does.
        let path =
            std::path::PathBuf::from(OsString::from_vec(socket_path_bytes().unwrap_or_default()));
        let Ok(metadata) = std::fs::metadata(&path) else {
            return;
        };
        // The bits of the permissions: read and execute for the owner, the group and the others.
        let (rusr, rgrp, roth) = (0o400, 0o040, 0o004);
        let (xusr, xgrp, xoth) = (0o100, 0o010, 0o001);
        let mut mode = metadata.mode() & 0o777;
        if n != 0 {
            if mode & rusr != 0 {
                mode |= xusr;
            }
            if mode & rgrp != 0 {
                mode |= xgrp;
            }
            if mode & roth != 0 {
                mode |= xoth;
            }
        } else {
            mode &= !(xusr | xgrp | xoth);
        }
        // C ignores the result.
        let _ = std::fs::set_permissions(&path, std::fs::Permissions::from_mode(mode));
    }
}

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
    let c = server_client_create(newfd);
    if !server_acl_join(c) {
        with_state(|st| {
            st.clients.with_mut_any(c, |c| {
                c.exit_message = Some(Box::from(*b"access not allowed"));
                c.retval = 1;
                c.flags |= client_flag::EXIT;
            })
        });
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
        // The socket that systemd made is not replaced.
        #[cfg(systemd)]
        libc::SIGUSR1 if crate::compat::systemd::systemd_activated() => {}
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
                server_update_socket_mode();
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

            spawn_editor_finish(id);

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
/// Add a message to the log (for the callers that have text).
pub fn server_add_message_(args: std::fmt::Arguments) {
    server_add_message_bytes(args.to_string().as_bytes());
}

/// Add a message to the log. The bytes that are not valid UTF-8 stay as they are.
pub fn server_add_message_bytes(text: &[u8]) {
    // A C string ends at the first NUL byte.
    let msg = text.split(|&b| b == 0).next().unwrap_or_default().to_vec();
    log_debug!("message: {}", _b(&msg));

    // C ignores the result: the time is zero if the call fails.
    let msg_time = now().unwrap_or(timeval {
        tv_sec: 0,
        tv_usec: 0,
    });
    let limit = options_global_number("message-limit") as u32;
    MESSAGE_LOG.with_borrow_mut(|log| log.add(msg, msg_time, limit));
}

/// The messages of the log, the newest first (show-messages).
pub fn server_messages() -> Vec<message_entry> {
    MESSAGE_LOG.with_borrow(|log| log.entries.iter().rev().cloned().collect())
}

#[cfg(test)]
mod idle_tests {
    use super::*;

    #[test]
    fn the_hourly_work_waits_until_the_server_is_idle() {
        let last_hour = || with_state(|st| st.server.last_hour.get());
        let hour_ago = time_now() - 3600;
        with_state(|st| st.server.last_hour.set(hour_ago));

        server_set_busy();
        server_idle_event(-1, 0, null_mut());
        assert_eq!(last_hour(), hour_ago);

        // The end of the pass of the loop.
        server_idle_check();
        server_idle_event(-1, 0, null_mut());
        assert!(last_hour() > hour_ago);
        assert!(!server_hour_over(time_now()));
    }
}

#[cfg(test)]
mod socket_mode_tests {
    use super::*;

    fn mode_of(path: &std::path::Path) -> u32 {
        std::fs::metadata(path).unwrap().mode() & 0o777
    }

    // Each test runs in its own thread, so it has its own server state and socket path.
    #[test]
    fn the_execute_bits_go_when_no_session_is_attached_and_the_work_is_done_once() {
        let path = std::env::temp_dir().join(format!("retmux-socket-mode-{}", std::process::id()));
        std::fs::write(&path, b"").unwrap();
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755)).unwrap();
        set_socket_path(path.as_os_str().as_encoded_bytes());

        server_update_socket_mode();
        assert_eq!(mode_of(&path), 0o644);

        // The state did not change, so the second call leaves the file alone.
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755)).unwrap();
        server_update_socket_mode();
        assert_eq!(mode_of(&path), 0o755);
        std::fs::remove_file(&path).unwrap();
    }

    #[test]
    fn a_socket_that_is_not_there_is_left_alone() {
        set_socket_path(b"/nonexistent/retmux-socket");
        server_update_socket_mode();
        assert_eq!(with_state(|st| st.server.last_attached.get()), 0);
    }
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
