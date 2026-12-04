// retmux only, tmux 3.8 has nothing like it.
//
// Which agent runs in a pane: the names of the known agents, the unwrap of runtimes and shells,
// and the walk of the foreground job of the pane.
#[cfg(any(target_os = "linux", test))]
use std::collections::VecDeque;
#[cfg(target_os = "linux")]
use std::{fs::File, io::Read};

/// The program names of the known agents (herdr's list, and aider, goose, crush).
const KNOWN_NAMES: &[&[u8]] = &[
    b"pi",
    b"claude",
    b"claude-code",
    b"codex",
    b"gemini",
    b"cursor",
    b"cursor-agent",
    b"devin",
    b"devin-cli",
    b"agy",
    b"antigravity",
    b"antigravity-cli",
    b"cline",
    b".cline",
    b"omp",
    b"mastracode",
    b"mastra-code",
    b"opencode",
    b"opencode2",
    b"open-code",
    b"copilot",
    b"github-copilot",
    b"ghcs",
    b"kimi",
    b"kimi-code",
    b"kiro",
    b"kiro-cli",
    b"droid",
    b"amp",
    b"amp-local",
    b"grok",
    b"grok-build",
    b"hermes",
    b"hermes-agent",
    b"kilo",
    b"kilo-code",
    b"qodercli",
    b"qoderclicn",
    b"qoder",
    b"qodercn",
    b"qwen",
    b"qwen-code",
    b"letta",
    b"letta-code",
    b"maki",
    b"muse",
    b"muse-code",
    b"muse-cli",
    b"aider",
    b"goose",
    b"crush",
];
/// Most processes that one name check looks at.
#[cfg(any(target_os = "linux", target_os = "macos", test))]
const JOB_MAX: usize = 32;
/// Most bytes read from one /proc file: the words that count are at the start.
#[cfg(target_os = "linux")]
const READ_MAX: usize = 4096;
/// Most bytes that the arguments and the environment of one process can have on macOS, for the
/// process to be read.
#[cfg(target_os = "macos")]
const PROCARGS_MAX: usize = 1 << 20;
/// The kind of `proc_listpids` that lists the processes of one process group (libproc.h; the libc
/// crate has the function, not the constant).
#[cfg(target_os = "macos")]
const PROC_PGRP_ONLY: u32 = 2;

/// The name of a program from one word of its command line: the base name, without the dash of a
/// login shell, up to the first dot (so "/usr/lib/x/codex.js" gives "codex"; a dot at the start
/// stays, as in ".cline"), in lower case.
fn normalize(word: &[u8]) -> Vec<u8> {
    let base = word.rsplit(|&b| b == b'/').next().unwrap_or_default();
    let base = base.strip_prefix(b"-").unwrap_or(base);
    let end = base
        .iter()
        .skip(1)
        .position(|&b| b == b'.')
        .map_or(base.len(), |i| i + 1);
    base[..end].to_ascii_lowercase()
}

/// The agent name for a program `name` (already normalized): a known name, "muse" for the
/// versioned binary of Muse, or a name in `extra` (the words of @agents-names).
fn label(name: &[u8], extra: &[u8]) -> Option<Vec<u8>> {
    if name.is_empty() {
        return None;
    }
    if KNOWN_NAMES.contains(&name) {
        return Some(name.to_vec());
    }
    if name
        .strip_prefix(b"muse-bin-")
        .and_then(<[u8]>::first)
        .is_some_and(u8::is_ascii_digit)
    {
        return Some(b"muse".to_vec());
    }
    extra
        .split(|&b| matches!(b, b' ' | b',' | b'\t'))
        .any(|word| normalize(word) == name)
        .then(|| name.to_vec())
}

