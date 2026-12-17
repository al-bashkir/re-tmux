// retmux only, tmux 3.8 has nothing like it.
//
// Where an agent works: the git branch of its working directory, or else the short path of the
// directory. The agents tick reads it once a second and stores it (src/agents.rs); the sidebar
// only shows the stored value.
#![forbid(unsafe_code)]

use std::{
    ffi::OsStr,
    fs::{self, OpenOptions},
    io::Read,
    os::unix::{ffi::OsStrExt, fs::OpenOptionsExt},
    path::Path,
};

/// The most bytes read from `.git` (a file) and `HEAD`.
const READ_MAX: u64 = 4096;

/// The place of an agent.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Place {
    /// The branch (or a short commit id) of the git work tree that has the directory.
    Branch(Vec<u8>),
    /// The directory, as a short path.
    Dir(Vec<u8>),
}

/// The length in bytes of the first character of `bytes`, from its first byte; a byte that does
/// not start a character counts as one.
fn first_char_len(bytes: &[u8]) -> usize {
    let len = match bytes.first() {
        Some(0xc0..=0xdf) => 2,
        Some(0xe0..=0xef) => 3,
        Some(0xf0..=0xf7) => 4,
        _ => 1,
    };
    len.min(bytes.len())
}

/// A directory component of a path, short: its first character; a component that starts with a
/// dot keeps the dot and the next character (as the prompt of fish does).
fn short_component(component: &[u8]) -> &[u8] {
    let mut len = first_char_len(component);
    if component.first() == Some(&b'.') {
        len += first_char_len(&component[len..]);
    }
    &component[..len]
}

/// The path with the home directory as `~`, and each directory but the last one as its first
/// character: `/home/u/Projects/Work/workDir` is `~/P/W/workDir`. A `home` that is empty or `/` is
/// not replaced.
pub fn short_path(path: &[u8], home: Option<&[u8]>) -> Vec<u8> {
    let home = home
        .map(|h| &h[..h.iter().rposition(|&b| b != b'/').map_or(0, |i| i + 1)])
        .filter(|h| !h.is_empty());
    let full = match home.and_then(|h| path.strip_prefix(h)) {
        Some(rest) if rest.first().is_none_or(|&b| b == b'/') => [b"~", rest].concat(),
        _ => path.to_vec(),
    };
    let mut parts = full.split(|&b| b == b'/');
    let mut out = Vec::with_capacity(full.len());
    let mut part = parts.next().unwrap_or_default();
    for next in parts {
        out.extend_from_slice(short_component(part));
        out.push(b'/');
        part = next;
    }
    out.extend_from_slice(part);
    out
}

/// The branch that the content of a `HEAD` file names: the name of a branch, the target of another
/// kind of ref, or the first 7 characters of a commit id (a detached head). None for an empty or
/// other content.
pub fn branch_of_head(head: &[u8]) -> Option<Vec<u8>> {
    let head = head.trim_ascii();
    if let Some(target) = head.strip_prefix(b"ref:") {
        let target = target.trim_ascii();
        let name = target.strip_prefix(b"refs/heads/").unwrap_or(target);
        return (!name.is_empty()).then(|| name.to_vec());
    }
    (head.len() >= 7 && head.iter().all(u8::is_ascii_hexdigit)).then(|| head[..7].to_vec())
}

/// At most `READ_MAX` bytes of a regular file, None if it cannot be read. The open does not wait
/// (a FIFO would block the server), and only a regular file is read.
pub(crate) fn read_start(path: &Path) -> Option<Vec<u8>> {
    let file = OpenOptions::new()
        .read(true)
        .custom_flags(libc::O_NONBLOCK)
        .open(path)
        .ok()?;
    if !file.metadata().ok()?.is_file() {
        return None;
    }
    let mut bytes = Vec::new();
    file.take(READ_MAX).read_to_end(&mut bytes).ok()?;
    Some(bytes)
}

/// The branch of the git work tree that has `dir`, from the `.git` of `dir` or of the nearest
/// directory above it. No git process runs. None if there is no `.git`, and when the first one
/// that is found has no readable `HEAD`.
pub fn git_branch(dir: &Path) -> Option<Vec<u8>> {
    for d in dir.ancestors() {
        let dot_git = d.join(".git");
        let Ok(meta) = fs::metadata(&dot_git) else {
            continue;
        };
        let git_dir = if meta.is_dir() {
            dot_git
        } else if meta.is_file() {
            // A work tree or a submodule: `gitdir: <path>`, relative to the directory of the file.
            let text = read_start(&dot_git)?;
            let target = text.strip_prefix(b"gitdir:")?.trim_ascii();
            d.join(OsStr::from_bytes(target))
        } else {
            return None;
        };
        return branch_of_head(&read_start(&git_dir.join("HEAD"))?);
    }
    None
}

