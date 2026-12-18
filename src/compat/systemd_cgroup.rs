#![forbid(unsafe_code)]
//! The unit, the user unit and the user slice of a process, as libsystemd gives them
//! (`sd_pid_get_unit`, `sd_pid_get_user_unit` and `sd_pid_get_user_slice`, v259), without the
//! library: the rules are the ones of `cgroup-util.c`, `unit-name.c` and `path-util.c` of systemd.
//! The functions that take a path are pure; the ones with a pid read `/proc`.

use crate::sys::Errno;

const NAME_MAX: usize = 255;
const UNIT_NAME_MAX: usize = 256;
const ROOT_SLICE: &[u8] = b"-.slice";
const UNIT_TYPES: [&[u8]; 11] = [
    b"service",
    b"socket",
    b"target",
    b"device",
    b"mount",
    b"automount",
    b"swap",
    b"timer",
    b"path",
    b"slice",
    b"scope",
];

/// A path of `/proc/PID/cgroup` as the kernel gives it, minus the root of the cgroup of init
/// (`cg_pid_get_path_shifted`).
pub fn pid_path_shifted(pid: u32) -> Result<Vec<u8>, Errno> {
    let raw = pid_path(pid)?;
    let root = root_path()?;
    Ok(shift_path(&raw, &root).to_vec())
}

/// The unit of a (shifted) cgroup path: `cg_path_get_unit_full`. The error is `ENXIO` if the path
/// has no unit.
pub fn unit(path: &[u8]) -> Result<Vec<u8>, Errno> {
    let unit = decode_unit(skip_slices(path))?;
    // The slices were skipped, so no slice is accepted now.
    if unit.ends_with(b".slice") {
        return Err(Errno(::libc::ENXIO));
    }
    Ok(unit)
}

/// The unit of the user manager or the session that a (shifted) path is in
/// (`cg_path_get_user_unit_full`).
pub fn user_unit(path: &[u8]) -> Result<Vec<u8>, Errno> {
    unit(skip_user_prefix(path).ok_or(Errno(::libc::ENXIO))?)
}

/// The right-most slice that comes before the first other unit of a (shifted) path
/// (`cg_path_get_slice`): `-.slice` if there is none.
pub fn slice(path: &[u8]) -> Result<Vec<u8>, Errno> {
    let mut rest = path;
    let mut found = None;
    loop {
        let (component, next) = first_component(rest, false)?;
        rest = next;
        match component {
            Some((first, len)) if valid_slice_name(&first[..len]) => found = Some(&first[..len]),
            _ => break,
        }
    }
    match found {
        Some(component) => decode_unit(component),
        None => Ok(ROOT_SLICE.to_vec()),
    }
}

/// The slice of the user manager or the session of a (shifted) path (`cg_path_get_user_slice`).
pub fn user_slice(path: &[u8]) -> Result<Vec<u8>, Errno> {
    slice(skip_user_prefix(path).ok_or(Errno(::libc::ENXIO))?)
}

/// The cgroup of a process, as `/proc/PID/cgroup` has it for the unified hierarchy
/// (`cg_pid_get_path`).
fn pid_path(pid: u32) -> Result<Vec<u8>, Errno> {
    let text = std::fs::read(format!("/proc/{pid}/cgroup")).map_err(|e| match e.kind() {
        std::io::ErrorKind::NotFound => Errno(::libc::ESRCH),
        _ => Errno(e.raw_os_error().unwrap_or(::libc::EIO)),
    })?;
    for line in text.split(|&c| c == b'\n') {
        let Some(line) = line.strip_prefix(b"0:") else {
            continue;
        };
        let Some(colon) = line.iter().position(|&c| c == b':') else {
            continue;
        };
        let path = &line[colon + 1..];
        // A path from outside the cgroup namespace is refused.
        if path.starts_with(b"/../") {
            return Err(Errno(::libc::EUNATCH));
        }
        // A zombie has a suffix.
        return Ok(path.strip_suffix(b" (deleted)").unwrap_or(path).to_vec());
    }
    Err(Errno(::libc::ENODATA))
}

/// The root of the cgroup tree: the cgroup of process 1 without `/init.scope`
/// (`cg_get_root_path`).
fn root_path() -> Result<Vec<u8>, Errno> {
    let path = pid_path(1)?;
    Ok(path.strip_suffix(b"/init.scope").unwrap_or(&path).to_vec())
}

