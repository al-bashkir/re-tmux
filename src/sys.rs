//! The calls of the operating system that retmux makes through libc (no C file).
//!
//! A function here makes one call, with the same flags as the C code, and gives the same errno.
//! It has a safe signature: a file descriptor comes in as `BorrowedFd`, data as a slice, and an
//! error comes out as `Errno`. A function does not retry: the caller handles `EINTR` and
//! `EAGAIN`, as the C code does. Each `unsafe` block has one call and a `// SAFETY:` comment.
#![expect(unsafe_code, reason = "FFI: calls libc")]

use std::fmt;
use std::io::IoSlice;
use std::os::fd::{AsRawFd, BorrowedFd, FromRawFd, IntoRawFd, OwnedFd};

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

/// Wait until a file descriptor can be read, or has an error or a hang-up (`poll` with `POLLIN`),
/// at most `timeout` milliseconds (-1: no time limit). The error is the one of `poll` (`EINTR` if a
/// signal came).
pub(crate) fn wait_readable(fd: BorrowedFd<'_>, timeout: libc::c_int) -> Result<(), Errno> {
    let mut pfd = libc::pollfd {
        fd: fd.as_raw_fd(),
        events: libc::POLLIN,
        revents: 0,
    };
    // SAFETY: `pfd` is one valid `pollfd`, and the count is 1.
    if unsafe { libc::poll(&raw mut pfd, 1, timeout) } == -1 {
        return Err(Errno::last());
    }
    Ok(())
}

/// The size in bytes of the data that `sysctl` gives for `mib` (a call with no buffer).
#[cfg(target_os = "macos")]
pub(crate) fn sysctl_size(mib: &mut [libc::c_int]) -> Result<usize, Errno> {
    let mut size = 0;
    // SAFETY: `mib` has the number of integers that is given; with a null buffer the call only
    // sets `size`.
    let rc = unsafe {
        libc::sysctl(
            mib.as_mut_ptr(),
            mib.len() as libc::c_uint,
            std::ptr::null_mut(),
            &raw mut size,
            std::ptr::null_mut(),
            0,
        )
    };
    if rc != 0 {
        return Err(Errno::last());
    }
    Ok(size)
}

/// Read the data that `sysctl` gives for `mib` into `buf`. It gives the number of bytes written.
#[cfg(target_os = "macos")]
pub(crate) fn sysctl_read(mib: &mut [libc::c_int], buf: &mut [u8]) -> Result<usize, Errno> {
    let mut size = buf.len();
    // SAFETY: `mib` has the number of integers that is given; `buf` has `size` bytes, and the call
    // writes at most that many and sets `size` to the number it wrote.
    let rc = unsafe {
        libc::sysctl(
            mib.as_mut_ptr(),
            mib.len() as libc::c_uint,
            buf.as_mut_ptr().cast(),
            &raw mut size,
            std::ptr::null_mut(),
            0,
        )
    };
    if rc != 0 {
        return Err(Errno::last());
    }
    Ok(size)
}

/// The processes of a kind (`proc_listpids`): it fills `pids` and gives the number of bytes that it
/// wrote (0 or less for an error).
#[cfg(target_os = "macos")]
pub(crate) fn proc_listpids(kind: u32, info: u32, pids: &mut [libc::pid_t]) -> libc::c_int {
    // SAFETY: `pids` has the number of bytes that is given; the call writes at most that many.
    unsafe {
        libc::proc_listpids(
            kind,
            info,
            pids.as_mut_ptr().cast(),
            size_of_val(pids) as libc::c_int,
        )
    }
}

/// Make a FIFO (`mkfifo`), for a test.
#[cfg(test)]
pub(crate) fn mkfifo(path: &std::ffi::CStr, mode: libc::mode_t) -> Result<(), Errno> {
    // SAFETY: the path is a C string that lives for the call.
    if unsafe { libc::mkfifo(path.as_ptr(), mode) } == -1 {
        return Err(Errno::last());
    }
    Ok(())
}

/// The size of a memory page in bytes (`sysconf`), or none if the system does not say.
pub(crate) fn page_size() -> Option<u64> {
    // SAFETY: sysconf has no pointer argument.
    let size = unsafe { libc::sysconf(libc::_SC_PAGESIZE) };
    u64::try_from(size).ok()
}

/// The load average of 1, 5 and 15 minutes (`getloadavg`), or none if the system does not say.
#[cfg(target_os = "macos")]
pub(crate) fn getloadavg() -> Option<[f64; 3]> {
    let mut load = [0.0; 3];
    // SAFETY: `load` has the 3 doubles that the call may write.
    let n = unsafe { libc::getloadavg(load.as_mut_ptr(), 3) };
    (n == 3).then_some(load)
}

/// The IPv4 address of each interface that has one (`getifaddrs`), with the name of the interface.
pub(crate) fn ipv4_addresses() -> Vec<(Vec<u8>, std::net::Ipv4Addr)> {
    let mut head = std::mem::MaybeUninit::<*mut libc::ifaddrs>::uninit();
    // SAFETY: `head` is the place where the call puts the head of its list (it is freed below),
    // and it is read only when the call gave 0, so it was written (null for an empty list).
    let list = unsafe {
        if libc::getifaddrs(head.as_mut_ptr()) != 0 {
            return Vec::new();
        }
        head.assume_init()
    };
    let mut out = Vec::new();
    let mut node = std::ptr::NonNull::new(list);
    while let Some(next) = node {
        // SAFETY: `next` is an entry of the list of getifaddrs, which lives until freeifaddrs.
        let entry = unsafe { next.as_ref() };
        node = std::ptr::NonNull::new(entry.ifa_next);
        if entry.ifa_addr.is_null() || entry.ifa_name.is_null() {
            continue;
        }
        // SAFETY: `ifa_addr` is not null, so it points to a sockaddr.
        if i32::from(unsafe { (*entry.ifa_addr).sa_family }) != libc::AF_INET {
            continue;
        }
        // SAFETY: the family is AF_INET, so the address is a sockaddr_in; the name is a C string.
        let (sin, name) = unsafe {
            (
                &*entry.ifa_addr.cast::<libc::sockaddr_in>(),
                std::ffi::CStr::from_ptr(entry.ifa_name),
            )
        };
        let address = std::net::Ipv4Addr::from(u32::from_be(sin.sin_addr.s_addr));
        out.push((name.to_bytes().to_vec(), address));
    }
    // SAFETY: `list` came from a good getifaddrs and nothing points into it any more.
    unsafe { libc::freeifaddrs(list) };
    out
}

/// The CPU ticks of the host by state (`host_statistics`).
#[cfg(target_os = "macos")]
pub(crate) fn host_cpu_ticks() -> Option<[u32; libc::CPU_STATE_MAX as usize]> {
    let mut info = libc::host_cpu_load_info {
        cpu_ticks: [0; libc::CPU_STATE_MAX as usize],
    };
    let mut count = libc::HOST_CPU_LOAD_INFO_COUNT;
    // SAFETY: `info` is a host_cpu_load_info and `count` is its size in integers, as the call needs;
    // the call writes at most `count` integers into it.
    #[expect(deprecated)]
    let rc = unsafe {
        libc::host_statistics(
            libc::mach_host_self(),
            libc::HOST_CPU_LOAD_INFO,
            (&raw mut info).cast(),
            &raw mut count,
        )
    };
    (rc == 0).then_some(info.cpu_ticks)
}

/// The counts of the memory pages of the host that are in use.
#[cfg(target_os = "macos")]
pub(crate) struct VmPages {
    pub(crate) active: u32,
    pub(crate) wired: u32,
    pub(crate) compressor: u32,
    pub(crate) speculative: u32,
}

/// The counts of the pages of the host (`host_statistics64`).
#[cfg(target_os = "macos")]
pub(crate) fn host_vm_pages() -> Option<VmPages> {
    // SAFETY: vm_statistics64 holds integers only, so all zero bytes are a valid value.
    let mut info: libc::vm_statistics64 = unsafe { std::mem::zeroed() };
    let mut count = libc::HOST_VM_INFO64_COUNT;
    // SAFETY: `info` is a vm_statistics64 and `count` is its size in integers, as the call needs;
    // the call writes at most `count` integers into it.
    #[expect(deprecated)]
    let rc = unsafe {
        libc::host_statistics64(
            libc::mach_host_self(),
            libc::HOST_VM_INFO64,
            (&raw mut info).cast(),
            &raw mut count,
        )
    };
    (rc == 0).then_some(VmPages {
        active: info.active_count,
        wired: info.wire_count,
        compressor: info.compressor_page_count,
        speculative: info.speculative_count,
    })
}

/// The memory of the host in bytes (`sysctlbyname` `hw.memsize`).
#[cfg(target_os = "macos")]
pub(crate) fn hw_memsize() -> Option<u64> {
    let mut total: u64 = 0;
    let mut len = size_of::<u64>();
    // SAFETY: `total` has the `len` bytes that the call may write; the name is a C string.
    let rc = unsafe {
        libc::sysctlbyname(
            c"hw.memsize".as_ptr(),
            (&raw mut total).cast(),
            &raw mut len,
            std::ptr::null_mut(),
            0,
        )
    };
    (rc == 0).then_some(total)
}