/// True for the programs that run another program given on their command line: JavaScript and
/// Python runtimes and shells. `name` is normalized.
fn is_runtime(name: &[u8]) -> bool {
    matches!(
        name,
        b"node" | b"bun" | b"python" | b"sh" | b"bash" | b"dash" | b"zsh" | b"fish"
    ) || name
        .strip_prefix(b"python")
        .is_some_and(|rest| rest.iter().all(u8::is_ascii_digit))
}

/// The first word of the argument of `-c` of a shell, without quotes at its ends.
fn first_word(arg: &[u8]) -> Option<&[u8]> {
    let mut word = arg
        .split(u8::is_ascii_whitespace)
        .find(|word| !word.is_empty())?;
    while let [b'\'' | b'"', rest @ ..] = word {
        word = rest;
    }
    while let [rest @ .., b'\'' | b'"'] = word {
        word = rest;
    }
    (!word.is_empty()).then_some(word)
}

/// The program that a runtime runs, from the words of its command line: the script of node, bun
/// and python, the command of `sh -c`. None if the first word is not a runtime, or if the program
/// is code on the command line (`node -e`, `python -c`, `python -m`).
fn wrapped_program<'a>(argv: &[&'a [u8]]) -> Option<&'a [u8]> {
    let runtime = normalize(argv.first()?);
    if !is_runtime(&runtime) {
        return None;
    }
    let js = runtime == b"node" || runtime == b"bun";
    let python = runtime.starts_with(b"python");
    let mut words = argv[1..].iter().copied();
    while let Some(word) = words.next() {
        let inline = if js {
            word.starts_with(b"-e")
                || word.starts_with(b"--eval=")
                || word.starts_with(b"--print=")
                || matches!(word, b"--eval" | b"-p" | b"--print")
        } else if python {
            word.starts_with(b"-c") || word.starts_with(b"-m")
        } else {
            false
        };
        match word {
            b"--" => return words.next(),
            _ if inline => return None,
            b"-c" if !js && !python => return first_word(words.next()?),
            b"-r"
            | b"--require"
            | b"--loader"
            | b"--import"
            | b"--experimental-loader"
            | b"--inspect-port"
            | b"-W"
            | b"-X"
            | b"-o" => {
                words.next();
            }
            _ if word.starts_with(b"-") => (),
            _ => return Some(word),
        }
    }
    None
}

/// The agent name in a command line (the words are separated by NUL), if there is one: the first
/// word, the program that it runs if it is a runtime, or the second word (for "npx claude"). The
/// words of `extra` (the option @agents-names) are agent names too.
pub fn agent_name(cmdline: &[u8], extra: &[u8]) -> Option<Vec<u8>> {
    let words: Vec<&[u8]> = cmdline
        .split(|&b| b == 0)
        .filter(|word| !word.is_empty())
        .collect();
    label(&normalize(words.first()?), extra)
        .or_else(|| wrapped_program(&words).and_then(|word| label(&normalize(word), extra)))
        .or_else(|| label(&normalize(words.get(1)?), extra))
}

/// The name of the program of a command line, for an agent that has no known name: the base name
/// of its first word, or "agent" if there is none.
pub fn command_name(cmdline: &[u8]) -> Vec<u8> {
    let word = cmdline.split(|&b| b == 0).next().unwrap_or_default();
    match word.rsplit(|&b| b == b'/').next() {
        Some(base) if !base.is_empty() => base.to_vec(),
        _ => b"agent".to_vec(),
    }
}

/// What a process says about itself in /proc/PID/stat.
#[cfg(any(target_os = "linux", test))]
struct ProcInfo {
    comm: Vec<u8>,
    state: u8,
    pgrp: i32,
}

