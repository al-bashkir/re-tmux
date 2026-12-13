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
//! The start of the program: the globals of the process (options, environment, socket path, pty
//! master, shell command), the checks of a shell, and `tmux_main`. What is still unsafe is marked
//! with `expect(unsafe_code)`: the calls of libc that have no safe form here (`getpwuid`, `access`,
//! `strrchr`, `clock_gettime`, `setlocale`, `nl_langinfo`, `tzset`), the readers of raw pointers of
//! old code (the global environment, C strings), and `tmux_main`, which sets the globals once and
//! passes C strings and raw pointers to `client_main`.
#![deny(unsafe_code)]

use std::borrow::Cow;
use std::cell::Cell;
use std::ffi::OsStr;
use std::os::unix::ffi::{OsStrExt as _, OsStringExt as _};
use std::os::unix::fs::{DirBuilderExt as _, MetadataExt as _};
use std::path::PathBuf;
use std::sync::OnceLock;

use crate::compat::getopt::{GetOpt, Opt};
use crate::libc::{
    CLOCK_MONOTONIC, CLOCK_REALTIME, CODESET, EEXIST, LC_CTYPE, LC_TIME, X_OK, access,
    clock_gettime, getpwuid, getuid, nl_langinfo, setlocale, strerror_text, timespec,
};
use crate::options_::{OptionsOwner, options, options_default, options_write};
use crate::*;

thread_local! {
    /// The global environment (null before `tmux_main` makes it).
    static GLOBAL_ENVIRON: Cell<*mut Environ> = const { Cell::new(null_mut()) };
    /// The path of the socket (null before `tmux_main` sets it): a C string that lives until the
    /// process ends.
    static SOCKET_PATH: Cell<*const u8> = const { Cell::new(null()) };
    /// The command of the `-c` flag (null if it is not given): a C string that lives until the
    /// process ends.
    static SHELL_COMMAND: Cell<*mut u8> = const { Cell::new(null_mut()) };
    /// When the server started (zero in a client).
    static START_TIME: Cell<timeval> = const { Cell::new(timeval { tv_sec: 0, tv_usec: 0 }) };
}

/// The global set of options of a kind (null before `tmux_main` makes it). The server state owns
/// the set (adapter for the old code that reads options through a raw pointer).
fn global_set_ptr(kind: GlobalSet) -> *mut options {
    with_state(|st| st.global_sets.table(kind).find(kind)).map_or(null_mut(), NonNull::as_ptr)
}

/// The global server options (null before `tmux_main` makes them).
pub fn global_options() -> *mut options {
    global_set_ptr(GlobalSet::Server)
}

/// Make the server state own the global server options.
pub fn set_global_options(oo: Box<options>) {
    with_state(|st| {
        st.global_sets
            .table(GlobalSet::Server)
            .insert(GlobalSet::Server, oo, 0)
    });
}

/// The global session options (null before `tmux_main` makes them).
pub fn global_s_options() -> *mut options {
    global_set_ptr(GlobalSet::Session)
}

/// Make the server state own the global session options.
pub fn set_global_s_options(oo: Box<options>) {
    with_state(|st| {
        st.global_sets
            .table(GlobalSet::Session)
            .insert(GlobalSet::Session, oo, 0)
    });
}

/// The global window options (null before `tmux_main` makes them).
pub fn global_w_options() -> *mut options {
    global_set_ptr(GlobalSet::Window)
}

/// Make the server state own the global window options.
pub fn set_global_w_options(oo: Box<options>) {
    with_state(|st| {
        st.global_sets
            .table(GlobalSet::Window)
            .insert(GlobalSet::Window, oo, 0)
    });
}

/// Free the global sets of options (`client_main` does it after the options are not needed any
/// more): each set goes where this function drops it, and its entries go in the order of their
/// names.
pub fn free_global_options() {
    for kind in [GlobalSet::Server, GlobalSet::Session, GlobalSet::Window] {
        drop(with_state(|st| st.global_sets.table(kind).remove(kind)));
    }
}

/// The global environment (null before `tmux_main` makes it).
pub fn global_environ() -> *mut Environ {
    GLOBAL_ENVIRON.get()
}

pub fn set_global_environ(env: *mut Environ) {
    GLOBAL_ENVIRON.set(env);
}

/// The path of the socket, a C string (null before `tmux_main` sets it).
pub fn socket_path_ptr() -> *const u8 {
    SOCKET_PATH.get()
}