/// The boot time of the system in seconds since 1970 (`sysctlbyname` `kern.boottime`).
#[cfg(target_os = "macos")]
pub(crate) fn boot_time_secs() -> Option<i64> {
    let mut boot = libc::timeval {
        tv_sec: 0,
        tv_usec: 0,
    };
    let mut len = size_of::<libc::timeval>();
    // SAFETY: `boot` has the `len` bytes that the call may write; the name is a C string.
    let rc = unsafe {
        libc::sysctlbyname(
            c"kern.boottime".as_ptr(),
            (&raw mut boot).cast(),
            &raw mut len,
            std::ptr::null_mut(),
            0,
        )
    };
    (rc == 0).then_some(boot.tv_sec)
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

/// A connected pair of Unix stream sockets (`socketpair` of `AF_UNIX`, `SOCK_STREAM`, protocol 0).
pub(crate) fn socketpair() -> Result<(OwnedFd, OwnedFd), Errno> {
    let mut pair: [libc::c_int; 2] = [-1; 2];
    // SAFETY: socketpair writes two ints through the pointer, and pair has room for two.
    let rc = unsafe { libc::socketpair(libc::AF_UNIX, libc::SOCK_STREAM, 0, pair.as_mut_ptr()) };
    if rc == -1 {
        return Err(Errno::last());
    }
    // SAFETY: socketpair made the two descriptors, and nothing else owns them.
    let first = unsafe { OwnedFd::from_raw_fd(pair[0]) };
    // SAFETY: as above.
    let second = unsafe { OwnedFd::from_raw_fd(pair[1]) };
    Ok((first, second))
}

/// The user and the group of the process at the other end of a Unix socket (`getpeereid`; on Linux
/// `SO_PEERCRED`, the ids that the process had when it connected).
pub(crate) fn getpeereid(sock: BorrowedFd<'_>) -> Result<(libc::uid_t, libc::gid_t), Errno> {
    #[cfg(target_os = "linux")]
    {
        let mut cred = libc::ucred {
            pid: 0,
            uid: 0,
            gid: 0,
        };
        let mut len = size_of::<libc::ucred>() as libc::socklen_t;
        // SAFETY: `cred` and `len` live for the call, and `len` is the size of `cred`; the
        // descriptor is open while it is borrowed.
        let rc = unsafe {
            libc::getsockopt(
                sock.as_raw_fd(),
                libc::SOL_SOCKET,
                libc::SO_PEERCRED,
                (&raw mut cred).cast(),
                &raw mut len,
            )
        };
        if rc == -1 {
            return Err(Errno::last());
        }
        Ok((cred.uid, cred.gid))
    }
    #[cfg(not(target_os = "linux"))]
    {
        let (mut uid, mut gid): (libc::uid_t, libc::gid_t) = (0, 0);
        // SAFETY: the call writes the user and the group only when it succeeds, and `uid` and
        // `gid` are valid for a write for the call.
        if unsafe { libc::getpeereid(sock.as_raw_fd(), &raw mut uid, &raw mut gid) } != 0 {
            return Err(Errno::last());
        }
        Ok((uid, gid))
    }
}

/// Make a descriptor that is given by its number close on `exec` (`fcntl` `F_GETFD` and
/// `F_SETFD`). The descriptor is not borrowed or owned: a number that is not open gives `EBADF`.
#[cfg(systemd)]
pub(crate) fn set_cloexec_raw(fd: libc::c_int) -> Result<(), Errno> {
    // SAFETY: F_GETFD takes no pointer, and reads only a flag of the descriptor table.
    let flags = unsafe { libc::fcntl(fd, libc::F_GETFD) };
    if flags == -1 {
        return Err(Errno::last());
    }
    if flags & libc::FD_CLOEXEC != 0 {
        return Ok(());
    }
    // SAFETY: F_SETFD takes an int and no pointer, and changes only a flag of the descriptor table.
    if unsafe { libc::fcntl(fd, libc::F_SETFD, flags | libc::FD_CLOEXEC) } == -1 {
        return Err(Errno::last());
    }
    Ok(())
}

/// An int option of a socket that is given by its number (`getsockopt` at `SOL_SOCKET`). `EINVAL`
/// if the option is not the size of an int.
#[cfg(systemd)]
fn socket_option_int(fd: libc::c_int, option: libc::c_int) -> Result<libc::c_int, Errno> {
    let mut value: libc::c_int = 0;
    let mut len = size_of::<libc::c_int>() as libc::socklen_t;
    // SAFETY: `value` and `len` live for the call, and `len` is the size of `value`; the call
    // reads no descriptor memory.
    let rc = unsafe {
        libc::getsockopt(
            fd,
            libc::SOL_SOCKET,
            option,
            (&raw mut value).cast(),
            &raw mut len,
        )
    };
    if rc == -1 {
        return Err(Errno::last());
    }
    if len as usize != size_of::<libc::c_int>() {
        return Err(Errno(libc::EINVAL));
    }
    Ok(value)
}

/// Is the descriptor a listening Unix stream socket? This is `sd_is_socket_unix(fd, SOCK_STREAM,
/// 1, NULL, 0)` of libsystemd, with the same results: false for a descriptor that is not a
/// socket, not a stream socket, not listening or not a Unix socket; the error of the call that
/// failed (`EBADF` for a descriptor that is not open). A descriptor that is not a socket makes
/// `getsockopt` fail with `ENOTSOCK`, where libsystemd looks at the type with `fstat`: the result
/// is the same.
#[cfg(systemd)]
pub(crate) fn is_listening_unix_stream(fd: libc::c_int) -> Result<bool, Errno> {
    if fd < 0 {
        return Err(Errno(libc::EBADF));
    }
    match socket_option_int(fd, libc::SO_TYPE) {
        Err(Errno(libc::ENOTSOCK)) => return Ok(false),
        Err(e) => return Err(e),
        Ok(libc::SOCK_STREAM) => {}
        Ok(_) => return Ok(false),
    }
    if socket_option_int(fd, libc::SO_ACCEPTCONN)? == 0 {
        return Ok(false);
    }
    let mut addr = libc::sockaddr_un {
        sun_family: 0,
        sun_path: [0; 108],
    };
    let mut len = size_of::<libc::sockaddr_un>() as libc::socklen_t;
    // SAFETY: `addr` and `len` live for the call, and `len` is the size of `addr`; the call
    // writes at most `len` bytes.
    let rc = unsafe { libc::getsockname(fd, (&raw mut addr).cast(), &raw mut len) };
    if rc == -1 {
        return Err(Errno::last());
    }
    if (len as usize) < size_of::<libc::sa_family_t>() {
        return Err(Errno(libc::EINVAL));
    }
    Ok(i32::from(addr.sun_family) == libc::AF_UNIX)
}

/// Take the descriptor that systemd passed to the process as its own.
#[cfg(systemd)]
pub(crate) fn take_listen_fd(fd: libc::c_int) -> OwnedFd {
    // SAFETY: the caller has seen that the process was started by systemd with this descriptor
    // (`LISTEN_PID` is the pid of the process and `LISTEN_FDS` is 1, so the descriptor is 3), and
    // that it is open (`set_cloexec_raw` succeeded on it) and is not a socket that the process
    // made itself (the check gave no `false`; the server makes no listening socket before this
    // call). So nothing else in the process owns the number, and the caller takes it once.
    unsafe { OwnedFd::from_raw_fd(fd) }
}

/// The id of the pidfd of this process (the inode of the pidfd, `pidfd_get_inode_id_self_cached` of
/// libsystemd, without its cache): `EOPNOTSUPP` if the kernel has no pidfs (before Linux 6.9) or
/// the inode has 32 bits.
#[cfg(systemd)]
pub(crate) fn pidfd_inode_id_self() -> Result<u64, Errno> {
    use std::os::unix::fs::MetadataExt;
    const PID_FS_MAGIC: i64 = 0x5049_4446;
    if size_of::<libc::ino_t>() != size_of::<u64>() {
        return Err(Errno(libc::EOPNOTSUPP));
    }
    // SAFETY: pidfd_open takes two integers (as `long`, as the variadic call needs) and no pointer.
    let fd = unsafe {
        libc::syscall(
            libc::SYS_pidfd_open,
            // A pid fits a `long` on every target (`From<u32>` exists only where it has 64 bits).
            std::process::id() as libc::c_long,
            0 as libc::c_long,
        )
    };
    if fd == -1 {
        return Err(Errno::last());
    }
    // SAFETY: pidfd_open made the descriptor (it fits an int), and nothing else owns it.
    let pidfd = unsafe { OwnedFd::from_raw_fd(fd as libc::c_int) };
    // SAFETY: statfs is a plain C struct of integers, so all zero bits are a valid value.
    let mut fs: libc::statfs = unsafe { std::mem::zeroed() };
    // SAFETY: `fs` lives for the call and is valid for a write; the descriptor is open.
    if unsafe { libc::fstatfs(pidfd.as_raw_fd(), &raw mut fs) } == -1 {
        return Err(Errno::last());
    }
    if fs.f_type as i64 != PID_FS_MAGIC {
        return Err(Errno(libc::EOPNOTSUPP));
    }
    let meta = std::fs::File::from(pidfd)
        .metadata()
        .map_err(|e| Errno(e.raw_os_error().unwrap_or(libc::EIO)))?;
    Ok(meta.ino())
}

/// What `keyctl` does. A key or a keyring is its serial number or a `KEY_SPEC_` constant.
#[cfg(all(feature = "keyring", target_os = "linux"))]
pub(crate) enum Keyctl<'a> {
    /// Read the serial numbers of the keys of a keyring into the buffer, as many as fit. The
    /// result is the size in bytes of the whole list, also when the buffer is too small.
    Read(i32, &'a mut [i32]),
    /// Link a key (the first) into a keyring (the second).
    Link(i32, i32),
    /// Join a new session keyring with no name.
    JoinNewSession,
    /// Remove all the keys of a keyring.
    Clear(i32),
}

/// Work on the kernel keyrings of this thread (`keyctl`).
#[cfg(all(feature = "keyring", target_os = "linux"))]
pub(crate) fn keyctl(op: Keyctl<'_>) -> Result<usize, Errno> {
    use libc::{KEYCTL_CLEAR, KEYCTL_JOIN_SESSION_KEYRING, KEYCTL_LINK, KEYCTL_READ, c_long};
    let (op, a, b, c) = match op {
        Keyctl::Read(ring, keys) => (
            KEYCTL_READ,
            c_long::from(ring),
            keys.as_mut_ptr().expose_provenance() as c_long,
            size_of_val(keys) as c_long,
        ),
        Keyctl::Link(key, ring) => (KEYCTL_LINK, c_long::from(key), c_long::from(ring), 0),
        Keyctl::JoinNewSession => (KEYCTL_JOIN_SESSION_KEYRING, 0, 0, 0),
        Keyctl::Clear(ring) => (KEYCTL_CLEAR, c_long::from(ring), 0, 0),
    };
    // SAFETY: the arguments are integers (as `long`, as the variadic call needs), except two: the
    // buffer of a read, which the borrow in `op` keeps valid for writes of its whole size during
    // the call (any bytes are a valid i32), and the name of a join, which is null (no name).
    let n = unsafe { libc::syscall(libc::SYS_keyctl, c_long::from(op), a, b, c) };
    usize::try_from(n).map_err(|_| Errno::last())
}

/// The proof that the code runs in the child of a `fork`, where one thread exists (a fork copies
/// only the calling thread): the child can change its environment, and it runs normal code until
/// it runs a program. Only `fork`, `forkpty` and `daemon` make one.
pub(crate) struct ChildProcess(());

/// The two sides of `fork`.
pub(crate) enum Fork {
    /// In the parent: the pid of the child.
    Parent(libc::pid_t),
    /// In the child.
    Child(ChildProcess),
}

/// Make a child process (`fork`). The child has copies of all the descriptors and signal handlers
/// of the parent.
///
/// # Why a fork is sound in a process that has threads
///
/// A fork copies only the thread that calls it. If another thread holds a lock at that moment (the
/// allocator, the environment, a `Mutex`, the lock of the log file), the child has the lock in the
/// locked state and no thread that can release it: the first step of the child that takes the lock
/// waits for ever. Rust and the C library only promise that the child can call functions that are
/// async-signal-safe (system calls, `_exit`, `execve`), so the child of a fork must run only code that
/// takes no lock and makes no allocation until it runs a program. Each caller keeps this rule:
/// everything that needs a lock or the allocator (the strings, the arrays, the log, the tables) is
/// made or read before the fork, and the child gets it by value.
///
/// The child of a pane (`spawn_process` in spawn.rs) runs these steps, in the order of tmux 3.8
/// (`spawn_pane` of spawn.c), and no other:
///
/// 0. Only on Linux, in a build with the features `systemd` and `cgroups`: the child moves itself
///    into a new scope of the user manager of systemd (`CgroupRequest::run` in compat/systemd.rs).
///    It talks to the bus, reads `/dev/urandom` and allocates: this is the one exception to the
///    rule above. It
///    is safe because: the allocator of glibc is safe to use in the child of a fork (it has
///    handlers for the fork); the step reads no environment, because the request was made before
///    the fork (`CgroupRequest::prepare`, with the values that tmux 3.8 reads in the child: the
///    parent of the child is the server, and its environment is the one of the server); it takes no
///    lock of std or of retmux, except the one of the log, which it takes with `try_lock`
///    (`log_debug_child`: the line is left out if the lock is held); and the sockets and the files
///    of std have no lock that spans the process.
/// 1. `PWD` goes into the environment. 3.8 does it in the child, on the environment object that
///    the child owns, so no later step can see a difference: here it goes into the object before
///    the fork, and the array of the child is made from it.
/// 2. `tcgetattr` of descriptor 0 (an `ioctl`; no lock). The result is not an error, or the child
///    ends with `_exit(1)`.
/// 3. The `c_cc` bytes of the session, the erase byte (read from the options before the fork) and
///    `IUTF8` change the copy of the mode, then `tcsetattr` of descriptor 0 (an `ioctl`; no lock).
///    An error ends the child with `_exit(1)`. It uses the raw descriptor 0 and not
///    `std::io::stdin()`, which has a lock (`OnceLock` and a `Mutex`) and a buffer.
/// 4. `proc_clear_signals`: two `sigaction` calls, the delete of each signal event of the process
///    (`event_del` of libevent: it takes a lock only when threads are enabled for libevent with
///    `evthread_use_pthreads`, which this program never calls, and it makes no allocation; the list
///    of the events is a `RefCell` that only the thread that forked uses), then nine `sigaction`
///    calls. The process of the server is read before the fork.
/// 5. `closefrom(3)`: `close_range`, or, on a kernel that does not have it, a read of
///    `/proc/self/fd` with a buffer on the stack (no allocation).
/// 6. `sigprocmask`: back to the mask that the parent had before the fork (the parent blocked all the
///    signals for the fork, so no handler ran in the child until now, and step 4 has put the
///    default action on every signal that the process catches).
/// 7. `environ` is set to the array that was made before the fork (`ChildExec::run`), then `execvp`
///    or `execv` (the search in `PATH` reads the new `environ` and uses the stack of the child), and
///    if the program cannot run, `_exit(1)`.
///
/// Step 7 replaces 3.8's `environ_push` (`clearenv` and `setenv`, which take the lock of the
/// environment and allocate). 3.8 also calls `log_close` between steps 6 and 7: it is not here. In 3.8
/// it runs after `closefrom`, so its `fclose` can only flush to a descriptor that is closed (and the
/// log has no unwritten bytes, because every line ends with a newline and the log file is line
/// buffered). Here the log file is behind a `Mutex`, which the child must not take.
///
/// The child of a job (`job_child` in job_.rs) and the child of pipe-pane (`cmd_pipe_pane_child`)
/// follow the same rule, with a `ChildExec` that was made before the fork. The job child runs: the
/// signals (as step 4), `sigprocmask` (as step 6), `chdir` to the first directory that it can enter
/// (the job directory, the home directory, `/`; each has its own environment, with its own PWD),
/// the descriptors (`dup2`, `open` of `/dev/null`), `closefrom`, then the environment and the
/// program (`SHELL` for a command is already in the array). The child of pipe-pane runs: the signals,
/// `sigprocmask`, `setpgid`, the descriptors, `closefrom`, then the program with the environment
/// that the process has. Both are in the order of 3.8 (`job_run` of job.c, `cmd_pipe_pane_exec`),
/// except that the environment comes with the exec at the end, as in step 7.
///
/// The code that is not changed to this rule runs in the client process, before any thread can
/// start (`assert_one_thread` guards `server_start` and `client_main`, which are the only callers):
/// the fork of `daemon` (`server_fork_and_daemon`), and the shell of the client (`client_exec`).
/// There is no other thread that can hold a lock, so they can take the lock of the environment and
/// allocate.
pub(crate) fn fork() -> Result<Fork, Errno> {
    // SAFETY: fork takes no argument. The child runs only code that takes no lock and makes no
    // allocation until it runs a program (see above).
    match unsafe { libc::fork() } {
        -1 => Err(Errno::last()),
        0 => Ok(Fork::Child(ChildProcess(()))),
        pid => Ok(Fork::Parent(pid)),
    }
}

/// The two sides of `forkpty`.
pub(crate) enum ForkPty {
    /// In the parent: the pid of the child and the master side of the pseudo-terminal.
    Parent(libc::pid_t, OwnedFd),
    /// In the child, which has the other side of the pseudo-terminal as its standard descriptors.
    Child(ChildProcess),
}

/// Make a child process on a new pseudo-terminal of size `ws` (`forkpty` with no terminal
/// settings). `name` gets the name of the terminal.
pub(crate) fn forkpty(
    ws: &libc::winsize,
    name: Option<&mut [u8; crate::TTY_NAME_MAX]>,
) -> Result<ForkPty, Errno> {
    let mut master: libc::c_int = -1;
    let name = name.map_or(std::ptr::null_mut(), |name| name.as_mut_ptr().cast());
    // SAFETY: `master` is an int that lives for the call. `name` is null or has room for the name
    // of a terminal (the type has 32 bytes, and the name is shorter). The terminal settings are
    // not asked for (null), and the kernel only reads `ws`.
    let result = unsafe {
        libc::forkpty(
            &raw mut master,
            name,
            std::ptr::null_mut(),
            std::ptr::from_ref(ws).cast_mut(),
        )
    };
    match result {
        -1 => Err(Errno::last()),
        0 => Ok(ForkPty::Child(ChildProcess(()))),
        // SAFETY: forkpty made the master descriptor, and nothing else owns it.
        pid => Ok(ForkPty::Parent(pid, unsafe {
            OwnedFd::from_raw_fd(master)
        })),
    }
}

/// Make the process a daemon (`daemon`): it forks, the parent exits, and the child starts a new
/// session. The result is the child. `nochdir` keeps the current directory (else it is `/`), and
/// `noclose` keeps the standard descriptors (else they are `/dev/null`).
pub(crate) fn daemon(nochdir: bool, noclose: bool) -> Result<ChildProcess, Errno> {
    #[cfg(target_os = "linux")]
    {
        // SAFETY: daemon takes two ints and no pointer.
        if unsafe { libc::daemon(libc::c_int::from(nochdir), libc::c_int::from(noclose)) } == -1 {
            return Err(Errno::last());
        }
        Ok(ChildProcess(()))
    }
    // The libc crate has no `daemon` for macOS, where it is deprecated: the same steps by hand.
    #[cfg(not(target_os = "linux"))]
    {
        // SAFETY: fork takes no argument.
        match unsafe { libc::fork() } {
            -1 => return Err(Errno::last()),
            0 => (),
            // SAFETY: _exit takes an int and does not return.
            _ => unsafe { libc::_exit(0) },
        }
        // SAFETY: setsid takes no argument.
        if unsafe { libc::setsid() } == -1 {
            return Err(Errno::last());
        }
        if !nochdir {
            let _ = std::env::set_current_dir("/");
        }
        if !noclose && let Ok(null) = open(c"/dev/null", libc::O_RDWR, 0) {
            for std_fd in [StdFd::In, StdFd::Out, StdFd::Err] {
                let _ = dup2_std(std::os::fd::AsFd::as_fd(&null), std_fd);
            }
            // A descriptor that is 0, 1 or 2 is one of the standard ones: it stays open.
            if null.as_raw_fd() <= libc::STDERR_FILENO {
                std::mem::forget(null);
            }
        }
        Ok(ChildProcess(()))
    }
}

/// Close all the descriptors from `low` up (`closefrom`). It is for a child that is going to run
/// a program: no owner of a descriptor must use it after this call.
pub(crate) fn closefrom(low: libc::c_int) {
    #[cfg(target_os = "linux")]
    {
        unsafe extern "C" {
            fn closefrom(lowfd: libc::c_int);
        }
        // SAFETY: closefrom takes an int and no pointer. An error is not reported.
        unsafe { closefrom(low) };
    }
    #[cfg(not(target_os = "linux"))]
    {
        // SAFETY: getdtablesize takes no argument.
        let max = unsafe { libc::getdtablesize() };
        for fd in low..max {
            // SAFETY: close takes an int; a descriptor that is not open only gives an error,
            // which is not reported.
            unsafe { libc::close(fd) };
        }
    }
}

/// Make `dst` a copy of `src` (`dup2`).
pub(crate) fn dup2_std(src: BorrowedFd<'_>, dst: StdFd) -> Result<(), Errno> {
    // SAFETY: dup2 takes two ints and no pointer; the descriptor is open while it is borrowed.
    if unsafe { libc::dup2(src.as_raw_fd(), dst.number()) } == -1 {
        return Err(Errno::last());
    }
    Ok(())
}

/// Make this process the leader of a new process group (`setpgid` of 0 and 0).
pub(crate) fn setpgid_self() -> Result<(), Errno> {
    // SAFETY: setpgid takes two ints and no pointer.
    if unsafe { libc::setpgid(0, 0) } == -1 {
        return Err(Errno::last());
    }
    Ok(())
}

/// End the process at once, with no clean-up (`_exit`).
pub(crate) fn exit_now(status: libc::c_int) -> ! {
    // SAFETY: _exit takes an int and does not return.
    unsafe { libc::_exit(status) }
}

/// Make `path` the current directory of this process (`chdir`). It makes no allocation and takes no
/// lock, so a child between the fork and the exec can call it.
pub(crate) fn chdir(path: &std::ffi::CStr) -> Result<(), Errno> {
    // SAFETY: the path is a NUL-terminated string that lives for the call.
    if unsafe { libc::chdir(path.as_ptr()) } == -1 {
        return Err(Errno::last());
    }
    Ok(())
}

/// The program that a child runs when it has finished its set-up, with its arguments and its
/// environment, all made as C strings before the fork. The child then needs no allocation and no
/// lock to run it: it sets the environment of the process to the prepared array and runs the program.
///
/// Why: another thread of the parent can hold the lock of the allocator (or of the environment, or of
/// a Rust `Mutex`) at the moment of the fork. The child has only the thread that forked, so it would
/// wait for ever for a lock that nobody can release. A child that allocates, or that takes a lock,
/// is therefore not sound in a process that has threads (see `fork`).
pub(crate) struct ChildExec {
    /// The strings of the environment (`NAME=value`) that `envp` points to. Nothing reads this
    /// field: it keeps the strings alive.
    _env: Vec<std::ffi::CString>,
    /// Pointers to `env`, then a null pointer. They point into the heap buffers of the strings, so
    /// they stay valid when the struct moves.
    envp: Vec<*const u8>,
    file: std::ffi::CString,
    /// The arguments that `argp` points to (kept alive, as `_env`).
    _args: Vec<std::ffi::CString>,
    /// Pointers to `_args`, then a null pointer.
    argp: Vec<*const u8>,
    /// Look for the file in `PATH` of the new environment (`execvp`), or use it as it is (`execv`).
    search_path: bool,
    /// Set `environ` to `envp` before the exec; if not, the program gets the environment that the
    /// process has.
    set_environ: bool,
}

impl ChildExec {
    /// Prepare the run of `file` with the arguments `args` (the name of the program first), with the
    /// environment that the process has (it is not changed).
    pub(crate) fn inherit(
        file: std::ffi::CString,
        args: Vec<std::ffi::CString>,
        search_path: bool,
    ) -> ChildExec {
        let mut exec = ChildExec::new(&[], file, args, search_path);
        exec.set_environ = false;
        exec
    }

    /// Prepare the run of `file` with the arguments `args` (the name of the program first). The
    /// environment is `vars` and nothing else, as `clearenv` and then `setenv` of each pair would
    /// make it: a name or a value ends at its first NUL byte, a name that is empty or has an `=` is
    /// left out, and a name that comes twice has the last value, at the place of the first.
    pub(crate) fn new(
        vars: &[(&[u8], &[u8])],
        file: std::ffi::CString,
        args: Vec<std::ffi::CString>,
        search_path: bool,
    ) -> ChildExec {
        let mut env: Vec<std::ffi::CString> = Vec::with_capacity(vars.len());
        for (name, value) in vars {
            let (name, value) = (crate::until_nul(name), crate::until_nul(value));
            if name.is_empty() || name.contains(&b'=') {
                continue;
            }
            let mut text = Vec::with_capacity(name.len() + 1 + value.len());
            text.extend_from_slice(name);
            text.push(b'=');
            text.extend_from_slice(value);
            // The pieces have no NUL byte, so the conversion cannot fail.
            let entry = std::ffi::CString::new(text).unwrap_or_default();
            let old = env.iter().position(|old| {
                old.to_bytes()
                    .strip_prefix(name)
                    .is_some_and(|rest| rest.first() == Some(&b'='))
            });
            match old {
                Some(at) => env[at] = entry,
                None => env.push(entry),
            }
        }
        let mut envp: Vec<*const u8> = env.iter().map(|var| var.as_ptr().cast()).collect();
        envp.push(std::ptr::null());
        let mut argp: Vec<*const u8> = args.iter().map(|arg| arg.as_ptr().cast()).collect();
        argp.push(std::ptr::null());
        ChildExec {
            _env: env,
            envp,
            file,
            _args: args,
            argp,
            search_path,
            set_environ: true,
        }
    }

    /// Run the program in place of the child (`environ` is set to the prepared array, if it has one,
    /// then `execvp` or `execv`); if it cannot run, the child ends at once with status 1 (`_exit`).
    /// It makes no allocation and takes no lock. `child` is the proof that this is the child of a
    /// fork.
    pub(crate) fn run(&self, _child: &ChildProcess) -> ! {
        if self.set_environ {
            // SAFETY: the child has one thread (`_child` is the proof), so nothing else reads or
            // changes `environ`. The array and its strings belong to `self`, which lives until the
            // process ends or runs the program, and nothing changes them.
            unsafe { crate::libc::environ = self.envp.as_ptr().cast_mut().cast() };
        }
        // SAFETY: the file is a NUL-terminated string, and the argument list is a list of
        // NUL-terminated strings that ends with a null pointer; all of them belong to `self`.
        unsafe {
            if self.search_path {
                libc::execvp(self.file.as_ptr(), self.argp.as_ptr().cast());
            } else {
                libc::execv(self.file.as_ptr(), self.argp.as_ptr().cast());
            }
        }
        exit_now(1)
    }
}

/// The terminal mode of the standard input of this process (`tcgetattr` of descriptor 0), for a
/// child between the fork and the exec: it needs no lock, so it does not use `std::io::stdin()`.
pub(crate) fn tcgetattr_stdin() -> Result<libc::termios, Errno> {
    let mut tio = termios_zeroed();
    // SAFETY: tio is a termios that lives for the call, and the call writes it; descriptor 0 is a
    // number that the call checks, and it does not give ownership.
    if unsafe { libc::tcgetattr(libc::STDIN_FILENO, &raw mut tio) } != 0 {
        return Err(Errno::last());
    }
    Ok(tio)
}

/// Set the terminal mode of the standard input of this process (`tcsetattr` of descriptor 0). See
/// `tcgetattr_stdin`.
pub(crate) fn tcsetattr_stdin(action: libc::c_int, tio: &libc::termios) -> Result<(), Errno> {
    // SAFETY: tio is a termios that lives for the call, and the call only reads it; descriptor 0 is
    // a number that the call checks, and it does not give ownership.
    if unsafe { libc::tcsetattr(libc::STDIN_FILENO, action, &raw const *tio) } != 0 {
        return Err(Errno::last());
    }
    Ok(())
}

/// Make a private file from a template that ends in six `X` (`mkstemp`): the file is new, and only
/// the user can use it. The result is the open file and its path.
pub(crate) fn mkstemp(template: &[u8]) -> Result<(OwnedFd, Vec<u8>), Errno> {
    let mut path = std::ffi::CString::new(template)
        .map_err(|_| Errno(libc::EINVAL))?
        .into_bytes_with_nul();
    // SAFETY: `path` is a writable C string that ends in the six `X` that mkstemp wants (an
    // invalid template gives an error, and the call writes only inside the string).
    let fd = unsafe { libc::mkstemp(path.as_mut_ptr().cast()) };
    if fd == -1 {
        return Err(Errno::last());
    }
    path.pop();
    // SAFETY: mkstemp made the descriptor, and nothing else owns it.
    Ok((unsafe { OwnedFd::from_raw_fd(fd) }, path))
}

/// True once this process has started a thread (see `spawn_thread`).
static THREAD_STARTED: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// Start a thread (`std::thread::Builder::spawn`). Every thread of the process starts here, so the
/// process knows if it is single-threaded: the functions that change or read the state of the whole
/// process, that C does without a lock (the environment, the locale, the time zone), stop with a
/// panic once a thread was started, in place of a data race.
#[expect(
    clippy::disallowed_methods,
    reason = "this is the one place that starts a thread"
)]
pub(crate) fn spawn_thread<F, T>(
    name: Option<&str>,
    f: F,
) -> std::io::Result<std::thread::JoinHandle<T>>
where
    F: FnOnce() -> T + Send + 'static,
    T: Send + 'static,
{
    // The flag is set before the start, so a thread that is running always shows it.
    THREAD_STARTED.store(true, std::sync::atomic::Ordering::SeqCst);
    let mut builder = std::thread::Builder::new();
    if let Some(name) = name {
        builder = builder.name(name.to_owned());
    }
    builder.spawn(f)
}