/// Read the fields of a /proc/PID/stat line. The name of the program (comm) is between the first
/// `(` and the last `)`: it can hold both and spaces.
#[cfg(any(target_os = "linux", test))]
fn parse_stat(stat: &[u8]) -> Option<ProcInfo> {
    let open = stat.iter().position(|&b| b == b'(')?;
    let close = stat.iter().rposition(|&b| b == b')')?;
    let comm = stat.get(open + 1..close)?.to_vec();
    let mut fields = stat[close + 1..]
        .split(u8::is_ascii_whitespace)
        .filter(|field| !field.is_empty());
    let state = *fields.next()?.first()?;
    let _ppid = fields.next()?;
    let pgrp = std::str::from_utf8(fields.next()?).ok()?.parse().ok()?;
    Some(ProcInfo { comm, state, pgrp })
}

/// The process IDs in a children file of /proc. `cut` is true when the read stopped at the limit:
/// the last word can be half a number and is dropped.
#[cfg(any(target_os = "linux", test))]
fn parse_pids(text: &[u8], cut: bool) -> Vec<i32> {
    let mut words: Vec<&[u8]> = text
        .split(u8::is_ascii_whitespace)
        .filter(|word| !word.is_empty())
        .collect();
    if cut {
        words.pop();
    }
    words
        .into_iter()
        .filter_map(|word| std::str::from_utf8(word).ok()?.parse().ok())
        .collect()
}

/// The agent name of the job (process group) `pgrp`. The walk goes down from `roots` (the leader
/// of the job and the shell of the pane), breadth first, over at most `JOB_MAX` processes. A process
/// of the job counts by its comm, which needs no read of the command line, and then by its command
/// line, unless it is in a state where the read can block (D) or that has no command line. The
/// children of every process are walked, in the job or not: a job can be a script that starts the
/// agent, or a pipeline that the shell started.
#[cfg(any(target_os = "linux", test))]
fn job_agent_name(
    pgrp: i32,
    roots: [i32; 2],
    extra: &[u8],
    mut info: impl FnMut(i32) -> Option<ProcInfo>,
    mut children: impl FnMut(i32) -> Vec<i32>,
    mut cmdline: impl FnMut(i32) -> Option<Vec<u8>>,
) -> Option<Vec<u8>> {
    let mut queue: VecDeque<i32> = roots.into_iter().filter(|&pid| pid > 0).collect();
    let mut visited = Vec::new();
    while let Some(pid) = queue.pop_front() {
        if visited.contains(&pid) {
            continue;
        }
        if visited.len() == JOB_MAX {
            break;
        }
        visited.push(pid);
        if let Some(proc) = info(pid).filter(|proc| proc.pgrp == pgrp) {
            if let Some(name) = label(&normalize(&proc.comm), extra) {
                return Some(name);
            }
            if !matches!(proc.state, b'D' | b'Z' | b'X' | b'x')
                && let Some(name) = cmdline(pid).and_then(|line| agent_name(&line, extra))
            {
                return Some(name);
            }
        }
        queue.extend(children(pid).into_iter().take(JOB_MAX));
    }
    None
}

/// The first bytes of a file of /proc/PID.
#[cfg(target_os = "linux")]
fn read_proc(pid: i32, file: &str) -> Option<Vec<u8>> {
    let mut bytes = Vec::new();
    File::open(format!("/proc/{pid}/{file}"))
        .ok()?
        .take(READ_MAX as u64)
        .read_to_end(&mut bytes)
        .ok()?;
    Some(bytes)
}

/// The command line from a `KERN_PROCARGS2` buffer of macOS: the words are separated by NUL, as in
/// /proc/PID/cmdline. The buffer has the number of arguments (a native `i32`), the path of the
/// program, NUL padding, the arguments and then the environment. If the buffer has fewer words
/// than the number says, the words that are there count. None if there is no word.
#[cfg(any(target_os = "macos", test))]
fn procargs2_argv(buf: &[u8]) -> Option<Vec<u8>> {
    let (argc, rest) = buf.split_first_chunk::<4>()?;
    let argc = usize::try_from(i32::from_ne_bytes(*argc))
        .ok()?
        .min(buf.len());
    if argc == 0 {
        return None;
    }
    let path_end = rest.iter().position(|&b| b == 0)?;
    let rest = &rest[path_end..];
    let rest = &rest[rest.iter().position(|&b| b != 0).unwrap_or(rest.len())..];
    let mut argv = Vec::new();
    for word in rest.split_inclusive(|&b| b == 0).take(argc) {
        argv.extend_from_slice(word.strip_suffix(&[0]).unwrap_or(word));
        argv.push(0);
    }
    (!argv.is_empty()).then_some(argv)
}