/// The path of the socket of the server, or none if it is not set.
#[expect(unsafe_code)]
pub fn socket_path_bytes() -> Option<Vec<u8>> {
    // SAFETY: the socket path is set once at start, before the server runs any format, and then it
    // is a C string that is never freed.
    unsafe { cstr_bytes(socket_path_ptr()) }.map(<[u8]>::to_vec)
}

pub fn set_socket_path(path: *const u8) {
    SOCKET_PATH.set(path);
}

/// The command of the `-c` flag, a C string (null if it is not given).
pub fn shell_command_ptr() -> *mut u8 {
    SHELL_COMMAND.get()
}

pub fn set_shell_command(command: *mut u8) {
    SHELL_COMMAND.set(command);
}

/// When the server started (zero in a client).
pub fn start_time() -> timeval {
    START_TIME.get()
}

pub fn set_start_time(tv: timeval) {
    START_TIME.set(tv);
}

/// Write the usage text, with the short name of `argv[0]` as the name of the program, to the
/// standard error (to the standard output with status 0) and exit.
pub fn usage(status: i32) -> ! {
    let text = [
        b"usage: ".as_slice(),
        &getprogname_argv0(),
        b" [-2CDhlNuVv] [-c shell-command] [-f file] [-L socket-name]\n",
        b"            [-S socket-path] [-T features] [command [flags]]\n",
    ]
    .concat();
    // A write error is not reported, as in C (fprintf, then exit).
    if status != 0 {
        _ = std::io::Write::write_all(&mut std::io::stderr(), &text);
    } else {
        let mut stdout = std::io::stdout();
        _ = std::io::Write::write_all(&mut stdout, &text);
        _ = std::io::Write::flush(&mut stdout);
    }
    std::process::exit(status)
}

/// The default shell: `SHELL` or the one of the password entry, if it is one that `checkshell`
/// takes, else `_PATH_BSHELL`.
///
/// # Safety
/// The caller reads no password entry (`getpw*`) until this returns.
#[expect(unsafe_code)]
unsafe fn getshell() -> Cow<'static, CStr> {
    // SAFETY: `getpwuid` gives null or a valid entry, whose `pw_shell` is null or a C string. The
    // string is copied before the next call of `getpw*`. `_PATH_BSHELL` is a C string constant.
    unsafe {
        // The bytes of SHELL are kept, also when they are not valid UTF-8.
        if let Some(shell) = std::env::var_os("SHELL")
            && let Ok(shell) = CString::new(shell.into_encoded_bytes())
            && checkshell_bytes(shell.to_bytes())
        {
            return Cow::Owned(shell);
        }

        if let Some(pw) = NonNull::new(getpwuid(getuid()))
            && !(*pw.as_ptr()).pw_shell.is_null()
            && checkshell_bytes(CStr::from_ptr((*pw.as_ptr()).pw_shell).to_bytes())
        {
            return Cow::Owned(CStr::from_ptr((*pw.as_ptr()).pw_shell).to_owned());
        }

        Cow::Borrowed(CStr::from_ptr(_PATH_BSHELL.cast()))
    }
}

/// Is this path a shell that tmux may run? It has to be an absolute path of a file that the user
/// can execute, and not the program itself. The path ends at its first NUL, as a C string does.
#[expect(unsafe_code)]
pub fn checkshell_bytes(shell: &[u8]) -> bool {
    // The bytes end before the first NUL, so there is no NUL inside.
    let Ok(shell) = CString::new(until_nul(shell)) else {
        return false;
    };
    if shell.to_bytes().first() != Some(&b'/') {
        return false;
    }
    if areshell(shell.to_bytes()) {
        return false;
    }
    // SAFETY: `shell` is a C string, and `access` keeps no pointer.
    unsafe { access(shell.as_ptr().cast(), X_OK) == 0 }
}

/// `checkshell_bytes` of a C string, false for null (adapter for the callers that hold a pointer).
///
/// # Safety
/// `shell` is null or a C string.
#[expect(unsafe_code)]
pub unsafe fn checkshell_(shell: *const u8) -> bool {
    if shell.is_null() {
        return false;
    }
    // SAFETY: as the caller says.
    checkshell_bytes(unsafe { CStr::from_ptr(shell.cast()) }.to_bytes())
}

/// The name of the program: `argv[0]` after the last "/" (`getprogname` of glibc). The macOS build
/// has always used the fixed name "tmux".
fn getprogname() -> Vec<u8> {
    if cfg!(target_os = "macos") {
        return b"tmux".to_vec();
    }
    getprogname_argv0()
}

