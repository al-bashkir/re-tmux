//! The tool segments of the own status bar (no C file): words whose text comes from a tool that
//! runs in the background (see `bar_plugin.rs`, the tool mode of the runner). For each word, a
//! pure function builds the shell command (every value is quoted) and a pure function turns the
//! result of the run (the exit code and the whole output) into the text of the block. The server
//! never waits for a tool, and never reads a directory of a pane: the tool does, in a job.
use crate::agent_sidebar::client_options;
use crate::bar_data::{data_name, flag_option, number_option, padded, parse_number, text_option};
use crate::bar_plugin::{ToolResult, clean_text, expand_bytes, sh_quote, tool_result};
use crate::options_::options_get_user;
use crate::*;

/// The platform that a command is made for. The builders take it as an argument, so the commands
/// of both are tested on one machine. No word of this commit needs it yet.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[expect(dead_code)]
pub enum Os {
    Linux,
    MacOs,
}

#[expect(dead_code)]
impl Os {
    pub fn current() -> Os {
        if cfg!(target_os = "macos") {
            Os::MacOs
        } else {
            Os::Linux
        }
    }
}

/// The seconds between two runs when `@bar-<word>-interval` is not set.
const DEFAULT_INTERVAL: u64 = 5;

// ---- Version control: git ----

/// The options that git, hg and fossil share (`@bar-<word>-...`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct VcsOptions {
    /// Show no counts of changes.
    pub disable_status: bool,
    /// The symbol of a clean repository, and of a dirty one.
    pub current_symbol: Vec<u8>,
    pub diff_symbol: Vec<u8>,
    /// The text when the directory is not a repository (empty: no block).
    pub no_repo_message: Vec<u8>,
    pub no_untracked: bool,
    pub show_remote: bool,
    pub show_repo_name: bool,
    /// The most characters of the branch.
    pub truncate: Option<usize>,
}

impl Default for VcsOptions {
    fn default() -> Self {
        VcsOptions {
            disable_status: false,
            current_symbol: "✓".into(),
            diff_symbol: "!".into(),
            no_repo_message: Vec::new(),
            no_untracked: false,
            show_remote: false,
            show_repo_name: false,
            truncate: None,
        }
    }
}

/// The first word of a symbol option (the value is split on spaces); no value is `default`.
fn symbol_option(oo: &options, name: &str, default: &str) -> Vec<u8> {
    options_get_user(oo, name).map_or_else(
        || default.as_bytes().to_vec(),
        |value| {
            value
                .split(|&b| b == b' ')
                .find(|w| !w.is_empty())
                .unwrap_or_default()
                .to_vec()
        },
    )
}

/// The options of a version control word.
pub fn vcs_options(oo: &options, word: &str) -> VcsOptions {
    let opt = |name: &str| format!("@bar-{word}-{name}");
    VcsOptions {
        disable_status: flag_option(oo, &opt("disable-status"), false),
        current_symbol: symbol_option(oo, &opt("current-symbol"), "✓"),
        diff_symbol: symbol_option(oo, &opt("diff-symbol"), "!"),
        no_repo_message: text_option(oo, &opt("no-repo-message"), ""),
        no_untracked: flag_option(oo, &opt("no-untracked-files"), false),
        show_remote: flag_option(oo, &opt("show-remote-status"), false),
        show_repo_name: flag_option(oo, &opt("show-repo-name"), false),
        truncate: options_get_user(oo, &opt("truncate-length"))
            .and_then(parse_number::<usize>)
            .filter(|&n| n > 0),
    }
}

/// What a version control tool says about a repository.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct VcsState {
    pub branch: Vec<u8>,
    pub dirty: bool,
    /// The counts of changes with their letters, in the order of the word; only those above 0.
    pub counts: Vec<(u32, char)>,
}

