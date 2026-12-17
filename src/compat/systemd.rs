#![forbid(unsafe_code)]
//! What tmux 3.8 does with systemd (`compat/systemd.c`), without libsystemd: the socket that
//! systemd made (socket activation, `sd_listen_fds` of libsystemd v259). The code of libsystemd
//! that this needs is written here in safe Rust.

use std::os::fd::OwnedFd;
use std::os::unix::ffi::OsStrExt;
use std::os::unix::net::UnixListener;

use crate::client_flag;
use crate::server::server_create_socket;
use crate::set_socket_path;
use crate::sys::{self, Errno};

/// The number of the first descriptor that systemd passes (`SD_LISTEN_FDS_START`).
const LISTEN_FDS_START: i32 = 3;

/// Did systemd start the server with a socket that is ready (`systemd_activated`)?
pub fn systemd_activated() -> bool {
    listen_fds().is_ok_and(|n| n >= 1)
}

/// The socket of the server that systemd made, or the socket that the server makes, or the error:
/// the text that the client shows (`systemd_create_socket`).
pub fn systemd_create_socket(flags: client_flag) -> Result<OwnedFd, Vec<u8>> {
    match listen_fds() {
        Ok(n) if n > 1 => Err(socket_error(Errno(::libc::E2BIG))),
        Ok(1) => activated_socket(),
        _ => server_create_socket(flags),
    }
}

fn socket_error(e: Errno) -> Vec<u8> {
    format!("systemd socket error ({e})").into_bytes()
}

/// The socket that systemd passed as descriptor 3. Its address is the path of the socket of the
/// server.
fn activated_socket() -> Result<OwnedFd, Vec<u8>> {
    // C tests `!sd_is_socket_unix(...)`: a result that is false is an error, but a result that is
    // an error is not: the code goes on to `getsockname`, which fails for the same cause.
    if sys::is_listening_unix_stream(LISTEN_FDS_START) == Ok(false) {
        return Err(socket_error(Errno(::libc::EPFNOSUPPORT)));
    }
    let listener = UnixListener::from(sys::take_listen_fd(LISTEN_FDS_START));
    let addr = listener
        .local_addr()
        .map_err(|e| socket_error(Errno(e.raw_os_error().unwrap_or(::libc::EINVAL))))?;
    // The path of a socket in the file system; an abstract or an unnamed socket has no path (C
    // copies `sun_path`, which is empty for them).
    set_socket_path(
        addr.as_pathname()
            .map_or(&[][..], |p| p.as_os_str().as_bytes()),
    );
    Ok(listener.into())
}

/// `sd_listen_fds(0)`: the number of descriptors that systemd passed to this process, from
/// descriptor 3 on, or 0 if it passed none to this process. They are made close-on-exec. The
/// environment is not changed.
fn listen_fds() -> Result<i32, Errno> {
    let var = |name: &str| std::env::var_os(name);
    let (pid, pidfdid, fds) = (var("LISTEN_PID"), var("LISTEN_PIDFDID"), var("LISTEN_FDS"));
    let n = decide_listen_fds(
        pid.as_deref().map(OsStrExt::as_bytes),
        pidfdid.as_deref().map(OsStrExt::as_bytes),
        fds.as_deref().map(OsStrExt::as_bytes),
        std::process::id(),
        sys::pidfd_inode_id_self,
    )?;
    for fd in LISTEN_FDS_START..LISTEN_FDS_START + n {
        sys::set_cloexec_raw(fd)?;
    }
    Ok(n)
}

