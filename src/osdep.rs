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
// Only the code for macOS uses `unsafe`: a Linux build has none left.
#![cfg_attr(target_os = "macos", expect(unsafe_code, reason = "FFI: calls libc"))]
#[cfg(target_os = "macos")]
use crate::libc;
use crate::*;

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

/// The name of the process that runs in a pane, as the system gives it, or none if it is not known
/// (`fd` is the terminal of the pane).
#[cfg(target_os = "linux")]
pub fn process_name_of(
    fd: std::os::fd::BorrowedFd<'_>,
    _tty: [u8; TTY_NAME_MAX],
) -> Option<Vec<u8>> {
    pane_process_name(fd)
}

/// The name of the process that runs in a pane, as the system gives it, or none if it is not known
/// (`fd` is the terminal of the pane).
#[cfg(target_os = "macos")]
pub fn process_name_of(
    fd: std::os::fd::BorrowedFd<'_>,
    tty: [u8; TTY_NAME_MAX],
) -> Option<Vec<u8>> {
    use std::os::fd::AsRawFd;

    // SAFETY: `fd` is open while it is borrowed. The name of the terminal is a C string: it is the
    // copy of the field of a pane. The function gives null or a string that it allocated, and
    // that is freed here.
    unsafe {
        let p = osdep_get_name(fd.as_raw_fd(), tty.as_ptr());
        let name = (!p.is_null()).then(|| CStr::from_ptr(p.cast()).to_bytes().to_vec());
        libc::free(p.cast());
        name
    }
}

/// The working directory of the process that runs in a pane, or none (`fd` is the terminal of the
/// pane).
#[cfg(target_os = "linux")]
pub fn process_cwd(fd: std::os::fd::BorrowedFd<'_>) -> Option<Vec<u8>> {
    pane_process_cwd(fd)
}

/// The working directory of the process that runs in a pane, or none (`fd` is the terminal of the
/// pane).
#[cfg(target_os = "macos")]
pub fn process_cwd(fd: std::os::fd::BorrowedFd<'_>) -> Option<Vec<u8>> {
    use std::os::fd::AsRawFd;

    // SAFETY: `fd` is open while it is borrowed. The function gives null or a C string in a buffer
    // that stays until the next call, and the string is copied here.
    unsafe {
        let cwd = osdep_get_cwd(fd.as_raw_fd());
        (!cwd.is_null()).then(|| CStr::from_ptr(cwd.cast()).to_bytes().to_vec())
    }
}

/// Make the event base. libevent reads the environment when it makes the base, so the variable
/// that turns off epoll is set for that call only. It is for the start of the process, before a
/// thread starts: it stops with a panic after that. It stops the process with a message if libevent
/// cannot make the base.
#[cfg(target_os = "linux")]
pub fn osdep_event_init() -> EventBase {
    // On Linux, epoll doesn't work on /dev/null (yes, really).
    crate::sys::set_env(b"EVENT_NOEPOLL", b"1");

    let base = EventBase::new();

    crate::sys::unset_env(b"EVENT_NOEPOLL");

    base.unwrap_or_else(|| fatalx("event_init failed"))
}

// osdep darwin

/// The name of the process of a pane as a C string that the caller frees with `free`, or null.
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

        let mut bsdinfo: proc_bsdshortinfo = std::mem::zeroed();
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
            return libc::strdup((&raw const bsdinfo.pbsi_comm).cast()).cast();
        }
        null_mut()
    }
}

/// The working directory of the process of a pane as a C string, or null. The string is in a
/// buffer of the thread that the next call replaces.
///
/// # Safety
///
/// `fd` is an open descriptor, or it is negative. The caller copies the string before the next call
/// of this function in the same thread.
#[cfg(target_os = "macos")]
pub unsafe fn osdep_get_cwd(fd: i32) -> *const u8 {
    thread_local! {
        static CWD: std::cell::RefCell<Vec<u8>> = const { std::cell::RefCell::new(Vec::new()) };
    }
    // SAFETY: `pathinfo` is plain data that the system fills, and all zero bytes are valid for it.
    // Each `proc_pidinfo` gets that buffer and its exact size; `tcgetpgrp` and `tcgetsid` take only
    // the descriptor and fail with -1 for a bad one. The path is read as bytes of the array that
    // holds it, up to the first NUL byte and at most `PATH_MAX - 1` of them (as `strlcpy` into a
    // buffer of `PATH_MAX` bytes did), so no read goes past the array.
    unsafe {
        let mut pathinfo: libc::proc_vnodepathinfo = std::mem::zeroed();

        let pgrp: pid_t = libc::tcgetpgrp(fd);
        if pgrp == -1 {
            return null_mut();
        }

        let mut ret = libc::proc_pidinfo(
            pgrp,
            libc::PROC_PIDVNODEPATHINFO as _,
            0,
            (&raw mut pathinfo).cast(),
            size_of::<libc::proc_vnodepathinfo>() as _,
        );
        // The process group can give nothing: ask for the session leader of the terminal.
        if ret != size_of::<libc::proc_vnodepathinfo>() as i32 {
            let sid = libc::tcgetsid(fd);
            if sid != -1 {
                ret = libc::proc_pidinfo(
                    sid,
                    libc::PROC_PIDVNODEPATHINFO as _,
                    0,
                    (&raw mut pathinfo).cast(),
                    size_of::<libc::proc_vnodepathinfo>() as _,
                );
            }
        }
        if ret == size_of::<libc::proc_vnodepathinfo>() as i32 {
            let all = std::slice::from_raw_parts(
                (&raw const pathinfo.pvi_cdir.vip_path).cast::<u8>(),
                size_of_val(&pathinfo.pvi_cdir.vip_path),
            );
            let end = all
                .iter()
                .position(|&b| b == 0)
                .unwrap_or(all.len())
                .min(libc::PATH_MAX as usize - 1);
            let mut path = all[..end].to_vec();
            path.push(b'\0');
            return CWD.with_borrow_mut(|buf| {
                *buf = path;
                buf.as_ptr()
            });
        }

        null_mut()
    }
}

/// Make the event base. libevent reads the environment when it makes the base, so the variables
/// that turn off kqueue and poll are set for that call only. It is for the start of the process,
/// before a thread starts: it stops with a panic after that. It stops the process with a message
/// if libevent cannot make the base.
#[cfg(target_os = "macos")]
pub fn osdep_event_init() -> EventBase {
    // On OS X, kqueue and poll are both completely broken and don't
    // work on anything except socket file descriptors (yes, really).
    crate::sys::set_env(b"EVENT_NOKQUEUE", b"1");
    crate::sys::set_env(b"EVENT_NOPOLL", b"1");

    let base = EventBase::new();

    crate::sys::unset_env(b"EVENT_NOKQUEUE");
    crate::sys::unset_env(b"EVENT_NOPOLL");

    base.unwrap_or_else(|| fatalx("event_init failed"))
}