/// The first `n` characters of `text` (UTF-8 characters; a byte that is not one counts as one).
fn first_chars(text: &[u8], n: usize) -> &[u8] {
    let mut end = 0;
    for _ in 0..n {
        let Some(&lead) = text.get(end) else { break };
        let len = match lead {
            0xF0.. => 4,
            0xE0.. => 3,
            0xC0.. => 2,
            _ => 1,
        };
        end = (end + len).min(text.len());
    }
    &text[..end]
}

/// The text of a version control word: `<symbol> <changes> <branch>`, with the parts that are
/// empty left out; the message of the options when there is no repository.
pub fn vcs_text(state: Option<&VcsState>, o: &VcsOptions) -> Vec<u8> {
    let Some(state) = state else {
        return o.no_repo_message.clone();
    };
    let symbol = if state.dirty {
        &o.diff_symbol
    } else {
        &o.current_symbol
    };
    let changes = if o.disable_status {
        Vec::new()
    } else {
        state
            .counts
            .iter()
            .filter(|&&(n, _)| n > 0)
            .map(|(n, letter)| format!("{n}{letter}"))
            .collect::<Vec<_>>()
            .join(" ")
            .into_bytes()
    };
    let branch = o
        .truncate
        .map_or(&state.branch[..], |n| first_chars(&state.branch, n));
    [symbol.as_slice(), &changes, branch]
        .iter()
        .filter(|part| !part.is_empty())
        .copied()
        .collect::<Vec<_>>()
        .join(&b' ')
}

/// The command of the git word for the directory. A failure of `rev-parse` (not a repository) ends
/// it. `core.fsmonitor` is off so that a repository cannot start a daemon.
pub fn git_command(dir: &[u8], no_untracked: bool) -> Vec<u8> {
    let dir = sh_quote(dir);
    let git = [&b"git -c core.fsmonitor=false -C "[..], &dir].concat();
    let mut command = [&git[..], b" rev-parse --show-toplevel && ", &git[..]].concat();
    command.extend_from_slice(b" --no-optional-locks status --porcelain --branch");
    if no_untracked {
        command.extend_from_slice(b" -uno");
    }
    command
}

/// The branch, the upstream and the ahead and behind counts of a `## ` line of `status --branch`.
fn git_branch_line(line: &[u8]) -> (Vec<u8>, Option<Vec<u8>>, u32, u32) {
    let line = line.strip_prefix(b"## ").unwrap_or(line);
    for prefix in [&b"No commits yet on "[..], b"Initial commit on "] {
        if let Some(branch) = line.strip_prefix(prefix) {
            return (branch.to_vec(), None, 0, 0);
        }
    }
    if line.starts_with(b"HEAD (") {
        return (b"HEAD".to_vec(), None, 0, 0);
    }
    let (names, info) = match line.windows(2).position(|w| w == b" [") {
        Some(at) => (&line[..at], &line[at + 2..]),
        None => (line, &b""[..]),
    };
    let number = |key: &[u8]| -> u32 {
        info.split(|&b| b == b',' || b == b']' || b == b' ')
            .collect::<Vec<_>>()
            .windows(2)
            .find(|w| w[0] == key)
            .and_then(|w| parse_number(w[1]))
            .unwrap_or(0)
    };
    match names.windows(3).position(|w| w == b"...") {
        Some(at) => (
            names[..at].to_vec(),
            Some(names[at + 3..].to_vec()),
            number(b"ahead"),
            number(b"behind"),
        ),
        None => (names.to_vec(), None, 0, 0),
    }
}

