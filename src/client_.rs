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
//! The client process: it connects to the server (and starts it when it has to), tells the server
//! who it is, sends the command, and handles the messages of the server until the server is done.
//! The state of the process is in one struct (`ClientProcess`). What is still unsafe is marked
//! with `expect(unsafe_code)`: the raw arguments and the C globals of the start (`client_main`),
//! the start of the server from the client process (`client_connect`), the process and the files
//! of `proc.rs` and `file.rs` that take pointers, the change of the environment before the exec,
//! and the dispatcher of the peer, which gets a pointer to the message.
#![deny(unsafe_code)]
#![deny(clippy::undocumented_unsafe_blocks)]

use std::cell::RefCell;
use std::ffi::OsStr;
use std::io::{IsTerminal, Write};
use std::os::fd::{AsFd, AsRawFd, FromRawFd, OwnedFd};
use std::os::unix::ffi::OsStrExt;

use crate::compat::{
    WAIT_ANY, closefrom,
    imsg::{IMSG_HEADER_SIZE, Imsg, MAX_IMSGSIZE, imsg},
};
use crate::libc::{
    CREAD, CS8, EAGAIN, ECHILD, ECONNREFUSED, EINTR, ENOENT, HUPCL, ICRNL, IXANY, LOCK_EX, LOCK_NB,
    O_CREAT, O_WRONLY, ONLCR, OPOST, SIGCHLD, SIGCONT, SIGHUP, SIGTERM, SIGTSTP, SIGWINCH,
    STDERR_FILENO, STDIN_FILENO, TCSAFLUSH, TCSANOW, VMIN, VTIME, WNOHANG, close, strlen,
};
use crate::options_::options_free;
use crate::server_state::PeerId;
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
    /// The process of the client: `proc_start` makes it and never frees it.
    proc_: Option<&'static tmuxproc>,
    /// The peer of the server, in the table of peers.
    peer: Option<PeerId>,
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
            proc_: None,
            peer: None,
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

/// The process of the client. `client_main` makes it before any code that asks for it runs (C reads
/// a null pointer before that and crashes).
fn client_proc() -> &'static tmuxproc {
    with_client(|c| c.proc_).unwrap_or_else(|| fatalx("the client has no process"))
}

/// The peer of the server as a pointer, for the functions of `file.rs` that take it (adapter);
/// null when there is none.
fn client_peer() -> *mut tmuxpeer {
    with_client(|c| c.peer).map_or(null_mut(), peer_ptr)
}

/// Queue a message for the peer, with a pointer and a length and an fd number (-1 for none): 0, or
/// -1 when it is not queued (adapter for the functions of `file.rs`, which hold the peer of the
/// client process by pointer: they get it from `client_peer`).
///
/// # Safety
/// `peer` is a peer of the table, `buf` is valid for `len` bytes, and `fd` is -1 or an open
/// descriptor that the caller gives up to the queue.
#[expect(unsafe_code)]
pub unsafe fn proc_send(
    peer: *mut tmuxpeer,
    type_: msgtype,
    fd: i32,
    buf: *const c_void,
    len: usize,
) -> i32 {
    // SAFETY: as the caller says.
    unsafe {
        // A bad peer leaves the fd open, as C does.
        if (*peer).flags & PEER_BAD != 0 {
            return -1;
        }
        let data = if len == 0 {
            &[]
        } else {
            std::slice::from_raw_parts(buf.cast::<u8>(), len)
        };
        let fd = (fd != -1).then(|| OwnedFd::from_raw_fd(fd));
        match proc_send_id((*peer).id, type_, fd, data) {
            Ok(()) => 0,
            Err(_) => -1,
        }
    }
}

/// Queue a message for the server. An error is an `Errno`: the peer is bad, or it is gone.
fn client_send(type_: msgtype, data: &[u8]) -> Result<(), Errno> {
    client_send_with(type_, None, data)
}

/// Queue a message with no data and one descriptor for the server: the queue closes the
/// descriptor after it was sent.
fn client_send_fd(type_: msgtype, fd: OwnedFd) -> Result<(), Errno> {
    client_send_with(type_, Some(fd), &[])
}