/// The decision of `sd_listen_fds` from the values of `LISTEN_PID`, `LISTEN_PIDFDID` and
/// `LISTEN_FDS`, the pid of this process, and the id of its pidfd (asked only if it is needed; if
/// it gives an error, the check is not made). The number is 0 if the descriptors are not for this
/// process.
fn decide_listen_fds(
    pid: Option<&[u8]>,
    pidfdid: Option<&[u8]>,
    fds: Option<&[u8]>,
    own_pid: u32,
    own_pidfdid: impl FnOnce() -> Result<u64, Errno>,
) -> Result<i32, Errno> {
    let Some(pid) = pid else {
        return Ok(0);
    };
    if parse_pid(pid)? != own_pid {
        return Ok(0);
    }
    if let Some(pidfdid) = pidfdid {
        let pidfdid = parse_u64(pidfdid)?;
        if own_pidfdid().is_ok_and(|own| own != pidfdid) {
            return Ok(0);
        }
    }
    let Some(fds) = fds else {
        return Ok(0);
    };
    match parse_i32(fds)? {
        n if n <= 0 || n > i32::MAX - LISTEN_FDS_START => Err(Errno(::libc::EINVAL)),
        n => Ok(n),
    }
}

/// The text of a number as `strtoul` and `strtoull` (`strtol`) read it, with the rules that
/// systemd adds (`safe_atoi`, `safe_atollu`): the white space before it is skipped, then a `0b`
/// or `0o` before the digits sets the base 2 or 8; with no prefix the base comes from the digits
/// (`0x` is 16, `0` is 8, else 10). The result is the sign and the size of the number.
/// `ERANGE` if the number does not fit in 64 bits, `EINVAL` if there are no digits or other text
/// follows them.
// shortcut: a sign or a space after `0b` or `0o`, and a sign after a vertical tab or a form
// feed, are not what systemd reads there (it reads them with `strtoul`); here a negative number
// is `ERANGE` as it is anywhere else. Upgrade if a value like `0b -1` must be read as systemd does.
fn parse_integer(s: &[u8]) -> Result<(bool, u64), Errno> {
    let is_space = |c: &u8| matches!(c, b' ' | b'\t' | b'\n' | b'\r' | 0x0B | 0x0C);
    let blanks = s
        .iter()
        .take_while(|&c| matches!(c, b' ' | b'\t' | b'\n' | b'\r'))
        .count();
    let mut s = &s[blanks..];
    let mut base = 0;
    if let Some(rest) = s.strip_prefix(b"0b").or_else(|| s.strip_prefix(b"0B")) {
        (base, s) = (2, rest);
    } else if let Some(rest) = s.strip_prefix(b"0o").or_else(|| s.strip_prefix(b"0O")) {
        (base, s) = (8, rest);
    }
    s = &s[s.iter().take_while(|&c| is_space(c)).count()..];
    let negative = s.first() == Some(&b'-');
    if matches!(s.first(), Some(b'-' | b'+')) {
        s = &s[1..];
    }
    if base == 0 {
        base = match s {
            [b'0', b'x' | b'X', c, ..] if c.is_ascii_hexdigit() => {
                s = &s[2..];
                16
            }
            [b'0', ..] => 8,
            _ => 10,
        };
    }
    let mut value: u64 = 0;
    let mut overflow = false;
    let mut digits = 0;
    for digit in s.iter().map_while(|&c| (c as char).to_digit(base)) {
        match value
            .checked_mul(u64::from(base))
            .and_then(|v| v.checked_add(u64::from(digit)))
        {
            Some(v) => value = v,
            None => overflow = true,
        }
        digits += 1;
    }
    if overflow {
        return Err(Errno(::libc::ERANGE));
    }
    if digits == 0 || digits != s.len() {
        return Err(Errno(::libc::EINVAL));
    }
    Ok((negative, value))
}

/// `safe_atollu`: a number that is not negative (`-0` is 0).
fn parse_u64(s: &[u8]) -> Result<u64, Errno> {
    match parse_integer(s)? {
        (true, value) if value != 0 => Err(Errno(::libc::ERANGE)),
        (_, value) => Ok(value),
    }
}

/// `safe_atoi`: a number that fits in an `int`.
fn parse_i32(s: &[u8]) -> Result<i32, Errno> {
    let (negative, value) = parse_integer(s)?;
    let signed = if negative {
        0i64.checked_sub_unsigned(value)
    } else {
        i64::try_from(value).ok()
    };
    signed
        .and_then(|v| i32::try_from(v).ok())
        .ok_or(Errno(::libc::ERANGE))
}

