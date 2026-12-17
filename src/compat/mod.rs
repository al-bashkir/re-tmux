pub mod b64;
pub mod getopt;
pub mod imsg;
pub mod imsg_buffer;
#[cfg(feature = "systemd")]
pub mod systemd;
#[cfg(all(feature = "systemd", feature = "cgroups"))]
mod systemd_bus;
#[cfg(all(feature = "systemd", feature = "cgroups"))]
mod systemd_cgroup;

mod setproctitle;
mod strtonum;
mod unvis;
mod vis;

pub use setproctitle::setproctitle_;
pub use strtonum::strtonum_;
pub use unvis::strunvis;
pub use vis::*;

pub const HOST_NAME_MAX: usize = 255;

pub const WAIT_ANY: libc::pid_t = -1;