/// `argv[0]` after the last "/", on every system.
fn getprogname_argv0() -> Vec<u8> {
    let argv0 = std::env::args_os().next().unwrap_or_default().into_vec();
    argv0
        .rsplit(|&b| b == b'/')
        .next()
        .unwrap_or_default()
        .to_vec()
}

/// Is the name of this shell the name of the program itself? (A "-" in front of the name of the
/// program, as a login shell has it, is not part of the name.)
fn areshell(shell: &[u8]) -> bool {
    let name = shell.rsplit(|&b| b == b'/').next().unwrap_or_default();
    let progname = getprogname();
    name == progname.strip_prefix(b"-").unwrap_or(&progname)
}

/// Expand the start of a path of a list of paths (the home directory for "~/", the value of a
/// variable of the global environment for "$NAME", which ends at the first "/"). `None` if there
/// is no home directory or no such variable.
#[expect(unsafe_code)]
fn expand_path(path: &[u8], home: Option<&[u8]>) -> Option<Vec<u8>> {
    if path.starts_with(b"~/") {
        return Some([home?, &path[1..]].concat());
    }

    if let Some(rest) = path.strip_prefix(b"$") {
        let end = rest.iter().position(|&b| b == b'/').unwrap_or(rest.len());
        let (name, tail) = rest.split_at(end);
        // SAFETY: GLOBAL_ENVIRON is null or the table that `tmux_main` made, which is never freed.
        // Only the main thread reads it, and nothing changes it while this function runs.
        let env = unsafe { global_environ().as_ref() }?;
        let value = env.find(name)?;
        // A removed variable has no value, which C prints as "(null)".
        return Some([value.value().unwrap_or(b"(null)"), tail].concat());
    }

    Some(path.to_vec())
}

/// The paths of a list that ends each path at ":". Each path is expanded, made absolute with
/// `realpath` (not with `no_realpath`) and kept once, in the order of the list. A path that fails
/// is left out.
fn expand_paths(s: &str, paths: &mut Vec<CString>, no_realpath: bool) {
    let home = find_home().map(CStr::to_bytes);
    let func = "expand_paths";

    paths.clear();

    for next in s.as_bytes().split(|&b| b == b':') {
        let Some(expanded) = expand_path(next, home) else {
            log_debug!("{func}: invalid path: {}", _b(next));
            continue;
        };

        let path = if no_realpath {
            expanded
        } else {
            match std::fs::canonicalize(OsStr::from_bytes(&expanded)) {
                Ok(resolved) => resolved.into_os_string().into_vec(),
                Err(error) => {
                    log_debug!(
                        "{func}: realpath(\"{}\") failed: {}",
                        _b(&expanded),
                        strerror_text(error.raw_os_error().unwrap_or(0)),
                    );
                    continue;
                }
            }
        };
        // The text of a list and a variable of the environment have no NUL byte.
        let Ok(path) = CString::new(path) else {
            continue;
        };

        if paths.contains(&path) {
            log_debug!("{func}: duplicate path: {}", _b(path.to_bytes()));
            continue;
        }

        paths.push(path);
    }
}

/// The text of an error of a system call on the directory of the socket, with its `strerror` text.
fn directory_error(what: &[u8], dir: &[u8], error: &std::io::Error) -> Vec<u8> {
    let reason = strerror_text(error.raw_os_error().unwrap_or(0));
    [what, dir, b" (", reason.as_bytes(), b")"].concat()
}

/// The path of the socket of a label (the label "default" if there is none), in the directory of
/// the user: `TMUX_TMPDIR` (or the next path of the list of directories) and `retmux-UID`, which
/// is made here with the mode 0700. The error is the text for the user: the directory could not be
/// made or read, it is not a directory, or it has another owner or a mode that others can use.
/// The bytes of the paths are kept, also when they are not valid UTF-8.
fn make_label(label: Option<&[u8]>) -> Result<Vec<u8>, Vec<u8>> {
    let label = label.unwrap_or(b"default");
    let uid = crate::sys::getuid();

    let mut paths: Vec<CString> = Vec::new();
    expand_paths(TMUX_SOCK, &mut paths, false);
    // There can be only one socket: the first path.
    let Some(path) = paths.first() else {
        return Err(b"no suitable socket path".to_vec());
    };

    let base = [path.to_bytes(), format!("/retmux-{uid}").as_bytes()].concat();
    let dir = OsStr::from_bytes(&base);
    if let Err(error) = std::fs::DirBuilder::new().mode(0o700).create(dir)
        && error.raw_os_error() != Some(EEXIST)
    {
        return Err(directory_error(
            b"couldn't create directory ",
            &base,
            &error,
        ));
    }
    // The directory itself, not what a link points to.
    let meta = match std::fs::symlink_metadata(dir) {
        Ok(meta) => meta,
        Err(error) => {
            return Err(directory_error(b"couldn't read directory ", &base, &error));
        }
    };
    if !meta.is_dir() {
        return Err([base.as_slice(), b" is not a directory"].concat());
    }
    if meta.uid() != uid || (meta.mode() & TMUX_SOCK_PERM) != 0 {
        return Err([b"directory ".as_slice(), &base, b" has unsafe permissions"].concat());
    }
    Ok([base.as_slice(), b"/", label].concat())
}

