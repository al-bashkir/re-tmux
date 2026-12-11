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
use std::cell::RefCell;
use std::io::Write;
use std::os::fd::{AsFd, AsRawFd, FromRawFd, IntoRawFd, OwnedFd};

use crate::compat::{
    WAIT_ANY, closefrom,
    imsg::{IMSG_HEADER_SIZE, MAX_IMSGSIZE, imsg},
};
use crate::libc::{
    CREAD, CS8, EAGAIN, ECHILD, ECONNREFUSED, EINTR, ENOENT, HUPCL, ICRNL, IXANY, LOCK_EX, LOCK_NB,
    O_CREAT, O_WRONLY, ONLCR, OPOST, SIGCHLD, SIGCONT, SIGHUP, SIGTERM, SIGTSTP, SIGWINCH,
    STDERR_FILENO, STDIN_FILENO, STDOUT_FILENO, TCSAFLUSH, TCSANOW, VMIN, VTIME, WNOHANG, close,
    dup, execl, getppid, isatty, kill, memcpy, strerror, strlen, strsignal, system, waitpid,
};
use crate::options_::options_free;
use crate::sys::{self, Errno, SignalAction, UnixAddr, sigaction};
use crate::*;

#[repr(i32)]
#[derive(Copy, Clone, Eq, PartialEq)]
pub enum client_exitreason {
    CLIENT_EXIT_NONE,
    CLIENT_EXIT_DETACHED,
    CLIENT_EXIT_DETACHED_HUP,
    CLIENT_EXIT_LOST_TTY,
    CLIENT_EXIT_TERMINATED,
    CLIENT_EXIT_LOST_SERVER,
    CLIENT_EXIT_EXITED,
    CLIENT_EXIT_SERVER_EXITED,
    CLIENT_EXIT_MESSAGE_PROVIDED,
}

/// The state of the client process: the process and its peer (the server), the flags, and what
/// the server told the client about how to exit.
struct ClientProcess {
    proc_: *mut tmuxproc,
    peer: *mut tmuxpeer,
    flags: client_flag,
    /// The client was stopped by a message of the server (`MSG_SUSPEND`) and has not continued.
    suspended: bool,
    /// The server sent `MSG_READY`: the client shows a session.
    attached: bool,
    exit_reason: client_exitreason,
    exit_flag: bool,
    exit_val: i32,
    exit_type: msgtype,
    /// The name of the session that the client detached from.
    exit_session: Option<Vec<u8>>,
    /// The message of the server about the exit, without the NUL byte.
    exit_message: Option<Vec<u8>>,
    /// The shell and the command of `MSG_EXEC`, without the NUL byte.
    exec_shell: Option<Vec<u8>>,
    exec_cmd: Option<Vec<u8>>,
}

impl ClientProcess {
    const fn new() -> ClientProcess {
        ClientProcess {
            proc_: null_mut(),
            peer: null_mut(),
            flags: client_flag::empty(),
            suspended: false,
            attached: false,
            exit_reason: client_exitreason::CLIENT_EXIT_NONE,
            exit_flag: false,
            exit_val: 0,
            exit_type: msgtype::MSG_ZERO,
            exit_session: None,
            exit_message: None,
            exec_shell: None,
            exec_cmd: None,
        }
    }
}

thread_local! {
    static CLIENT: RefCell<ClientProcess> = const { RefCell::new(ClientProcess::new()) };
    /// The files that the commands of the client read and write (see `file.rs`).
    static CLIENT_FILES: RefCell<client_files> = const { RefCell::new(client_files::new()) };
}

/// Run `f` on the state of the client process. `f` calls nothing else of the client, of `proc` or
/// of the event loop: they can run code that needs the state.
fn with_client<R>(f: impl FnOnce(&mut ClientProcess) -> R) -> R {
    CLIENT.with_borrow_mut(f)
}

fn client_proc() -> *mut tmuxproc {
    with_client(|c| c.proc_)
}

fn client_peer() -> *mut tmuxpeer {
    with_client(|c| c.peer)
}

fn client_flags() -> client_flag {
    with_client(|c| c.flags)
}

/// The files of the client process for the functions of `file.rs`, which take the map by pointer.
/// The map is not borrowed here: those functions are the only code that touches it.
fn client_files_ptr() -> *mut client_files {
    CLIENT_FILES.with(RefCell::as_ptr)
}

/// What `client_get_lock` found.
enum ClientLock {
    /// The lock file is open. It is locked, or the lock failed with an error other than "busy".
    Held(OwnedFd),
    /// Another process held the lock and has let it go: the client connects again.
    Waited,
    /// The lock file could not be opened.
    Failed,
}