/// Stop with a panic if this process has started a thread: `what` is the call that needs one
/// thread.
pub(crate) fn assert_one_thread(what: &str) {
    assert!(
        !THREAD_STARTED.load(std::sync::atomic::Ordering::SeqCst),
        "{what}: the process has started a thread"
    );
}

/// The strings of the environment of the process, as the C array `environ` holds them (`NAME=value`,
/// or any text). It is for the start of the process, before a thread starts: it stops with a panic
/// after that.
pub(crate) fn environ_entries() -> Vec<Vec<u8>> {
    assert_one_thread("environ_entries");
    let mut out = Vec::new();
    // SAFETY: `environ` is null or a list of C strings that ends with a null pointer. No thread was
    // started (the check above), and no code of the process calls `setenv` or `putenv` between
    // here and the end of the copy, so nothing changes the list or the strings while they are read.
    unsafe {
        let mut var = crate::libc::environ;
        while !var.is_null() && !(*var).is_null() {
            out.push(std::ffi::CStr::from_ptr((*var).cast()).to_bytes().to_vec());
            var = var.add(1);
        }
    }
    out
}

/// Set a variable of the environment of this process (`setenv`, with overwrite). It is for the
/// start of the process, before a thread starts: it stops with a panic after that. `name` and
/// `value` end at their first NUL byte, as C strings do; a name that is empty or has an `=` is not
/// set (`setenv` refuses it).
pub(crate) fn set_env(name: &[u8], value: &[u8]) {
    assert_one_thread("set_env");
    let (Ok(name), Ok(value)) = (
        std::ffi::CString::new(crate::until_nul(name)),
        std::ffi::CString::new(crate::until_nul(value)),
    ) else {
        return;
    };
    // SAFETY: both are NUL-terminated strings that live for the call (`setenv` copies them). No
    // thread was started (the check above), so no other code reads the environment. An error is
    // not reported.
    unsafe { libc::setenv(name.as_ptr(), value.as_ptr(), 1) };
}