/// The name that a shell gets as `argv[0]`: the part of the path after the last "/" (the whole path
/// when nothing is after it), with "-" before it for a login shell. The bytes are kept, also when
/// they are not valid UTF-8. The path ends at its first NUL byte.
pub fn shell_argv0_bytes(shell: &[u8], is_login: bool) -> Vec<u8> {
    let shell = until_nul(shell);
    let name = match shell.iter().rposition(|&b| b == b'/') {
        Some(slash) if slash + 1 < shell.len() => &shell[slash + 1..],
        _ => shell,
    };
    if is_login {
        [b"-".as_slice(), name].concat()
    } else {
        name.to_vec()
    }
}

/// Make reads and writes on `fd` block (`state` is not 0) or not (`state` is 0). An error is
/// ignored, as in C (adapter for the callers that hold a raw descriptor).
///
/// # Safety
///
/// `fd` is an open descriptor, or it is negative.
#[expect(unsafe_code)]
pub unsafe fn setblocking(fd: c_int, state: c_int) {
    // A negative number is no descriptor, and `BorrowedFd` cannot hold it: `fcntl` refuses it.
    if fd < 0 {
        return;
    }
    // SAFETY: the caller gives an open descriptor. The borrow ends in this function.
    let fd = unsafe { std::os::fd::BorrowedFd::borrow_raw(fd) };
    let _ = crate::sys::setblocking(fd, state != 0);
}

/// The time in milliseconds, from the monotonic clock (the real-time clock if that one fails).
///
/// # Safety
/// None: the function has no requirement (it is `unsafe` for the callers that already are). New
/// code calls `monotonic_ms`.
#[expect(unsafe_code)]
pub unsafe fn get_timer() -> u64 {
    monotonic_ms()
}

/// The time in milliseconds, from the monotonic clock (the real-time clock if that one fails).
#[expect(unsafe_code)]
pub fn monotonic_ms() -> u64 {
    // SAFETY: `ts` is valid for a write, and `clock_gettime` keeps no pointer.
    unsafe {
        let mut ts: timespec = zeroed();
        // We want a timestamp in milliseconds suitable for time measurement,
        // so prefer the monotonic clock.
        if clock_gettime(CLOCK_MONOTONIC, &raw mut ts) != 0 {
            clock_gettime(CLOCK_REALTIME, &raw mut ts);
        }
        (ts.tv_sec as u64 * 1000) + (ts.tv_nsec as u64 / 1000000)
    }
}

/// Clean a name or title: None if it is not valid UTF-8, otherwise the non-printable characters
/// are escaped (so no C0 characters get through). A name from a program (`untrusted`) has every
/// `#(` changed to `_(`: it runs a command; `#[` is a style and is useful. An empty name is a name.
/// The name ends at its first NUL.
pub fn clean_name_bytes(name: &[u8], untrusted: bool) -> Option<String> {
    let name = until_nul(name);
    if !utf8_isvalid(name) {
        return None;
    }
    let mut copy = name.to_vec();
    if untrusted {
        for i in 0..copy.len() {
            if copy[i] == b'#' && copy.get(i + 1) == Some(&b'(') {
                copy[i] = b'_';
            }
        }
    }
    let new_name = utf8_stravis(
        &copy,
        vis_flags::VIS_OCTAL | vis_flags::VIS_CSTYLE | vis_flags::VIS_TAB | vis_flags::VIS_NL,
    );
    Some(String::from_utf8_lossy(&new_name).into_owned())
}

/// Check a name given by a command: reject it if it is not valid UTF-8 (an empty name is
/// allowed). Other characters that `clean_name` would change (for example with `utf8_stravis`)
/// are allowed and fixed silently.
#[cfg_attr(not(test), expect(dead_code, reason = "only the tests call it"))]
#[expect(unsafe_code)]
pub unsafe fn check_name(name: *const u8) -> bool {
    // SAFETY: the caller gives a C string.
    check_name_bytes(unsafe { CStr::from_ptr(name.cast()) }.to_bytes())
}

