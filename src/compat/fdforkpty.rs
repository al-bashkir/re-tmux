#![deny(clippy::undocumented_unsafe_blocks)]

use core::ffi::c_int;

use libc::{pid_t, termios, winsize};

pub extern "C" fn getptmfd() -> c_int {
    c_int::MAX
}

pub unsafe fn fdforkpty(
    _ptmfd: c_int,
    master: *mut c_int,
    name: *mut u8,
    tio: *mut termios,
    ws: *mut winsize,
) -> pid_t {
    // SAFETY: the caller gives the pointers that forkpty needs: `master` is valid for a write, and
    // `name`, `tio` and `ws` are null or valid (`name` for a buffer that forkpty can fill).
    unsafe { ::libc::forkpty(master, name.cast(), tio, ws) }
}