/// Remove a variable from the environment of this process (`unsetenv`). It is for the start of the
/// process, before a thread starts: it stops with a panic after that. The name ends at its first
/// NUL byte.
pub(crate) fn unset_env(name: &[u8]) {
    assert_one_thread("unset_env");
    let Ok(name) = std::ffi::CString::new(crate::until_nul(name)) else {
        return;
    };
    // SAFETY: the name is a NUL-terminated string that lives for the call. No thread was started
    // (the check above), so no other code reads the environment. An error is not reported.
    unsafe { libc::unsetenv(name.as_ptr()) };
}

/// Set the locale of a category (`setlocale`) to the one that `locale` names ("" is the one of the
/// environment). The result is true if the system has that locale. It is for the start of the
/// process, before a thread starts: it stops with a panic after that.
pub(crate) fn set_locale(category: libc::c_int, locale: &std::ffi::CStr) -> bool {
    assert_one_thread("set_locale");
    // SAFETY: `locale` is a C string that lives for the call, and `setlocale` copies it. No thread
    // was started (the check above), so no other thread reads the locale.
    !unsafe { libc::setlocale(category, locale.as_ptr()) }.is_null()
}

/// The name of the character set of the locale of `LC_CTYPE` (`nl_langinfo` of `CODESET`), without
/// the NUL byte. It is for the start of the process, before a thread starts: it stops with a panic
/// after that.
pub(crate) fn codeset() -> Vec<u8> {
    assert_one_thread("codeset");
    // SAFETY: `nl_langinfo` gives a C string that stays valid until the next call of `setlocale` or
    // `nl_langinfo`, and it is copied at once. No thread was started (the check above).
    unsafe { c_string(libc::nl_langinfo(libc::CODESET).cast()) }
}

/// Read the time zone from the environment and the system files (`tzset`). It is for the start of
/// the process, before a thread starts: it stops with a panic after that.
pub(crate) fn tzset() {
    assert_one_thread("tzset");
    // SAFETY: `tzset` has no argument. No thread was started (the check above), so no other thread
    // changes the environment or uses the time zone while it runs.
    unsafe { crate::libc::tzset() }
}

/// The time in milliseconds from the monotonic clock (`clock_gettime`), or from the real-time
/// clock if the monotonic clock fails.
pub(crate) fn monotonic_ms() -> u64 {
    let mut ts = libc::timespec {
        tv_sec: 0,
        tv_nsec: 0,
    };
    // SAFETY: `ts` is valid for a write, and `clock_gettime` keeps no pointer.
    if unsafe { libc::clock_gettime(libc::CLOCK_MONOTONIC, &raw mut ts) } != 0 {
        // The result is not tested, as in C: `ts` stays zero if this call fails too.
        // SAFETY: as above.
        unsafe { libc::clock_gettime(libc::CLOCK_REALTIME, &raw mut ts) };
    }
    (ts.tv_sec as u64 * 1000) + (ts.tv_nsec as u64 / 1000000)
}

/// Give free memory of the heap back to the system (`malloc_trim` of glibc). It does nothing where
/// the C library has no such call.
pub(crate) fn malloc_trim() {
    #[cfg(not(target_os = "macos"))]
    // SAFETY: `malloc_trim` takes no pointer, and it does not change memory that the program uses.
    unsafe {
        libc::malloc_trim(0);
    }
}

/// Can the process run the file (`access` with `X_OK`)?
pub(crate) fn can_execute(path: &std::ffi::CStr) -> bool {
    // SAFETY: `path` is a C string that lives for the call, and `access` keeps no pointer.
    unsafe { libc::access(path.as_ptr(), libc::X_OK) == 0 }
}

/// Wait for a child process (`waitpid`). The result is the pid and the status of a child that
/// changed state, or `None` if `flags` has `WNOHANG` and no child changed state.
pub(crate) fn waitpid(
    pid: libc::pid_t,
    flags: libc::c_int,
) -> Result<Option<(libc::pid_t, libc::c_int)>, Errno> {
    let mut status: libc::c_int = 0;
    // SAFETY: status is an int that lives for the call, and the call writes one int to it.
    let found = unsafe { libc::waitpid(pid, &raw mut status, flags) };
    match found {
        -1 => Err(Errno::last()),
        0 => Ok(None),
        pid => Ok(Some((pid, status))),
    }
}

/// Send a signal to a process (`kill`).
pub(crate) fn kill(pid: libc::pid_t, sig: libc::c_int) -> Result<(), Errno> {
    // SAFETY: kill takes two ints and no pointer.
    if unsafe { libc::kill(pid, sig) } == -1 {
        return Err(Errno::last());
    }
    Ok(())
}

/// Send a signal to all the processes of a process group (`killpg`).
pub(crate) fn killpg(pgrp: libc::pid_t, sig: libc::c_int) -> Result<(), Errno> {
    // SAFETY: killpg takes two ints and no pointer.
    if unsafe { libc::killpg(pgrp, sig) } == -1 {
        return Err(Errno::last());
    }
    Ok(())
}

/// The text of a signal (`strsignal`), copied: the C function gives a buffer that the next call
/// can change.
pub(crate) fn strsignal(sig: libc::c_int) -> Vec<u8> {
    // SAFETY: strsignal takes an int. It gives null or a C string that stays valid until the next
    // call of strsignal; it is copied at once, and the server has one thread.
    let text = unsafe { libc::strsignal(sig) };
    if text.is_null() {
        return Vec::new();
    }
    // SAFETY: the text is not null, so it is a C string.
    unsafe { std::ffi::CStr::from_ptr(text) }
        .to_bytes()
        .to_vec()
}

/// What a signal does when it has no handler.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum SignalAction {
    /// The signal is dropped (`SIG_IGN`).
    Ignore,
    /// The signal has its default action (`SIG_DFL`).
    Default,
}

/// Set a signal to be ignored or to have its default action (`sigaction` with an empty mask and
/// the flag `SA_RESTART`).
pub(crate) fn sigaction(sig: libc::c_int, action: SignalAction) -> Result<(), Errno> {
    // SAFETY: an all-zero sigaction is valid: no handler, no flags and an empty mask.
    let mut sa: libc::sigaction = unsafe { std::mem::zeroed() };
    // SAFETY: sa_mask is a sigset_t that lives for the call.
    unsafe { libc::sigemptyset(&raw mut sa.sa_mask) };
    sa.sa_flags = libc::SA_RESTART;
    sa.sa_sigaction = match action {
        SignalAction::Ignore => libc::SIG_IGN,
        SignalAction::Default => libc::SIG_DFL,
    };
    // SAFETY: sa lives for the call, and the old action is not asked for (a null pointer).
    if unsafe { libc::sigaction(sig, &raw const sa, std::ptr::null_mut()) } != 0 {
        return Err(Errno::last());
    }
    Ok(())
}

/// A set of signals (`sigset_t`). The default is the empty set.
pub(crate) struct SignalMask(libc::sigset_t);

impl Default for SignalMask {
    fn default() -> SignalMask {
        let mut set = std::mem::MaybeUninit::<libc::sigset_t>::uninit();
        // SAFETY: sigemptyset sets the whole set through the pointer.
        unsafe { libc::sigemptyset(set.as_mut_ptr()) };
        // SAFETY: sigemptyset set the set just before.
        SignalMask(unsafe { set.assume_init() })
    }
}

/// Block all signals of this thread (`sigfillset` and `sigprocmask` with `SIG_BLOCK`). The result
/// is the mask that was set before.
pub(crate) fn sigprocmask_block_all() -> Result<SignalMask, Errno> {
    let mut all = SignalMask::default();
    // SAFETY: the set is a sigset_t that lives for the call.
    unsafe { libc::sigfillset(&raw mut all.0) };
    let mut old = SignalMask::default();
    // SAFETY: both sets are sigset_t that live for the call, and the kernel only reads the first
    // and writes the second.
    if unsafe { libc::sigprocmask(libc::SIG_BLOCK, &raw const all.0, &raw mut old.0) } != 0 {
        return Err(Errno::last());
    }
    Ok(old)
}

/// Set the mask of blocked signals of this thread to `mask` (`sigprocmask` with `SIG_SETMASK`).
pub(crate) fn sigprocmask_set(mask: &SignalMask) -> Result<(), Errno> {
    // SAFETY: the set is a sigset_t that lives for the call, and the old mask is not asked for (a
    // null pointer).
    if unsafe { libc::sigprocmask(libc::SIG_SETMASK, &raw const mask.0, std::ptr::null_mut()) } != 0
    {
        return Err(Errno::last());
    }
    Ok(())
}

/// Take one connection from the queue of a listening socket (`accept`, with no address asked for).
/// The new descriptor is not close-on-exec and not non-blocking, as `accept` gives it.
pub(crate) fn accept(sock: BorrowedFd<'_>) -> Result<OwnedFd, Errno> {
    // SAFETY: null pointers for the address and its length ask for no address; the descriptor is
    // open while it is borrowed.
    let fd = unsafe { libc::accept(sock.as_raw_fd(), std::ptr::null_mut(), std::ptr::null_mut()) };
    if fd == -1 {
        return Err(Errno::last());
    }
    // SAFETY: accept made the descriptor, and nothing else owns it.
    Ok(unsafe { OwnedFd::from_raw_fd(fd) })
}

/// A new Unix stream socket (`socket` of `AF_UNIX`, `SOCK_STREAM`, protocol 0).
pub(crate) fn socket_unix_stream() -> Result<OwnedFd, Errno> {
    // SAFETY: socket takes three ints and no pointer.
    let fd = unsafe { libc::socket(libc::AF_UNIX, libc::SOCK_STREAM, 0) };
    if fd == -1 {
        return Err(Errno::last());
    }
    // SAFETY: socket made the descriptor, and nothing else owns it.
    Ok(unsafe { OwnedFd::from_raw_fd(fd) })
}

/// The address of a Unix socket (`sockaddr_un`).
pub(crate) struct UnixAddr(libc::sockaddr_un);