impl ClientLock {
    /// The number of the result in C: the descriptor, or -1 or -2.
    fn code(&self) -> i32 {
        match self {
            ClientLock::Held(fd) => fd.as_raw_fd(),
            ClientLock::Waited => -2,
            ClientLock::Failed => -1,
        }
    }
}

/// Take the lock of the file that guards the start of the server. A lock that another process
/// holds is waited for, and then let go.
fn client_get_lock(lockfile: &CStr) -> ClientLock {
    log_debug!("lock file is {}", _b(lockfile.to_bytes()));

    let lockfd = match sys::open(lockfile, O_WRONLY | O_CREAT, 0o600) {
        Ok(fd) => fd,
        Err(e) => {
            log_debug!("open failed: {}", e);
            return ClientLock::Failed;
        }
    };

    if let Err(e) = sys::flock(lockfd.as_fd(), LOCK_EX | LOCK_NB) {
        log_debug!("flock failed: {}", e);
        if e.0 != EAGAIN {
            return ClientLock::Held(lockfd);
        }
        while sys::flock(lockfd.as_fd(), LOCK_EX) == Err(Errno(EINTR)) {}
        return ClientLock::Waited;
    }
    log_debug!("flock succeeded");

    ClientLock::Held(lockfd)
}

/// Connect to the server at `path` (bytes up to the first NUL), and start the server when the
/// flags say so and nobody listens. The socket is not blocking. The error is the errno of the
/// call that failed.
///
/// # Safety
/// The process has one thread, and the client process is started (`client_main` did it): the
/// server is made from it. `base` is the event base of the client process.
pub unsafe fn client_connect(
    base: *mut event_base,
    path: &[u8],
    flags: client_flag,
) -> Result<OwnedFd, Errno> {
    let path = until_nul(path);
    let addr = UnixAddr::new(path)?;
    log_debug!("socket is {}", _b(path));
    let path_c = CString::new(path).unwrap_or_default();
    let lockname = CString::new([path, b".lock"].concat()).unwrap_or_default();

    let mut locked = false;
    let mut lockfd: Option<OwnedFd> = None;
    let sock = loop {
        let sock = sys::socket_unix_stream()?;

        log_debug!("trying connect");
        let Err(e) = sys::connect(sock.as_fd(), &addr) else {
            break sock;
        };
        log_debug!("connect failed: {}", e);
        if e.0 != ECONNREFUSED && e.0 != ENOENT {
            return Err(e);
        }
        if flags.intersects(client_flag::NOSTARTSERVER) {
            return Err(e);
        }
        if !flags.intersects(client_flag::STARTSERVER) {
            return Err(e);
        }
        drop(sock);

        if !locked {
            let lock = client_get_lock(&lockname);
            if !matches!(lock, ClientLock::Held(_)) {
                log_debug!("didn't get lock ({})", lock.code());

                if matches!(lock, ClientLock::Waited) {
                    continue;
                }
            }
            log_debug!("got lock ({})", lock.code());
            lockfd = match lock {
                ClientLock::Held(fd) => Some(fd),
                ClientLock::Waited | ClientLock::Failed => None,
            };

            locked = true;
            continue;
        }

        if lockfd.is_some()
            && let Err(e) = sys::unlink(&path_c)
            && e.0 != ENOENT
        {
            return Err(e);
        }
        // The server frees the path of the lock file and closes the lock file in the server
        // process, and does not return there; here they are freed and closed after the call.
        let lockfile = if lockfd.is_some() {
            xstrdup_bytes(lockname.to_bytes()).as_ptr()
        } else {
            null_mut()
        };
        let raw = lockfd.as_ref().map_or(-1, AsRawFd::as_raw_fd);
        // SAFETY: the process has one thread. `client_proc` is the process of the client, `base`
        // its event base, and `raw` is -1 or the lock file, which is open, with `lockfile` its
        // malloc'ed path; the call keeps neither, and they are freed or closed below.
        let fd = unsafe { server_start(client_proc(), flags, base, raw, lockfile) };
        // SAFETY: `lockfile` is null or the malloc'ed path made above.
        unsafe { free_(lockfile) };
        if fd == -1 {
            return Err(Errno(
                std::io::Error::last_os_error().raw_os_error().unwrap_or(0),
            ));
        }
        // SAFETY: `server_start` gives an open descriptor that nothing else owns.
        break unsafe { OwnedFd::from_raw_fd(fd) };
    };

    drop(lockfd);
    // C ignores the result.
    let _ = sys::setblocking(sock.as_fd(), false);
    Ok(sock)
}