/// The command line of the process `pid` on macOS (see `procargs2_argv`).
#[cfg(target_os = "macos")]
fn procargs(pid: libc::pid_t) -> Option<Vec<u8>> {
    let mut mib = [libc::CTL_KERN, libc::KERN_PROCARGS2, pid];
    let mut size = 0;
    // SAFETY: mib has the 3 integers that the call reads; with a null buffer the call only gives
    // the size.
    let rc = unsafe {
        libc::sysctl(
            mib.as_mut_ptr(),
            3,
            std::ptr::null_mut(),
            &mut size,
            std::ptr::null_mut(),
            0,
        )
    };
    if rc != 0 || size == 0 || size > PROCARGS_MAX {
        return None;
    }
    let mut buf = vec![0u8; size];
    // SAFETY: buf has `size` bytes, and the call writes at most that many and sets `size` to the
    // number it wrote.
    let rc = unsafe {
        libc::sysctl(
            mib.as_mut_ptr(),
            3,
            buf.as_mut_ptr().cast(),
            &mut size,
            std::ptr::null_mut(),
            0,
        )
    };
    if rc != 0 {
        return None;
    }
    buf.truncate(size);
    procargs2_argv(&buf)
}

/// The process group of the foreground job of the terminal `fd`.
#[cfg(any(target_os = "linux", target_os = "macos"))]
fn foreground_pgrp(fd: i32) -> Option<i32> {
    if fd == -1 {
        return None;
    }
    // SAFETY: tcgetpgrp only reads the state of the descriptor, and a bad descriptor is an error.
    let pgrp = unsafe { libc::tcgetpgrp(fd) };
    (pgrp > 0).then_some(pgrp)
}

/// The agent name of the foreground job of the terminal `fd`, whose shell is `shell`. `extra` is
/// the option @agents-names.
#[cfg(target_os = "linux")]
pub fn foreground_agent_name(fd: i32, shell: i32, extra: &[u8]) -> Option<Vec<u8>> {
    let pgrp = foreground_pgrp(fd)?;
    job_agent_name(
        pgrp,
        [pgrp, shell],
        extra,
        |pid| parse_stat(&read_proc(pid, "stat")?),
        |pid| {
            // shortcut: only the children of the main thread are seen, others need a read of
            // each task; upgrade if an agent is missed.
            let text = read_proc(pid, &format!("task/{pid}/children")).unwrap_or_default();
            parse_pids(&text, text.len() == READ_MAX)
        },
        |pid| read_proc(pid, "cmdline"),
    )
}

/// The command line of the leader of the foreground job of the terminal `fd`: the words are
/// separated by NUL.
#[cfg(target_os = "linux")]
pub fn foreground_cmdline(fd: i32) -> Option<Vec<u8>> {
    read_proc(foreground_pgrp(fd)?, "cmdline")
}

/// The agent name of the foreground job of the terminal `fd` on macOS: the leader of the process
/// group, then the other processes of the group (at most `JOB_MAX`).
#[cfg(target_os = "macos")]
pub fn foreground_agent_name(fd: i32, _shell: i32, extra: &[u8]) -> Option<Vec<u8>> {
    let pgrp = foreground_pgrp(fd)?;
    let mut pids = [0 as libc::pid_t; JOB_MAX];
    // SAFETY: pids has the number of bytes that is given; the call writes at most that many.
    let bytes = unsafe {
        libc::proc_listpids(
            PROC_PGRP_ONLY,
            pgrp as u32,
            pids.as_mut_ptr().cast(),
            size_of_val(&pids) as i32,
        )
    };
    // The call gives the number of bytes it wrote.
    let n = (bytes.max(0) as usize / size_of::<libc::pid_t>()).min(JOB_MAX);
    std::iter::once(pgrp)
        .chain(
            pids[..n]
                .iter()
                .copied()
                .filter(|&pid| pid > 0 && pid != pgrp),
        )
        .find_map(|pid| agent_name(&procargs(pid)?, extra))
}

