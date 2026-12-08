#![deny(clippy::undocumented_unsafe_blocks)]

#[cfg(target_os = "linux")]
pub unsafe fn getprogname() -> *const u8 {
    unsafe extern "C" {
        static mut program_invocation_short_name: *mut u8;
    }

    // SAFETY: glibc sets the variable before main runs, and it is not written afterwards.
    unsafe { program_invocation_short_name }
}

#[cfg(target_os = "macos")]
pub unsafe fn getprogname() -> *const u8 {
    c"tmux".as_ptr().cast()
}