/// The text of the reason that the client exits, as bytes.
pub fn client_exit_message() -> Vec<u8> {
    with_client(|c| match c.exit_reason {
        client_exitreason::CLIENT_EXIT_DETACHED => match &c.exit_session {
            Some(session) => [b"detached (from session ".as_slice(), session, b")"].concat(),
            None => b"detached".to_vec(),
        },
        client_exitreason::CLIENT_EXIT_DETACHED_HUP => match &c.exit_session {
            Some(session) => [
                b"detached and SIGHUP (from session ".as_slice(),
                session,
                b")",
            ]
            .concat(),
            None => b"detached and SIGHUP".to_vec(),
        },
        client_exitreason::CLIENT_EXIT_LOST_TTY => b"lost tty".to_vec(),
        client_exitreason::CLIENT_EXIT_TERMINATED => b"terminated".to_vec(),
        client_exitreason::CLIENT_EXIT_LOST_SERVER => b"server exited unexpectedly".to_vec(),
        client_exitreason::CLIENT_EXIT_EXITED => b"exited".to_vec(),
        client_exitreason::CLIENT_EXIT_SERVER_EXITED => b"server exited".to_vec(),
        // The message comes from the server: its bytes are kept.
        client_exitreason::CLIENT_EXIT_MESSAGE_PROVIDED => {
            c.exit_message.clone().unwrap_or_default()
        }
        client_exitreason::CLIENT_EXIT_NONE => b"unknown reason".to_vec(),
    })
}

unsafe fn client_exit() {
    unsafe {
        if file_write_left(client_files_ptr()) == 0 {
            proc_exit(client_proc());
        }
    }
}