fn client_send_with(type_: msgtype, fd: Option<OwnedFd>, data: &[u8]) -> Result<(), Errno> {
    match with_client(|c| c.peer) {
        Some(peer) => proc_send_id(peer, type_, fd, data),
        None => Err(Errno(ENOENT)),
    }
}

/// End the loop of the client process, after the queues of its peers are written.
fn client_proc_exit() {
    proc_exit(client_proc());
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
#[expect(unsafe_code)]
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

/// End the client when no file of a command is left to write.
#[expect(unsafe_code)]
fn client_exit() {
    // SAFETY: the map is the one of the client process, and nothing else uses it while the
    // function runs.
    if unsafe { file_write_left(client_files_ptr()) } == 0 {
        client_proc_exit();
    }
}

/// Run the client: connect to the server (and start it if needed), send who the client is and
/// its command, and handle the messages until the server is done. The result is the exit status.
///
/// # Safety
/// The process has one thread, and the globals of `tmux_main` are set. `argv` has `argc` strings
/// that end with a NUL byte, and `base` is the event base of the process.
#[expect(unsafe_code)]
pub unsafe extern "C-unwind" fn client_main(
    base: *mut event_base,
    argc: i32,
    argv: *mut *mut u8,
    mut flags: client_flag,
    feat: i32,
) -> i32 {
    // SAFETY: as the caller says. The function works with the C globals of the startup, the
    // raw argument vector, and the lists of the terminal code, which are not safe types.
    unsafe {
        let data: *mut msg_command;
        let fd;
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
        with_client(|c| c.proc_ = Some(proc_));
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
        let peer_id = proc_add_peer(fd, PeerDispatch::Client);
        with_client(|c| c.peer = Some(peer_id));

        let cwd = find_cwd().map(|e| {
            CString::new(std::os::unix::ffi::OsStringExt::into_vec(
                e.into_os_string(),
            ))
            .unwrap()
        });
        let cwd = cwd.as_deref().or_else(|| find_home()).unwrap_or(c"/");

        let ttynam = ttyname(STDIN_FILENO);
        let ttynam = if ttynam.is_null() {
            c""
        } else {
            CStr::from_ptr(ttynam.cast())
        };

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

        if std::io::stdin().is_terminal()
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

        let cap_list: Vec<&CStr> = (0..ncaps as usize)
            .map(|i| CStr::from_ptr((*caps.add(i)).cast()))
            .collect();
        client_send_identify(ttynam, &termname, &cap_list, cwd, feat);
        drop(cap_list);
        tty_term_free_list(caps, ncaps);
        if let Some(peer) = with_client(|c| c.peer) {
            proc_flush_peer(peer);
        }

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

            if client_send(msg, std::slice::from_raw_parts(data.cast(), size)).is_err() {
                c_eprintln!("failed to send command");
                free_(data);
                return 1;
            }
            free_(data);
        } else if msg == msgtype::MSG_SHELL {
            let _ = client_send(msg, &[]);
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

            let ppid = std::os::unix::process::parent_id() as pid_t;
            if exit_type == msgtype::MSG_DETACHKILL && ppid > 1 {
                let _ = sys::kill(ppid, SIGHUP);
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
        client_streams_blocking();

        // The wait for the exit of a control client can run the dispatcher of the peer.
        with_client(|c| c.exit_val)
    }
}

/// Tell the server who the client is: its flags, terminal, directory, terminal capabilities,
/// input and output, process and environment. The results of the sends are ignored, as in C.
fn client_send_identify(ttynam: &CStr, termname: &CStr, caps: &[&CStr], cwd: &CStr, feat: i32) {
    let flags = client_flags().bits().to_ne_bytes();
    let _ = client_send(msgtype::MSG_IDENTIFY_LONGFLAGS, &flags);
    let _ = client_send(msgtype::MSG_IDENTIFY_LONGFLAGS, &flags);

    let _ = client_send(msgtype::MSG_IDENTIFY_TERM, termname.to_bytes_with_nul());
    let _ = client_send(msgtype::MSG_IDENTIFY_FEATURES, &feat.to_ne_bytes());

    let _ = client_send(msgtype::MSG_IDENTIFY_TTYNAME, ttynam.to_bytes_with_nul());
    let _ = client_send(msgtype::MSG_IDENTIFY_CWD, cwd.to_bytes_with_nul());

    for cap in caps {
        let _ = client_send(msgtype::MSG_IDENTIFY_TERMINFO, cap.to_bytes_with_nul());
    }

    let Ok(fd) = std::io::stdin().as_fd().try_clone_to_owned() else {
        fatal("dup failed");
    };
    let _ = client_send_fd(msgtype::MSG_IDENTIFY_STDIN, fd);

    let Ok(fd) = std::io::stdout().as_fd().try_clone_to_owned() else {
        fatal("dup failed");
    };
    let _ = client_send_fd(msgtype::MSG_IDENTIFY_STDOUT, fd);

    let _ = client_send(
        msgtype::MSG_IDENTIFY_CLIENTPID,
        &(std::process::id() as i32).to_ne_bytes(),
    );

    // A variable that does not fit in a message is not sent. A string of the environment that has
    // no "=" is not sent: the server does not use it.
    for (name, value) in std::env::vars_os() {
        let var = [name.as_bytes(), b"=", value.as_bytes(), b"\0"].concat();
        if var.len() > MAX_IMSGSIZE - IMSG_HEADER_SIZE {
            continue;
        }
        let _ = client_send(msgtype::MSG_IDENTIFY_ENVIRON, &var);
    }

    let _ = client_send(msgtype::MSG_IDENTIFY_DONE, &[]);
}

/// Run `shell -c shellcmd` in place of the client process. `shell` and `shellcmd` are the bytes of
/// C strings: they end at the first NUL byte. With no `shellcmd` the argument list ends after `-c`.
#[expect(unsafe_code)]
fn client_exec(shell: &[u8], shellcmd: Option<&[u8]>) {
    let shell = CString::new(until_nul(shell)).unwrap_or_default();
    let shellcmd = shellcmd.map(|s| CString::new(until_nul(s)).unwrap_or_default());
    log_debug!(
        "shell {}, command {}",
        _b(shell.to_bytes()),
        _b(shellcmd
            .as_deref()
            .map_or(b"(null)".as_slice(), CStr::to_bytes))
    );
    let argv0 = shell_argv0_bytes(
        shell.to_bytes(),
        client_flags().intersects(client_flag::LOGIN),
    );
    let argv0 = CString::new(argv0).unwrap_or_default();

    // SAFETY: the process has one thread, so nothing reads the environment while it changes.
    unsafe { std::env::set_var("SHELL", OsStr::from_bytes(shell.to_bytes())) };

    proc_clear_signals(client_proc(), 1);

    client_streams_blocking();
    // SAFETY: closes the descriptors above the standard ones; the process owns them and the exec
    // follows.
    unsafe { closefrom(STDERR_FILENO + 1) };

    let mut args = vec![argv0.as_c_str(), c"-c"];
    args.extend(shellcmd.as_deref());
    // The call returns only when the shell cannot be run.
    let _ = sys::execv(&shell, &args);
    fatal("execl failed");
}

/// Make the standard streams block again: the server can have made them not block, for the
/// files of a command. C ignores the errors.
fn client_streams_blocking() {
    let _ = sys::setblocking(std::io::stdin().as_fd(), true);
    let _ = sys::setblocking(std::io::stdout().as_fd(), true);
    let _ = sys::setblocking(std::io::stderr().as_fd(), true);
}

fn client_signal(sig: i32) {
    log_debug!("{}: {}", "client_signal", _b(&sys::strsignal(sig)));
    if sig == SIGCHLD {
        loop {
            match sys::waitpid(WAIT_ANY, WNOHANG) {
                Ok(None) | Err(Errno(ECHILD)) => break,
                Ok(Some(_)) => {}
                Err(e) => log_debug!("waitpid failed: {}", e),
            }
        }
    } else if !with_client(|c| c.attached) {
        if sig == SIGTERM || sig == SIGHUP {
            client_proc_exit();
        }
    } else {
        match sig {
            SIGHUP => {
                with_client(|c| {
                    c.exit_reason = client_exitreason::CLIENT_EXIT_LOST_TTY;
                    c.exit_val = 1;
                });
                let _ = client_send(msgtype::MSG_EXITING, &[]);
            }
            SIGTERM => {
                with_client(|c| {
                    if !c.suspended {
                        c.exit_reason = client_exitreason::CLIENT_EXIT_TERMINATED;
                    }
                    c.exit_val = 1;
                });
                let _ = client_send(msgtype::MSG_EXITING, &[]);
            }
            SIGWINCH => {
                let _ = client_send(msgtype::MSG_RESIZE, &[]);
            }
            SIGCONT => {
                if sigaction(SIGTSTP, SignalAction::Ignore).is_err() {
                    fatal("sigaction failed");
                }
                let _ = client_send(msgtype::MSG_WAKEUP, &[]);
                with_client(|c| c.suspended = false);
            }
            _ => (),
        }
    }
}

fn client_file_check_cb(
    _c: *mut client,
    _path: *mut u8,
    _error: i32,
    _closed: i32,
    _buffer: *mut evbuffer,
    _data: *mut c_void,
) {
    if with_client(|c| c.exit_flag) {
        client_exit();
    }
}

/// A message of the server, copied out of the message of the peer.
struct ServerMessage {
    /// The type as the server sent it: a number that `msgtype` may not have.
    type_: u32,
    /// The field of the header that has the protocol version in its low byte.
    peerid: u32,
    data: Vec<u8>,
}

impl ServerMessage {
    /// Copy a message of the peer.
    fn from_imsg(msg: &Imsg) -> ServerMessage {
        ServerMessage {
            type_: msg.hdr.type_,
            peerid: msg.hdr.peerid,
            data: msg.data.clone(),
        }
    }
}

/// The server is gone (the peer is lost or has an error): the client ends. It is a failure unless
/// the server said it would exit.
fn client_lost() {
    with_client(|c| {
        if !c.exit_flag {
            c.exit_reason = client_exitreason::CLIENT_EXIT_LOST_SERVER;
            c.exit_val = 1;
        }
    });
    client_proc_exit();
}

/// The dispatcher of the peer of the server: `msg` is none when the peer is lost or has an error.
#[expect(unsafe_code)]
pub(crate) fn client_dispatch(msg: Option<&mut Imsg>) {
    let Some(msg) = msg else {
        client_lost();
        return;
    };

    let copy = ServerMessage::from_imsg(msg);
    // The view takes the fd of the message, also when the client shows a session, as before.
    let mut view = imsg_view(msg);
    if with_client(|c| c.attached) {
        client_dispatch_attached(&copy);
    } else {
        // SAFETY: `view` is the view of `msg`, which lives for the call, and its data is not
        // changed meanwhile.
        unsafe { client_dispatch_wait(&copy, &raw mut view) };
    }
}

/// Take the flags of a `MSG_FLAGS` message: 8 bytes, copied as they are (also the bits that
/// retmux has no name for). A message of another size is a fatal error.
fn client_set_flags(data: &[u8]) {
    let Some(bytes) = data.first_chunk::<{ size_of::<u64>() }>() else {
        fatalx("bad MSG_FLAGS string");
    };
    if data.len() != size_of::<u64>() {
        fatalx("bad MSG_FLAGS string");
    }
    let flags = client_flag::from_bits_retain(u64::from_ne_bytes(*bytes));
    with_client(|c| c.flags = flags);
    log_debug!("new flags are {:#x}", flags.bits() as c_ulonglong);
}

/// Take the exit value and the text of a `MSG_EXIT` or `MSG_SHUTDOWN` message. The data is
/// empty, or has the value (an int) and then a text that ends with a NUL byte.
fn client_dispatch_exit_message(data: &[u8]) {
    const SIZE_OF_RETVAL: usize = size_of::<i32>();

    if data.len() < SIZE_OF_RETVAL && !data.is_empty() {
        fatalx("bad MSG_EXIT size");
    }

    if let Some(retval) = data.first_chunk::<SIZE_OF_RETVAL>() {
        with_client(|c| c.exit_val = i32::from_ne_bytes(*retval));
    }

    if data.len() > SIZE_OF_RETVAL {
        // The last byte of the data is the end of the text, whatever it is.
        let text = &data[SIZE_OF_RETVAL..data.len() - 1];
        let text = until_nul(text).to_vec();
        with_client(|c| {
            c.exit_message = Some(text);
            c.exit_reason = client_exitreason::CLIENT_EXIT_MESSAGE_PROVIDED;
        });
    }
}

/// The messages of the server that the client handles before it shows a session. `imsg` is the
/// message of the peer that `msg` was copied from: the functions of the files read it.
///
/// # Safety
/// `imsg` is a message of the peer that lives for the call.
#[expect(unsafe_code)]
unsafe fn client_dispatch_wait(msg: &ServerMessage, imsg: *mut imsg) {
    // static mut PLEDGE_APPLIED: i32 = 0;

    /*
    // TODO no pledge
    if pledge_applied == 0 {
        if pledge("stdio rpath wpath cpath unix proc exec tty", null_mut()) != 0 {
            fatal( c!("pledge failed"));
        }
        pledge_applied = 1;
    }
    */

    let data = msg.data.as_slice();
    let Ok(msg_hdr_type) = msgtype::try_from(msg.type_) else {
        log_debug!("unknown message type {}", msg.type_);
        return;
    };
    match msg_hdr_type {
        msgtype::MSG_EXIT | msgtype::MSG_SHUTDOWN => {
            client_dispatch_exit_message(data);
            with_client(|c| c.exit_flag = true);
            client_exit();
        }
        msgtype::MSG_READY => {
            if !data.is_empty() {
                fatalx("bad MSG_READY size");
            }

            with_client(|c| c.attached = true);
            let _ = client_send(msgtype::MSG_RESIZE, &[]);
        }
        msgtype::MSG_VERSION => {
            if !data.is_empty() {
                fatalx("bad MSG_VERSION size");
            }

            c_eprintln!(
                "protocol version mismatch (client {}, server {})",
                PROTOCOL_VERSION,
                msg.peerid & 0xff,
            );
            with_client(|c| c.exit_val = 1);
            client_proc_exit();
        }
        msgtype::MSG_FLAGS => client_set_flags(data),
        msgtype::MSG_SHELL => {
            if data.last() != Some(&0) {
                fatalx("bad MSG_SHELL string");
            }

            // SAFETY: SHELL_COMMAND is set before the client starts, and nothing changes it.
            let shellcmd = unsafe { cstr_bytes(SHELL_COMMAND) };
            client_exec(data, shellcmd);
        }
        msgtype::MSG_DETACH | msgtype::MSG_DETACHKILL => {
            let _ = client_send(msgtype::MSG_EXITING, &[]);
        }
        msgtype::MSG_EXITED => client_proc_exit(),
        // SAFETY: the map is the one of the client process, the peer is the one of the server, and
        // `imsg` is the message of the caller. The same holds for the file calls below.
        msgtype::MSG_READ_OPEN => unsafe {
            file_read_open(
                client_files_ptr(),
                client_peer(),
                imsg,
                1,
                !client_flags().intersects(client_flag::CONTROL) as i32,
                Some(client_file_check_cb),
                null_mut(),
            );
        },
        // SAFETY: as for MSG_READ_OPEN.
        msgtype::MSG_READ_CANCEL => unsafe { file_read_cancel(client_files_ptr(), imsg) },
        // SAFETY: as for MSG_READ_OPEN.
        msgtype::MSG_WRITE_OPEN => unsafe {
            file_write_open(
                client_files_ptr(),
                client_peer(),
                imsg,
                1,
                !client_flags().intersects(client_flag::CONTROL) as i32,
                Some(client_file_check_cb),
                null_mut(),
            );
        },
        // SAFETY: as for MSG_READ_OPEN.
        msgtype::MSG_WRITE => unsafe { file_write_data(client_files_ptr(), imsg) },
        // SAFETY: as for MSG_READ_OPEN.
        msgtype::MSG_WRITE_CLOSE => unsafe { file_write_close(client_files_ptr(), imsg) },
        msgtype::MSG_OLDSTDERR | msgtype::MSG_OLDSTDIN | msgtype::MSG_OLDSTDOUT => {
            c_eprintln!("server version is too old for client");
            client_proc_exit();
        }
        _ => log_debug!("unknown message type {}", msg.type_),
    }
}

/// The messages of the server that the client handles while it shows a session.
fn client_dispatch_attached(msg: &ServerMessage) {
    let data = msg.data.as_slice();
    let Ok(mht) = msgtype::try_from(msg.type_) else {
        log_debug!("unknown message type {}", msg.type_);
        return;
    };
    match mht {
        msgtype::MSG_FLAGS => client_set_flags(data),
        msgtype::MSG_DETACH | msgtype::MSG_DETACHKILL => {
            if data.last() != Some(&0) {
                fatalx("bad MSG_DETACH string");
            }

            let session = until_nul(data).to_vec();
            with_client(|c| {
                c.exit_session = Some(session);
                c.exit_type = mht;
                c.exit_reason = if mht == msgtype::MSG_DETACHKILL {
                    client_exitreason::CLIENT_EXIT_DETACHED_HUP
                } else {
                    client_exitreason::CLIENT_EXIT_DETACHED
                };
            });
            let _ = client_send(msgtype::MSG_EXITING, &[]);
        }
        msgtype::MSG_EXEC => {
            // The command, then the shell: two strings that end with a NUL byte.
            let cmd = until_nul(data);
            if data.last() != Some(&0) || cmd.len() + 1 == data.len() {
                fatalx("bad MSG_EXEC string");
            }
            let shell = until_nul(&data[cmd.len() + 1..]);
            let (cmd, shell) = (cmd.to_vec(), shell.to_vec());
            with_client(|c| {
                c.exec_cmd = Some(cmd);
                c.exec_shell = Some(shell);
                c.exit_type = mht;
            });
            let _ = client_send(msgtype::MSG_EXITING, &[]);
        }
        msgtype::MSG_EXIT => {
            client_dispatch_exit_message(data);
            with_client(|c| {
                if c.exit_reason == client_exitreason::CLIENT_EXIT_NONE {
                    c.exit_reason = client_exitreason::CLIENT_EXIT_EXITED;
                }
            });
            let _ = client_send(msgtype::MSG_EXITING, &[]);
        }
        msgtype::MSG_EXITED => {
            if !data.is_empty() {
                fatalx("bad MSG_EXITED size");
            }

            client_proc_exit();
        }
        msgtype::MSG_SHUTDOWN => {
            if !data.is_empty() {
                fatalx("bad MSG_SHUTDOWN size");
            }

            let _ = client_send(msgtype::MSG_EXITING, &[]);
            with_client(|c| {
                c.exit_reason = client_exitreason::CLIENT_EXIT_SERVER_EXITED;
                c.exit_val = 1;
            });
        }
        msgtype::MSG_SUSPEND => {
            if !data.is_empty() {
                fatalx("bad MSG_SUSPEND size");
            }

            if sigaction(SIGTSTP, SignalAction::Default).is_err() {
                fatal("sigaction failed");
            }
            with_client(|c| c.suspended = true);
            let _ = sys::kill(std::process::id() as i32, SIGTSTP);
        }
        msgtype::MSG_LOCK => {
            // The data is a command that ends with a NUL byte.
            let Ok(command) = CStr::from_bytes_until_nul(data) else {
                fatalx("bad MSG_LOCK string");
            };
            // C ignores the status of the command.
            let _ = sys::system(command);
            let _ = client_send(msgtype::MSG_UNLOCK, &[]);
        }
        _ => log_debug!("unknown message type {}", msg.type_),
    }
}

#[cfg(test)]
#[expect(unsafe_code)]
mod tests {
    use super::*;

    /// A message of the server with the type and the data. Each test runs in its own thread, so
    /// each has its own client state.
    fn message(type_: msgtype, data: &[u8]) -> ServerMessage {
        ServerMessage {
            type_: type_ as u32,
            peerid: 8,
            data: data.to_vec(),
        }
    }

    #[test]
    fn a_message_is_copied_from_the_message_of_the_peer() {
        let mut peer_msg = Imsg {
            hdr: crate::compat::imsg::ImsgHdr {
                type_: msgtype::MSG_DETACH as u32,
                len: (IMSG_HEADER_SIZE + 4) as u32,
                peerid: 0x1208,
                pid: 0,
            },
            fd: None,
            data: b"abc\0".to_vec(),
        };
        let msg = ServerMessage::from_imsg(&peer_msg);
        assert_eq!(msg.type_, msgtype::MSG_DETACH as u32);
        assert_eq!(msg.peerid, 0x1208);
        assert_eq!(msg.data, b"abc\0");

        // A message with no data has a length of the header.
        peer_msg.hdr.len = IMSG_HEADER_SIZE as u32;
        peer_msg.data = Vec::new();
        let msg = ServerMessage::from_imsg(&peer_msg);
        assert!(msg.data.is_empty());
    }

    #[test]
    fn detach_keeps_the_bytes_of_the_session_name() {
        client_dispatch_attached(&message(msgtype::MSG_DETACH, b"s\xe9\0"));
        assert_eq!(client_exit_message(), b"detached (from session s\xe9)");
        with_client(|c| {
            assert_eq!(c.exit_type, msgtype::MSG_DETACH);
            assert!(c.exit_reason == client_exitreason::CLIENT_EXIT_DETACHED);
        });

        client_dispatch_attached(&message(msgtype::MSG_DETACHKILL, b"t\0junk\0"));
        assert_eq!(
            client_exit_message(),
            b"detached and SIGHUP (from session t)"
        );
        with_client(|c| assert_eq!(c.exit_type, msgtype::MSG_DETACHKILL));
    }

    #[test]
    fn exec_splits_the_command_and_the_shell() {
        client_dispatch_attached(&message(msgtype::MSG_EXEC, b"echo \xe9\0/bin/sh\0"));
        with_client(|c| {
            assert_eq!(c.exec_cmd.as_deref(), Some(&b"echo \xe9"[..]));
            assert_eq!(c.exec_shell.as_deref(), Some(&b"/bin/sh"[..]));
            assert_eq!(c.exit_type, msgtype::MSG_EXEC);
        });
    }

    #[test]
    fn exit_takes_the_value_and_the_text_of_the_message() {
        let mut data = 7i32.to_ne_bytes().to_vec();
        data.extend_from_slice(b"bye\xe9\0");
        client_dispatch_attached(&message(msgtype::MSG_EXIT, &data));
        assert_eq!(client_exit_message(), b"bye\xe9");
        with_client(|c| assert_eq!(c.exit_val, 7));

        // The last byte ends the text, whatever it is; a NUL byte in it ends it sooner.
        client_dispatch_exit_message(&[1, 0, 0, 0, b'a', b'b', b'c']);
        assert_eq!(client_exit_message(), b"ab");
        client_dispatch_exit_message(&[2, 0, 0, 0, b'a', 0, b'b', 0]);
        assert_eq!(client_exit_message(), b"a");
        with_client(|c| assert_eq!(c.exit_val, 2));
    }

    #[test]
    fn exit_with_a_value_only_or_no_data_keeps_the_reason_exited() {
        client_dispatch_attached(&message(msgtype::MSG_EXIT, &9i32.to_ne_bytes()));
        assert_eq!(client_exit_message(), b"exited");
        with_client(|c| assert_eq!(c.exit_val, 9));

        client_dispatch_attached(&message(msgtype::MSG_EXIT, &[]));
        assert_eq!(client_exit_message(), b"exited");
        with_client(|c| assert_eq!(c.exit_val, 9));
    }

    #[test]
    fn shutdown_gives_the_reason_and_a_failure() {
        client_dispatch_attached(&message(msgtype::MSG_SHUTDOWN, &[]));
        assert_eq!(client_exit_message(), b"server exited");
        with_client(|c| assert_eq!(c.exit_val, 1));
    }

    #[test]
    fn flags_keep_all_the_bits_of_the_message() {
        let bits: u64 = 0x8000_0000_0000_0003;
        client_dispatch_attached(&message(msgtype::MSG_FLAGS, &bits.to_ne_bytes()));
        assert_eq!(client_flags().bits(), bits);
    }

    #[test]
    fn ready_makes_the_client_attached_and_an_unknown_type_does_nothing() {
        let wait = |msg: &ServerMessage| {
            // SAFETY: only the messages that read no file message are used, so the pointer is not
            // read.
            unsafe { client_dispatch_wait(msg, null_mut()) }
        };
        wait(&ServerMessage {
            type_: 399,
            peerid: 8,
            data: vec![1],
        });
        assert!(!with_client(|c| c.attached));
        wait(&message(msgtype::MSG_READY, &[]));
        assert!(with_client(|c| c.attached));
        client_dispatch_attached(&ServerMessage {
            type_: 399,
            peerid: 8,
            data: vec![1],
        });
        assert!(with_client(|c| c.attached));
    }
}