/// `parse_pid`: a number from 1 to the largest `int`.
fn parse_pid(s: &[u8]) -> Result<u32, Errno> {
    match i32::try_from(parse_u64(s)?) {
        Ok(pid) if pid > 0 => Ok(pid as u32),
        _ => Err(Errno(::libc::ERANGE)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::fd::AsRawFd;

    const EINVAL: Errno = Errno(::libc::EINVAL);
    const ERANGE: Errno = Errno(::libc::ERANGE);

    #[test]
    fn numbers_are_read_as_systemd_reads_them() {
        assert_eq!(parse_u64(b"0"), Ok(0));
        assert_eq!(parse_u64(b"123"), Ok(123));
        assert_eq!(parse_u64(b" \t\n\r12"), Ok(12));
        assert_eq!(parse_u64(b"+5"), Ok(5));
        assert_eq!(parse_u64(b"-0"), Ok(0));
        assert_eq!(parse_u64(b"0x1F"), Ok(31));
        assert_eq!(parse_u64(b"010"), Ok(8));
        assert_eq!(parse_u64(b"0b101"), Ok(5));
        assert_eq!(parse_u64(b"0o17"), Ok(15));
        assert_eq!(parse_u64(b"0B11"), Ok(3));
        assert_eq!(parse_u64(b"18446744073709551615"), Ok(u64::MAX));
        assert_eq!(parse_u64(b"18446744073709551616"), Err(ERANGE));
        assert_eq!(parse_u64(b"-1"), Err(ERANGE));
        assert_eq!(parse_u64(b""), Err(EINVAL));
        assert_eq!(parse_u64(b"+"), Err(EINVAL));
        assert_eq!(parse_u64(b"1 "), Err(EINVAL));
        assert_eq!(parse_u64(b"12a"), Err(EINVAL));
        assert_eq!(parse_u64(b"08"), Err(EINVAL));
        assert_eq!(parse_u64(b"0x"), Err(EINVAL));
        assert_eq!(parse_u64(b"0b"), Err(EINVAL));
        assert_eq!(parse_u64(b"0b2"), Err(EINVAL));
        // The size is more important than the other text.
        assert_eq!(parse_u64(b"18446744073709551616x"), Err(ERANGE));
        assert_eq!(parse_i32(b"2147483647"), Ok(i32::MAX));
        assert_eq!(parse_i32(b"-2147483648"), Ok(i32::MIN));
        assert_eq!(parse_i32(b"2147483648"), Err(ERANGE));
        assert_eq!(parse_i32(b"-2147483649"), Err(ERANGE));
        assert_eq!(parse_i32(b"-9223372036854775808"), Err(ERANGE));
        assert_eq!(parse_i32(b"-1"), Ok(-1));
        assert_eq!(parse_i32(b"x"), Err(EINVAL));
    }

    #[test]
    fn pids_are_read_as_systemd_reads_them() {
        assert_eq!(parse_pid(b"1"), Ok(1));
        assert_eq!(parse_pid(b"2147483647"), Ok(i32::MAX as u32));
        assert_eq!(parse_pid(b"2147483648"), Err(ERANGE));
        assert_eq!(parse_pid(b"0"), Err(ERANGE));
        assert_eq!(parse_pid(b"-1"), Err(ERANGE));
        assert_eq!(parse_pid(b"x"), Err(EINVAL));
    }

    fn decide(
        pid: Option<&str>,
        pidfdid: Option<&str>,
        fds: Option<&str>,
        own: Result<u64, Errno>,
    ) -> Result<i32, Errno> {
        decide_listen_fds(
            pid.map(str::as_bytes),
            pidfdid.map(str::as_bytes),
            fds.map(str::as_bytes),
            42,
            || own,
        )
    }

    #[test]
    fn the_descriptors_are_for_the_process_that_the_pid_names() {
        let own = Ok(7);
        assert_eq!(decide(None, None, Some("1"), own), Ok(0));
        assert_eq!(decide(None, None, None, own), Ok(0));
        assert_eq!(decide(Some("x"), None, Some("1"), own), Err(EINVAL));
        assert_eq!(decide(Some("0"), None, Some("1"), own), Err(ERANGE));
        assert_eq!(decide(Some("43"), None, Some("1"), own), Ok(0));
        // The other values are not read if the pid is not ours.
        assert_eq!(decide(Some("43"), Some("x"), Some("x"), own), Ok(0));
        assert_eq!(decide(Some("42"), None, Some("1"), own), Ok(1));
        assert_eq!(decide(Some("42"), None, Some("2"), own), Ok(2));
    }

    #[test]
    fn the_id_of_the_pidfd_is_checked_if_it_is_there() {
        assert_eq!(decide(Some("42"), Some("7"), Some("1"), Ok(7)), Ok(1));
        assert_eq!(decide(Some("42"), Some("8"), Some("1"), Ok(7)), Ok(0));
        assert_eq!(decide(Some("42"), Some("x"), Some("1"), Ok(7)), Err(EINVAL));
        assert_eq!(
            decide(Some("42"), Some("-1"), Some("1"), Ok(7)),
            Err(ERANGE)
        );
        // The kernel does not tell the id: the check is not made.
        let none = Err(Errno(::libc::EOPNOTSUPP));
        assert_eq!(decide(Some("42"), Some("8"), Some("1"), none), Ok(1));
        assert_eq!(decide(Some("42"), Some("8"), None, none), Ok(0));
    }

    #[test]
    fn the_number_of_descriptors_is_checked() {
        let go = |fds: Option<&str>| decide(Some("42"), None, fds, Ok(0));
        assert_eq!(go(None), Ok(0));
        assert_eq!(go(Some("x")), Err(EINVAL));
        assert_eq!(go(Some("")), Err(EINVAL));
        assert_eq!(go(Some("0")), Err(EINVAL));
        assert_eq!(go(Some("-1")), Err(EINVAL));
        assert_eq!(go(Some("2147483644")), Ok(2147483644));
        assert_eq!(go(Some("2147483645")), Err(EINVAL));
        assert_eq!(go(Some("2147483648")), Err(ERANGE));
    }

    #[test]
    fn the_id_of_the_pidfd_of_this_process_is_the_same_each_time() {
        // Linux before 6.9 has no pidfs: then the id is not known.
        match (sys::pidfd_inode_id_self(), sys::pidfd_inode_id_self()) {
            (Ok(a), Ok(b)) => assert_eq!(a, b),
            (Err(Errno(::libc::EOPNOTSUPP | ::libc::ENOSYS)), _) => {}
            (a, b) => panic!("{a:?} {b:?}"),
        }
    }

    #[test]
    fn a_descriptor_is_a_listening_unix_socket_or_it_is_not() {
        let check = |fd: &dyn AsRawFd| sys::is_listening_unix_stream(fd.as_raw_fd());
        assert_eq!(sys::is_listening_unix_stream(-1), Err(Errno(::libc::EBADF)));
        assert_eq!(
            sys::is_listening_unix_stream(1 << 20),
            Err(Errno(::libc::EBADF))
        );
        // A connected socket does not listen.
        let (a, _b) = std::os::unix::net::UnixStream::pair().unwrap();
        assert_eq!(check(&a), Ok(false));
        assert_eq!(check(&std::fs::File::open("/dev/null").unwrap()), Ok(false));
        let path = std::env::temp_dir().join(format!("retmux-listen-{}", std::process::id()));
        let listener = UnixListener::bind(&path).unwrap();
        assert_eq!(check(&listener), Ok(true));
        std::fs::remove_file(&path).unwrap();
        assert_eq!(
            check(&std::net::UdpSocket::bind("127.0.0.1:0").unwrap()),
            Ok(false)
        );
        assert_eq!(
            check(&std::net::TcpListener::bind("127.0.0.1:0").unwrap()),
            Ok(false)
        );
    }
}