pub unsafe extern "C-unwind" fn client_main(
    base: *mut event_base,
    argc: i32,
    argv: *mut *mut u8,
    mut flags: client_flag,
    feat: i32,
) -> i32 {
    unsafe {
        let data: *mut msg_command;
        let fd;
        let mut ttynam: *const u8;
        let msg: msgtype;
        // The mode of the terminal before a -CC client made it raw.
        let mut saved_tio: Option<termios> = None;
        let mut caps: *mut *mut u8 = null_mut();
        let mut cause: *mut u8 = null_mut();
        let mut ncaps: u32 = 0;

        if !SHELL_COMMAND.is_null() {
            msg = msgtype::MSG_SHELL;
            flags |= client_flag::STARTSERVER;
        } else if argc == 0 {
            msg = msgtype::MSG_COMMAND;
            flags |= client_flag::STARTSERVER;
        } else {
            msg = msgtype::MSG_COMMAND;

            let mut values = args_from_vector(argc, argv);
            match cmd_parse_from_arguments(values.as_mut_ptr(), argc as u32, None) {
                Ok(cmdlist) => {
                    if cmd_list_any_have(cmdlist, cmd_flag::CMD_STARTSERVER) {
                        flags |= client_flag::STARTSERVER;
                    }
                    cmd_list_free(cmdlist);
                }
                Err(error) => {
                    free_(error);
                }
            }
        }

        let proc_ = proc_start(c"client");
        with_client(|c| c.proc_ = proc_);
        proc_set_signals(proc_, Some(client_signal));

        let client_flags_now = flags | client_flag::WRITE_ACK;
        with_client(|c| c.flags = client_flags_now);
        log_debug!("flags are {:#x}", client_flags_now.bits() as c_ulonglong);

        let socket_path = CStr::from_ptr(SOCKET_PATH.cast()).to_bytes();

        // #ifdef HAVE_SYSTEMD
        #[cfg(feature = "systemd")]
        {
            unsafe extern "C" {
                fn systemd_activated() -> i32;
            }
            if systemd_activated() != 0 {
                let started = server_start(proc_, flags, base, 0, null_mut());
                fd = if started == -1 {
                    Err(Errno(errno!()))
                } else {
                    Ok(OwnedFd::from_raw_fd(started))
                };
            } else {
                fd = client_connect(base, socket_path, client_flags_now);
            }
        }
        #[cfg(not(feature = "systemd"))]
        {
            fd = client_connect(base, socket_path, client_flags_now);
        }
        let fd = match fd {
            Ok(fd) => fd,
            Err(Errno(e)) => {
                // The path is bytes: they are written as they are, also when they are not UTF-8.
                let text = if e == ECONNREFUSED {
                    [b"no server running on ", socket_path, b"\n"].concat()
                } else {
                    let cause = format!(" ({})\n", Errno(e));
                    [b"error connecting to ", socket_path, cause.as_bytes()].concat()
                };
                _ = std::io::stderr().write_all(&text);
                return 1;
            }
        };
        let peer = proc_add_peer(fd.into_raw_fd(), PeerDispatch::Client);
        with_client(|c| c.peer = peer);

        let cwd = find_cwd().map(|e| {
            CString::new(std::os::unix::ffi::OsStringExt::into_vec(
                e.into_os_string(),
            ))
            .unwrap()
        });
        let cwd = cwd.as_deref().or_else(|| find_home()).unwrap_or(c"/");

        ttynam = ttyname(STDIN_FILENO);
        if ttynam.is_null() {
            ttynam = c!("");
        }

        let termname = std::env::var_os("TERM").map_or_default(|s| {
            // An environment variable has no NUL byte.
            CString::new(std::os::unix::ffi::OsStringExt::into_vec(s)).unwrap()
        });

        /*
            // TODO no pledge
            if pledge( c!("stdio rpath wpath cpath unix sendfd proc exec tty"), null_mut()) != 0 {
                fatal( c!("pledge failed"));
            }
        */

        if isatty(STDIN_FILENO) != 0
            && !termname.is_empty()
            && tty_term_read_list(
                termname.as_ptr().cast(),
                STDIN_FILENO,
                &raw mut caps,
                &raw mut ncaps,
                &raw mut cause,
            ) != 0
        {
            // The text has the bytes of the terminal name as they are.
            let text = [CStr::from_ptr(cause.cast()).to_bytes(), b"\n"].concat();
            _ = std::io::stderr().write_all(&text);
            free_(cause);
            return 1;
        }

        if PTM_FD != -1 {
            close(PTM_FD);
        }
        options_free(GLOBAL_OPTIONS);
        options_free(GLOBAL_S_OPTIONS);
        options_free(GLOBAL_W_OPTIONS);
        environ_free(GLOBAL_ENVIRON);

        if client_flags().intersects(client_flag::CONTROLCONTROL) {
            let saved = match sys::tcgetattr(std::io::stdin().as_fd()) {
                Ok(saved) => saved,
                Err(e) => {
                    c_eprintln!("tcgetattr failed: {}", e);
                    return 1;
                }
            };
            let mut tio = sys::termios_zeroed();
            sys::cfmakeraw(&mut tio);
            tio.c_iflag = ICRNL | IXANY;
            tio.c_oflag = OPOST | ONLCR;
            #[cfg(feature = "nokerninfo")]
            {
                // tio.c_lflag = NOKERNINFO;
            }
            tio.c_cflag = CREAD | CS8 | HUPCL;
            tio.c_cc[VMIN] = 1;
            tio.c_cc[VTIME] = 0;
            // C ignores the results of the calls that set the speed and the mode.
            let _ = sys::cfsetispeed(&mut tio, sys::cfgetispeed(&saved));
            let _ = sys::cfsetospeed(&mut tio, sys::cfgetospeed(&saved));
            let _ = sys::tcsetattr(std::io::stdin().as_fd(), TCSANOW, &tio);
            saved_tio = Some(saved);
        }

        client_send_identify(ttynam, &termname, caps, ncaps, cwd, feat);
        tty_term_free_list(caps, ncaps);
        proc_flush_peer(client_peer());

        if msg == msgtype::MSG_COMMAND {
            let mut size = 0;
            for i in 0..argc {
                size += strlen(*argv.add(i as _)) + 1;
            }
            if size > MAX_IMSGSIZE - size_of::<msg_command>() {
                c_eprintln!("command too long");
                return 1;
            }
            data = xmalloc(size_of::<msg_command>() + size).cast().as_ptr();

            (*data).argc = argc;
            // TODO this cast seems fishy
            if cmd_pack_argv(argc, argv, data.add(1).cast(), size) != 0 {
                c_eprintln!("command too long");
                free_(data);
                return 1;
            }
            size += size_of::<msg_command>();

            if proc_send(client_peer(), msg, -1, data as _, size) != 0 {
                c_eprintln!("failed to send command");
                free_(data);
                return 1;
            }
            free_(data);
        } else if msg == msgtype::MSG_SHELL {
            proc_send(client_peer(), msg, -1, null_mut(), 0);
        }

        proc_loop(client_proc(), None);

        let (exit_type, exit_reason, attached, flags) =
            with_client(|c| (c.exit_type, c.exit_reason, c.attached, c.flags));

        if exit_type == msgtype::MSG_EXEC {
            if flags.intersects(client_flag::CONTROLCONTROL)
                && let Some(saved) = &saved_tio
            {
                let _ = sys::tcsetattr(std::io::stdout().as_fd(), TCSAFLUSH, saved);
            }
            let (shell, cmd) = with_client(|c| (c.exec_shell.take(), c.exec_cmd.take()));
            client_exec(&shell.unwrap_or_default(), cmd.as_deref());
        }

        if attached {
            if exit_reason != client_exitreason::CLIENT_EXIT_NONE {
                let text = [b"[", client_exit_message().as_slice(), b"]\n"].concat();
                _ = std::io::stdout().write_all(&text);
            }

            let ppid = getppid();
            if exit_type == msgtype::MSG_DETACHKILL && ppid > 1 {
                kill(ppid, SIGHUP);
            }
        } else if flags.intersects(client_flag::CONTROL) {
            if exit_reason != client_exitreason::CLIENT_EXIT_NONE {
                let text = [b"%exit ", client_exit_message().as_slice(), b"\n"].concat();
                _ = std::io::stdout().write_all(&text);
            } else {
                c_println!("%exit");
            }
            // flush stdout (should already be flushed by println! macro)
            if flags.intersects(client_flag::CONTROL_WAITEXIT) {
                control_wait_exit(STDIN_FILENO);
            }
            // The wait can run the dispatcher of the peer, which can change the flags.
            if client_flags().intersects(client_flag::CONTROLCONTROL) {
                _ = std::io::stdout().lock().write(b"\x1b\\");
                // flush stdout
                if let Some(saved) = &saved_tio {
                    let _ = sys::tcsetattr(std::io::stdout().as_fd(), TCSAFLUSH, saved);
                }
            }
        } else if exit_reason != client_exitreason::CLIENT_EXIT_NONE {
            let text = [client_exit_message().as_slice(), b"\n"].concat();
            _ = std::io::stderr().write_all(&text);
        }

        // Restore the streams to blocking.
        setblocking(STDIN_FILENO, 1);
        setblocking(STDOUT_FILENO, 1);
        setblocking(STDERR_FILENO, 1);

        // The wait for the exit of a control client can run the dispatcher of the peer.
        with_client(|c| c.exit_val)
    }
}

