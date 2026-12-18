#![forbid(unsafe_code)]

use ::std::{ffi::CString, os::unix::ffi::OsStringExt as _};

fn main() {
    // Raw bytes, as C argv: args() panics on an argument that is not UTF-8. A word of the command
    // line has no NUL byte.
    let args = std::env::args_os()
        .filter_map(|s| CString::new(s.into_vec()).ok())
        .collect::<Vec<CString>>();

    retmux::tmux_main(args)
}