impl UnixAddr {
    /// The address of the socket at `path`, which ends at its first NUL byte. `ENAMETOOLONG` if
    /// the path does not fit in the address with its NUL byte.
    pub(crate) fn new(path: &[u8]) -> Result<UnixAddr, Errno> {
        let path = crate::until_nul(path);
        // SAFETY: an all-zero sockaddr_un is valid: family 0 and a path of NUL bytes.
        let mut sa: libc::sockaddr_un = unsafe { std::mem::zeroed() };
        sa.sun_family = libc::AF_UNIX as libc::sa_family_t;
        if path.len() >= sa.sun_path.len() {
            return Err(Errno(libc::ENAMETOOLONG));
        }
        for (to, from) in sa.sun_path.iter_mut().zip(path) {
            *to = *from as _;
        }
        Ok(UnixAddr(sa))
    }
}

/// Connect a socket to a Unix socket (`connect`, with the size of a whole `sockaddr_un`).
pub(crate) fn connect(sock: BorrowedFd<'_>, addr: &UnixAddr) -> Result<(), Errno> {
    // SAFETY: the address is a sockaddr_un that lives for the call, and the length is its size;
    // the descriptor is open while it is borrowed.
    let rc = unsafe {
        libc::connect(
            sock.as_raw_fd(),
            (&raw const addr.0).cast(),
            size_of::<libc::sockaddr_un>() as libc::socklen_t,
        )
    };
    if rc == -1 {
        return Err(Errno::last());
    }
    Ok(())
}

/// Open a file (`open`). The descriptor is not close-on-exec unless `flags` says so.
pub(crate) fn open(
    path: &std::ffi::CStr,
    flags: libc::c_int,
    mode: libc::mode_t,
) -> Result<OwnedFd, Errno> {
    // SAFETY: the path is a NUL-terminated string that lives for the call; the mode is passed as
    // an unsigned int, as a variadic argument needs.
    let fd = unsafe { libc::open(path.as_ptr(), flags, libc::c_uint::from(mode)) };
    if fd == -1 {
        return Err(Errno::last());
    }
    // SAFETY: open made the descriptor, and nothing else owns it.
    Ok(unsafe { OwnedFd::from_raw_fd(fd) })
}

/// Lock or unlock a file (`flock`). `op` is `LOCK_EX`, `LOCK_SH` or `LOCK_UN`, with `LOCK_NB`
/// not to wait.
pub(crate) fn flock(fd: BorrowedFd<'_>, op: libc::c_int) -> Result<(), Errno> {
    // SAFETY: flock takes two ints and no pointer; the descriptor is open while it is borrowed.
    if unsafe { libc::flock(fd.as_raw_fd(), op) } == -1 {
        return Err(Errno::last());
    }
    Ok(())
}

/// Remove a name from the file system (`unlink`).
pub(crate) fn unlink(path: &std::ffi::CStr) -> Result<(), Errno> {
    // SAFETY: the path is a NUL-terminated string that lives for the call.
    if unsafe { libc::unlink(path.as_ptr()) } == -1 {
        return Err(Errno::last());
    }
    Ok(())
}

/// Close a descriptor (`close`). An error is not reported: the descriptor can be closed already
/// (a child that closed every descriptor), and a caller can do nothing else. The owner of `fd`
/// is gone, so the standard library does not close it a second time and does not stop on it.
pub(crate) fn close(fd: OwnedFd) {
    let raw = fd.into_raw_fd();
    // SAFETY: `raw` is not owned by anything now, so this is the only close of it.
    unsafe { libc::close(raw) };
}

/// Close a descriptor and give the error of `close`, if any. The owner of `fd` is gone, as for
/// `close`.
pub(crate) fn close_checked(fd: OwnedFd) -> Result<(), Errno> {
    let raw = fd.into_raw_fd();
    // SAFETY: `raw` is not owned by anything now, so this is the only close of it.
    if unsafe { libc::close(raw) } != 0 {
        return Err(Errno::last());
    }
    Ok(())
}

/// One of the three standard descriptors of the process.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum StdFd {
    In,
    Out,
    Err,
}

impl StdFd {
    fn number(self) -> libc::c_int {
        match self {
            StdFd::In => libc::STDIN_FILENO,
            StdFd::Out => libc::STDOUT_FILENO,
            StdFd::Err => libc::STDERR_FILENO,
        }
    }
}

/// Make a copy of a standard descriptor (`dup`). The copy is not close-on-exec.
pub(crate) fn dup_std(fd: StdFd) -> Result<OwnedFd, Errno> {
    // SAFETY: dup takes an int and no pointer.
    let copy = unsafe { libc::dup(fd.number()) };
    if copy == -1 {
        return Err(Errno::last());
    }
    // SAFETY: dup made the descriptor, and nothing else owns it.
    Ok(unsafe { OwnedFd::from_raw_fd(copy) })
}

/// Close a standard descriptor of the process (`close`). An error is not reported. The process
/// has no owner for these descriptors, so nothing closes them a second time.
pub(crate) fn close_std(fd: StdFd) {
    // SAFETY: close takes an int and no pointer.
    unsafe { libc::close(fd.number()) };
}

/// The user id of the process (`getuid`).
pub(crate) fn getuid() -> libc::uid_t {
    // SAFETY: getuid takes no argument and cannot fail.
    unsafe { libc::getuid() }
}

/// Set the file creation mask and give the old one (`umask`).
pub(crate) fn umask(mask: libc::mode_t) -> libc::mode_t {
    // SAFETY: umask takes a mode and cannot fail.
    unsafe { libc::umask(mask) }
}

/// Give a socket the address `addr` (`bind`, with the size of a whole `sockaddr_un`).
pub(crate) fn bind(sock: BorrowedFd<'_>, addr: &UnixAddr) -> Result<(), Errno> {
    // SAFETY: the address is a sockaddr_un that lives for the call, and the length is its size;
    // the descriptor is open while it is borrowed.
    let rc = unsafe {
        libc::bind(
            sock.as_raw_fd(),
            (&raw const addr.0).cast(),
            size_of::<libc::sockaddr_un>() as libc::socklen_t,
        )
    };
    if rc == -1 {
        return Err(Errno::last());
    }
    Ok(())
}

/// Make a bound socket take connections (`listen`) with a queue of `backlog` connections.
pub(crate) fn listen(sock: BorrowedFd<'_>, backlog: libc::c_int) -> Result<(), Errno> {
    // SAFETY: listen takes two ints and no pointer; the descriptor is open while it is borrowed.
    if unsafe { libc::listen(sock.as_raw_fd(), backlog) } == -1 {
        return Err(Errno::last());
    }
    Ok(())
}

/// Run a command with the shell and wait for it (`system`). The result is the wait status, or -1
/// if the shell could not be started.
pub(crate) fn system(command: &std::ffi::CStr) -> libc::c_int {
    // SAFETY: the command is a NUL-terminated string that lives for the call.
    unsafe { libc::system(command.as_ptr()) }
}

/// Run a program in place of this process (`execve`): `path` is the file (no search in `PATH`),
/// `args` is the list of arguments with the name of the program first, and `env` is the list of
/// `NAME=value` strings of the new environment (the environment of this process does not change).
/// It returns only when the program could not be run, and the result is the errno.
pub(crate) fn execve(
    path: &std::ffi::CStr,
    args: &[&std::ffi::CStr],
    env: &[std::ffi::CString],
) -> Errno {
    let mut argv: Vec<_> = args.iter().map(|arg| arg.as_ptr()).collect();
    argv.push(std::ptr::null());
    let mut envp: Vec<_> = env.iter().map(|var| var.as_ptr()).collect();
    envp.push(std::ptr::null());
    // SAFETY: the path is a NUL-terminated string, and argv and envp are lists of NUL-terminated
    // strings that end with a null pointer; the strings live for the call.
    unsafe { libc::execve(path.as_ptr(), argv.as_ptr(), envp.as_ptr()) };
    Errno::last()
}

/// An all-zero `termios`: a plain set of numbers that has no meaning until it is filled.
pub(crate) fn termios_zeroed() -> libc::termios {
    // SAFETY: termios is a plain C struct of integers and an array of integers, so all zero bits
    // are a valid value.
    unsafe { std::mem::zeroed() }
}

/// The mode of the terminal of a file descriptor (`tcgetattr`).
pub(crate) fn tcgetattr(fd: BorrowedFd<'_>) -> Result<libc::termios, Errno> {
    let mut tio = termios_zeroed();
    // SAFETY: tio is a termios that lives for the call, and the call writes it; the descriptor is
    // open while it is borrowed.
    if unsafe { libc::tcgetattr(fd.as_raw_fd(), &raw mut tio) } != 0 {
        return Err(Errno::last());
    }
    Ok(tio)
}

/// Set the mode of the terminal of a file descriptor (`tcsetattr`). `action` is `TCSANOW`,
/// `TCSADRAIN` or `TCSAFLUSH`.
pub(crate) fn tcsetattr(
    fd: BorrowedFd<'_>,
    action: libc::c_int,
    tio: &libc::termios,
) -> Result<(), Errno> {
    // SAFETY: tio is a termios that lives for the call, and the call only reads it; the
    // descriptor is open while it is borrowed.
    if unsafe { libc::tcsetattr(fd.as_raw_fd(), action, &raw const *tio) } != 0 {
        return Err(Errno::last());
    }
    Ok(())
}

/// Is the file descriptor a terminal (`isatty`)?
pub(crate) fn isatty(fd: BorrowedFd<'_>) -> bool {
    // SAFETY: isatty takes an int and no pointer; the descriptor is open while it is borrowed.
    unsafe { libc::isatty(fd.as_raw_fd()) != 0 }
}

/// The size of the terminal of a file descriptor (`ioctl` `TIOCGWINSZ`).
pub(crate) fn tiocgwinsz(fd: BorrowedFd<'_>) -> Result<libc::winsize, Errno> {
    let mut ws = libc::winsize {
        ws_row: 0,
        ws_col: 0,
        ws_xpixel: 0,
        ws_ypixel: 0,
    };
    // SAFETY: TIOCGWINSZ writes one winsize through the pointer, and ws is a winsize that lives for
    // the call; the descriptor is open while it is borrowed.
    if unsafe { libc::ioctl(fd.as_raw_fd(), libc::TIOCGWINSZ, &raw mut ws) } == -1 {
        return Err(Errno::last());
    }
    Ok(ws)
}

/// Set the size of the terminal of a file descriptor (`ioctl` `TIOCSWINSZ`).
pub(crate) fn tiocswinsz(fd: BorrowedFd<'_>, ws: &libc::winsize) -> Result<(), Errno> {
    // SAFETY: TIOCSWINSZ reads one winsize through the pointer, and ws lives for the call; the
    // descriptor is open while it is borrowed.
    if unsafe { libc::ioctl(fd.as_raw_fd(), libc::TIOCSWINSZ, std::ptr::from_ref(ws)) } == -1 {
        return Err(Errno::last());
    }
    Ok(())
}

/// The number of bytes that wait to be read from a file descriptor (`ioctl` `FIONREAD`).
pub(crate) fn fionread(fd: BorrowedFd<'_>) -> Result<libc::c_int, Errno> {
    let mut n: libc::c_int = 0;
    // SAFETY: FIONREAD writes one int through the pointer, and `n` lives for the call; the
    // descriptor is open while it is borrowed.
    if unsafe { libc::ioctl(fd.as_raw_fd(), libc::FIONREAD, &raw mut n) } == -1 {
        return Err(Errno::last());
    }
    Ok(n)
}

/// Shut down the write side of a socket (`shutdown` with `SHUT_WR`).
pub(crate) fn shutdown_write(sock: BorrowedFd<'_>) -> Result<(), Errno> {
    // SAFETY: shutdown takes two ints and no pointer; the descriptor is open while it is borrowed.
    if unsafe { libc::shutdown(sock.as_raw_fd(), libc::SHUT_WR) } == -1 {
        return Err(Errno::last());
    }
    Ok(())
}

/// Write bytes to a file descriptor (`write`). The result is the number of bytes written, which
/// can be less than the length of `data`.
pub(crate) fn write(fd: BorrowedFd<'_>, data: &[u8]) -> Result<usize, Errno> {
    // SAFETY: the pointer and the length are those of `data`, which is valid for reads for the
    // call; the descriptor is open while it is borrowed.
    let n = unsafe { libc::write(fd.as_raw_fd(), data.as_ptr().cast(), data.len()) };
    if n == -1 {
        return Err(Errno::last());
    }
    Ok(n as usize)
}

/// Throw away the data that was written to the terminal of a file descriptor and not sent
/// (`tcflush`). `queue` is `TCIFLUSH`, `TCOFLUSH` or `TCIOFLUSH`.
pub(crate) fn tcflush(fd: BorrowedFd<'_>, queue: libc::c_int) -> Result<(), Errno> {
    // SAFETY: tcflush takes two ints and no pointer; the descriptor is open while it is borrowed.
    if unsafe { libc::tcflush(fd.as_raw_fd(), queue) } != 0 {
        return Err(Errno::last());
    }
    Ok(())
}