/// The command line of the leader of the foreground job of the terminal `fd` on macOS.
#[cfg(target_os = "macos")]
pub fn foreground_cmdline(fd: i32) -> Option<Vec<u8>> {
    procargs(foreground_pgrp(fd)?)
}

/// Other systems have no guessed agents.
#[cfg(not(any(target_os = "linux", target_os = "macos")))]
pub fn foreground_agent_name(fd: i32, shell: i32, extra: &[u8]) -> Option<Vec<u8>> {
    let _ = (fd, shell, extra);
    None
}

/// Other systems have no guessed agents.
#[cfg(not(any(target_os = "linux", target_os = "macos")))]
pub fn foreground_cmdline(fd: i32) -> Option<Vec<u8>> {
    let _ = fd;
    None
}

#[cfg(test)]
mod tests {
    use std::{cell::Cell, collections::BTreeMap};

    use super::*;

    fn name(cmdline: &[u8]) -> Option<Vec<u8>> {
        agent_name(cmdline, b"")
    }

    fn some(name: &str) -> Option<Vec<u8>> {
        Some(name.as_bytes().to_vec())
    }

    #[test]
    fn every_known_name_is_found() {
        for known in KNOWN_NAMES {
            let cmdline = [b"/usr/bin/", *known, b"\0"].concat();
            assert_eq!(name(&cmdline).as_deref(), Some(*known));
        }
    }

    #[test]
    fn names_in_command_lines() {
        assert_eq!(name(b"claude\0--resume\0"), some("claude"));
        assert_eq!(name(b"/usr/bin/aider\0"), some("aider"));
        assert_eq!(name(b"node\0/usr/lib/x/codex.js\0--flag\0"), some("codex"));
        assert_eq!(name(b"cursor-agent\0"), some("cursor-agent"));
        assert_eq!(name(b"/bin/sh\0"), None);
        assert_eq!(name(b"bash\0-l\0"), None);
        // The base name is compared whole: no prefix match, and not a directory name.
        assert_eq!(name(b"claudette\0"), None);
        assert_eq!(name(b"/opt/claude/bin/tool\0"), None);
        assert_eq!(name(b""), None);
        assert_eq!(name(b"\xff\xfe\0"), None);
    }

    #[test]
    fn a_shell_that_runs_a_command_shows_the_command() {
        assert_eq!(name(b"sh\0-c\0claude\0"), some("claude"));
    }

    #[test]
    fn wrappers_show_the_program_they_run() {
        assert_eq!(name(b"node\0--require\0x\0/x/kimi.js\0"), some("kimi"));
        assert_eq!(name(b"node\0-e\0require('claude')\0"), None);
        assert_eq!(name(b"node\0--eval=1\0claude\0"), None);
        assert_eq!(name(b"bun\0/x/omp\0"), some("omp"));
        assert_eq!(
            name(b"python3.12\0-W\0ignore\0/u/.local/bin/aider\0"),
            some("aider")
        );
        assert_eq!(name(b"python3\0-m\0aider\0"), None);
        assert_eq!(name(b"python\0-c\0import x\0"), None);
        assert_eq!(name(b"bash\0-c\0claude --resume\0"), some("claude"));
        assert_eq!(name(b"zsh\0-l\0-c\0agy\0"), some("agy"));
        assert_eq!(name(b"sh\0/u/bin/omp\0"), some("omp"));
        assert_eq!(name(b"fish\0--\0droid\0"), some("droid"));
        assert_eq!(name(b"-bash\0"), None);
    }