/// The text of the git word for the result of its command.
pub fn git_text(result: &ToolResult, o: &VcsOptions) -> Vec<u8> {
    if result.exit != Some(0) {
        return vcs_text(None, o);
    }
    let mut lines = result.output.split(|&b| b == b'\n');
    let top = lines.next().unwrap_or_default();
    let Some(branch_line) = lines.next().filter(|l| l.starts_with(b"## ")) else {
        return vcs_text(None, o);
    };
    let (branch, upstream, ahead, behind) = git_branch_line(branch_line);
    // Counts in the order A M U D; a line `XY path` that has no count (`??`) is still a change.
    let (mut dirty, mut counts) = (false, [0u32; 4]);
    for line in lines.filter(|l| l.len() >= 3 && l[2] == b' ') {
        dirty = true;
        let (x, y) = (line[0], line[1]);
        let has = |c: u8| x == c || y == c;
        let slot = if has(b'U') || (x, y) == (b'A', b'A') || (x, y) == (b'D', b'D') {
            Some(2)
        } else if x == b'A' {
            Some(0)
        } else if has(b'D') {
            Some(3)
        } else if has(b'M') || has(b'R') || has(b'C') {
            Some(1)
        } else {
            None
        };
        if let Some(slot) = slot {
            counts[slot] += 1;
        }
    }
    let state = VcsState {
        branch,
        dirty,
        counts: counts.into_iter().zip(['A', 'M', 'U', 'D']).collect(),
    };
    let mut text = vcs_text(Some(&state), o);
    if o.show_remote
        && let Some(upstream) = upstream
    {
        text.extend_from_slice(b"...");
        text.extend_from_slice(&upstream);
        if ahead > 0 {
            text.extend_from_slice(format!(" +{ahead}").as_bytes());
        }
        if behind > 0 {
            text.extend_from_slice(format!(" -{behind}").as_bytes());
        }
    }
    if o.show_repo_name {
        let name = top.rsplit(|&b| b == b'/').next().unwrap_or_default();
        if !name.is_empty() {
            text = [name, b" | ", &text].concat();
        }
    }
    text
}

// ---- The line builder ----