unsafe fn client_send_identify(
    ttynam: *const u8,
    termname: &CStr,
    caps: *const *mut u8,
    ncaps: u32,
    cwd: &CStr,
    mut feat: i32,
) {
    unsafe {
        let mut flags: client_flag = client_flags();

        proc_send(
            client_peer(),
            msgtype::MSG_IDENTIFY_LONGFLAGS,
            -1,
            &raw mut flags as _,
            size_of::<u64>(),
        );
        proc_send(
            client_peer(),
            msgtype::MSG_IDENTIFY_LONGFLAGS,
            -1,
            &raw mut flags as _,
            size_of::<u64>(),
        );

        proc_send(
            client_peer(),
            msgtype::MSG_IDENTIFY_TERM,
            -1,
            termname.as_ptr().cast(),
            termname.to_bytes_with_nul().len(),
        );
        proc_send(
            client_peer(),
            msgtype::MSG_IDENTIFY_FEATURES,
            -1,
            &raw mut feat as _,
            size_of::<i32>(),
        );

        proc_send(
            client_peer(),
            msgtype::MSG_IDENTIFY_TTYNAME,
            -1,
            ttynam as _,
            strlen(ttynam) + 1,
        );
        proc_send(
            client_peer(),
            msgtype::MSG_IDENTIFY_CWD,
            -1,
            cwd.as_ptr().cast(),
            cwd.to_bytes_with_nul().len(),
        );

        for i in 0..ncaps {
            proc_send(
                client_peer(),
                msgtype::MSG_IDENTIFY_TERMINFO,
                -1,
                *caps.add(i as usize) as _,
                strlen(*caps.add(i as usize)) + 1,
            );
        }

        let fd = dup(STDIN_FILENO);
        if fd == -1 {
            fatal("dup failed");
        }
        proc_send(
            client_peer(),
            msgtype::MSG_IDENTIFY_STDIN,
            fd,
            null_mut(),
            0,
        );

        let fd = dup(STDOUT_FILENO);
        if fd == -1 {
            fatal("dup failed");
        }
        proc_send(
            client_peer(),
            msgtype::MSG_IDENTIFY_STDOUT,
            fd,
            null_mut(),
            0,
        );

        let mut pid = std::process::id() as i32;
        proc_send(
            client_peer(),
            msgtype::MSG_IDENTIFY_CLIENTPID,
            -1,
            &raw mut pid as _,
            size_of::<i32>(),
        );

        let mut ss = environ;
        while !(*ss).is_null() {
            let sslen = strlen(*ss) + 1;
            if sslen > MAX_IMSGSIZE - IMSG_HEADER_SIZE {
                ss = ss.add(1);
                continue;
            }
            proc_send(
                client_peer(),
                msgtype::MSG_IDENTIFY_ENVIRON,
                -1,
                *ss as _,
                sslen,
            );
            ss = ss.add(1);
        }

        proc_send(client_peer(), msgtype::MSG_IDENTIFY_DONE, -1, null_mut(), 0);
    }
}