    #[test]
    fn labels() {
        assert_eq!(name(b"/x/muse-bin-0.1.0-R708.1\0"), some("muse"));
        assert_eq!(name(b"/x/muse-binary\0"), None);
        assert_eq!(name(b"/x/muse-bin\0"), None);
        assert_eq!(name(b"/usr/bin/Claude\0"), some("claude"));
        assert_eq!(name(b"/x/.cline\0"), some(".cline"));
    }

    #[test]
    fn the_user_adds_names() {
        assert_eq!(agent_name(b"/x/MyTool\0", b"other, mytool"), some("mytool"));
        assert_eq!(agent_name(b"/x/MyTool\0", b""), None);
        assert_eq!(agent_name(b"/x/mytool\0", b"other\tMYTOOL"), some("mytool"));
        assert_eq!(agent_name(b"/x/mytool\0", b" , ,"), None);
    }

    #[test]
    fn command_names() {
        assert_eq!(command_name(b"/usr/bin/vim\0file\0"), b"vim");
        assert_eq!(command_name(b""), b"agent");
        assert_eq!(command_name(b"/\0"), b"agent");
    }

    #[test]
    fn stat_lines() {
        let got = parse_stat(b"123 (claude) S 1 123 123 34816 ...").unwrap();
        assert_eq!(
            (got.comm.as_slice(), got.state, got.pgrp),
            (&b"claude"[..], b'S', 123)
        );
        let got = parse_stat(b"9 (a) b (c)) R 1 77 77 0 ").unwrap();
        assert_eq!(
            (got.comm.as_slice(), got.state, got.pgrp),
            (&b"a) b (c)"[..], b'R', 77)
        );
        assert!(parse_stat(b"bad").is_none());
        assert!(parse_stat(b"1 (x) S 1").is_none());
    }

    /// A buffer of `KERN_PROCARGS2`: argc, the path of the program, then NUL padding, then the
    /// arguments and the environment.
    fn buffer(argc: i32, rest: &[u8]) -> Vec<u8> {
        [&argc.to_ne_bytes()[..], rest].concat()
    }

    #[test]
    fn arguments_of_a_macos_process() {
        let rest = b"/usr/local/bin/node\0\0\0\0node\0/x/codex.js\0HOME=/u\0";
        assert_eq!(
            procargs2_argv(&buffer(2, rest)),
            Some(b"node\0/x/codex.js\0".to_vec())
        );
        // More arguments than the buffer has: the words that are there.
        assert_eq!(
            procargs2_argv(&buffer(5, b"/bin/sh\0\0sh\0-c\0")),
            Some(b"sh\0-c\0".to_vec())
        );
        assert_eq!(procargs2_argv(&buffer(0, rest)), None);
        assert_eq!(procargs2_argv(&buffer(-1, rest)), None);
        assert_eq!(procargs2_argv(&[2, 0, 0]), None);
        assert_eq!(procargs2_argv(&buffer(2, b"/usr/bin/node")), None);
        assert_eq!(procargs2_argv(&buffer(2, b"/usr/bin/node\0\0\0")), None);
    }

    #[test]
    fn pid_lists() {
        assert_eq!(parse_pids(b"12 34 56 ", false), [12, 34, 56]);
        assert_eq!(parse_pids(b"12 34 5", true), [12, 34]);
        assert_eq!(parse_pids(b"", false), Vec::<i32>::new());
        assert_eq!(parse_pids(b"x 7", false), [7]);
    }

    /// A process of the fake table: comm, state, process group, children, command line.
    struct Fake {
        comm: &'static str,
        state: u8,
        pgrp: i32,
        children: Vec<i32>,
        cmdline: &'static str,
    }

    fn fake(comm: &'static str, pgrp: i32, children: &[i32]) -> Fake {
        Fake {
            comm,
            state: b'S',
            pgrp,
            children: children.to_vec(),
            cmdline: "",
        }
    }