/// `check_name` for the bytes of a name (the name ends at the first NUL).
pub fn check_name_bytes(name: &[u8]) -> bool {
    utf8_isvalid(until_nul(name))
}

/// Report "invalid WHAT name: NAME" for a name that `check_name_bytes` refused, for an item by ID.
/// NAME has its bytes as they are, which are not valid UTF-8 (the name ends at the first NUL).
pub fn invalid_name_error_id(item: CmdqItemId, what: &str, name: &[u8]) {
    let mut msg = format!("invalid {what} name: ").into_bytes();
    msg.extend_from_slice(until_nul(name));
    cmdq_error_bytes_id(item, &msg);
}

pub fn find_cwd() -> Option<PathBuf> {
    let cwd = std::env::current_dir().ok()?;

    // The bytes of PWD are kept, also when they are not valid UTF-8.
    let pwd = match std::env::var_os("PWD") {
        Some(val) if !val.is_empty() => PathBuf::from(val),
        _ => return Some(cwd),
    };

    // We want to use PWD so that symbolic links are maintained,
    // but only if it matches the actual working directory.

    let Ok(resolved1) = pwd.canonicalize() else {
        return Some(cwd);
    };

    let Ok(resolved2) = cwd.canonicalize() else {
        return Some(cwd);
    };

    if resolved1 != resolved2 {
        return Some(cwd);
    }

    Some(pwd)
}

/// The home directory: `HOME` if it is set and not empty, else the one of the password entry of
/// the user. The bytes of `HOME` are kept, also when they are not valid UTF-8.
#[expect(unsafe_code)]
pub fn find_home() -> Option<&'static CStr> {
    static HOME: OnceLock<Option<CString>> = OnceLock::new();
    HOME.get_or_init(|| match std::env::var_os("HOME") {
        // An environment value has no NUL byte, so CString::new does not fail.
        Some(home) if !home.is_empty() => CString::new(home.into_encoded_bytes()).ok(),
        // SAFETY: getpwuid gives NULL or a valid entry; pw_dir is a NUL-terminated C string.
        _ => unsafe {
            NonNull::new(getpwuid(getuid()))
                .map(|pw| CStr::from_ptr((*pw.as_ptr()).pw_dir).to_owned())
        },
    })
    .as_deref()
}

pub fn getversion() -> &'static str {
    crate::TMUX_VERSION
}