/// Run `shell -c shellcmd` in place of the client process. `shell` and `shellcmd` are the bytes of
/// C strings: they end at the first NUL byte. With no `shellcmd` the argument list ends after `-c`.
unsafe fn client_exec(shell: &[u8], shellcmd: Option<&[u8]>) {
    unsafe {
        let shell = CString::new(until_nul(shell)).unwrap_or_default();
        let shellcmd = shellcmd.map(|s| CString::new(until_nul(s)).unwrap_or_default());
        log_debug!(
            "shell {}, command {}",
            _b(shell.to_bytes()),
            _b(shellcmd
                .as_deref()
                .map_or(b"(null)".as_slice(), CStr::to_bytes))
        );
        let argv0 = shell_argv0(
            shell.as_ptr().cast(),
            client_flags().intersects(client_flag::LOGIN) as c_int,
        );

        std::env::set_var("SHELL", cstr_to_os(shell.as_ptr().cast()));

        proc_clear_signals(client_proc(), 1);

        setblocking(STDIN_FILENO, 1);
        setblocking(STDOUT_FILENO, 1);
        setblocking(STDERR_FILENO, 1);
        closefrom(STDERR_FILENO + 1);

        execl(
            shell.as_ptr(),
            argv0.cast(),
            c"-c".as_ptr(),
            shellcmd.as_ref().map_or(null(), |s| s.as_ptr()),
            null_mut::<c_void>(),
        );
        fatal("execl failed");
    }
}

unsafe fn client_signal(sig: i32) {
    unsafe {
        let mut status: i32 = 0;
        let mut pid: pid_t;

        log_debug!("{}: {}", "client_signal", _s(strsignal(sig).cast::<u8>()));
        if sig == SIGCHLD {
            loop {
                pid = waitpid(WAIT_ANY, &raw mut status, WNOHANG);
                if pid == 0 {
                    break;
                }
                if pid == -1 {
                    if errno!() == ECHILD {
                        break;
                    }
                    log_debug!("waitpid failed: {}", strerror(errno!()));
                }
            }
        } else if !with_client(|c| c.attached) {
            if sig == SIGTERM || sig == SIGHUP {
                proc_exit(client_proc());
            }
        } else {
            match sig {
                SIGHUP => {
                    with_client(|c| {
                        c.exit_reason = client_exitreason::CLIENT_EXIT_LOST_TTY;
                        c.exit_val = 1;
                    });
                    proc_send(client_peer(), msgtype::MSG_EXITING, -1, null_mut(), 0);
                }
                SIGTERM => {
                    with_client(|c| {
                        if !c.suspended {
                            c.exit_reason = client_exitreason::CLIENT_EXIT_TERMINATED;
                        }
                        c.exit_val = 1;
                    });
                    proc_send(client_peer(), msgtype::MSG_EXITING, -1, null_mut(), 0);
                }
                SIGWINCH => {
                    proc_send(client_peer(), msgtype::MSG_RESIZE, -1, null_mut(), 0);
                }
                SIGCONT => {
                    if sigaction(SIGTSTP, SignalAction::Ignore).is_err() {
                        fatal("sigaction failed");
                    }
                    proc_send(client_peer(), msgtype::MSG_WAKEUP, -1, null_mut(), 0);
                    with_client(|c| c.suspended = false);
                }
                _ => (),
            }
        }
    }
}

unsafe fn client_file_check_cb(
    _c: *mut client,
    _path: *mut u8,
    _error: i32,
    _closed: i32,
    _buffer: *mut evbuffer,
    _data: *mut c_void,
) {
    unsafe {
        if with_client(|c| c.exit_flag) {
            client_exit();
        }
    }
}

pub(crate) unsafe fn client_dispatch(imsg: *mut imsg, _arg: *mut c_void) {
    unsafe {
        if imsg.is_null() {
            with_client(|c| {
                if !c.exit_flag {
                    c.exit_reason = client_exitreason::CLIENT_EXIT_LOST_SERVER;
                    c.exit_val = 1;
                }
            });
            proc_exit(client_proc());
            return;
        }

        if with_client(|c| c.attached) {
            client_dispatch_attached(imsg);
        } else {
            client_dispatch_wait(imsg);
        }
    }
}