/// `cg_shift_path`: the path without its root, with the slash before the rest, or the path
/// unchanged if it is not below the root.
fn shift_path<'a>(cgroup: &'a [u8], root: &[u8]) -> &'a [u8] {
    path_startswith(cgroup, root).unwrap_or(cgroup)
}

/// `skip_slash_or_dot` of `path-util.c`: drop the slashes and the `./` that start the path.
fn skip_slash_or_dot(mut p: &[u8]) -> &[u8] {
    loop {
        match p {
            [b'/', rest @ ..] | [b'.', b'/', rest @ ..] => p = rest,
            _ => return p,
        }
    }
}

/// A component of a path: the path that starts with it, and the length of the component.
type Component<'a> = Option<(&'a [u8], usize)>;

/// `path_find_first_component`: the first component and the rest of the path. There is no
/// component at the end of the path, or at a `.` that ends it. A component that is too long is an
/// error, and so is `..` unless it is accepted.
fn first_component(p: &[u8], accept_dot_dot: bool) -> Result<(Component<'_>, &[u8]), Errno> {
    let first = skip_slash_or_dot(p);
    if first.is_empty() {
        return Ok((None, first));
    }
    if first == b"." {
        return Ok((None, &first[1..]));
    }
    let len = first.iter().position(|&c| c == b'/').unwrap_or(first.len());
    if len > NAME_MAX || (!accept_dot_dot && &first[..len] == b"..") {
        return Err(Errno(::libc::EINVAL));
    }
    let next = skip_slash_or_dot(&first[len..]);
    let next = if next == b"." { &next[1..] } else { next };
    Ok((Some((first, len)), next))
}

/// `path_startswith_full` with `PATH_STARTSWITH_REFUSE_DOT_DOT` and
/// `PATH_STARTSWITH_RETURN_LEADING_SLASH`: the rest of `original` after the components of
/// `prefix`, starting at the slash before it. None if `prefix` is not a prefix, or if there is no
/// slash before the rest (as in systemd, the path that is equal to the prefix has none).
fn path_startswith<'a>(original: &'a [u8], prefix: &[u8]) -> Option<&'a [u8]> {
    if (original.first() == Some(&b'/')) != (prefix.first() == Some(&b'/')) {
        return None;
    }
    let (mut path, mut prefix) = (original, prefix);
    loop {
        let (m, next_path) = first_component(path, false).ok()?;
        path = next_path;
        let (n, next_prefix) = first_component(prefix, false).ok()?;
        prefix = next_prefix;
        let Some((q, n)) = n else {
            let p = m.map_or(path, |(first, _)| first);
            let at = (original.len() - p.len()).checked_sub(1)?;
            return (original[at] == b'/').then(|| &original[at..]);
        };
        let (p, m) = m?;
        if m != n || p[..m] != q[..n] {
            return None;
        }
    }
}

/// `cg_unescape`: one `_` at the start protects a name that the kernel could use.
fn unescape(p: &[u8]) -> &[u8] {
    p.strip_prefix(b"_").unwrap_or(p)
}

#[derive(Debug, PartialEq, Clone, Copy)]
enum UnitClass {
    /// `foo.service`
    Plain,
    /// `foo@.service`
    Template,
    /// `foo@bar.service`
    Instance,
}

/// `unit_name_is_valid` for the three classes: what class the name is, or none if it is not a
/// valid unit name.
fn unit_class(n: &[u8]) -> Option<UnitClass> {
    if n.is_empty() || n.len() >= UNIT_NAME_MAX {
        return None;
    }
    let dot = n.iter().rposition(|&c| c == b'.')?;
    if dot == 0 || !UNIT_TYPES.contains(&&n[dot + 1..]) {
        return None;
    }
    let valid = |c: &u8| c.is_ascii_alphanumeric() || b"@:-_.\\".contains(c);
    if !n[..dot].iter().all(valid) {
        return None;
    }
    match n[..dot].iter().position(|&c| c == b'@') {
        None => Some(UnitClass::Plain),
        Some(0) => None,
        Some(at) if dot > at + 1 => Some(UnitClass::Instance),
        Some(_) => Some(UnitClass::Template),
    }
}

/// `unit_name_to_instance`: the instance of a name like `user@1000.service`, when the name is
/// valid and has one.
fn instance(n: &[u8]) -> Option<&[u8]> {
    if unit_class(n)? != UnitClass::Instance {
        return None;
    }
    let after = &n[n.iter().position(|&c| c == b'@')? + 1..];
    Some(&after[..after.iter().rposition(|&c| c == b'.')?])
}

