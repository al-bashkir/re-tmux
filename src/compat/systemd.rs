#![deny(clippy::undocumented_unsafe_blocks)]
#![expect(unsafe_code, reason = "not converted yet")]

use std::os::fd::{FromRawFd, OwnedFd};

/// Did systemd start the server with a socket that is ready (`systemd_activated`)?
#[cfg(feature = "systemd")]
pub fn systemd_activated() -> bool {
    unsafe extern "C" {
        fn systemd_activated() -> i32;
    }
    // SAFETY: the C function has no argument and no state that this code shares.
    unsafe { systemd_activated() != 0 }
}

/// Move a process into a new cgroup, for the isolation that systemd-oomd needs. The error is the
/// text of the C function, or none if it gave no text.
#[cfg(all(feature = "systemd", feature = "cgroups"))]
pub fn systemd_move_pid_to_new_cgroup(pid: i32) -> Result<(), Option<Vec<u8>>> {
    unsafe extern "C" {
        fn systemd_move_pid_to_new_cgroup(pid: i32, cause: *mut *mut u8) -> i32;
    }
    let mut cause: *mut u8 = std::ptr::null_mut();
    // SAFETY: `cause` is the address of a local pointer, which is valid for a write.
    if unsafe { systemd_move_pid_to_new_cgroup(pid, &raw mut cause) } >= 0 {
        return Ok(());
    }
    if cause.is_null() {
        return Err(None);
    }
    // SAFETY: on failure the C function sets `cause` to a malloc'ed C string, which is read and
    // freed here once.
    let text = unsafe { std::ffi::CStr::from_ptr(cause.cast()) }
        .to_bytes()
        .to_vec();
    // SAFETY: as above, the string came from malloc and nothing uses it after this.
    unsafe { crate::libc::free(cause.cast()) };
    Err(Some(text))
}

/// The socket of the server that systemd made, or the error: the text that the client shows when
/// it cannot give one, or none if the C function gave no text.
pub fn systemd_create_socket(flags: i32) -> Result<OwnedFd, Option<Vec<u8>>> {
    unsafe extern "C" {
        fn systemd_create_socket(flags: i32, cause: *mut *mut u8) -> i32;
    }
    let mut cause: *mut u8 = std::ptr::null_mut();
    // SAFETY: `cause` is the address of a local pointer, which is valid for a write.
    let fd = unsafe { systemd_create_socket(flags, &raw mut cause) };
    if fd != -1 {
        // SAFETY: the C function gave a new open descriptor that nothing else owns.
        return Ok(unsafe { OwnedFd::from_raw_fd(fd) });
    }
    if cause.is_null() {
        return Err(None);
    }
    // SAFETY: on failure the C function sets `cause` to a malloc'ed C string, which is read and
    // freed here once.
    let text = unsafe { std::ffi::CStr::from_ptr(cause.cast()) }
        .to_bytes()
        .to_vec();
    // SAFETY: as above, the string came from malloc and nothing uses it after this.
    unsafe { crate::libc::free(cause.cast()) };
    Err(Some(text))
}