/// Take the flags of a `MSG_FLAGS` message: 8 bytes, copied as they are (also the bits that
/// retmux has no name for).
unsafe fn client_set_flags(data: *const u8) {
    // SAFETY: the caller checked that the message has 8 bytes of data.
    let bits = unsafe { data.cast::<u64>().read_unaligned() };
    let flags = client_flag::from_bits_retain(bits);
    with_client(|c| c.flags = flags);
    log_debug!("new flags are {:#x}", flags.bits() as c_ulonglong);
}

unsafe fn client_dispatch_exit_message(mut data: *const u8, mut datalen: usize) {
    unsafe {
        let mut retval = 0;
        const SIZE_OF_RETVAL: usize = size_of::<i32>();

        if datalen < SIZE_OF_RETVAL && datalen != 0 {
            fatalx("bad MSG_EXIT size");
        }

        if datalen >= SIZE_OF_RETVAL {
            memcpy(&raw mut retval as _, data as _, SIZE_OF_RETVAL);
            with_client(|c| c.exit_val = retval);
        }

        if datalen > SIZE_OF_RETVAL {
            datalen -= SIZE_OF_RETVAL;
            data = data.add(SIZE_OF_RETVAL);

            // The last byte of the data is the end of the text, whatever it is.
            let text = until_nul(std::slice::from_raw_parts(data, datalen - 1)).to_vec();
            with_client(|c| {
                c.exit_message = Some(text);
                c.exit_reason = client_exitreason::CLIENT_EXIT_MESSAGE_PROVIDED;
            });
        }
    }
}

unsafe fn client_dispatch_wait(imsg: *mut imsg) {
    // static mut PLEDGE_APPLIED: i32 = 0;

    unsafe {
        /*
        // TODO no pledge
        if pledge_applied == 0 {
            if pledge("stdio rpath wpath cpath unix proc exec tty", null_mut()) != 0 {
                fatal( c!("pledge failed"));
            }
            pledge_applied = 1;
        }
        */

        let data: *mut u8 = (*imsg).data as _;
        let datalen = (*imsg).hdr.len as usize - IMSG_HEADER_SIZE;

        let Ok(msg_hdr_type) = msgtype::try_from((*imsg).hdr.type_) else {
            log_debug!("unknown message type {}", (*imsg).hdr.type_);
            return;
        };
        match msg_hdr_type {
            msgtype::MSG_EXIT | msgtype::MSG_SHUTDOWN => {
                client_dispatch_exit_message(data, datalen);
                with_client(|c| c.exit_flag = true);
                client_exit();
            }
            msgtype::MSG_READY => {
                if datalen != 0 {
                    fatalx("bad MSG_READY size");
                }

                with_client(|c| c.attached = true);
                proc_send(client_peer(), msgtype::MSG_RESIZE, -1, null_mut(), 0);
            }
            msgtype::MSG_VERSION => {
                if datalen != 0 {
                    fatalx("bad MSG_VERSION size");
                }

                c_eprintln!(
                    "protocol version mismatch (client {}, server {})",
                    PROTOCOL_VERSION,
                    (*imsg).hdr.peerid & 0xff,
                );
                with_client(|c| c.exit_val = 1);
                proc_exit(client_proc());
            }
            msgtype::MSG_FLAGS => {
                if datalen != size_of::<u64>() {
                    fatalx("bad MSG_FLAGS string");
                }

                client_set_flags(data);
            }
            msgtype::MSG_SHELL => {
                if datalen == 0 || *data.add(datalen - 1) != b'\0' {
                    fatalx("bad MSG_SHELL string");
                }

                client_exec(
                    std::slice::from_raw_parts(data, datalen),
                    cstr_bytes(SHELL_COMMAND),
                );
            }
            msgtype::MSG_DETACH | msgtype::MSG_DETACHKILL => {
                proc_send(client_peer(), msgtype::MSG_EXITING, -1, null_mut(), 0);
            }
            msgtype::MSG_EXITED => proc_exit(client_proc()),
            msgtype::MSG_READ_OPEN => {
                file_read_open(
                    client_files_ptr(),
                    client_peer(),
                    imsg,
                    1,
                    !client_flags().intersects(client_flag::CONTROL) as i32,
                    Some(client_file_check_cb),
                    null_mut(),
                );
            }
            msgtype::MSG_READ_CANCEL => file_read_cancel(client_files_ptr(), imsg),
            msgtype::MSG_WRITE_OPEN => {
                file_write_open(
                    client_files_ptr(),
                    client_peer(),
                    imsg,
                    1,
                    !client_flags().intersects(client_flag::CONTROL) as i32,
                    Some(client_file_check_cb),
                    null_mut(),
                );
            }
            msgtype::MSG_WRITE => file_write_data(client_files_ptr(), imsg),
            msgtype::MSG_WRITE_CLOSE => file_write_close(client_files_ptr(), imsg),
            msgtype::MSG_OLDSTDERR | msgtype::MSG_OLDSTDIN | msgtype::MSG_OLDSTDOUT => {
                c_eprintln!("server version is too old for client");
                proc_exit(client_proc());
            }
            _ => log_debug!("unknown message type {}", (*imsg).hdr.type_),
        }
    }
}