/// Entrypoint for tmux binary. `args` are the words of the command line, the program name first.
///
/// It runs the client and ends the process. It is for the binary, once, before it makes a thread:
/// a second call panics.
#[expect(unsafe_code)]
pub fn tmux_main(args: Vec<CString>) -> ! {
    static STARTED: atomic::AtomicBool = atomic::AtomicBool::new(false);
    assert!(
        !STARTED.swap(true, atomic::Ordering::SeqCst),
        "tmux_main is called once"
    );

    let default_hook = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |panic_info| {
        // Keep the "panicked at" message on stderr, or client panics are silent.
        default_hook(panic_info);
        let backtrace = std::backtrace::Backtrace::force_capture();
        _ = std::fs::write("client-panic.txt", format!("{panic_info}\n{backtrace:#?}"));
    }));

    // SAFETY: the function runs once (the check above), in the thread that the binary starts with,
    // before any other thread: the globals that it sets have no other reader or writer yet. The
    // pointers that it passes on point to C strings that live until the process ends.
    unsafe {
        let mut path: *const u8 = null_mut();
        let mut label: *mut u8 = null_mut();
        let mut feat: i32 = 0;
        let mut fflag: i32 = 0;
        let mut flags: client_flag = client_flag::empty();

        if setlocale(LC_CTYPE, c!("en_US.UTF-8")).is_null()
            && setlocale(LC_CTYPE, c!("C.UTF-8")).is_null()
        {
            if setlocale(LC_CTYPE, c!("")).is_null() {
                c_eprintln!("invalid LC_ALL, LC_CTYPE or LANG");
                std::process::exit(1);
            }
            let s: *mut u8 = nl_langinfo(CODESET).cast();
            if !strcaseeq_(s, "UTF-8") && !strcaseeq_(s, "UTF8") {
                c_eprintln!("need UTF-8 locale (LC_CTYPE) but have {}", _s(s));
                std::process::exit(1);
            }
        }

        setlocale(LC_TIME, c!(""));
        tzset();

        if args.first().and_then(|name| name.to_bytes().first()) == Some(&b'-') {
            flags = client_flag::LOGIN;
        }

        set_global_environ(environ_create().as_ptr());

        let mut var = environ;
        while !(*var).is_null() {
            environ_put(global_environ(), *var, environ_flags::empty());
            var = var.add(1);
        }

        // The bytes of the directory are kept, also when they are not valid UTF-8. A path has no NUL
        // byte, so CString::new does not fail.
        if let Some(cwd) = find_cwd()
            && let Ok(cwd) = CString::new(cwd.into_os_string().into_encoded_bytes())
        {
            environ_set_cstr(
                global_environ(),
                c!("PWD"),
                environ_flags::empty(),
                cwd.as_ptr().cast(),
            );
        }
        expand_paths(TMUX_CONF, &mut CFG_FILES.lock().unwrap(), true);
        expand_paths(RETMUX_CONF, &mut RETMUX_CFG_FILES.lock().unwrap(), true);

        let words: Vec<Vec<u8>> = args.iter().map(|word| word.to_bytes().to_vec()).collect();
        let mut options = GetOpt::new(words, b"2c:CDdf:hlL:NqS:T:uUvV");
        for opt in options.by_ref() {
            match opt {
                Opt::Flag(b'2') => tty_parse_features(b"256", b":,", &mut feat, None),
                Opt::Arg(b'c', value) => set_shell_command(xstrdup_bytes(&value).as_ptr()),
                Opt::Flag(b'D') => flags |= client_flag::NOFORK,
                Opt::Flag(b'C') => {
                    if flags.intersects(client_flag::CONTROL) {
                        flags |= client_flag::CONTROLCONTROL;
                    } else {
                        flags |= client_flag::CONTROL;
                    }
                }
                Opt::Arg(b'f', value) => {
                    if fflag == 0 {
                        fflag = 1;
                        CFG_FILES.lock().unwrap().clear();
                        RETMUX_CFG_FILES.lock().unwrap().clear();
                    }
                    // An argument of a command line has no NUL byte.
                    if let Ok(file) = CString::new(value) {
                        CFG_FILES.lock().unwrap().push(file);
                    }
                    CFG_QUIET.store(false, atomic::Ordering::Relaxed);
                }
                Opt::Flag(b'h') => usage(0),
                Opt::Flag(b'V') => {
                    c_println!("tmux {}", getversion());
                    std::process::exit(0);
                }
                Opt::Flag(b'l') => flags |= client_flag::LOGIN,
                Opt::Arg(b'L', value) => {
                    free(label as _);
                    label = xstrdup_bytes(&value).as_ptr();
                }
                Opt::Flag(b'N') => flags |= client_flag::NOSTARTSERVER,
                Opt::Flag(b'q') => (),
                Opt::Arg(b'S', value) => {
                    free(path as _);
                    path = xstrdup_bytes(&value).as_ptr();
                }
                Opt::Arg(b'T', value) => tty_parse_features(&value, b":,", &mut feat, None),
                Opt::Flag(b'u') => flags |= client_flag::UTF8,
                Opt::Flag(b'v') => log_add_level(),
                Opt::Unknown(_) | Opt::Missing(_) => {
                    if let Some(text) = opt.error_text(&getprogname_argv0()) {
                        _ = std::io::Write::write_all(&mut std::io::stderr(), &text);
                    }
                    usage(1)
                }
                _ => usage(1),
            }
        }
        // The words that the scan did not use up are the command.
        let command = args.get(options.optind()..).unwrap_or_default();

        if !shell_command_ptr().is_null() && !command.is_empty() {
            usage(1);
        }
        if flags.intersects(client_flag::NOFORK) && !command.is_empty() {
            usage(1);
        }

        /*
        // TODO no pledge on linux
            if pledge("stdio rpath wpath cpath flock fattr unix getpw sendfd recvfd proc exec tty ps", null_mut()) != 0 {
                err(1, "pledge");
        }
        */

        // tmux is a UTF-8 terminal, so if TMUX is set, assume UTF-8.
        // Otherwise, if the user has set LC_ALL, LC_CTYPE or LANG to contain
        // UTF-8, it is a safe assumption that either they are using a UTF-8
        // terminal, or if not they know that output from UTF-8-capable
        // programs may be wrong.
        // The values are bytes: they are kept, also when they are not valid UTF-8. The first of the
        // three that is set and not empty is the locale.
        if std::env::var_os("TMUX").is_some() {
            flags |= client_flag::UTF8;
        } else {
            let s = ["LC_ALL", "LC_CTYPE", "LANG"]
                .into_iter()
                .filter_map(std::env::var_os)
                .find(|s| !s.is_empty())
                .unwrap_or_default()
                .into_encoded_bytes()
                .to_ascii_lowercase();

            if s.windows(5).any(|w| w == b"utf-8") || s.windows(4).any(|w| w == b"utf8") {
                flags |= client_flag::UTF8;
            }
        }

        set_global_options(options::new_root());
        set_global_s_options(options::new_root());
        set_global_w_options(options::new_root());

        for oe in &OPTIONS_TABLE {
            if oe.scope & OPTIONS_TABLE_SERVER != 0 {
                options_default(global_options(), oe);
            }
            if oe.scope & OPTIONS_TABLE_SESSION != 0 {
                options_default(global_s_options(), oe);
            }
            if oe.scope & OPTIONS_TABLE_WINDOW != 0 {
                options_default(global_w_options(), oe);
            }
        }

        // The default shell comes from SHELL or from the user's passwd entry if available.
        _ = (*global_s_options()).set_string("default-shell", false, getshell().to_bytes());

        // Override keys to vi if VISUAL or EDITOR are set. The bytes are kept, also when they are
        // not valid UTF-8.
        if let Some(s) = std::env::var_os("VISUAL").or_else(|| std::env::var_os("EDITOR")) {
            let s = s.as_encoded_bytes();
            _ = (*global_options()).set_string("editor", false, s);

            let s = s
                .iter()
                .rposition(|&b| b == b'/')
                .map_or(s, |i| &s[i + 1..]);

            let keys = if s.windows(2).any(|w| w == b"vi") {
                modekey::MODEKEY_VI
            } else {
                modekey::MODEKEY_EMACS
            };
            options_write(OptionsOwner::GlobalSession, |oo| {
                oo.set_number("status-keys", keys as _)
            });
            options_write(OptionsOwner::GlobalWindow, |oo| {
                oo.set_number("mode-keys", keys as _)
            });
        }

        // If socket is specified on the command-line with -S or -L, it is
        // used. Otherwise, $TMUX is checked and if that fails "default" is
        // used.
        if path.is_null()
            && label.is_null()
            && let Some(s) = std::env::var_os("TMUX")
            && let s = s.as_encoded_bytes()
            && s.first().is_some_and(|&first| first != b',')
        {
            let end = s.iter().position(|&b| b == b',').unwrap_or(s.len());
            path = xstrdup_bytes(&s[..end]).as_ptr();
        }
        if path.is_null() {
            let wanted = (!label.is_null()).then(|| CStr::from_ptr(label.cast()).to_bytes());
            match make_label(wanted) {
                Ok(made) => path = xstrdup_bytes(&made).as_ptr(),
                Err(cause) => {
                    let line = [cause.as_slice(), b"\n"].concat();
                    _ = std::io::Write::write_all(&mut std::io::stderr(), &line);
                    std::process::exit(1);
                }
            }
            flags |= client_flag::DEFAULTSOCKET;
        }
        set_socket_path(path);
        free_(label);

        // The retmux commands that run here and need no server (src/persist_saves.rs).
        // SAFETY: path is the NUL terminated socket path set above.
        let words: Vec<Vec<u8>> = command
            .iter()
            .map(|word| word.to_bytes().to_vec())
            .collect();
        if let Some(socket) = cstr_bytes(path)
            && let Some(status) = crate::persist_saves::client_command(&words, socket)
        {
            std::process::exit(status);
        }

        // Pass control to the client: its argv is the command, and it lives until the process ends.
        let mut argv: Vec<*mut u8> = command
            .iter()
            .map(|word| word.as_ptr().cast_mut().cast())
            .collect();
        argv.push(null_mut());
        let argc = i32::try_from(command.len()).unwrap_or(i32::MAX);
        std::process::exit(client_main(
            osdep_event_init(),
            argc,
            argv.as_mut_ptr(),
            flags,
            feat,
        ))
    }
}

