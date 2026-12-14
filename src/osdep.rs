// Copyright (c) 2009 Nicholas Marriott <nicholas.marriott@gmail.com>
// Copyright (c) 2009 Joshua Elsasser <josh@elsasser.org>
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
#[cfg(target_os = "macos")]
use crate::libc;
use crate::*;

/// Make reads and writes on `fd` block (`state` is not 0) or not (`state` is 0). An error is
/// ignored, as in C (adapter for the callers that hold a raw descriptor).
///
/// # Safety
///
/// `fd` is an open descriptor, or it is negative.
pub unsafe fn setblocking(fd: c_int, state: c_int) {
    // A negative number is no descriptor, and `BorrowedFd` cannot hold it: `fcntl` refuses it.
    if fd < 0 {
        return;
    }
    // SAFETY: the caller gives an open descriptor. The borrow ends in this function.
    let fd = unsafe { std::os::fd::BorrowedFd::borrow_raw(fd) };
    let _ = crate::sys::setblocking(fd, state != 0);
}

/// The name of the process that runs in the foreground of the terminal `fd`: the first word of its
/// command line (it ends at the first NUL). None if the terminal has no such process, or the name
/// is empty.
#[cfg(target_os = "linux")]
pub fn pane_process_name(fd: std::os::fd::BorrowedFd<'_>) -> Option<Vec<u8>> {
    use std::io::Read;

    let pgrp = crate::sys::tcgetpgrp(fd).ok()?;
    let mut file = std::fs::File::open(format!("/proc/{pgrp}/cmdline")).ok()?;
    let mut name = Vec::new();
    // A read that fails ends the name there, as the end of the file does.
    let _ = file.read_to_end(&mut name);
    name.truncate(name.iter().position(|&b| b == 0).unwrap_or(name.len()));
    (!name.is_empty()).then_some(name)
}

/// The working directory of the process that runs in the foreground of the terminal `fd`. If that
/// process has none, the session leader of the terminal is asked. None if no directory is known,
/// or it is empty.
#[cfg(target_os = "linux")]
pub fn pane_process_cwd(fd: std::os::fd::BorrowedFd<'_>) -> Option<Vec<u8>> {
    use std::os::unix::ffi::OsStringExt;

    let pgrp = crate::sys::tcgetpgrp(fd).ok()?;
    let mut target = std::fs::read_link(format!("/proc/{pgrp}/cwd"));
    if target.is_err()
        && let Ok(sid) = crate::sys::tiocgsid(fd)
    {
        target = std::fs::read_link(format!("/proc/{sid}/cwd"));
    }
    let target = target.ok()?.into_os_string().into_vec();
    (!target.is_empty()).then_some(target)
}

/// The name of the process of a pane as a C string that the caller frees with `free_`, or null
/// (adapter for `process_name_of`; see `pane_process_name`).
///
/// # Safety
///
/// `fd` is an open descriptor, or it is negative.
#[cfg(target_os = "linux")]
pub unsafe fn osdep_get_name(fd: i32, _tty: *const u8) -> *mut u8 {
    if fd < 0 {
        return null_mut();
    }
    // SAFETY: the caller gives an open descriptor. The borrow ends in this function.
    let fd = unsafe { std::os::fd::BorrowedFd::borrow_raw(fd) };
    match pane_process_name(fd) {
        Some(name) => crate::xmalloc::xstrdup_bytes(&name).as_ptr(),
        None => null_mut(),
    }
}

/// The working directory of the process of a pane as a C string, or null. The string is in a
/// buffer of the thread that the next call replaces (adapter for `agents.rs`, `bar_data.rs`,
/// `process_cwd` and `persist.rs`; see `pane_process_cwd`).
///
/// # Safety
///
/// `fd` is an open descriptor, or it is negative.
#[cfg(target_os = "linux")]
pub unsafe fn osdep_get_cwd(fd: i32) -> *const u8 {
    thread_local! {
        static CWD: std::cell::RefCell<Vec<u8>> = const { std::cell::RefCell::new(Vec::new()) };
    }

    if fd < 0 {
        return null_mut();
    }
    // SAFETY: the caller gives an open descriptor. The borrow ends in this function.
    let fd = unsafe { std::os::fd::BorrowedFd::borrow_raw(fd) };
    let Some(mut cwd) = pane_process_cwd(fd) else {
        return null_mut();
    };
    cwd.push(b'\0');
    CWD.with_borrow_mut(|buf| {
        *buf = cwd;
        buf.as_ptr()
    })
}

/// The name of the process that runs in a pane, as the system gives it, or none if it is not known
/// (the safe form of `osdep_get_name` for the code that has a descriptor and a terminal name).
pub fn process_name_of(fd: i32, tty: [u8; TTY_NAME_MAX]) -> Option<Vec<u8>> {
    // SAFETY: the callers give the descriptor of a pane: it is open, or negative. The name of the
    // terminal is a C string: it is the copy of the field of a pane. The function gives null or a
    // string that it allocated, and that is freed here.
    unsafe {
        let p = osdep_get_name(fd, tty.as_ptr());
        let name = (!p.is_null()).then(|| CStr::from_ptr(p.cast()).to_bytes().to_vec());
        free_(p);
        name
    }
}

