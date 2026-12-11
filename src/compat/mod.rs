pub mod b64;
pub mod fdforkpty;
pub mod getopt;
pub mod getprogname;
pub mod imsg;
pub mod imsg_buffer;
pub mod queue;
pub mod reallocarray;
pub mod systemd;

mod closefrom;
mod daemon;
mod getpeereid;
mod setproctitle;
mod strlcat;
// osdep_get_cwd of macOS is the last user.
#[cfg(any(target_os = "macos", test))]
mod strlcpy;
mod strtonum;
mod unvis;
mod vis;

pub use closefrom::closefrom;
pub use daemon::daemon;
pub use getpeereid::getpeereid;
pub use setproctitle::setproctitle_;
pub use strlcat::strlcat;
#[cfg(target_os = "macos")]
pub use strlcpy::strlcpy;
pub use strtonum::{strtonum, strtonum_};
pub use unvis::strunvis;
pub use vis::*;

pub const HOST_NAME_MAX: usize = 255;

pub const WAIT_ANY: libc::pid_t = -1;

pub const ACCESSPERMS: libc::mode_t = libc::S_IRWXU | libc::S_IRWXG | libc::S_IRWXO;