/// The place of an agent that works in `dir`.
pub fn place_of(dir: &[u8], home: Option<&[u8]>) -> Place {
    match git_branch(Path::new(OsStr::from_bytes(dir))) {
        Some(branch) => Place::Branch(branch),
        None => Place::Dir(short_path(dir, home)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    const HOME: Option<&[u8]> = Some(b"/home/u");

    fn short(path: &str, home: Option<&[u8]>) -> String {
        String::from_utf8(short_path(path.as_bytes(), home)).unwrap()
    }

    #[test]
    fn a_short_path_has_the_first_character_of_each_directory_but_the_last() {
        assert_eq!(
            short("/home/u/Projects/Work/jobs/workDir", HOME),
            "~/P/W/j/workDir"
        );
        assert_eq!(short("/etc/nginx", HOME), "/e/nginx");
        assert_eq!(short("/etc", HOME), "/etc");
        assert_eq!(short("/", HOME), "/");
        assert_eq!(short("", HOME), "");
        assert_eq!(short("/usr/local/bin/", HOME), "/u/l/b/");
        assert_eq!(short("relative/dir/x", None), "r/d/x");
    }

    #[test]
    fn the_home_directory_is_a_tilde_on_a_component_boundary() {
        assert_eq!(short("/home/u", HOME), "~");
        assert_eq!(short("/home/u/", HOME), "~/");
        assert_eq!(short("/home/u/x", HOME), "~/x");
        assert_eq!(short("/home/user2/x", HOME), "/h/u/x");
        assert_eq!(short("/home/u/.config/retmux", HOME), "~/.c/retmux");
        assert_eq!(short("/home/u/../v/x", HOME), "~/../v/x");
        assert_eq!(short("/home/u/a/b", Some(b"/home/u/")), "~/a/b");
    }

    #[test]
    fn a_home_that_is_empty_or_the_root_is_not_replaced() {
        assert_eq!(short("/home/u/x", Some(b"")), "/h/u/x");
        assert_eq!(short("/home/u/x", Some(b"/")), "/h/u/x");
        assert_eq!(short("/home/u/x", None), "/h/u/x");
    }

    #[test]
    fn a_short_path_keeps_whole_characters_and_bytes_that_are_not_utf8() {
        assert_eq!(short("/home/u/Проекты/работа/dir", HOME), "~/П/р/dir");
        assert_eq!(short("/home/u/.ёлка/x", HOME), "~/.ё/x");
        assert_eq!(short("/a/日本語/x", HOME), "/a/日/x");
        assert_eq!(short_path(b"/\xffab/\xe3\x81/x", None), b"/\xff/\xe3\x81/x");
        assert_eq!(short_path(b"/home/u/\xffz/x", HOME), b"~/\xff/x");
    }

    fn branch(head: &str) -> Option<String> {
        branch_of_head(head.as_bytes()).map(|b| String::from_utf8(b).unwrap())
    }

    #[test]
    fn the_head_of_a_branch_names_it() {
        assert_eq!(branch("ref: refs/heads/main\n").as_deref(), Some("main"));
        assert_eq!(
            branch("ref: refs/heads/feat/new-conf\n").as_deref(),
            Some("feat/new-conf")
        );
        assert_eq!(branch("ref: refs/heads/x").as_deref(), Some("x"));
        assert_eq!(
            branch("ref: refs/remotes/o/x\n").as_deref(),
            Some("refs/remotes/o/x")
        );
    }

    #[test]
    fn a_detached_head_is_the_start_of_the_commit_id() {
        let id = "0123456789abcdef0123456789abcdef01234567";
        assert_eq!(branch(&format!("{id}\n")).as_deref(), Some("0123456"));
        assert_eq!(branch(id).as_deref(), Some("0123456"));
    }

    #[test]
    fn a_head_that_is_empty_or_junk_has_no_branch() {
        for head in [
            "",
            "\n",
            "ref:",
            "ref: \n",
            "ref: refs/heads/\n",
            "xyz\n",
            "abc\n",
        ] {
            assert_eq!(branch(head), None, "{head:?}");
        }
        assert_eq!(branch_of_head(b"\xff\xfe"), None);
    }

    /// A directory that is made for a test and removed at its end.
    struct Temp(PathBuf);

    impl Temp {
        fn new(name: &str) -> Self {
            let dir =
                std::env::temp_dir().join(format!("retmux-place-{}-{name}", std::process::id()));
            let _ = fs::remove_dir_all(&dir);
            fs::create_dir_all(&dir).unwrap();
            Temp(dir)
        }
    }

    impl Drop for Temp {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    fn branch_in(dir: &Path) -> Option<String> {
        git_branch(dir).map(|b| String::from_utf8(b).unwrap())
    }

    #[test]
    fn a_head_that_is_not_a_regular_file_is_not_read() {
        // A FIFO would block an open for reading, and the server with it.
        let t = Temp::new("fifo");
        fs::create_dir_all(t.0.join(".git")).unwrap();
        let fifo = std::ffi::CString::new(t.0.join(".git/HEAD").as_os_str().as_bytes());
        crate::sys::mkfifo(&fifo.unwrap(), 0o600).unwrap();
        let (tx, rx) = std::sync::mpsc::channel();
        let dir = t.0.clone();
        crate::sys::spawn_thread(None, move || tx.send(git_branch(&dir)))
            .expect("failed to spawn thread");
        let got = rx.recv_timeout(std::time::Duration::from_secs(2));
        assert_eq!(got, Ok(None), "git_branch waited on the FIFO");
    }

    #[test]
    fn the_branch_is_found_from_a_directory_below_the_work_tree() {
        let t = Temp::new("walk");
        let deep = t.0.join("a/b");
        fs::create_dir_all(&deep).unwrap();
        fs::create_dir_all(t.0.join(".git")).unwrap();
        fs::write(t.0.join(".git/HEAD"), "ref: refs/heads/feat/x\n").unwrap();
        assert_eq!(branch_in(&deep).as_deref(), Some("feat/x"));
        assert_eq!(branch_in(&t.0).as_deref(), Some("feat/x"));
    }

    #[test]
    fn a_git_file_points_to_the_git_directory_also_by_a_relative_path() {
        let t = Temp::new("file");
        fs::create_dir_all(t.0.join("real/wt")).unwrap();
        fs::write(t.0.join("real/wt/HEAD"), "ref: refs/heads/wt-branch\n").unwrap();
        fs::create_dir_all(t.0.join("work/sub")).unwrap();
        fs::write(t.0.join("work/.git"), "gitdir: ../real/wt\n").unwrap();
        assert_eq!(
            branch_in(&t.0.join("work/sub")).as_deref(),
            Some("wt-branch")
        );
        let absolute = format!("gitdir: {}\n", t.0.join("real/wt").display());
        fs::write(t.0.join("work/.git"), absolute).unwrap();
        assert_eq!(branch_in(&t.0.join("work")).as_deref(), Some("wt-branch"));
    }

    #[test]
    fn a_detached_head_in_a_work_tree_is_the_short_commit_id() {
        let t = Temp::new("detached");
        fs::create_dir_all(t.0.join(".git")).unwrap();
        fs::write(
            t.0.join(".git/HEAD"),
            "89abcdef0123456789abcdef0123456789abcdef\n",
        )
        .unwrap();
        assert_eq!(branch_in(&t.0).as_deref(), Some("89abcde"));
    }

    #[test]
    fn no_git_directory_and_an_unreadable_head_give_no_branch() {
        let t = Temp::new("none");
        let dir = t.0.join("a");
        fs::create_dir_all(&dir).unwrap();
        assert_eq!(branch_in(&dir), None);
        // The nearest `.git` has no HEAD: the walk stops there.
        fs::create_dir_all(t.0.join(".git")).unwrap();
        fs::write(t.0.join(".git/HEAD"), "ref: refs/heads/outer\n").unwrap();
        fs::create_dir_all(dir.join(".git")).unwrap();
        assert_eq!(branch_in(&dir), None);
        // A `.git` file that is not a gitdir line.
        fs::remove_dir_all(dir.join(".git")).unwrap();
        fs::write(dir.join(".git"), "junk\n").unwrap();
        assert_eq!(branch_in(&dir), None);
    }

    #[test]
    fn a_place_is_the_branch_or_else_the_short_directory() {
        let t = Temp::new("place");
        fs::create_dir_all(t.0.join("proj/src")).unwrap();
        fs::create_dir_all(t.0.join("proj/.git")).unwrap();
        fs::write(t.0.join("proj/.git/HEAD"), "ref: refs/heads/dev\n").unwrap();
        let dir = t.0.join("proj/src");
        assert_eq!(
            place_of(dir.as_os_str().as_bytes(), None),
            Place::Branch(b"dev".to_vec())
        );
        let plain = Temp::new("plain");
        let home = plain.0.as_os_str().as_bytes().to_vec();
        let work = plain.0.join("Projects/Work");
        fs::create_dir_all(&work).unwrap();
        assert_eq!(
            place_of(work.as_os_str().as_bytes(), Some(&home)),
            Place::Dir(b"~/P/Work".to_vec())
        );
    }
}