/// Make a mode raw (`cfmakeraw`): the fields that it changes are the ones of the C function.
pub(crate) fn cfmakeraw(tio: &mut libc::termios) {
    // SAFETY: tio is a termios that lives for the call, and the call changes it.
    unsafe { libc::cfmakeraw(&raw mut *tio) };
}

/// The input speed of a mode (`cfgetispeed`).
pub(crate) fn cfgetispeed(tio: &libc::termios) -> libc::speed_t {
    // SAFETY: tio is a termios that lives for the call, and the call only reads it.
    unsafe { libc::cfgetispeed(&raw const *tio) }
}

/// The output speed of a mode (`cfgetospeed`).
pub(crate) fn cfgetospeed(tio: &libc::termios) -> libc::speed_t {
    // SAFETY: tio is a termios that lives for the call, and the call only reads it.
    unsafe { libc::cfgetospeed(&raw const *tio) }
}

/// Set the input speed of a mode (`cfsetispeed`).
pub(crate) fn cfsetispeed(tio: &mut libc::termios, speed: libc::speed_t) -> Result<(), Errno> {
    // SAFETY: tio is a termios that lives for the call, and the call changes it.
    if unsafe { libc::cfsetispeed(&raw mut *tio, speed) } != 0 {
        return Err(Errno::last());
    }
    Ok(())
}

/// Set the output speed of a mode (`cfsetospeed`).
pub(crate) fn cfsetospeed(tio: &mut libc::termios, speed: libc::speed_t) -> Result<(), Errno> {
    // SAFETY: tio is a termios that lives for the call, and the call changes it.
    if unsafe { libc::cfsetospeed(&raw mut *tio, speed) } != 0 {
        return Err(Errno::last());
    }
    Ok(())
}

/// The size of the control message that carries one file descriptor.
// SAFETY: CMSG_SPACE only does arithmetic on its argument.
const ONE_FD_SPACE: usize = unsafe { libc::CMSG_SPACE(size_of::<libc::c_int>() as u32) } as usize;

/// The buffer of the control message of one file descriptor (a union, so that it is aligned for
/// `cmsghdr`).
#[repr(C)]
union OneFdControl {
    _align: libc::cmsghdr,
    bytes: [u8; ONE_FD_SPACE],
}

impl OneFdControl {
    fn new() -> OneFdControl {
        OneFdControl {
            bytes: [0; ONE_FD_SPACE],
        }
    }
}

/// An empty `msghdr`.
fn empty_msghdr() -> libc::msghdr {
    // SAFETY: an all-zero msghdr is valid: null pointers and zero lengths.
    unsafe { std::mem::zeroed() }
}

