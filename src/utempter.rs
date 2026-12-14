#![deny(clippy::undocumented_unsafe_blocks)]

use core::ffi::{c_char, c_int};
unsafe extern "C" {
    /// Add a utmp record for the pseudo-terminal `master_fd`.
    ///
    /// # Safety
    ///
    /// `master_fd` must be the open master side of a pseudo-terminal. `hostname` must be null or a
    /// NUL-terminated string that lives for the call.
    pub unsafe fn utempter_add_record(master_fd: c_int, hostname: *const c_char) -> c_int;
    /// Remove the record that the last `utempter_add_record` call added.
    ///
    /// # Safety
    ///
    /// No other thread may call a `utempter` function at the same time.
    pub unsafe fn utempter_remove_added_record() -> c_int;
    /// Remove the utmp record of the pseudo-terminal `master_fd`.
    ///
    /// # Safety
    ///
    /// `master_fd` must be the open master side of a pseudo-terminal.
    pub unsafe fn utempter_remove_record(master_fd: c_int) -> c_int;
    /// Set the path of the helper program of `utempter`.
    ///
    /// # Safety
    ///
    /// `pathname` must point to a NUL-terminated string that lives as long as the helper may run.
    /// No other thread may call a `utempter` function at the same time.
    pub unsafe fn utempter_set_helper(pathname: *const c_char);
}