unsafe fn client_dispatch_attached(imsg: *mut imsg) {
    unsafe {
        let data: *mut u8 = (*imsg).data as _;
        let datalen = (*imsg).hdr.len as usize - IMSG_HEADER_SIZE;

        let Ok(mht) = msgtype::try_from((*imsg).hdr.type_) else {
            log_debug!("unknown message type {}", (*imsg).hdr.type_);
            return;
        };
        match mht {
            msgtype::MSG_FLAGS => {
                if datalen != size_of::<u64>() {
                    // TODO use size_of_val_raw
                    fatalx("bad MSG_FLAGS string");
                }

                client_set_flags(data);
            }
            msgtype::MSG_DETACH | msgtype::MSG_DETACHKILL => {
                if datalen == 0 || *data.add(datalen - 1) != b'\0' {
                    fatalx("bad MSG_DETACH string");
                }

                let session = until_nul(std::slice::from_raw_parts(data, datalen)).to_vec();
                with_client(|c| {
                    c.exit_session = Some(session);
                    c.exit_type = mht;
                    c.exit_reason = if mht == msgtype::MSG_DETACHKILL {
                        client_exitreason::CLIENT_EXIT_DETACHED_HUP
                    } else {
                        client_exitreason::CLIENT_EXIT_DETACHED
                    };
                });
                proc_send(client_peer(), msgtype::MSG_EXITING, -1, null_mut(), 0);
            }
            msgtype::MSG_EXEC => {
                if datalen == 0 || *data.add(datalen - 1) != b'\0' || strlen(data) + 1 == datalen {
                    fatalx("bad MSG_EXEC string");
                }
                let bytes = std::slice::from_raw_parts(data, datalen);
                let cmd = until_nul(bytes);
                let shell = until_nul(&bytes[cmd.len() + 1..]);
                let (cmd, shell) = (cmd.to_vec(), shell.to_vec());
                with_client(|c| {
                    c.exec_cmd = Some(cmd);
                    c.exec_shell = Some(shell);
                    c.exit_type = mht;
                });
                proc_send(client_peer(), msgtype::MSG_EXITING, -1, null_mut(), 0);
            }
            msgtype::MSG_EXIT => {
                client_dispatch_exit_message(data, datalen);
                with_client(|c| {
                    if c.exit_reason == client_exitreason::CLIENT_EXIT_NONE {
                        c.exit_reason = client_exitreason::CLIENT_EXIT_EXITED;
                    }
                });
                proc_send(client_peer(), msgtype::MSG_EXITING, -1, null_mut(), 0);
            }
            msgtype::MSG_EXITED => {
                if datalen != 0 {
                    fatalx("bad MSG_EXITED size");
                }

                proc_exit(client_proc());
            }
            msgtype::MSG_SHUTDOWN => {
                if datalen != 0 {
                    fatalx("bad MSG_SHUTDOWN size");
                }

                proc_send(client_peer(), msgtype::MSG_EXITING, -1, null_mut(), 0);
                with_client(|c| {
                    c.exit_reason = client_exitreason::CLIENT_EXIT_SERVER_EXITED;
                    c.exit_val = 1;
                });
            }
            msgtype::MSG_SUSPEND => {
                if datalen != 0 {
                    fatalx("bad MSG_SUSPEND size");
                }

                if sigaction(SIGTSTP, SignalAction::Default).is_err() {
                    fatal("sigaction failed");
                }
                with_client(|c| c.suspended = true);
                kill(std::process::id() as i32, SIGTSTP);
            }
            msgtype::MSG_LOCK => {
                if datalen == 0 || *data.add(datalen - 1) != b'\0' {
                    fatalx("bad MSG_LOCK string");
                }

                system(data.cast());
                proc_send(client_peer(), msgtype::MSG_UNLOCK, -1, null_mut(), 0);
            }
            _ => log_debug!("unknown message type {}", (*imsg).hdr.type_),
        }
    }
}
