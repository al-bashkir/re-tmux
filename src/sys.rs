//! The calls of the operating system that retmux makes through libc (no C file).
//!
//! A function here makes one call, with the same flags as the C code, and gives the same errno.
//! It has a safe signature: a file descriptor comes in as `BorrowedFd`, data as a slice, and an
//! error comes out as `Errno`. A function does not retry: the caller handles `EINTR` and
//! `EAGAIN`, as the C code does. Each `unsafe` block has one call and a `// SAFETY:` comment.
#![deny(clippy::undocumented_unsafe_blocks)]

use std::fmt;
use std::os::fd::{AsRawFd, BorrowedFd};

/// The errno of a call that failed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Errno(pub(crate) i32);

impl Errno {
    /// The errno that the last call of this thread set.
    fn last() -> Errno {
        Errno(std::io::Error::last_os_error().raw_os_error().unwrap_or(0))
    }
}

/// The text of `strerror`, without the suffix that the text of std adds.
impl fmt::Display for Errno {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&crate::libc::strerror_text(self.0))
    }
}

/// The status flags of a file descriptor (`fcntl` `F_GETFL`).
fn fd_flags(fd: BorrowedFd<'_>) -> Result<libc::c_int, Errno> {
    // SAFETY: F_GETFL takes no pointer; the descriptor is open while it is borrowed.
    let flags = unsafe { libc::fcntl(fd.as_raw_fd(), libc::F_GETFL) };
    if flags == -1 {
        return Err(Errno::last());
    }
    Ok(flags)
}

/// Set the status flags of a file descriptor (`fcntl` `F_SETFL`).
fn set_fd_flags(fd: BorrowedFd<'_>, flags: libc::c_int) -> Result<(), Errno> {
    // SAFETY: F_SETFL takes an int and no pointer; the descriptor is open while it is borrowed.
    if unsafe { libc::fcntl(fd.as_raw_fd(), libc::F_SETFL, flags) } == -1 {
        return Err(Errno::last());
    }
    Ok(())
}

/// Make reads and writes on a file descriptor block or not (`O_NONBLOCK`). The other flags stay.
pub(crate) fn setblocking(fd: BorrowedFd<'_>, blocking: bool) -> Result<(), Errno> {
    let flags = fd_flags(fd)?;
    set_fd_flags(
        fd,
        if blocking {
            flags & !libc::O_NONBLOCK
        } else {
            flags | libc::O_NONBLOCK
        },
    )
}

/// The process group of the foreground of the terminal of a file descriptor (`tcgetpgrp`).
pub(crate) fn tcgetpgrp(fd: BorrowedFd<'_>) -> Result<libc::pid_t, Errno> {
    // SAFETY: tcgetpgrp takes no pointer; the descriptor is open while it is borrowed.
    let pgrp = unsafe { libc::tcgetpgrp(fd.as_raw_fd()) };
    if pgrp == -1 {
        return Err(Errno::last());
    }
    Ok(pgrp)
}

/// The session of the terminal of a file descriptor (`ioctl` `TIOCGSID`).
#[cfg(target_os = "linux")]
pub(crate) fn tiocgsid(fd: BorrowedFd<'_>) -> Result<libc::pid_t, Errno> {
    let mut sid: libc::pid_t = 0;
    // SAFETY: TIOCGSID writes one pid_t through the pointer, and sid is a pid_t that lives for the
    // call; the descriptor is open while it is borrowed.
    if unsafe { libc::ioctl(fd.as_raw_fd(), libc::TIOCGSID, &raw mut sid) } == -1 {
        return Err(Errno::last());
    }
    Ok(sid)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::fd::AsFd;

    #[test]
    fn setblocking_sets_and_clears_the_flag_and_keeps_the_others() {
        let (read, _write) = std::io::pipe().unwrap();
        let fd = read.as_fd();
        let before = fd_flags(fd).unwrap();
        assert_eq!(before & libc::O_NONBLOCK, 0);

        setblocking(fd, false).unwrap();
        assert_eq!(fd_flags(fd).unwrap(), before | libc::O_NONBLOCK);

        setblocking(fd, true).unwrap();
        assert_eq!(fd_flags(fd).unwrap(), before);
    }

    #[test]
    fn a_pipe_has_no_foreground_process_group() {
        let (read, _write) = std::io::pipe().unwrap();
        assert_eq!(tcgetpgrp(read.as_fd()), Err(Errno(libc::ENOTTY)));
        #[cfg(target_os = "linux")]
        assert_eq!(tiocgsid(read.as_fd()), Err(Errno(libc::ENOTTY)));
    }
}