/// `cg_path_decode_unit`: the unit that is the first component of the path.
fn decode_unit(cgroup: &[u8]) -> Result<Vec<u8>, Errno> {
    let n = cgroup
        .iter()
        .position(|&c| c == b'/')
        .unwrap_or(cgroup.len());
    let name = unescape(&cgroup[..n]);
    if n < 3
        || !matches!(
            unit_class(name),
            Some(UnitClass::Plain | UnitClass::Instance)
        )
    {
        return Err(Errno(::libc::ENXIO));
    }
    Ok(name.to_vec())
}

/// `valid_slice_name`: a name like `user-1000.slice`, in the form that the cgroup has.
fn valid_slice_name(p: &[u8]) -> bool {
    p.len() >= b"x.slice".len()
        && p.ends_with(b".slice")
        && unit_class(unescape(p)) == Some(UnitClass::Plain)
}

fn skip_leading_slash(p: &[u8]) -> &[u8] {
    &p[p.iter().take_while(|&&c| c == b'/').count()..]
}

/// The component that the path starts with, after its leading slashes (as `strcspn` does).
fn first_part(p: &[u8]) -> (&[u8], &[u8]) {
    let p = skip_leading_slash(p);
    p.split_at(p.iter().position(|&c| c == b'/').unwrap_or(p.len()))
}

/// `skip_slices`: the path after all the slices that it starts with.
fn skip_slices(mut p: &[u8]) -> &[u8] {
    loop {
        let (part, rest) = first_part(p);
        if !valid_slice_name(part) {
            return skip_leading_slash(p);
        }
        p = rest;
    }
}

/// `skip_session`: the path after a `session-ID.scope` that it starts with.
fn skip_session(p: &[u8]) -> Option<&[u8]> {
    let (part, rest) = first_part(p);
    if part.len() < b"session-x.scope".len() {
        return None;
    }
    let id = part.strip_prefix(b"session-")?.strip_suffix(b".scope")?;
    // The id of a session: letters and digits only.
    (!id.is_empty() && id.iter().all(u8::is_ascii_alphanumeric)).then(|| skip_leading_slash(rest))
}

/// `parse_uid`: a decimal number with no sign, no space and no leading zero, that is a valid
/// user id (not 65535 and not 4294967295).
fn is_uid(s: &[u8]) -> bool {
    if s.is_empty() || !s.iter().all(u8::is_ascii_digit) || (s[0] == b'0' && s.len() > 1) {
        return false;
    }
    std::str::from_utf8(s)
        .ok()
        .and_then(|s| s.parse::<u32>().ok())
        .is_some_and(|uid| uid != 0xFFFF && uid != u32::MAX)
}

/// `capsule_name_is_valid`: a file name that makes a valid user name with `c-` before it (the
/// letters, the digits, `_` and `-`, and at most 31 bytes with the `c-`).
fn is_capsule_name(s: &[u8]) -> bool {
    !s.is_empty()
        && s.len() + 2 <= 31
        && s.iter()
            .all(|&c| c.is_ascii_alphanumeric() || c == b'_' || c == b'-')
}

/// `skip_user_manager`: the path after a `user@UID.service` or `capsule@NAME.service` that it
/// starts with.
fn skip_user_manager(p: &[u8]) -> Option<&[u8]> {
    let (part, rest) = first_part(p);
    if part.len() < b"user@x.service".len() {
        return None;
    }
    let i = instance(part)?;
    let ok = (part.starts_with(b"user@") && is_uid(i))
        || (part.starts_with(b"capsule@") && is_capsule_name(i));
    ok.then(|| skip_leading_slash(rest))
}