#[cfg(test)]
#[expect(unsafe_code)]
mod tests {
    use super::*;

    fn clean(name: &[u8], untrusted: bool) -> Option<String> {
        clean_name_bytes(name, untrusted)
    }

    #[test]
    fn shell_argv0_is_the_name_after_the_last_slash() {
        assert_eq!(shell_argv0_bytes(b"/bin/sh", false), b"sh");
        assert_eq!(shell_argv0_bytes(b"/bin/sh", true), b"-sh");
        assert_eq!(shell_argv0_bytes(b"sh", false), b"sh");
        assert_eq!(shell_argv0_bytes(b"sh", true), b"-sh");
        // A path that ends with a slash, and a slash alone, give the whole path.
        assert_eq!(shell_argv0_bytes(b"/bin/", false), b"/bin/");
        assert_eq!(shell_argv0_bytes(b"/", true), b"-/");
        assert_eq!(shell_argv0_bytes(b"", false), b"");
        // The bytes are kept, and the path ends at a NUL byte.
        assert_eq!(shell_argv0_bytes(b"/a\xe9/b\x80", false), b"b\x80");
        assert_eq!(shell_argv0_bytes(b"/bin/sh\0/x", false), b"sh");
    }

    // : and . are allowed in every name; # is kept unless it starts #( in an untrusted name.
    #[test]
    fn clean_name_keeps_colon_and_dot() {
        for untrusted in [false, true] {
            assert_eq!(clean(b"abc", untrusted), Some("abc".into()));
            assert_eq!(clean(b"a#b:c.d", untrusted), Some("a#b:c.d".into()));
            assert_eq!(clean(b"a\\b", untrusted), Some("a\\\\b".into()));
        }
    }