    /// The agent of the job `pgrp` in the table, with the number of `info` and `cmdline` calls.
    fn walk(
        table: &BTreeMap<i32, Fake>,
        pgrp: i32,
        roots: [i32; 2],
    ) -> (Option<Vec<u8>>, usize, usize) {
        let infos = Cell::new(0);
        let cmdlines = Cell::new(0);
        let got = job_agent_name(
            pgrp,
            roots,
            b"",
            |p| {
                infos.set(infos.get() + 1);
                table.get(&p).map(|f| ProcInfo {
                    comm: f.comm.as_bytes().to_vec(),
                    state: f.state,
                    pgrp: f.pgrp,
                })
            },
            |p| table.get(&p).map_or_else(Vec::new, |f| f.children.clone()),
            |p| {
                cmdlines.set(cmdlines.get() + 1);
                table.get(&p).map(|f| f.cmdline.as_bytes().to_vec())
            },
        );
        (got, infos.get(), cmdlines.get())
    }

    #[test]
    fn the_leader_is_found_by_its_comm_without_a_cmdline_read() {
        let table = BTreeMap::from([(10, fake("claude", 10, &[]))]);
        assert_eq!(walk(&table, 10, [10, 5]), (some("claude"), 1, 0));
    }

    #[test]
    fn a_child_of_a_script_in_the_job_is_found() {
        let mut leader = fake("launcher", 10, &[11]);
        leader.cmdline = "/bin/sh\0/x/launcher\0";
        let table = BTreeMap::from([(10, leader), (11, fake("omp", 10, &[]))]);
        let (got, _, cmdlines) = walk(&table, 10, [10, 5]);
        assert_eq!(got, some("omp"));
        assert_eq!(cmdlines, 1);
    }

    #[test]
    fn a_child_in_another_group_is_not_the_job() {
        let table = BTreeMap::from([(10, fake("sh", 10, &[11])), (11, fake("claude", 99, &[]))]);
        assert_eq!(walk(&table, 10, [10, 5]).0, None);
    }

    #[test]
    fn a_member_that_cannot_be_read_is_skipped_and_its_children_are_not() {
        let mut stuck = fake("node", 10, &[11]);
        stuck.state = b'D';
        stuck.cmdline = "node\0/x/codex.js\0";
        let table = BTreeMap::from([(10, stuck), (11, fake("claude", 10, &[]))]);
        let (got, _, cmdlines) = walk(&table, 10, [10, 5]);
        assert_eq!(got, some("claude"));
        assert_eq!(cmdlines, 0);
    }

    #[test]
    fn the_walk_looks_at_32_processes_at_most() {
        let mut table = BTreeMap::new();
        for pid in 1..=40 {
            let child = if pid < 40 { vec![pid + 1] } else { vec![] };
            let comm = if pid == 35 { "claude" } else { "sh" };
            table.insert(pid, fake(comm, 1, &child));
        }
        let (got, infos, _) = walk(&table, 1, [1, 0]);
        assert_eq!(got, None);
        assert!(infos <= 32);
    }

    #[test]
    fn a_loop_of_children_ends() {
        let table = BTreeMap::from([
            (10, fake("sh", 10, &[11, 11, 10])),
            (11, fake("sh", 10, &[10, 11])),
        ]);
        assert_eq!(walk(&table, 10, [10, 11]).0, None);
    }

    #[test]
    fn a_member_of_a_pipeline_is_found_through_the_shell() {
        // The shell 5 is not in the group; the leader 10 and the member 12 are its children.
        let table = BTreeMap::from([
            (5, fake("zsh", 5, &[10, 12])),
            (10, fake("sleep", 10, &[])),
            (12, fake("agy", 10, &[])),
        ]);
        assert_eq!(walk(&table, 10, [10, 5]).0, some("agy"));
    }
}