/// `skip_user_prefix`: the path after the slices and the user manager, or the session, that it
/// starts with.
fn skip_user_prefix(path: &[u8]) -> Option<&[u8]> {
    let e = skip_slices(path);
    skip_user_manager(e).or_else(|| skip_session(e))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn text(r: Result<Vec<u8>, Errno>) -> Result<String, i32> {
        r.map(|v| String::from_utf8(v).unwrap()).map_err(|e| e.0)
    }

    const ENXIO: i32 = ::libc::ENXIO;

    type Name = Result<&'static str, i32>;

    /// path, unit, user unit, user slice
    fn cases() -> Vec<(&'static str, Name, Name, Name)> {
        vec![
            (
                "/user.slice/user-1000.slice/user@1000.service/app.slice/app-foot@x.service",
                Ok("user@1000.service"),
                Ok("app-foot@x.service"),
                Ok("app.slice"),
            ),
            (
                "/user.slice/user-1000.slice/session-2.scope",
                Ok("session-2.scope"),
                Err(ENXIO),
                Ok("-.slice"),
            ),
            (
                "/system.slice/sshd.service",
                Ok("sshd.service"),
                Err(ENXIO),
                Err(ENXIO),
            ),
            ("/init.scope", Ok("init.scope"), Err(ENXIO), Err(ENXIO)),
            (
                "/system.slice/_foo.service",
                Ok("foo.service"),
                Err(ENXIO),
                Err(ENXIO),
            ),
            (
                "/a.slice/a-b.slice/x.service",
                Ok("x.service"),
                Err(ENXIO),
                Err(ENXIO),
            ),
            ("/", Err(ENXIO), Err(ENXIO), Err(ENXIO)),
            ("", Err(ENXIO), Err(ENXIO), Err(ENXIO)),
            (
                "/user.slice/user-1000.slice/user@1000.service/init.scope",
                Ok("user@1000.service"),
                Ok("init.scope"),
                Ok("-.slice"),
            ),
            // The user manager is a unit of its own, not a slice, and a name with a leading zero
            // is not a user id.
            (
                "/user.slice/user@01.service/x.service",
                Ok("user@01.service"),
                Err(ENXIO),
                Err(ENXIO),
            ),
            (
                "/user.slice/capsule@web.service/x.service",
                Ok("capsule@web.service"),
                Ok("x.service"),
                Ok("-.slice"),
            ),
            // A unit is not a slice, and a slice name needs its suffix.
            ("/x.slice/y.slice", Err(ENXIO), Err(ENXIO), Err(ENXIO)),
        ]
    }

    #[test]
    fn the_unit_the_user_unit_and_the_user_slice_of_a_path() {
        for (path, unit_, user_unit_, user_slice_) in cases() {
            let p = path.as_bytes();
            assert_eq!(text(unit(p)), unit_.map(String::from), "unit of {path}");
            assert_eq!(
                text(user_unit(p)),
                user_unit_.map(String::from),
                "user unit of {path}"
            );
            assert_eq!(
                text(user_slice(p)),
                user_slice_.map(String::from),
                "user slice of {path}"
            );
        }
    }

    #[test]
    fn the_slice_of_a_path() {
        let slice_ = |p: &str| text(slice(p.as_bytes()));
        assert_eq!(
            slice_("/a.slice/a-b.slice/x.service"),
            Ok("a-b.slice".into())
        );
        assert_eq!(
            slice_("/user.slice/user-1000.slice/session-2.scope"),
            Ok("user-1000.slice".into())
        );
        assert_eq!(
            slice_("/system.slice/sshd.service"),
            Ok("system.slice".into())
        );
        assert_eq!(slice_("/init.scope"), Ok("-.slice".into()));
        assert_eq!(slice_("/"), Ok("-.slice".into()));
        assert_eq!(slice_("/_a.slice/b.service"), Ok("a.slice".into()));
        // ".." is an error, and "." is nothing.
        assert_eq!(slice_("/a.slice/../b.slice"), Err(::libc::EINVAL));
        assert_eq!(slice_("/./a.slice/./b.service"), Ok("a.slice".into()));
        // A component that is too long.
        assert_eq!(
            slice_(&format!("/{}.slice", "a".repeat(300))),
            Err(::libc::EINVAL)
        );
    }

    #[test]
    fn a_name_that_is_too_long_is_not_a_unit() {
        let ok = format!(
            "{}.service",
            "a".repeat(UNIT_NAME_MAX - 1 - ".service".len())
        );
        assert_eq!(ok.len(), UNIT_NAME_MAX - 1);
        assert_eq!(text(unit(format!("/{ok}").as_bytes())), Ok(ok.clone()));
        let long = format!("{}.service", "a".repeat(UNIT_NAME_MAX - ".service".len()));
        assert_eq!(text(unit(format!("/{long}").as_bytes())), Err(ENXIO));
    }

    #[test]
    fn the_unit_names_that_are_valid() {
        use UnitClass::*;
        assert_eq!(unit_class(b"a.service"), Some(Plain));
        assert_eq!(unit_class(b"a@.service"), Some(Template));
        assert_eq!(unit_class(b"a@b.service"), Some(Instance));
        assert_eq!(unit_class(b"a@b@c.service"), Some(Instance));
        assert_eq!(unit_class(b"@b.service"), None);
        assert_eq!(unit_class(b".service"), None);
        assert_eq!(unit_class(b"a.unknown"), None);
        assert_eq!(unit_class(b"a b.service"), None);
        assert_eq!(unit_class(b"a/b.service"), None);
        assert_eq!(unit_class(b"a\\x2db.mount"), Some(Plain));
        assert_eq!(instance(b"user@1000.service"), Some(&b"1000"[..]));
        assert_eq!(instance(b"a.service"), None);
        assert_eq!(instance(b"a@.service"), None);
    }

    #[test]
    fn a_path_below_the_root_loses_its_root() {
        let shift = |p: &str, r: &str| {
            String::from_utf8(shift_path(p.as_bytes(), r.as_bytes()).to_vec()).unwrap()
        };
        assert_eq!(shift("/a/b/c", "/a"), "/b/c");
        assert_eq!(shift("/a/b/c", "/a/b/"), "/c");
        assert_eq!(shift("/a/b", "/"), "/a/b");
        assert_eq!(shift("/a/b", ""), "/a/b");
        assert_eq!(shift("/x/b", "/a"), "/x/b");
        // The path that is equal to the root has no slash before the rest: it stays as it is.
        assert_eq!(shift("/a/b", "/a/b"), "/a/b");
        assert_eq!(shift("/a/b/", "/a/b"), "/");
        // ".." is refused.
        assert_eq!(shift("/a/../b", "/a"), "/a/../b");
    }

    #[test]
    fn the_user_ids_and_the_capsule_names() {
        assert!(is_uid(b"1000"));
        assert!(is_uid(b"0"));
        assert!(!is_uid(b"01"));
        assert!(!is_uid(b"+1"));
        assert!(!is_uid(b""));
        assert!(!is_uid(b"65535"));
        assert!(!is_uid(b"4294967295"));
        assert!(!is_uid(b"4294967296"));
        assert!(is_capsule_name(b"web_1-x"));
        assert!(!is_capsule_name(b"a.b"));
        assert!(!is_capsule_name(&[b'a'; 30]));
        assert!(is_capsule_name(&[b'a'; 29]));
    }

    /// `ps` asks libsystemd for the unit and the user unit of each process: ours must be the same.
    #[test]
    fn the_units_of_the_processes_are_the_ones_that_ps_prints() {
        let mut ours = std::collections::BTreeMap::new();
        for entry in std::fs::read_dir("/proc").unwrap().flatten() {
            let Some(pid) = entry
                .file_name()
                .to_str()
                .and_then(|n| n.parse::<u32>().ok())
            else {
                continue;
            };
            if let Ok(path) = pid_path_shifted(pid) {
                ours.insert(pid, (unit(&path).ok(), user_unit(&path).ok()));
            }
        }
        let list = ours
            .keys()
            .map(u32::to_string)
            .collect::<Vec<_>>()
            .join(",");
        let out = match std::process::Command::new("ps")
            .args(["-o", "pid=,unit=,uunit=", "-p", &list])
            .output()
        {
            Ok(out) if out.status.success() || !out.stdout.is_empty() => out,
            _ => {
                crate::c_eprintln!("ps is missing or does not know the unit columns: skipped");
                return;
            }
        };
        let name = |s: &str| (s != "-").then(|| s.as_bytes().to_vec());
        let mut compared = 0;
        for line in String::from_utf8_lossy(&out.stdout).lines() {
            let f: Vec<&str> = line.split_whitespace().collect();
            let [pid, unit_, user_unit_] = f[..] else {
                continue;
            };
            let Ok(pid) = pid.parse::<u32>() else {
                continue;
            };
            // A process that ended after the list was made is not in the map, or has other values.
            if !std::path::Path::new(&format!("/proc/{pid}")).exists() {
                continue;
            }
            if let Some((u, uu)) = ours.get(&pid) {
                assert_eq!((u, uu), (&name(unit_), &name(user_unit_)), "pid {pid}");
                compared += 1;
            }
        }
        assert!(
            compared >= 5,
            "only {compared} processes were compared with ps"
        );
    }
}
