#![deny(clippy::undocumented_unsafe_blocks)]

pub fn systemd_create_socket(flags: i32, cause: *mut *mut u8) -> i32 {
    unsafe extern "C" {
        fn systemd_create_socket(flags: i32, cause: *mut *mut u8) -> i32;
    }
    // SAFETY: the one caller (the server) gives the address of a local pointer, which is valid for
    // a write.
    unsafe { systemd_create_socket(flags, cause) }
}