    // Only #( is changed in an untrusted name: it runs a command. #[ is a style, #{ is not
    // expanded again, and a # before another # is not a start.
    #[test]
    fn clean_name_changes_only_a_hash_before_a_parenthesis() {
        assert_eq!(clean(b"a#(b)", true), Some("a_(b)".into()));
        assert_eq!(clean(b"#(", true), Some("_(".into()));
        assert_eq!(clean(b"a#[fg=red]b", true), Some("a#[fg=red]b".into()));
        assert_eq!(clean(b"a#{b}", true), Some("a#{b}".into()));
        assert_eq!(clean(b"a##(b)", true), Some("a#_(b)".into()));
        assert_eq!(clean(b"a#", true), Some("a#".into()));
        assert_eq!(clean(b"a#(b)", false), Some("a#(b)".into()));
        assert_eq!(clean(b"a#(b:c)", true), Some("a_(b:c)".into()));
    }

    // utf8_isvalid does not take C0 characters or DEL (no escape sequences in a name).
    #[test]
    fn clean_name_refuses_control_characters() {
        for bad in [&b"a\x01b"[..], b"a\tb", b"a\nb", b"a\x1b[31mb", b"a\x7fb"] {
            assert_eq!(clean(bad, false), None, "{bad:?}");
        }
    }

    #[test]
    fn clean_name_refuses_invalid_utf8() {
        assert_eq!(clean(b"a\xffb", false), None);
        assert_eq!(clean(b"a\xc3", false), None);
        assert_eq!(clean(b"\xed\xa0\x80", false), None);
    }

    fn check(name: &[u8]) -> bool {
        let mut name = name.to_vec();
        name.push(b'\0');
        // SAFETY: name is a NUL terminated string.
        unsafe { check_name(name.as_ptr()) }
    }

    #[test]
    fn check_name_refuses_only_invalid_names() {
        assert!(check(b"abc"));
        assert!(check(b"a#b"));
        assert!(check(b"a:b.c"));
        assert!(check(b""));
        assert!(!check(b"a\xffb"));
        assert!(!check(b"a\tb"));
    }

    #[test]
    fn clean_name_of_nothing_is_nothing() {
        assert_eq!(clean(b"", true), Some(String::new()));
    }

    fn shell_ok(path: &[u8]) -> bool {
        let mut path = path.to_vec();
        path.push(b'\0');
        // SAFETY: path is a NUL terminated string.
        unsafe { checkshell_(path.as_ptr()) }
    }

    #[test]
    fn checkshell_takes_an_absolute_path_of_an_executable_file() {
        assert!(shell_ok(b"/bin/sh"));
        // A relative path, an empty path, a file that is not executable, and a path that is not
        // there.
        assert!(!shell_ok(b"bin/sh"));
        assert!(!shell_ok(b""));
        assert!(!shell_ok(b"/etc/passwd"));
        assert!(!shell_ok(b"/nonexistent/sh"));
        // SAFETY: a null pointer is allowed.
        assert!(!unsafe { checkshell_(null()) });
    }

    #[test]
    fn checkshell_refuses_the_program_itself() {
        let exe = std::env::current_exe().unwrap();
        let path = std::os::unix::ffi::OsStrExt::as_bytes(exe.as_os_str()).to_vec();
        assert!(!shell_ok(&path));
    }

    #[test]
    fn checkshell_ends_at_the_first_nul() {
        // The path is "/bin/sh" up to the NUL, so the bytes after it do not count.
        assert!(shell_ok(b"/bin/sh\0/nonexistent"));
        assert!(!shell_ok(b"/nonexistent\0/bin/sh"));
    }
}
