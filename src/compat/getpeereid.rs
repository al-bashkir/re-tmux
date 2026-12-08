#![deny(clippy::undocumented_unsafe_blocks)]

/// The uid and gid of the process at the other end of unix socket `s`, as C
/// tmux gets them with `SO_PEERCRED`. The server access list depends on it: it
/// must never report this process's own ids for a peer.
#[cfg(target_os = "linux")]
pub unsafe fn getpeereid(s: i32, uid: *mut libc::uid_t, gid: *mut libc::gid_t) -> i32 {
    // SAFETY: `uc` and `len` are valid for the write of getsockopt, and the caller gives `uid` and
    // `gid` that are valid for a write (they are written only when the call succeeds).
    unsafe {
        let mut uc: libc::ucred = std::mem::zeroed();
        let mut len = size_of::<libc::ucred>() as libc::socklen_t;
        if libc::getsockopt(
            s,
            libc::SOL_SOCKET,
            libc::SO_PEERCRED,
            (&raw mut uc).cast(),
            &raw mut len,
        ) == -1
        {
            return -1;
        }
        *uid = uc.uid;
        *gid = uc.gid;
    }
    0
}

#[cfg(not(target_os = "linux"))]
pub unsafe fn getpeereid(s: i32, uid: *mut libc::uid_t, gid: *mut libc::gid_t) -> i32 {
    // SAFETY: the caller gives `uid` and `gid` that are valid for a write.
    unsafe { libc::getpeereid(s, uid, gid) }
}

#[cfg(test)]
mod tests {
    use std::os::unix::io::AsRawFd;
    use std::os::unix::net::UnixStream;

    use super::getpeereid;

    #[test]
    fn reads_the_peer_of_a_socket() {
        let (a, _b) = UnixStream::pair().unwrap();
        let (mut uid, mut gid) = (u32::MAX, u32::MAX);
        // SAFETY: a is an open socket and uid and gid are valid.
        assert_eq!(unsafe { getpeereid(a.as_raw_fd(), &mut uid, &mut gid) }, 0);
        // SAFETY: plain libc calls.
        assert_eq!((uid, gid), unsafe { (libc::geteuid(), libc::getegid()) });
    }

    #[test]
    fn fails_when_there_is_no_peer() {
        let (mut uid, mut gid) = (0, 0);
        // SAFETY: uid and gid are valid; -1 is not a socket.
        assert_eq!(unsafe { getpeereid(-1, &mut uid, &mut gid) }, -1);
        let f = std::fs::File::open("/dev/null").unwrap();
        // SAFETY: f is an open file that is not a socket.
        assert_eq!(unsafe { getpeereid(f.as_raw_fd(), &mut uid, &mut gid) }, -1);
    }
}
