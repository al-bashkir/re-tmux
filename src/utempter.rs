#![expect(unsafe_code, reason = "FFI: calls libutempter")]

use core::ffi::{CStr, c_int};
use std::os::fd::{AsRawFd, BorrowedFd};

unsafe extern "C" {
    /// Add a utmp record for the pseudo-terminal `master_fd`.
    ///
    /// # Safety
    ///
    /// `master_fd` must be the open master side of a pseudo-terminal. `hostname` must be null or a
    /// NUL-terminated string that lives for the call.
    pub unsafe fn utempter_add_record(master_fd: c_int, hostname: *const u8) -> c_int;
    /// Remove the utmp record of the pseudo-terminal `master_fd`.
    ///
    /// # Safety
    ///
    /// `master_fd` must be the open master side of a pseudo-terminal.
    pub unsafe fn utempter_remove_record(master_fd: c_int) -> c_int;
}

/// Add a utmp record for the pseudo-terminal `master`. `host` is the text that the record shows.
/// The result of the call is not used, as in C.
pub fn add_record(master: BorrowedFd<'_>, host: &CStr) {
    // SAFETY: `master` is open while it is borrowed, and it is the master side of a pty of a pane.
    // `host` is a NUL-terminated string that lives for the call.
    unsafe { utempter_add_record(master.as_raw_fd(), host.as_ptr().cast()) };
}

/// Remove the utmp record of the pseudo-terminal `master`. The result of the call is not used, as in
/// C.
pub fn remove_record(master: BorrowedFd<'_>) {
    // SAFETY: `master` is open while it is borrowed, and it is the master side of a pty of a pane.
    unsafe { utempter_remove_record(master.as_raw_fd()) };
}