/// The block text of a tool word for the client: padded and escaped, or empty when the word has
/// nothing to show (then the bar draws nothing for it).
///
/// # Safety
/// `c` is a valid client with a session; `ft` is a valid format tree of it, with no jobs.
pub unsafe fn tool_markup(word: BarWord, c: *mut client, ft: *mut format_tree) -> Vec<u8> {
    // SAFETY: the caller gives a valid client.
    let oo = unsafe { client_options(&*c) };
    let name = data_name(word);
    let opt = |suffix: &str| format!("@bar-{name}-{suffix}");
    let interval: u64 = number_option(oo, &opt("interval"), DEFAULT_INTERVAL);
    let text = match word {
        BarWord::Git => {
            // SAFETY: the caller gives a valid tree.
            let dir = unsafe { expand_bytes(ft, b"#{pane_current_path}") };
            if dir.is_empty() {
                return Vec::new();
            }
            let o = vcs_options(oo, name);
            let command = git_command(&dir, o.no_untracked);
            // SAFETY: the caller gives a valid client.
            unsafe { tool_result(name.as_bytes(), &command, interval, c) }
                .map_or_else(Vec::new, |result| git_text(&result, &o))
        }
        _ => return Vec::new(),
    };
    padded(&escape_text(&clean_text(&text)))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::bar_plugin::{TOOL_OUTPUT_MAX, append_capped};

    fn ok(out: &str) -> ToolResult {
        ToolResult {
            exit: Some(0),
            output: out.as_bytes().to_vec(),
        }
    }

    fn git(out: &str, o: &VcsOptions) -> String {
        String::from_utf8(git_text(&ok(out), o)).unwrap()
    }

    #[test]
    fn git_command_quotes_the_dir() {
        assert_eq!(
            git_command(b"/tmp/a b", false),
            b"git -c core.fsmonitor=false -C '/tmp/a b' rev-parse --show-toplevel && git -c core.fsmonitor=false -C '/tmp/a b' --no-optional-locks status --porcelain --branch".to_vec()
        );
        assert!(git_command(b"/r", true).ends_with(b" status --porcelain --branch -uno"));
        // A quote in the directory stays inside the word.
        assert!(
            git_command(b"/it's", false)
                .starts_with(b"git -c core.fsmonitor=false -C '/it'\\''s' ")
        );
    }

    #[test]
    fn git_texts() {
        let d = VcsOptions::default();
        assert_eq!(git("/r\n## main...origin/main\n", &d), "✓ main");
        assert_eq!(
            git(
                "/r\n## main\nA  new.txt\nMM both.rs\n?? junk\n D gone\nUU conflict\nR  a -> b\n",
                &d
            ),
            "! 1A 2M 1U 1D main"
        );
        assert_eq!(git("/r\n## main\n?? junk\n", &d), "! main");
        assert_eq!(git("/r\n## HEAD (no branch)\n", &d), "✓ HEAD");
        assert_eq!(git("/r\n## No commits yet on main\n", &d), "✓ main");
        let remote = VcsOptions {
            show_remote: true,
            ..VcsOptions::default()
        };
        assert_eq!(
            git("/r\n## main...origin/main [ahead 2, behind 1]\n", &remote),
            "✓ main...origin/main +2 -1"
        );
        assert_eq!(
            git("/r\n## main...origin/main [behind 3]\n", &remote),
            "✓ main...origin/main -3"
        );
        assert_eq!(git("/r\n## main\n", &remote), "✓ main");
        let name = VcsOptions {
            show_repo_name: true,
            ..VcsOptions::default()
        };
        assert_eq!(git("/home/u/proj\n## main\n", &name), "proj | ✓ main");
        let cut = VcsOptions {
            truncate: Some(3),
            ..VcsOptions::default()
        };
        assert_eq!(git("/r\n## feature\n", &cut), "✓ fea");
        assert_eq!(git("/r\n## éééé\n", &cut), "✓ ééé");
        let off = VcsOptions {
            disable_status: true,
            ..VcsOptions::default()
        };
        assert_eq!(git("/r\n## main\nA  x\n", &off), "! main");
        let bare = VcsOptions {
            current_symbol: Vec::new(),
            diff_symbol: Vec::new(),
            ..VcsOptions::default()
        };
        assert_eq!(git("/r\n## main\n", &bare), "main");
        assert_eq!(git("/r\n## main\nA  x\n", &bare), "1A main");
        let failed = ToolResult {
            exit: Some(128),
            output: Vec::new(),
        };
        assert_eq!(git_text(&failed, &d), b"");
        let message = VcsOptions {
            no_repo_message: b"no repo".to_vec(),
            ..VcsOptions::default()
        };
        assert_eq!(git_text(&failed, &message), b"no repo");
        // A run that did not end well, and an output with no branch line, are not a repository.
        let late = ToolResult {
            exit: None,
            output: Vec::new(),
        };
        assert_eq!(git_text(&late, &message), b"no repo");
        assert_eq!(git_text(&ok("/r\n"), &message), b"no repo");
    }

    #[test]
    fn tool_output_is_capped() {
        // The porcelain output of thousands of files, cut at the cap: the counts of the lines that
        // are kept, and the branch (the first lines) still form the text.
        let mut out = b"/r\n## main\n".to_vec();
        let mut buf = Vec::new();
        out.extend(std::iter::repeat_n(&b" M some/file.rs\n"[..], 10000).flatten());
        assert!(append_capped(&mut buf, &out, TOOL_OUTPUT_MAX));
        let r = ToolResult {
            exit: Some(0),
            output: buf,
        };
        let text = String::from_utf8(git_text(&r, &VcsOptions::default())).unwrap();
        assert_eq!(text, format!("! {}M main", (TOOL_OUTPUT_MAX - 11) / 16 + 1));
    }

    #[test]
    fn a_hostile_branch_is_text_not_style() {
        let d = VcsOptions::default();
        assert_eq!(git("/r\n## fix#1\n", &d), "✓ fix#1");
        let text = git_text(&ok("/r\n## x#[bold]\n"), &d);
        assert_eq!(text, "✓ x#[bold]".as_bytes());
    }
}