/// Send the bytes of `iov` on a socket, with at most one file descriptor in the control message
/// (`sendmsg` with flags 0). The result is the number of bytes sent. The descriptor is not closed.
pub(crate) fn sendmsg(
    sock: BorrowedFd<'_>,
    iov: &[IoSlice<'_>],
    fd: Option<BorrowedFd<'_>>,
) -> Result<usize, Errno> {
    let mut control = OneFdControl::new();
    let mut msg = empty_msghdr();
    // IoSlice has the layout of iovec on Unix.
    msg.msg_iov = iov.as_ptr().cast_mut().cast();
    msg.msg_iovlen = iov.len() as _;
    if let Some(fd) = fd {
        msg.msg_control = (&raw mut control).cast();
        msg.msg_controllen = ONE_FD_SPACE as _;
        // SAFETY: msg_control points to ONE_FD_SPACE bytes, aligned for cmsghdr, and msg_controllen
        // is that size, so the first header exists.
        let cmsg = unsafe { libc::CMSG_FIRSTHDR(&raw const msg) };
        // SAFETY: cmsg points to the header at the start of the control buffer, which has room
        // for the header and one int.
        unsafe {
            (*cmsg).cmsg_len = libc::CMSG_LEN(size_of::<libc::c_int>() as u32) as _;
            (*cmsg).cmsg_level = libc::SOL_SOCKET;
            (*cmsg).cmsg_type = libc::SCM_RIGHTS;
        }
        // SAFETY: the data of the header is inside the control buffer, with room for one int.
        let data = unsafe { libc::CMSG_DATA(cmsg) };
        // SAFETY: as above; the data of a header can be unaligned for an int in general.
        unsafe { data.cast::<libc::c_int>().write_unaligned(fd.as_raw_fd()) };
    }
    // SAFETY: msg points to the slices of iov and to the control buffer, which all live until the
    // call returns, and the kernel only reads them.
    let n = unsafe { libc::sendmsg(sock.as_raw_fd(), &raw const msg, 0) };
    if n == -1 {
        return Err(Errno::last());
    }
    Ok(n as usize)
}

/// Read bytes from a socket into `buf`, with room for one file descriptor in the control message
/// (`recvmsg` with flags 0). The result is the number of bytes read (0 at the end of the stream)
/// and the first descriptor that came with them. Another descriptor that came with them is
/// closed.
pub(crate) fn recvmsg(
    sock: BorrowedFd<'_>,
    buf: &mut [u8],
) -> Result<(usize, Option<OwnedFd>), Errno> {
    let mut control = OneFdControl::new();
    let mut iov = libc::iovec {
        iov_base: buf.as_mut_ptr().cast(),
        iov_len: buf.len(),
    };
    let mut msg = empty_msghdr();
    msg.msg_iov = &raw mut iov;
    msg.msg_iovlen = 1;
    msg.msg_control = (&raw mut control).cast();
    msg.msg_controllen = ONE_FD_SPACE as _;
    // SAFETY: msg points to iov, which points to buf, and to the control buffer, which all live
    // until the call returns; the lengths are the sizes of the buffers.
    let n = unsafe { libc::recvmsg(sock.as_raw_fd(), &raw mut msg, 0) };
    if n == -1 {
        return Err(Errno::last());
    }
    Ok((n as usize, first_received_fd(&msg)))
}

/// The first descriptor in the control messages of a received message. The others are closed.
fn first_received_fd(msg: &libc::msghdr) -> Option<OwnedFd> {
    let mut first = None;
    // SAFETY: msg was filled by recvmsg, so its control data is valid for msg_controllen bytes.
    let mut cmsg = unsafe { libc::CMSG_FIRSTHDR(msg) };
    while !cmsg.is_null() {
        // SAFETY: cmsg is not null and points to a header inside the control data.
        let (level, kind, len) =
            unsafe { ((*cmsg).cmsg_level, (*cmsg).cmsg_type, (*cmsg).cmsg_len) };
        if level == libc::SOL_SOCKET && kind == libc::SCM_RIGHTS {
            // SAFETY: the data of a header is inside the control data.
            let data = unsafe { libc::CMSG_DATA(cmsg) };
            // SAFETY: CMSG_LEN(0) is the size of the header with its padding.
            let header = unsafe { libc::CMSG_LEN(0) } as usize;
            let len: usize = len as _;
            for i in 0..len.saturating_sub(header) / size_of::<libc::c_int>() {
                // SAFETY: cmsg_len counts the ints that follow the header.
                let raw = unsafe { data.cast::<libc::c_int>().add(i).read_unaligned() };
                // SAFETY: the kernel made this descriptor for this message and nothing else
                // owns it.
                let owned = unsafe { OwnedFd::from_raw_fd(raw) };
                first.get_or_insert(owned);
            }
        }
        // SAFETY: cmsg points to a header inside the control data of msg.
        cmsg = unsafe { libc::CMSG_NXTHDR(msg, cmsg) };
    }
    first
}

/// The fields of `uname` that the log and the bar show, as bytes without the NUL byte.
#[derive(Debug, Default, PartialEq, Eq)]
pub(crate) struct Uname {
    pub(crate) sysname: Vec<u8>,
    pub(crate) release: Vec<u8>,
    pub(crate) version: Vec<u8>,
    pub(crate) machine: Vec<u8>,
}

/// The name, the release and the version of the operating system (`uname`).
pub(crate) fn uname() -> Result<Uname, Errno> {
    let mut name = std::mem::MaybeUninit::<libc::utsname>::zeroed();
    // SAFETY: uname writes one utsname through the pointer, and `name` has room for one.
    if unsafe { libc::uname(name.as_mut_ptr()) } == -1 {
        return Err(Errno::last());
    }
    // SAFETY: the memory was zeroed, which is a valid utsname (arrays of integers), and uname
    // wrote into it.
    let name = unsafe { name.assume_init() };
    // A field is a C string: it ends at the first NUL byte, or at the end of the array. The type
    // of its characters is `i8` or `u8` as the platform says.
    fn text(field: &[impl Copy + Into<i64>]) -> Vec<u8> {
        field
            .iter()
            .map(|&c| c.into())
            .take_while(|&c| c != 0)
            .map(|c| c as u8)
            .collect()
    }
    Ok(Uname {
        sysname: text(&name.sysname),
        release: text(&name.release),
        version: text(&name.version),
        machine: text(&name.machine),
    })
}

/// Set the title of the process from the name of the process and the path of the socket
/// (`setproctitle` of the form `%s (%s)`; a missing path is written as `(null)`).
pub(crate) fn setproctitle(name: &std::ffi::CStr, socket_path: Option<&std::ffi::CStr>) {
    // SAFETY: `name` is a C string, and the path is a C string or null, for the whole call. The
    // call keeps neither.
    unsafe {
        crate::compat::setproctitle_(
            c"%s (%s)".as_ptr().cast(),
            name.as_ptr().cast(),
            socket_path.map_or(std::ptr::null(), |path| path.as_ptr().cast()),
        );
    }
}

/// The version of libevent (`event_get_version`), without the NUL byte.
pub(crate) fn event_version() -> Vec<u8> {
    // SAFETY: the call takes no argument and gives a C string that libevent owns and never frees,
    // or null.
    unsafe { c_string(crate::event_::event_get_version()) }
}

/// The name of the method that libevent uses (`event_get_method`), without the NUL byte. It needs
/// the base of libevent that `event_init` made.
pub(crate) fn event_method() -> Vec<u8> {
    // SAFETY: as for `event_version`; the base of libevent is made first.
    unsafe { c_string(crate::event_::event_get_method()) }
}

/// The bytes of a C string, or none for null.
///
/// # Safety
/// `ptr` is null or a C string that is valid for the call.
unsafe fn c_string(ptr: *const u8) -> Vec<u8> {
    if ptr.is_null() {
        return Vec::new();
    }
    // SAFETY: as the caller says.
    unsafe { std::ffi::CStr::from_ptr(ptr.cast()) }
        .to_bytes()
        .to_vec()
}

/// The version of utf8proc (`utf8proc_version`), without the NUL byte.
#[cfg(feature = "utf8proc")]
pub(crate) fn utf8proc_version() -> Vec<u8> {
    unsafe extern "C" {
        fn utf8proc_version() -> *const u8;
    }
    // SAFETY: the call takes no argument and gives a C string that the library owns.
    unsafe { c_string(utf8proc_version()) }
}

/// Run one pass of the event loop of libevent (`event_loop` with `EVLOOP_ONCE`): it waits for an
/// event and runs the callbacks of the events that are ready. The result is 0, or -1 for an error
/// (C callers ignore it).
pub(crate) fn event_loop_once() -> libc::c_int {
    // SAFETY: event_loop takes no pointer. Each callback that it runs was set by the code that
    // added its event, and that code vouched for the argument of the callback.
    unsafe { crate::event_::event_loop(crate::event_::EVLOOP_ONCE) }
}

/// The two ends of a new pseudo-terminal, for tests: the master and the slave.
#[cfg(test)]
pub(crate) fn openpty() -> (OwnedFd, OwnedFd) {
    let (mut master, mut slave) = (-1, -1);
    // SAFETY: the two ints live for the call, and the null pointers ask for no name, mode or
    // size.
    let rc = unsafe {
        libc::openpty(
            &raw mut master,
            &raw mut slave,
            std::ptr::null_mut(),
            std::ptr::null_mut(),
            std::ptr::null_mut(),
        )
    };
    assert_eq!(rc, 0);
    // SAFETY: openpty made the two descriptors, and nothing else owns them.
    unsafe { (OwnedFd::from_raw_fd(master), OwnedFd::from_raw_fd(slave)) }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{Read, Write};
    use std::os::fd::AsFd;

    #[test]
    fn the_prepared_environment_is_what_setenv_would_make() {
        let vars: [(&[u8], &[u8]); 6] = [
            (b"A", b"1"),
            (b"", b"no name"),
            (b"B=C", b"has an equal sign"),
            (b"D", b"cut\0here"),
            (b"A", b"2"),
            (b"E", b""),
        ];
        let exec = ChildExec::new(
            &vars,
            c"/bin/true".to_owned(),
            vec![c"true".to_owned()],
            false,
        );
        // SAFETY: each pointer before the null one points to a string that `exec` owns.
        let env: Vec<&[u8]> = exec.envp[..exec.envp.len() - 1]
            .iter()
            .map(|&var| unsafe { std::ffi::CStr::from_ptr(var.cast()) }.to_bytes())
            .collect();
        // The old value of A is replaced where it was, and the empty name and the name with = are out.
        assert_eq!(env, [&b"A=2"[..], b"D=cut", b"E="]);
        assert_eq!(exec.envp.len(), 4);
        assert!(exec.envp[3].is_null());
        assert_eq!(exec.argp.len(), 2);
        assert!(exec.argp[1].is_null());
    }

    #[test]
    fn a_program_that_inherits_the_environment_does_not_set_it() {
        let exec = ChildExec::inherit(c"/bin/true".to_owned(), vec![c"true".to_owned()], false);
        assert!(!exec.set_environ);
        assert_eq!(exec.argp.len(), 2);
        assert!(exec.argp[1].is_null());
    }

    #[test]
    fn chdir_gives_the_errno_of_a_directory_that_is_not_there() {
        assert_eq!(chdir(c"/nonexistent/dir"), Err(Errno(libc::ENOENT)));
    }

    #[test]
    fn mkstemp_makes_a_private_new_file_and_gives_its_path() {
        let (fd, path) = mkstemp(b"/tmp/retmux-mkstemp.XXXXXX").unwrap();
        assert!(path.starts_with(b"/tmp/retmux-mkstemp."));
        assert!(!path.ends_with(b"XXXXXX"));
        let path = std::path::PathBuf::from(
            <std::ffi::OsString as std::os::unix::ffi::OsStringExt>::from_vec(path),
        );
        let mode = std::os::unix::fs::PermissionsExt::mode(
            &std::fs::metadata(&path).unwrap().permissions(),
        );
        assert_eq!(mode & 0o777, 0o600);
        drop(fd);
        std::fs::remove_file(&path).unwrap();
    }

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
    fn close_ends_the_write_side_of_a_pipe() {
        let (mut read, write) = std::io::pipe().unwrap();
        close(OwnedFd::from(write));
        // The reader sees the end of the file, so the descriptor is closed.
        assert_eq!(read.read(&mut [0u8; 4]).unwrap(), 0);
    }

    #[test]
    fn a_pipe_has_no_foreground_process_group() {
        let (read, _write) = std::io::pipe().unwrap();
        assert_eq!(tcgetpgrp(read.as_fd()), Err(Errno(libc::ENOTTY)));
        #[cfg(target_os = "linux")]
        assert_eq!(tiocgsid(read.as_fd()), Err(Errno(libc::ENOTTY)));
    }

    #[test]
    fn fionread_counts_the_bytes_that_wait_in_a_pipe() {
        let (read, mut write) = std::io::pipe().unwrap();
        assert_eq!(fionread(read.as_fd()), Ok(0));
        write.write_all(b"abc").unwrap();
        assert_eq!(fionread(read.as_fd()), Ok(3));
    }

    #[test]
    fn a_fifo_is_made_once() {
        let dir = std::env::temp_dir().join(format!("retmux-sys-fifo-{}", std::process::id()));
        let path = std::ffi::CString::new(dir.as_os_str().as_encoded_bytes()).unwrap();
        mkfifo(&path, 0o600).unwrap();
        assert_eq!(mkfifo(&path, 0o600), Err(Errno(libc::EEXIST)));
        std::fs::remove_file(&dir).unwrap();
    }

    // The flag only goes from false to true, so this holds in any order of the tests.
    #[test]
    fn a_thread_start_makes_the_one_thread_check_fail() {
        spawn_thread(Some("sys-test"), || 7)
            .unwrap()
            .join()
            .unwrap();
        let result = std::panic::catch_unwind(|| assert_one_thread("a test"));
        assert!(result.is_err());
        // The calls that change the environment stop before they change it.
        assert!(std::panic::catch_unwind(|| set_env(b"RETMUX_SYS_TEST", b"1")).is_err());
        assert!(std::panic::catch_unwind(|| unset_env(b"PATH")).is_err());
        assert!(std::env::var_os("RETMUX_SYS_TEST").is_none());
        assert!(std::env::var_os("PATH").is_some());
    }

    #[test]
    fn a_shell_can_be_run_and_a_data_file_cannot() {
        assert!(can_execute(c"/bin/sh"));
        assert!(!can_execute(c"/etc/passwd"));
        assert!(!can_execute(c"/nonexistent/sh"));
    }

    #[test]
    fn the_monotonic_clock_does_not_go_back() {
        let first = monotonic_ms();
        assert!(first > 0);
        assert!(monotonic_ms() >= first);
    }

    #[test]
    fn the_page_size_is_a_power_of_two() {
        let page = page_size().unwrap();
        assert!(page >= 512 && page.is_power_of_two());
    }

    #[test]
    fn every_address_of_an_interface_has_a_name() {
        assert!(ipv4_addresses().iter().all(|(name, _)| !name.is_empty()));
    }

    #[test]
    fn the_loopback_address_is_in_the_list() {
        let loopback = std::net::Ipv4Addr::LOCALHOST;
        assert!(
            ipv4_addresses()
                .iter()
                .any(|(_, address)| *address == loopback)
        );
    }

    #[test]
    fn a_pipe_is_no_terminal() {
        let (read, _write) = std::io::pipe().unwrap();
        assert!(!isatty(read.as_fd()));
        assert_eq!(tiocgwinsz(read.as_fd()).err(), Some(Errno(libc::ENOTTY)));
        assert_eq!(
            tcflush(read.as_fd(), libc::TCOFLUSH),
            Err(Errno(libc::ENOTTY))
        );
    }

    #[test]
    fn write_gives_the_number_of_bytes_and_the_errno() {
        let (mut read, write_end) = std::io::pipe().unwrap();
        assert_eq!(write(write_end.as_fd(), b"abc"), Ok(3));
        let mut got = [0u8; 3];
        read.read_exact(&mut got).unwrap();
        assert_eq!(&got, b"abc");
        // The read end is not open for writing: the write fails with EBADF. (A closed reader would
        // give EPIPE, but a child that another test forks can still hold the read end.)
        assert_eq!(write(read.as_fd(), b"x"), Err(Errno(libc::EBADF)));
    }

    #[test]
    fn socketpair_makes_two_connected_stream_sockets() {
        let (a, b) = socketpair().unwrap();
        let (mut a, mut b) = (std::fs::File::from(a), std::fs::File::from(b));
        a.write_all(b"ab").unwrap();
        b.write_all(b"cd").unwrap();
        let mut got = [0u8; 2];
        b.read_exact(&mut got).unwrap();
        assert_eq!(&got, b"ab");
        a.read_exact(&mut got).unwrap();
        assert_eq!(&got, b"cd");
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn uname_gives_the_fields_of_the_system_without_the_nul_byte() {
        let name = uname().unwrap();
        assert_eq!(name.sysname, b"Linux");
        let release = std::fs::read("/proc/sys/kernel/osrelease").unwrap();
        assert_eq!(name.release, release.trim_ascii_end());
        assert!(!name.version.is_empty());
    }

    // Only a read: a join in a test would change the keyring of its thread.
    #[cfg(all(feature = "keyring", target_os = "linux"))]
    #[test]
    fn keyctl_of_a_key_that_does_not_exist_gives_the_errno() {
        let mut keys = [0; 4];
        let e = keyctl(Keyctl::Read(0, &mut keys)).unwrap_err();
        // A container can refuse the call.
        assert!([libc::ENOKEY, libc::EPERM, libc::ENOSYS].contains(&e.0));
        assert_eq!(keys, [0; 4]);
    }

    #[test]
    fn uname_gives_the_machine() {
        let machine = uname().unwrap().machine;
        assert!(!machine.is_empty());
        assert!(!machine.contains(&0));
    }

    #[test]
    fn the_version_of_libevent_is_a_text() {
        assert!(event_version().iter().all(u8::is_ascii_graphic));
        assert!(!event_version().is_empty());
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn setproctitle_names_the_thread_with_the_name_and_the_path() {
        setproctitle(c"ab", Some(c"s"));
        let comm = std::fs::read("/proc/thread-self/comm").unwrap();
        assert_eq!(comm, b"tmux: ab (s)\n");
    }

    #[test]
    fn getpeereid_gives_the_user_and_the_group_of_the_other_end() {
        let (a, _b) = socketpair().unwrap();
        // SAFETY: geteuid and getegid take no argument.
        let ids = unsafe { (libc::geteuid(), libc::getegid()) };
        assert_eq!(getpeereid(a.as_fd()), Ok(ids));
        let (read, _write) = std::io::pipe().unwrap();
        assert_eq!(getpeereid(read.as_fd()), Err(Errno(libc::ENOTSOCK)));
    }

    #[test]
    fn fork_gives_the_pid_to_the_parent_and_the_child_ends_with_its_status() {
        let pid = match fork().unwrap() {
            Fork::Child(_) => exit_now(7),
            Fork::Parent(pid) => pid,
        };
        let mut status = 0;
        // SAFETY: `pid` is a child of this process and `status` is an int that lives for the call.
        let waited = unsafe { libc::waitpid(pid, &raw mut status, 0) };
        assert_eq!(waited, pid);
        assert!(libc::WIFEXITED(status));
        assert_eq!(libc::WEXITSTATUS(status), 7);
    }

    #[test]
    fn sendmsg_sends_the_slices_and_one_fd_and_recvmsg_takes_them() {
        let (a, b) = socketpair().unwrap();
        let (mut r, w) = std::io::pipe().unwrap();
        let w = OwnedFd::from(w);
        let sent = sendmsg(
            a.as_fd(),
            &[IoSlice::new(b"he"), IoSlice::new(b""), IoSlice::new(b"llo")],
            Some(w.as_fd()),
        );
        assert_eq!(sent, Ok(5));
        // The caller keeps the descriptor: it can still write to it.
        std::fs::File::from(w).write_all(b"x").unwrap();

        let mut buf = [0u8; 16];
        let (n, fd) = recvmsg(b.as_fd(), &mut buf).unwrap();
        assert_eq!((n, &buf[..n]), (5, &b"hello"[..]));
        let mut got = [0u8; 2];
        r.read_exact(&mut got[..1]).unwrap();
        assert_eq!(got[0], b'x');
        // The descriptor that came is a write end of the same pipe.
        std::fs::File::from(fd.unwrap()).write_all(b"y").unwrap();
        r.read_exact(&mut got[..1]).unwrap();
        assert_eq!(got[0], b'y');
    }

    #[test]
    fn sendmsg_without_an_fd_and_recvmsg_give_no_fd() {
        let (a, b) = socketpair().unwrap();
        assert_eq!(sendmsg(a.as_fd(), &[IoSlice::new(b"abc")], None), Ok(3));
        let mut buf = [0u8; 2];
        let (n, fd) = recvmsg(b.as_fd(), &mut buf).unwrap();
        assert_eq!((n, &buf[..n], fd.is_none()), (2, &b"ab"[..], true));
        let (n, fd) = recvmsg(b.as_fd(), &mut buf).unwrap();
        assert_eq!((n, &buf[..n], fd.is_none()), (1, &b"c"[..], true));
    }

    #[test]
    fn recvmsg_gives_0_at_the_end_of_the_stream_and_eagain_for_no_data() {
        let (a, b) = socketpair().unwrap();
        setblocking(b.as_fd(), false).unwrap();
        let mut buf = [0u8; 4];
        assert_eq!(
            recvmsg(b.as_fd(), &mut buf).unwrap_err(),
            Errno(libc::EAGAIN)
        );
        drop(a);
        assert_eq!(recvmsg(b.as_fd(), &mut buf).unwrap().0, 0);
    }

    #[test]
    fn sendmsg_to_a_closed_peer_gives_epipe_and_to_a_pipe_gives_enotsock() {
        let (a, b) = socketpair().unwrap();
        drop(b);
        assert_eq!(
            sendmsg(a.as_fd(), &[IoSlice::new(b"x")], None),
            Err(Errno(libc::EPIPE))
        );
        let (r, _w) = std::io::pipe().unwrap();
        assert_eq!(
            sendmsg(r.as_fd(), &[IoSlice::new(b"x")], None),
            Err(Errno(libc::ENOTSOCK))
        );
    }

    /// The pid of a child of the test that runs `script` with `sh`. The test waits for it with
    /// `waitpid`.
    fn child(script: &str) -> libc::pid_t {
        let child = std::process::Command::new("sh")
            .args(["-c", script])
            .spawn()
            .unwrap();
        let pid = child.id() as libc::pid_t;
        // The `Child` does not wait on drop: the test does.
        std::mem::forget(child);
        pid
    }

    #[test]
    fn waitpid_gives_the_status_of_a_child_and_none_while_it_runs() {
        // The pid of the child, not -1: other tests have children too.
        let pid = child("exit 3");
        let (got, status) = waitpid(pid, 0).unwrap().unwrap();
        assert_eq!(got, pid);
        assert!(libc::WIFEXITED(status));
        assert_eq!(libc::WEXITSTATUS(status), 3);
        assert_eq!(waitpid(pid, 0), Err(Errno(libc::ECHILD)));

        let pid = child("sleep 100");
        assert_eq!(waitpid(pid, libc::WNOHANG), Ok(None));
        kill(pid, libc::SIGKILL).unwrap();
        let (got, status) = waitpid(pid, 0).unwrap().unwrap();
        assert_eq!(got, pid);
        assert!(libc::WIFSIGNALED(status));
        assert_eq!(libc::WTERMSIG(status), libc::SIGKILL);
    }

    #[test]
    fn waitpid_gives_a_stopped_child_with_wuntraced() {
        let pid = child("kill -STOP $$; exit 0");
        let (got, status) = waitpid(pid, libc::WUNTRACED).unwrap().unwrap();
        assert_eq!(got, pid);
        assert!(libc::WIFSTOPPED(status));
        assert_eq!(libc::WSTOPSIG(status), libc::SIGSTOP);
        kill(pid, libc::SIGCONT).unwrap();
        let (_, status) = waitpid(pid, 0).unwrap().unwrap();
        assert!(libc::WIFEXITED(status));
    }

    #[test]
    fn kill_and_killpg_give_esrch_for_no_process() {
        // The pid of a child that was waited for is not in use by this test any more.
        let pid = child("exit 0");
        waitpid(pid, 0).unwrap();
        assert_eq!(kill(pid, 0), Err(Errno(libc::ESRCH)));
        assert_eq!(killpg(pid, 0), Err(Errno(libc::ESRCH)));
        assert_eq!(kill(-1000000000, 0), Err(Errno(libc::ESRCH)));
    }

    #[test]
    fn strsignal_gives_the_text_of_the_signal() {
        // glibc gives the name; the C library of macOS adds the number ("Terminated: 15").
        let check = |sig, name: &str| {
            let want = if cfg!(target_os = "macos") {
                format!("{name}: {sig}")
            } else {
                name.to_string()
            };
            assert_eq!(strsignal(sig), want.as_bytes());
        };
        check(libc::SIGTERM, "Terminated");
        check(libc::SIGCONT, "Continued");
    }

    #[test]
    fn accept_gives_the_connection_and_eagain_for_none() {
        let dir = std::env::temp_dir().join(format!("retmux-accept-{}", std::process::id()));
        std::fs::create_dir(&dir).unwrap();
        let path = dir.join("sock");
        let listener = std::os::unix::net::UnixListener::bind(&path).unwrap();
        listener.set_nonblocking(true).unwrap();
        assert_eq!(accept(listener.as_fd()).unwrap_err(), Errno(libc::EAGAIN));

        let mut client = std::os::unix::net::UnixStream::connect(&path).unwrap();
        let mut server = std::fs::File::from(accept(listener.as_fd()).unwrap());
        client.write_all(b"hi").unwrap();
        let mut got = [0u8; 2];
        server.read_exact(&mut got).unwrap();
        assert_eq!(&got, b"hi");
        assert_eq!(
            accept(client.as_fd()).unwrap_err(),
            Errno(libc::EINVAL),
            "a connected socket does not listen"
        );
        std::fs::remove_file(&path).unwrap();
        std::fs::remove_dir(&dir).unwrap();
    }

    /// The handler that `sigaction` says the signal has now.
    fn handler_of(sig: libc::c_int) -> libc::sighandler_t {
        // SAFETY: an all-zero sigaction is valid.
        let mut old: libc::sigaction = unsafe { std::mem::zeroed() };
        // SAFETY: a null new action only asks for the old one, which is written to `old`.
        let rc = unsafe { libc::sigaction(sig, std::ptr::null(), &raw mut old) };
        assert_eq!(rc, 0);
        old.sa_sigaction
    }

    #[test]
    fn sigaction_ignores_a_signal_and_gives_it_back_its_default() {
        // SIGTTOU: the tests do not use it, and the end of the test sets it back.
        assert_eq!(handler_of(libc::SIGTTOU), libc::SIG_DFL);
        sigaction(libc::SIGTTOU, SignalAction::Ignore).unwrap();
        assert_eq!(handler_of(libc::SIGTTOU), libc::SIG_IGN);
        sigaction(libc::SIGTTOU, SignalAction::Default).unwrap();
        assert_eq!(handler_of(libc::SIGTTOU), libc::SIG_DFL);
        assert_eq!(
            sigaction(-1, SignalAction::Ignore),
            Err(Errno(libc::EINVAL))
        );
    }

    /// True if the signal is blocked in this thread.
    fn blocked(sig: libc::c_int) -> bool {
        let mut now = SignalMask::default();
        // SAFETY: a null new set only asks for the mask, which is written to `now`.
        let rc = unsafe { libc::sigprocmask(libc::SIG_BLOCK, std::ptr::null(), &raw mut now.0) };
        assert_eq!(rc, 0);
        // SAFETY: the set is a valid sigset_t.
        unsafe { libc::sigismember(&raw const now.0, sig) == 1 }
    }

    #[test]
    fn block_all_gives_the_old_mask_and_set_brings_it_back() {
        assert!(!blocked(libc::SIGUSR1));
        let old = sigprocmask_block_all().unwrap();
        assert!(blocked(libc::SIGUSR1));
        assert!(blocked(libc::SIGTERM));
        sigprocmask_set(&old).unwrap();
        assert!(!blocked(libc::SIGUSR1));
        assert!(!blocked(libc::SIGTERM));
    }

    #[test]
    fn tcgetattr_gives_enotty_for_a_pipe() {
        let (read, _write) = std::io::pipe().unwrap();
        assert_eq!(tcgetattr(read.as_fd()).err(), Some(Errno(libc::ENOTTY)));
        assert_eq!(
            tcsetattr(read.as_fd(), libc::TCSANOW, &termios_zeroed()),
            Err(Errno(libc::ENOTTY))
        );
    }

    #[test]
    fn a_mode_is_read_made_raw_set_and_read_back_with_its_speed() {
        let (_master, slave) = openpty();
        let saved = tcgetattr(slave.as_fd()).unwrap();
        assert_ne!(saved.c_lflag & libc::ICANON, 0);
        let (ispeed, ospeed) = (cfgetispeed(&saved), cfgetospeed(&saved));

        let mut tio = termios_zeroed();
        cfmakeraw(&mut tio);
        tio.c_iflag = libc::ICRNL | libc::IXANY;
        tio.c_oflag = libc::OPOST | libc::ONLCR;
        tio.c_cflag = libc::CREAD | libc::CS8 | libc::HUPCL;
        tio.c_cc[libc::VMIN] = 1;
        tio.c_cc[libc::VTIME] = 0;
        assert_eq!(cfsetispeed(&mut tio, ispeed), Ok(()));
        assert_eq!(cfsetospeed(&mut tio, ospeed), Ok(()));
        assert_eq!(tcsetattr(slave.as_fd(), libc::TCSANOW, &tio), Ok(()));

        let now = tcgetattr(slave.as_fd()).unwrap();
        assert_eq!(now.c_lflag & (libc::ICANON | libc::ECHO | libc::ISIG), 0);
        assert_eq!(
            now.c_iflag & (libc::ICRNL | libc::IXANY),
            libc::ICRNL | libc::IXANY
        );
        assert_eq!(now.c_cc[libc::VMIN], 1);
        assert_eq!((cfgetispeed(&now), cfgetospeed(&now)), (ispeed, ospeed));

        assert_eq!(tcsetattr(slave.as_fd(), libc::TCSAFLUSH, &saved), Ok(()));
        let back = tcgetattr(slave.as_fd()).unwrap();
        assert_eq!(back.c_lflag, saved.c_lflag);
        assert_eq!(back.c_iflag, saved.c_iflag);
    }

    #[test]
    fn system_gives_the_status_of_the_command() {
        assert_eq!(system(c"exit 3"), 3 << 8);
        assert_eq!(system(c"true"), 0);
    }

    /// A directory for one test, with the name of the test and the process.
    fn test_dir(name: &str) -> std::path::PathBuf {
        let dir = std::env::temp_dir().join(format!("retmux-sys-{}-{name}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn c_path(path: &std::path::Path) -> std::ffi::CString {
        std::ffi::CString::new(std::os::unix::ffi::OsStrExt::as_bytes(path.as_os_str())).unwrap()
    }

    #[test]
    fn connect_gives_enoent_econnrefused_or_a_connection() {
        let dir = test_dir("connect");
        let path = dir.join("sock");
        let addr = UnixAddr::new(&c_path(&path).into_bytes()).unwrap();

        let sock = socket_unix_stream().unwrap();
        assert_eq!(connect(sock.as_fd(), &addr), Err(Errno(libc::ENOENT)));

        let listener = std::os::unix::net::UnixListener::bind(&path).unwrap();
        let sock = socket_unix_stream().unwrap();
        assert_eq!(connect(sock.as_fd(), &addr), Ok(()));
        let (mut peer, _) = listener.accept().unwrap();
        std::fs::File::from(sock).write_all(b"x").unwrap();
        let mut got = [0u8; 1];
        peer.read_exact(&mut got).unwrap();
        assert_eq!(&got, b"x");

        // The socket file stays when the listener goes: nobody listens on it.
        drop(listener);
        let sock = socket_unix_stream().unwrap();
        assert_eq!(connect(sock.as_fd(), &addr), Err(Errno(libc::ECONNREFUSED)));
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn unix_addr_takes_a_path_shorter_than_the_address_and_ends_it_at_a_nul() {
        let size = std::mem::size_of_val(&UnixAddr::new(b"a").unwrap().0.sun_path);
        assert!(UnixAddr::new(&vec![b'a'; size - 1]).is_ok());
        assert_eq!(
            UnixAddr::new(&vec![b'a'; size]).err(),
            Some(Errno(libc::ENAMETOOLONG))
        );
        let mut long = vec![b'a'; size];
        long[3] = 0;
        assert!(UnixAddr::new(&long).is_ok());
        // The bytes are kept as they are.
        let addr = UnixAddr::new(b"\x80\xe9").unwrap();
        let head: Vec<u8> = addr.0.sun_path[..3].iter().map(|&c| c as u8).collect();
        assert_eq!(head, [0x80, 0xe9, 0]);
    }

    #[test]
    fn open_flock_and_unlink_work_on_a_lock_file() {
        let dir = test_dir("lock");
        let path = c_path(&dir.join("a.lock"));
        assert_eq!(
            open(&path, libc::O_WRONLY, 0).err(),
            Some(Errno(libc::ENOENT))
        );
        let first = open(&path, libc::O_WRONLY | libc::O_CREAT, 0o600).unwrap();
        let second = open(&path, libc::O_WRONLY | libc::O_CREAT, 0o600).unwrap();
        assert_eq!(flock(first.as_fd(), libc::LOCK_EX | libc::LOCK_NB), Ok(()));
        assert_eq!(
            flock(second.as_fd(), libc::LOCK_EX | libc::LOCK_NB),
            Err(Errno(libc::EAGAIN))
        );
        assert_eq!(flock(first.as_fd(), libc::LOCK_UN), Ok(()));
        assert_eq!(flock(second.as_fd(), libc::LOCK_EX), Ok(()));

        assert_eq!(unlink(&path), Ok(()));
        assert_eq!(unlink(&path), Err(Errno(libc::ENOENT)));
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn getuid_gives_the_user_of_the_process() {
        // The owner of a file that this process makes is the user of the process.
        let dir = test_dir("uid");
        let owner = std::os::unix::fs::MetadataExt::uid(&std::fs::metadata(&dir).unwrap());
        assert_eq!(getuid(), owner);
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn bind_and_listen_make_a_socket_that_connect_reaches() {
        let dir = test_dir("bind");
        let path = dir.join("s");
        let path_bytes = std::os::unix::ffi::OsStrExt::as_bytes(path.as_os_str());
        let addr = UnixAddr::new(path_bytes).unwrap();
        let server = socket_unix_stream().unwrap();
        // The file is made by bind, and nobody takes connections before listen.
        assert_eq!(bind(server.as_fd(), &addr), Ok(()));
        assert!(path.exists());
        assert_eq!(
            connect(socket_unix_stream().unwrap().as_fd(), &addr),
            Err(Errno(libc::ECONNREFUSED))
        );
        assert_eq!(listen(server.as_fd(), 128), Ok(()));
        let client = socket_unix_stream().unwrap();
        assert_eq!(connect(client.as_fd(), &addr), Ok(()));
        // The name is taken: a second bind fails with EADDRINUSE.
        let other = socket_unix_stream().unwrap();
        assert_eq!(bind(other.as_fd(), &addr), Err(Errno(libc::EADDRINUSE)));
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn umask_gives_the_old_mask() {
        // The mask is one of the process: the test puts it back at once.
        let old = umask(0o077);
        assert_eq!(umask(old), 0o077);
    }
}