/// The working directory of the process that runs in a pane, or none (the safe form of
/// `osdep_get_cwd` for the code that has a descriptor).
pub fn process_cwd(fd: i32) -> Option<Vec<u8>> {
    // SAFETY: the callers give the descriptor of a pane: it is open, or negative. The function
    // gives null or a C string in a buffer that stays until the next call, and the string is
    // copied here.
    unsafe {
        let cwd = osdep_get_cwd(fd);
        (!cwd.is_null()).then(|| CStr::from_ptr(cwd.cast()).to_bytes().to_vec())
    }
}

/// Make the event base. libevent reads the environment when it makes the base, so the variable
/// that turns off epoll is set for that call only.
///
/// # Safety
///
/// No other thread reads or changes the environment while this function runs.
#[cfg(target_os = "linux")]
pub unsafe fn osdep_event_init() -> *mut event_base {
    // On Linux, epoll doesn't work on /dev/null (yes, really).
    // SAFETY: the caller gives that no other thread uses the environment.
    unsafe { std::env::set_var("EVENT_NOEPOLL", "1") };

    // SAFETY: event_init has no argument. It reads the environment on this thread.
    let base = unsafe { event_init() };

    // SAFETY: the caller gives that no other thread uses the environment.
    unsafe { std::env::remove_var("EVENT_NOEPOLL") };

    base
}

// osdep darwin

/// The name of the process of a pane as a C string that the caller frees with `free_`, or null.
///
/// # Safety
///
/// `fd` is an open descriptor, or it is negative.
#[cfg(target_os = "macos")]
pub unsafe fn osdep_get_name(fd: i32, _tty: *const u8) -> *mut u8 {
    // note only bothering to port the version for > Mac OS X 10.7 SDK or later
    // SAFETY: `bsdinfo` is plain data that the system fills, and all zero bytes are valid for it.
    // `proc_pidinfo` gets a buffer and its exact size. `pbsi_comm` is NUL-terminated and
    // not empty when `strdup` copies it. The caller gives that `fd` is open or negative, and
    // `tcgetpgrp` gives -1 for a bad descriptor.
    unsafe {
        use libc::proc_pidinfo;

        let mut bsdinfo: proc_bsdshortinfo = zeroed();
        let pgrp: pid_t = libc::tcgetpgrp(fd);
        if pgrp == -1 {
            return null_mut();
        }

        const PROC_PIDT_SHORTBSDINFO: i32 = 13;
        // abi compatible version of struct defined in sys/proc_info.h
        #[repr(C)]
        struct proc_bsdshortinfo {
            padding1: [u32; 4],
            pbsi_comm: [u8; 16],
            padding2: [u32; 8],
        }

        let ret = proc_pidinfo(
            pgrp,
            PROC_PIDT_SHORTBSDINFO as _,
            0,
            (&raw mut bsdinfo).cast(),
            size_of::<proc_bsdshortinfo>() as _,
        );
        if ret == size_of::<proc_bsdshortinfo>() as _ && bsdinfo.pbsi_comm[0] != b'\0' {
            return libc::strdup((&raw const bsdinfo.pbsi_comm).cast());
        }
        null_mut()
    }
}

/// The working directory of the process of a pane as a C string, or null. The string is in a
/// static buffer that the next call replaces.
///
/// # Safety
///
/// `fd` is an open descriptor, or it is negative. No other thread calls this function at the same
/// time, and the caller copies the string before the next call.
#[cfg(target_os = "macos")]
pub unsafe fn osdep_get_cwd(fd: i32) -> *const u8 {
    static mut WD: [u8; libc::PATH_MAX as usize] = [0; libc::PATH_MAX as usize];
    // SAFETY: `pathinfo` is plain data that the system fills, and all zero bytes are valid for it.
    // `proc_pidinfo` gets a buffer and its exact size. `strlcpy` copies at most `PATH_MAX` bytes
    // from the NUL-terminated path into `WD`, which has that size. The caller gives that no other
    // thread uses `WD`.
    unsafe {
        let mut pathinfo: libc::proc_vnodepathinfo = zeroed();

        let pgrp: pid_t = libc::tcgetpgrp(fd);
        if pgrp == -1 {
            return null_mut();
        }

        let ret = libc::proc_pidinfo(
            pgrp,
            libc::PROC_PIDVNODEPATHINFO as _,
            0,
            (&raw mut pathinfo).cast(),
            size_of::<libc::proc_vnodepathinfo>() as _,
        );
        if ret == size_of::<libc::proc_vnodepathinfo>() as i32 {
            crate::compat::strlcpy(
                &raw mut WD as *mut u8,
                &raw const pathinfo.pvi_cdir.vip_path as *const u8,
                libc::PATH_MAX as usize,
            );
            return &raw const WD as *const u8;
        }

        null_mut()
    }
}

/// Make the event base. libevent reads the environment when it makes the base, so the variables
/// that turn off kqueue and poll are set for that call only.
///
/// # Safety
///
/// No other thread reads or changes the environment while this function runs.
#[cfg(target_os = "macos")]
pub unsafe fn osdep_event_init() -> *mut event_base {
    // SAFETY: the caller gives that no other thread uses the environment. `event_init` has no
    // argument and reads the environment on this thread.
    unsafe {
        // On OS X, kqueue and poll are both completely broken and don't
        // work on anything except socket file descriptors (yes, really).
        std::env::set_var("EVENT_NOKQUEUE", "1");
        std::env::set_var("EVENT_NOPOLL", "1");

        let base: *mut event_base = event_init();

        std::env::remove_var("EVENT_NOKQUEUE");
        std::env::remove_var("EVENT_NOPOLL");

        base
    }
}
