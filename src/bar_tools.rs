//! The tool segments of the own status bar (no C file): words whose text comes from a tool that
//! runs in the background (see `bar_plugin.rs`, the tool mode of the runner). For each word, a
//! pure function builds the shell command (every value is quoted) and a pure function turns the
//! result of the run (the exit code and the whole output) into the text of the block. The server
//! never waits for a tool, and never reads a directory of a pane: the tool does, in a job.
#![forbid(unsafe_code)]

use crate::agent_sidebar::ClientOptions;
use crate::bar_data::{
    Battery, data_name, flag_option, labelled, number_option, padded, parse_battery, parse_number,
    sys_path, text_option,
};
use crate::bar_plugin::{ToolResult, clean_text, expand_bytes, sh_quote, tool_result};
use crate::*;

/// The platform that a command is made for. The builders take it as an argument, so the commands
/// of both are tested on one machine.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Os {
    Linux,
    MacOs,
}

impl Os {
    pub fn current() -> Os {
        if cfg!(target_os = "macos") {
            Os::MacOs
        } else {
            Os::Linux
        }
    }
}

/// The seconds between two runs when `@bar-<word>-interval` is not set: 5, but 1200 for the words
/// that call a service on the network (the public address, the weather).
const DEFAULT_INTERVAL: u64 = 5;
const SERVICE_INTERVAL: u64 = 1200;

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
fn symbol_option(oo: ClientOptions, name: &str, default: &str) -> Vec<u8> {
    oo.user(name).map_or_else(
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
pub fn vcs_options(oo: ClientOptions, word: &str) -> VcsOptions {
    let opt = |name: &str| format!("@bar-{word}-{name}");
    VcsOptions {
        disable_status: flag_option(oo, &opt("disable-status"), false),
        current_symbol: symbol_option(oo, &opt("current-symbol"), "✓"),
        diff_symbol: symbol_option(oo, &opt("diff-symbol"), "!"),
        no_repo_message: text_option(oo, &opt("no-repo-message"), ""),
        no_untracked: flag_option(oo, &opt("no-untracked-files"), false),
        show_remote: flag_option(oo, &opt("show-remote-status"), false),
        show_repo_name: flag_option(oo, &opt("show-repo-name"), false),
        truncate: oo
            .user(&opt("truncate-length"))
            .and_then(|text| parse_number::<usize>(&text))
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

/// The shell code after `git ... ` that puts in `"$@"` a `-c NAME=` (an empty command) for each
/// filter command that the repository defines: in its config, a file that it includes or its
/// worktree config, not in the global or system config (git-lfs is there). `git config` runs
/// nothing. A name that `-c` cannot carry (a `=` in it), or a git that does not know
/// `--show-scope` (before 2.26), ends the run: the word then shows no repository.
const EMPTY_REPOSITORY_FILTERS: &str = concat!(
    " config --show-scope --name-only --get-regexp '^filter\\..*\\.(clean|process|required)$')",
    " || [ $? = 1 ] || exit 1; set --; IFS='\n'; set -f; for l in $k; do case ${l%%\t*} in",
    " global|system) ;; *) case ${l#*\t} in *=*) exit 1 ;; esac;",
    " set -- \"$@\" -c \"${l#*\t}=\" ;; esac; done; unset IFS; set +f; ",
);

/// The command of the git word for the directory. A failure of `rev-parse` (not a repository) ends
/// it. The directory can come from an archive or from another person, so the files of the
/// repository run no code there: `core.fsmonitor` is off (no daemon); the filters of the
/// repository are empty (`EMPTY_REPOSITORY_FILTERS`); a submodule is not looked into, only its
/// commit is compared (its own config can have filters); no transport is allowed (a partial clone
/// fetches no missing object with the ssh command of the repository); `--no-optional-locks`
/// writes no index, so no hook runs.
pub fn git_command(dir: &[u8], no_untracked: bool) -> Vec<u8> {
    let dir = sh_quote(dir);
    let git = [&b"git -c core.fsmonitor=false -C "[..], &dir].concat();
    let mut command = [
        &git[..],
        // The C locale: in UTF-8, `.` does not match a byte that is not UTF-8 (the filter would stay).
        b" rev-parse --show-toplevel && { k=$(LC_ALL=C ",
        &git,
        EMPTY_REPOSITORY_FILTERS.as_bytes(),
        // No protocol is allowed: protocol.NAME.allow of the repository wins over protocol.allow.
        b"GIT_ALLOW_PROTOCOL= ",
        &git,
        b" -c protocol.allow=never \"$@\" --no-optional-locks status --porcelain --branch",
        b" --ignore-submodules=dirty",
    ]
    .concat();
    if no_untracked {
        command.extend_from_slice(b" -uno");
    }
    command.extend_from_slice(b"; }");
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

// ---- Version control: hg and fossil ----

/// The branch (the first line) and the lines of changes of a result of hg or fossil; None when the
/// run did not end well or told no branch (the directory is not a repository).
fn branch_and_lines(result: &ToolResult) -> Option<(&[u8], impl Iterator<Item = &[u8]>)> {
    if result.exit != Some(0) {
        return None;
    }
    let mut lines = result.output.split(|&b| b == b'\n');
    let branch = lines.next().map(<[u8]>::trim_ascii)?;
    (!branch.is_empty()).then_some((branch, lines.filter(|l| !l.is_empty())))
}

/// The state of a repository from its branch and the counts of changes (in the order of `letters`).
fn counted_state(branch: &[u8], dirty: bool, counts: &[u32], letters: &[char]) -> VcsState {
    VcsState {
        branch: branch.to_vec(),
        dirty,
        counts: counts
            .iter()
            .copied()
            .zip(letters.iter().copied())
            .collect(),
    }
}

/// The shell code before the hg word that ends the run (the word shows no repository) unless hg
/// is 5.3 or later, the first release that knows `HGRCSKIPREPO`. `hg version` runs in `/`, out of
/// any repository (hg reads the config of the repository of its directory for any command), and
/// `HGPLAIN` keeps its text in English. A text that is not a version ends the run too.
const HG_SKIPS_REPO_HGRC: &str = concat!(
    "v=$(HGPLAIN=1 hg --cwd / version -q) || exit 1; v=${v##*version }; m=${v%%.*};",
    " n=${v#*.}; n=${n%%[!0-9]*}; { [ \"$m\" -gt 5 ] || { [ \"$m\" -eq 5 ] && [ \"$n\" -ge 3 ]; }; }",
    " 2>/dev/null || exit 1; ",
);

/// The command of the hg word for the directory (`--cwd`, not `-R`: hg finds the root from a
/// subdirectory). `status` shows added, deleted, modified and removed files, and unknown ones
/// unless `no_untracked`. `HGRCSKIPREPO` keeps hg from reading the `.hg/hgrc` of the repository:
/// its hooks, aliases and extensions would run code in a directory that can come from another
/// person. An hg before 5.3 does not know it, so the run ends first (`HG_SKIPS_REPO_HGRC`).
pub fn hg_command(dir: &[u8], no_untracked: bool) -> Vec<u8> {
    let hg = [&b"HGRCSKIPREPO=1 hg --cwd "[..], &sh_quote(dir)].concat();
    let mut command = [
        HG_SKIPS_REPO_HGRC.as_bytes(),
        &hg,
        b" branch && ",
        &hg,
        b" status -admr",
    ]
    .concat();
    if !no_untracked {
        command.push(b'u');
    }
    command
}

/// The text of the hg word: the counts in the order A M D R ? (`!` is a file that is missing).
pub fn hg_text(r: &ToolResult, o: &VcsOptions) -> Vec<u8> {
    let Some((branch, lines)) = branch_and_lines(r) else {
        return vcs_text(None, o);
    };
    let (mut dirty, mut counts) = (false, [0u32; 5]);
    for line in lines.filter(|l| l.len() >= 2 && l[1] == b' ') {
        dirty = true;
        let slot = match line[0] {
            b'A' => 0,
            b'M' => 1,
            b'!' => 2,
            b'R' => 3,
            b'?' => 4,
            _ => continue,
        };
        counts[slot] += 1;
    }
    let state = counted_state(branch, dirty, &counts, &['A', 'M', 'D', 'R', '?']);
    vcs_text(Some(&state), o)
}

/// The command of the fossil word: `fossil` finds the checkout in the directory or above it.
pub fn fossil_command(dir: &[u8]) -> Vec<u8> {
    [
        &b"cd "[..],
        &sh_quote(dir),
        b" && fossil branch current && fossil changes --differ",
    ]
    .concat()
}

/// The text of the fossil word: the counts in the order A M U D. A file that is not in the
/// checkout (`EXTRA`) is a change, unless `no_untracked`, and counts nothing.
pub fn fossil_text(r: &ToolResult, o: &VcsOptions) -> Vec<u8> {
    let Some((branch, lines)) = branch_and_lines(r) else {
        return vcs_text(None, o);
    };
    let (mut dirty, mut counts) = (false, [0u32; 4]);
    for line in lines {
        let label = line.split(|&b| b == b' ').next().unwrap_or_default();
        match label {
            b"ADDED" => counts[0] += 1,
            b"EDITED" | b"RENAMED" => counts[1] += 1,
            b"CONFLICT" => counts[2] += 1,
            b"DELETED" | b"MISSING" => counts[3] += 1,
            b"EXTRA" if o.no_untracked => continue,
            _ => {}
        }
        dirty = true;
    }
    let state = counted_state(branch, dirty, &counts, &['A', 'M', 'U', 'D']);
    vcs_text(Some(&state), o)
}

// ---- terraform ----

/// The command of the terraform word: in a directory with `.terraform`, the workspace (the
/// variable of the environment, else the file that terraform writes, else `default`). No
/// terraform process runs.
pub fn terraform_command(dir: &[u8]) -> Vec<u8> {
    [
        &b"cd "[..],
        &sh_quote(dir),
        b" && test -d .terraform && { [ -n \"$TF_WORKSPACE\" ] && printf '%s\\n' \"$TF_WORKSPACE\" || head -n 1 .terraform/environment 2>/dev/null || echo default; }",
    ]
    .concat()
}

/// The text of the terraform word: `⚙️ <label> <workspace>`; `⚙️ N/A` where there is no
/// `.terraform` (nothing when `hide`).
pub fn terraform_text(r: &ToolResult, label: &[u8], hide: bool) -> Vec<u8> {
    let icon = "⚙\u{fe0f}".as_bytes();
    let parts: [&[u8]; 3] = if r.exit != Some(0) {
        if hide {
            return Vec::new();
        }
        [icon, b"", b"N/A"]
    } else {
        let workspace = r
            .output
            .split(|&b| b == b'\n')
            .next()
            .unwrap_or_default()
            .trim_ascii();
        [
            icon,
            label,
            if workspace.is_empty() {
                b"default"
            } else {
                workspace
            },
        ]
    };
    parts
        .iter()
        .filter(|part| !part.is_empty())
        .copied()
        .collect::<Vec<_>>()
        .join(&b' ')
}

// ---- kubernetes-context ----

/// The options of the kubernetes-context word.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct KubeOptions {
    /// Show an EKS cluster ARN as the name of the cluster.
    pub hide_arn: bool,
    /// Put the account of an EKS cluster ARN before the name.
    pub extract_account: bool,
    pub hide_user: bool,
    /// Show the name of the context only.
    pub only_context: bool,
    /// Show nothing when there is no valid configuration.
    pub hide_no_config: bool,
    pub label: Vec<u8>,
}

/// The command of the kubernetes-context word: one `kubectl` that prints the context, the user,
/// the cluster and the namespace, a line each. It has no value of the user, so nothing is quoted.
pub const KUBE_COMMAND: &[u8] = br#"kubectl config view --minify -o 'jsonpath={.current-context}{"\n"}{.contexts[0].context.user}{"\n"}{.contexts[0].context.cluster}{"\n"}{.contexts[0].context.namespace}{"\n"}'"#;

/// `(account, name)` of a cluster ARN: `^arn:(aws|aws-[a-z-]*-gov):eks:[a-z0-9-]*:[0-9]*:cluster/[a-z0-9-]*$`.
fn eks_arn(cluster: &[u8]) -> Option<(&[u8], &[u8])> {
    let all = |ok: fn(u8) -> bool, bytes: &[u8]| bytes.iter().copied().all(ok);
    let name_byte: fn(u8) -> bool = |b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-';
    let [b"arn", partition, b"eks", region, account, tail] =
        cluster.split(|&b| b == b':').collect::<Vec<_>>()[..]
    else {
        return None;
    };
    let name = tail.strip_prefix(b"cluster/")?;
    let partition_ok = partition == b"aws"
        || partition
            .strip_prefix(b"aws-")
            .and_then(|p| p.strip_suffix(b"-gov"))
            .is_some_and(|p| all(|b| b.is_ascii_lowercase() || b == b'-', p));
    (partition_ok
        && all(name_byte, region)
        && all(|b| b.is_ascii_digit(), account)
        && all(name_byte, name))
    .then_some((account, name))
}

/// The text of the kubernetes-context word: `<user>@<cluster>:<namespace>`.
pub fn kube_text(r: &ToolResult, o: &KubeOptions) -> Vec<u8> {
    let mut lines = r.output.split(|&b| b == b'\n').map(<[u8]>::trim_ascii);
    let mut next = || lines.next().unwrap_or_default();
    let (context, user, cluster, namespace) = (next(), next(), next(), next());
    let text = if r.exit != Some(0)
        || [context, user, cluster, namespace]
            .iter()
            .all(|l| l.is_empty())
    {
        if o.hide_no_config {
            return Vec::new();
        }
        b"kubeconfig not valid".to_vec()
    } else if o.only_context {
        context.to_vec()
    } else {
        let mut cluster = cluster.to_vec();
        if (o.hide_arn || o.extract_account)
            && let Some((account, name)) = eks_arn(&cluster)
        {
            cluster = if o.extract_account {
                [account, b"/", name].concat()
            } else {
                name.to_vec()
            };
        }
        let mut text = Vec::new();
        if !o.hide_user && !user.is_empty() {
            text.extend_from_slice(&[user, b"@"].concat());
        }
        text.extend_from_slice(&cluster);
        if !namespace.is_empty() {
            text.extend_from_slice(&[b":", namespace].concat());
        }
        text
    };
    if o.label.is_empty() || text.is_empty() {
        text
    } else {
        labelled(&o.label, &text)
    }
}

// ---- krbtgt ----

/// The principal with the `@` that the cache list shows (`alice` is `alice@`; `alice@EX.COM` stays).
fn with_at(principal: &[u8]) -> Vec<u8> {
    if principal.contains(&b'@') {
        principal.to_vec()
    } else {
        [principal, b"@"].concat()
    }
}

/// The command of the krbtgt word: the cache of the principal (the first of `klist -l` whose name
/// starts with it) and its list of tickets. None for no principal.
pub fn krbtgt_command(principal: &[u8]) -> Option<Vec<u8>> {
    (!principal.is_empty()).then(|| {
        [
            &b"cc=$(klist -l | awk -v p="[..],
            &sh_quote(&with_at(principal)),
            b" 'index($1, p) == 1 { print $2; exit }') && [ -n \"$cc\" ] && LC_ALL=C klist \"$cc\"",
        ]
        .concat()
    })
}

/// The text of the krbtgt word: `<principal> <expiry time>` of the ticket-granting ticket, or
/// `<principal> -` when there is none. `principal` has its `@` (see `with_at`).
pub fn krbtgt_text(r: &ToolResult, principal: &[u8], label: &[u8]) -> Vec<u8> {
    let expiry = (r.exit == Some(0))
        .then(|| {
            r.output
                .split(|&b| b == b'\n')
                .filter(|l| l.windows(7).any(|w| w == b"krbtgt/"))
                .find_map(|l| {
                    l.split(u8::is_ascii_whitespace)
                        .filter(|f| !f.is_empty())
                        .nth(3)
                })
        })
        .flatten()
        .unwrap_or(b"-");
    let text = [principal, b" ", expiry].concat();
    if label.is_empty() {
        text
    } else {
        labelled(label, &text)
    }
}

// ---- network, network-ping, network-public-ip ----

/// The command of the network word: the first host that answers a ping decides `online` (then the
/// Wi-Fi tool prints its interfaces); none is `offline`. Each host is one quoted word.
pub fn network_command(hosts: &[u8], os: Os) -> Vec<u8> {
    let hosts = hosts
        .split(u8::is_ascii_whitespace)
        .filter(|h| !h.is_empty())
        .map(sh_quote)
        .collect::<Vec<_>>()
        .join(&b' ');
    let (ping_time, wifi): (&[u8], &[u8]) = match os {
        // WSL has no `iw` that sees the Wi-Fi of Windows: `netsh.exe` does.
        Os::Linux => (
            b"-w 1",
            b"if grep -qi microsoft /proc/version 2>/dev/null && command -v netsh.exe >/dev/null; then netsh.exe wlan show interfaces; else iw dev; fi",
        ),
        Os::MacOs => (
            b"-t 1",
            b"d=$(networksetup -listallhardwareports | awk '/Hardware Port: Wi-Fi/ { getline; print $2; exit }'); [ -n \"$d\" ] && ipconfig getsummary \"$d\"",
        ),
    };
    [
        &b"for h in "[..],
        &hosts,
        b"; do if ping -c 1 ",
        ping_time,
        b" \"$h\" >/dev/null 2>&1; then echo online; ",
        wifi,
        b"; exit 0; fi; done; echo offline",
    ]
    .concat()
}

/// The name of the Wi-Fi network in the output of `iw dev` (`ssid <name>`), of `netsh.exe wlan
/// show interfaces` and of `ipconfig getsummary` (`SSID : <name>`; `BSSID` is not a match).
fn ssid(output: &[u8]) -> Option<&[u8]> {
    output.split(|&b| b == b'\n').find_map(|line| {
        let line = line.trim_ascii();
        let name = line
            .strip_prefix(b"ssid ")
            .or_else(|| {
                line.strip_prefix(b"SSID")?
                    .trim_ascii_start()
                    .strip_prefix(b":")
            })?
            .trim_ascii();
        (!name.is_empty()).then_some(name)
    })
}

/// The text of the network word: the name of the Wi-Fi network (after `wifi_label`), or
/// `ethernet_label` when online with no such name, or `offline_label`.
pub fn network_text(
    r: &ToolResult,
    wifi_label: &[u8],
    ethernet_label: &[u8],
    offline_label: &[u8],
) -> Vec<u8> {
    let mut lines = r.output.splitn(2, |&b| b == b'\n');
    let first = lines.next().unwrap_or_default().trim_ascii();
    if r.exit != Some(0) {
        Vec::new()
    } else if first == b"offline" {
        offline_label.to_vec()
    } else if first != b"online" {
        Vec::new()
    } else if let Some(name) = ssid(lines.next().unwrap_or_default()) {
        [wifi_label, name].concat()
    } else {
        ethernet_label.to_vec()
    }
}

/// The command of the network-ping word: one ping, 2 seconds at most.
pub fn ping_command(server: &[u8], os: Os) -> Vec<u8> {
    let deadline: &[u8] = match os {
        Os::Linux => b"-w 2",
        Os::MacOs => b"-t 2",
    };
    [&b"ping -c 1 "[..], deadline, b" ", &sh_quote(server)].concat()
}

/// The text of the network-ping word: the average round trip time (`min/avg/max/...` of Linux
/// and of macOS) as the ping prints it, and ` ms`. A failed ping shows nothing.
pub fn ping_text(r: &ToolResult) -> Vec<u8> {
    let avg = (r.exit == Some(0))
        .then(|| {
            r.output
                .split(|&b| b == b'\n')
                .find(|l| l.windows(12).any(|w| w == b"min/avg/max/"))
                .and_then(|l| l.split(|&b| b == b'=').nth(1))
                .and_then(|values| values.trim_ascii().split(|&b| b == b'/').nth(1))
        })
        .flatten()
        .filter(|avg| !avg.is_empty());
    avg.map_or_else(Vec::new, |avg| [avg, b" ms"].concat())
}

/// The command of the network-public-ip word.
pub const PUBLIC_IP_COMMAND: &[u8] = b"curl -sS --max-time 10 https://ifconfig.me";

/// The text of the network-public-ip word: `<label><address>` (no space). The answer of the
/// service is untrusted: only one token of hex digits, `.` and `:` (45 bytes at most, the longest
/// IPv6 text) is shown, so a page of HTML is not.
pub fn public_ip_text(r: &ToolResult, label: &[u8]) -> Vec<u8> {
    let ip = r.output.trim_ascii();
    let valid = r.exit == Some(0)
        && !ip.is_empty()
        && ip.len() <= 45
        && ip
            .iter()
            .all(|&b| b.is_ascii_hexdigit() || b == b'.' || b == b':');
    if valid {
        [label, ip].concat()
    } else {
        Vec::new()
    }
}

// ---- weather ----

/// `text` for a URL: every byte but `A-Za-z0-9-._~` as `%XX`.
pub fn url_encode(text: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(text.len());
    for &b in text {
        if b.is_ascii_alphanumeric() || b"-._~".contains(&b) {
            out.push(b);
        } else {
            out.extend_from_slice(format!("%{b:02X}").as_bytes());
        }
    }
    out
}

/// The command of the weather word: the body of the answer of wttr.in, a line break and the HTTP
/// code. The encoded location has no byte that the quotes of the URL do not hold.
pub fn weather_command(location: &[u8], fahrenheit: bool) -> Vec<u8> {
    [
        &br"curl -sSL --max-time 10 -w '\n%{http_code}' 'https://wttr.in/"[..],
        &url_encode(location),
        b"?format=%C:%t:%l&",
        if fahrenheit { b"u" } else { b"m" },
        b"'",
    ]
    .concat()
}

/// The text of the weather word: `<icon> <temperature> <location>` from `<condition>:<temperature>:
/// <location>` (the body of the answer), `Unknown Location` for the HTTP code 404, else `Weather
/// Unavailable`. With `hide_errors` the two errors show nothing.
pub fn weather_text(r: &ToolResult, show_location: bool, hide_errors: bool) -> Vec<u8> {
    let error = |text: &[u8]| {
        if hide_errors {
            Vec::new()
        } else {
            text.to_vec()
        }
    };
    if r.exit != Some(0) {
        return error(b"Weather Unavailable");
    }
    let Some(cut) = r.output.iter().rposition(|&b| b == b'\n') else {
        return error(b"Weather Unavailable");
    };
    let (body, code) = (
        r.output[..cut].trim_ascii(),
        r.output[cut + 1..].trim_ascii(),
    );
    let fields = body.split(|&b| b == b':').collect::<Vec<_>>();
    if code == b"404" {
        return error(b"Unknown Location");
    }
    let [condition, temperature, .., location] = fields[..] else {
        return error(b"Weather Unavailable");
    };
    if code != b"200" {
        return error(b"Weather Unavailable");
    }
    let condition = condition.to_ascii_lowercase();
    let has = |part: &[u8]| condition.windows(part.len()).any(|w| w == part);
    let icon: &[u8] = if has(b"snow") {
        "❄".as_bytes()
    } else if has(b"rain") || has(b"shower") {
        "☂".as_bytes()
    } else if has(b"overcast") || has(b"cloud") {
        "☁".as_bytes()
    } else if condition == b"na" {
        b""
    } else {
        "☀".as_bytes()
    };
    let temperature: Vec<u8> = temperature.iter().copied().filter(|&b| b != b'+').collect();
    // `City, Region, Country` is shown as `City, Region`.
    let location = location.trim_ascii();
    let parts = location.split(|&b| b == b',').collect::<Vec<_>>();
    let location = if parts.len() == 3 {
        parts[..2].join(&b',')
    } else {
        location.to_vec()
    };
    let mut shown = vec![icon, temperature.as_slice()];
    if show_location {
        shown.push(location.as_slice());
    }
    shown.retain(|part| !part.is_empty());
    shown.join(&b' ')
}

// ---- gpu-usage, gpu-ram-usage, gpu-power-draw ----

/// Which source the GPU words use: `@bar-gpu-force` is `nvidia` or `amd` (any case), else the
/// words look for `nvidia-smi` first and for the cards of AMD next.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum GpuForce {
    Auto,
    Nvidia,
    Amd,
}

pub fn gpu_force(value: &[u8]) -> GpuForce {
    if value.eq_ignore_ascii_case(b"nvidia") {
        GpuForce::Nvidia
    } else if value.eq_ignore_ascii_case(b"amd") {
        GpuForce::Amd
    } else {
        GpuForce::Auto
    }
}

// No `nvidia-smi` is exit 127: the server has no PATH search, so the job looks for the tool.
pub const NVIDIA_USAGE: &[u8] = b"command -v nvidia-smi >/dev/null || exit 127; nvidia-smi --query-gpu=utilization.gpu --format=csv,noheader,nounits";
pub const NVIDIA_RAM: &[u8] = b"command -v nvidia-smi >/dev/null || exit 127; nvidia-smi --query-gpu=memory.used,memory.total --format=csv,noheader,nounits";
pub const NVIDIA_POWER: &[u8] = b"command -v nvidia-smi >/dev/null || exit 127; nvidia-smi --query-gpu=power.draw,power.limit --format=csv,noheader,nounits";
/// The Mac has no `nvidia-smi`: `ioreg` tells the use of the GPU with no `sudo`.
pub const IOREG_COMMAND: &[u8] = b"ioreg -r -d 1 -w 0 -c IOAccelerator";

/// `|a|b|` for the texts of the cards of NVIDIA; nothing for no card.
fn card_list(items: &[Vec<u8>]) -> Vec<u8> {
    if items.is_empty() {
        return Vec::new();
    }
    let mut text = vec![b'|'];
    for item in items {
        text.extend_from_slice(item);
        text.push(b'|');
    }
    text
}

/// The lines of the output of `nvidia-smi` as the list of their comma separated fields.
fn csv_lines(out: &[u8]) -> impl Iterator<Item = Vec<&[u8]>> {
    out.split(|&b| b == b'\n')
        .map(|line| line.split(|&b| b == b',').map(<[u8]>::trim_ascii).collect())
        .filter(|fields: &Vec<&[u8]>| fields.iter().any(|f| !f.is_empty()))
}

/// `|23%|45%|`: the busy percent of each card (a line that is no number, as `[N/A]`, is left out).
pub fn nvidia_usage_text(out: &[u8]) -> Vec<u8> {
    let items: Vec<Vec<u8>> = csv_lines(out)
        .filter_map(|f| parse_number::<u64>(f[0]))
        .map(|n| format!("{n}%").into_bytes())
        .collect();
    card_list(&items)
}

/// The digits after the point that an accuracy asks for: `.0f` to `.3f`; `d` and all else are none.
fn accuracy(value: &[u8]) -> Option<usize> {
    match value {
        [b'.', n @ b'0'..=b'3', b'f'] => Some(usize::from(n - b'0')),
        _ => None,
    }
}

/// `3.5` GiB as text with the accuracy: `d` (truncated integer) or `.Nf`.
fn gib_text(mib: u64, acc: &[u8]) -> String {
    match accuracy(acc) {
        Some(digits) => format!("{:.digits$}", mib as f64 / 1024.0),
        None => (mib / 1024).to_string(),
    }
}

/// `|3GB/8GB|` (memory in MiB), or `|37%|` with `percent`.
pub fn nvidia_ram_text(out: &[u8], percent: bool, used_acc: &[u8], total_acc: &[u8]) -> Vec<u8> {
    let items: Vec<Vec<u8>> = csv_lines(out)
        .filter_map(|f| {
            let used = parse_number::<u64>(f.first()?)?;
            let total = parse_number::<u64>(f.get(1)?)?;
            if percent {
                (total > 0).then(|| format!("{}%", u128::from(used) * 100 / u128::from(total)))
            } else {
                Some(format!(
                    "{}GB/{}GB",
                    gib_text(used, used_acc),
                    gib_text(total, total_acc)
                ))
            }
        })
        .map(String::into_bytes)
        .collect();
    card_list(&items)
}

/// `|95W/250W|` (watts, floats cut to integers), or `|38%|` with `percent`.
pub fn nvidia_power_text(out: &[u8], percent: bool) -> Vec<u8> {
    let watts = |f: &[u8]| parse_number::<f64>(f).filter(|w| w.is_finite() && *w >= 0.0);
    let items: Vec<Vec<u8>> = csv_lines(out)
        .filter_map(|f| {
            let (draw, limit) = (watts(f.first()?)?, watts(f.get(1)?)?);
            if percent {
                (limit > 0.0).then(|| format!("{}%", (draw / limit * 100.0) as u64))
            } else {
                Some(format!("{}W/{}W", draw as u64, limit as u64))
            }
        })
        .map(String::into_bytes)
        .collect();
    card_list(&items)
}

/// `37%` from the first `"Device Utilization %"=37` of `ioreg -r -d 1 -w 0 -c IOAccelerator`.
pub fn ioreg_usage_text(out: &[u8]) -> Option<Vec<u8>> {
    const KEY: &[u8] = b"\"Device Utilization %\"";
    let at = out.windows(KEY.len()).position(|w| w == KEY)?;
    let rest = out[at + KEY.len()..]
        .trim_ascii_start()
        .strip_prefix(b"=")?;
    let rest = rest.trim_ascii_start();
    let digits = rest.iter().take_while(|b| b.is_ascii_digit()).count();
    (digits > 0).then(|| [&rest[..digits], b"%"].concat())
}

/// A size as `numfmt --to=iec` prints it, with a `B` after the unit: divide by 1024 while there
/// are 1024 or more; below 10 one decimal, else an integer, both rounded up (`1.2GB`, `10GB`).
pub fn numfmt_iec(bytes: u64) -> Vec<u8> {
    let mut unit = 0;
    let mut divisor: u128 = 1;
    // The rounded-up value picks the unit: 1023.5 KiB is printed as 1.0MB, as numfmt does.
    while unit < 6 && u128::from(bytes).div_ceil(divisor) >= 1024 {
        divisor *= 1024;
        unit += 1;
    }
    let letter = ["", "K", "M", "G", "T", "P", "E"][unit];
    let bytes = u128::from(bytes);
    let tenths = (bytes * 10).div_ceil(divisor);
    let number = if unit == 0 {
        bytes.to_string()
    } else if tenths < 100 {
        format!("{}.{}", tenths / 10, tenths % 10)
    } else {
        bytes.div_ceil(divisor).to_string()
    };
    format!("{number}{letter}B").into_bytes()
}

/// What `/sys/class/drm/card*/device` tells about a card of AMD (a value that is missing is None).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct AmdCard {
    pub busy: Option<u64>,
    pub vram_used: Option<u64>,
    pub vram_total: Option<u64>,
    /// The average power and its cap, in microwatts.
    pub power_avg: Option<u64>,
    pub power_cap: Option<u64>,
}

/// The cards that have `device/gpu_busy_percent`, sorted by name (`RETMUX_TEST_SYSROOT` applies).
fn read_amd_cards() -> Vec<AmdCard> {
    let Ok(entries) = std::fs::read_dir(sys_path("/sys/class/drm")) else {
        return Vec::new();
    };
    let mut dirs: Vec<std::path::PathBuf> = entries.flatten().map(|e| e.path()).collect();
    dirs.sort();
    let number =
        |path: std::path::PathBuf| -> Option<u64> { parse_number(&std::fs::read(path).ok()?) };
    dirs.iter()
        .filter_map(|card| {
            let device = card.join("device");
            let busy = number(device.join("gpu_busy_percent"))?;
            // The first hwmon that has the power files.
            let mut hwmons: Vec<_> = std::fs::read_dir(device.join("hwmon"))
                .map_or_default(|d| d.flatten().map(|e| e.path()).collect());
            hwmons.sort();
            let hwmon = hwmons
                .into_iter()
                .find(|h| h.join("power1_average").exists());
            Some(AmdCard {
                busy: Some(busy),
                vram_used: number(device.join("mem_info_vram_used")),
                vram_total: number(device.join("mem_info_vram_total")),
                power_avg: hwmon
                    .as_ref()
                    .and_then(|h| number(h.join("power1_average"))),
                power_cap: hwmon
                    .as_ref()
                    .and_then(|h| number(h.join("power1_cap_max"))),
            })
        })
        .collect()
}

/// The texts of the cards of AMD for one word, joined by `|`; a card that lacks a value is left out.
fn amd_list(cards: &[AmdCard], text: impl Fn(&AmdCard) -> Option<Vec<u8>>) -> Vec<u8> {
    cards
        .iter()
        .filter_map(text)
        .collect::<Vec<_>>()
        .join(&b'|')
}

/// `42%|17%`
pub fn amd_usage_text(cards: &[AmdCard]) -> Vec<u8> {
    amd_list(cards, |c| c.busy.map(|n| format!("{n}%").into_bytes()))
}

/// `1.2GB/8.0GB`
pub fn amd_ram_text(cards: &[AmdCard]) -> Vec<u8> {
    amd_list(cards, |c| {
        Some(
            [
                &numfmt_iec(c.vram_used?)[..],
                b"/",
                &numfmt_iec(c.vram_total?),
            ]
            .concat(),
        )
    })
}

/// `45/250W` (microwatts cut to watts)
pub fn amd_power_text(cards: &[AmdCard]) -> Vec<u8> {
    amd_list(cards, |c| {
        Some(format!("{}/{}W", c.power_avg? / 1_000_000, c.power_cap? / 1_000_000).into_bytes())
    })
}

/// The options of the GPU words that change the text.
pub struct GpuOptions {
    pub force: GpuForce,
    pub percent: bool,
    pub used_accuracy: Vec<u8>,
    pub total_accuracy: Vec<u8>,
}

/// The text of a GPU word before its label: the source is NVIDIA (a job), else the cards of AMD
/// (files), else `unknown`; a Mac asks `ioreg` for the use only. `run` gives the result of a
/// command (None before the first); nothing is shown until it has a result.
pub fn gpu_body(
    word: BarWord,
    o: &GpuOptions,
    os: Os,
    run: &dyn Fn(&[u8]) -> Option<ToolResult>,
    cards: &dyn Fn() -> Vec<AmdCard>,
) -> Vec<u8> {
    const UNKNOWN: &[u8] = b"unknown";
    let known = |text: Vec<u8>| {
        if text.is_empty() {
            UNKNOWN.to_vec()
        } else {
            text
        }
    };
    if os == Os::MacOs {
        if word != BarWord::GpuUsage {
            return UNKNOWN.to_vec();
        }
        return run(IOREG_COMMAND).map_or_else(Vec::new, |r| {
            (r.exit == Some(0))
                .then(|| ioreg_usage_text(&r.output))
                .flatten()
                .unwrap_or_else(|| UNKNOWN.to_vec())
        });
    }
    if o.force != GpuForce::Amd {
        let command = match word {
            BarWord::GpuUsage => NVIDIA_USAGE,
            BarWord::GpuRamUsage => NVIDIA_RAM,
            _ => NVIDIA_POWER,
        };
        let Some(r) = run(command) else {
            return Vec::new();
        };
        match r.exit {
            Some(0) => {
                return known(match word {
                    BarWord::GpuUsage => nvidia_usage_text(&r.output),
                    BarWord::GpuRamUsage => {
                        nvidia_ram_text(&r.output, o.percent, &o.used_accuracy, &o.total_accuracy)
                    }
                    _ => nvidia_power_text(&r.output, o.percent),
                });
            }
            // No `nvidia-smi`: the cards of AMD, unless the user forced NVIDIA.
            Some(127) if o.force == GpuForce::Auto => {}
            _ => return UNKNOWN.to_vec(),
        }
    }
    let cards = cards();
    known(match word {
        BarWord::GpuUsage => amd_usage_text(&cards),
        BarWord::GpuRamUsage => amd_ram_text(&cards),
        _ => amd_power_text(&cards),
    })
}

// ---- Players: mpc, playerctl, spotify-tui, spr, mac-player ----

/// The first `n` characters of `text`, and `...` after them when the text was longer and
/// `ellipsis` is set. The cut is at a character boundary. `n` 0 is no limit (a length option that
/// is 0 or not a number shows the whole text).
pub fn cut_chars(text: &[u8], n: usize, ellipsis: bool) -> Vec<u8> {
    if n == 0 {
        return text.to_vec();
    }
    let head = first_chars(text, n);
    if ellipsis && head.len() < text.len() {
        [head, b"..."].concat()
    } else {
        head.to_vec()
    }
}

/// The first line of the output of a run that ended well, trimmed; empty for a run that failed (a
/// tool that is not installed is 127): a player word shows nothing, never an error text.
fn player_line(r: &ToolResult) -> &[u8] {
    if r.exit != Some(0) {
        return b"";
    }
    r.output
        .split(|&b| b == b'\n')
        .next()
        .unwrap_or_default()
        .trim_ascii()
}

pub fn mpc_command(format: &[u8]) -> Vec<u8> {
    [&b"mpc current -f "[..], &sh_quote(format)].concat()
}

/// The text of the mpc word: the output with each run of white space made one space.
pub fn mpc_text(r: &ToolResult) -> Vec<u8> {
    if r.exit != Some(0) {
        return Vec::new();
    }
    r.output
        .split(u8::is_ascii_whitespace)
        .filter(|w| !w.is_empty())
        .collect::<Vec<_>>()
        .join(&b' ')
}

pub fn playerctl_command(format: &[u8]) -> Vec<u8> {
    [&b"playerctl metadata --format "[..], &sh_quote(format)].concat()
}

/// The text of the playerctl word: the first line, cut to `length` characters (no scroll).
pub fn playerctl_text(r: &ToolResult, length: usize) -> Vec<u8> {
    cut_chars(player_line(r), length, false)
}

/// The command of the spotify-tui word: the format is asked only when `spt` has a device.
pub fn spotify_tui_command(format: &[u8]) -> Vec<u8> {
    [
        &b"d=$(spt list --devices) && [ \"$d\" != 'No devices available' ] && spt playback -f "[..],
        &sh_quote(format),
    ]
    .concat()
}

/// The text of the spotify-tui word: the first line, cut to `max_len` characters (0: no limit).
pub fn spotify_tui_text(r: &ToolResult, max_len: usize) -> Vec<u8> {
    cut_chars(player_line(r), max_len, false)
}

/// The command of the spr word: `is_playing`, then `<artists> - <title>`, as two lines.
pub const SPR_COMMAND: &[u8] = br#"spotify_player get key playback | jq -r '.is_playing, ((.item.artists // []) | map(.name) | join(", ")) + " - " + (.item.name // "")'"#;

/// The text of the spr word: the icon of the state and `<artists> - <title>` cut to `length`
/// characters (`...` when it was longer). Line 1 is `true`, `false` or `null` (not running); any
/// other line 1 is an error text of `spotify_player` (it shares the output): nothing.
pub fn spr_text(r: &ToolResult, length: usize, play: &[u8], pause: &[u8]) -> Vec<u8> {
    if r.exit != Some(0) {
        return Vec::new();
    }
    let mut lines = r.output.split(|&b| b == b'\n').map(<[u8]>::trim_ascii);
    let icon = match lines.next() {
        Some(b"true") => play,
        Some(b"false") => pause,
        Some(b"null") => return b"spotify not running".to_vec(),
        _ => return Vec::new(),
    };
    let song = lines.next().unwrap_or_default();
    // No space is added: the icon option has its own.
    [icon, &cut_chars(song, length, true)].concat()
}

/// The command of the mac-player word (macOS only): the shell finds the first of Spotify and Music
/// that runs, and only then our `AppleScript` asks that app for `<state> TAB <artist> TAB <title>`;
/// none runs is `none`. A tell block with player terms (`player state`) compiles only where the app
/// is installed, so each app has its own script, compiled only when the app runs. The scripts hold
/// no single quote, as each is one single-quoted word of the shell.
pub const MAC_PLAYER_COMMAND: &[u8] =
    br#"if pgrep -x Spotify >/dev/null; then osascript -e 'tell application "Spotify"
try
return (player state as text) & tab & (artist of current track) & tab & (name of current track)
on error
return "stopped"
end try
end tell'; elif pgrep -x Music >/dev/null; then osascript -e 'tell application "Music"
try
return (player state as text) & tab & (artist of current track) & tab & (name of current track)
on error
return "stopped"
end try
end tell'; else echo none; fi"#;

/// The text of the mac-player word, from the line of `MAC_PLAYER_COMMAND`: `<icon> <artist> - <title>`
/// (the part after the icon cut as in `spr_text`) when playing or paused, `stopped`,
/// `not running`. The icon is `play` or `pause` (a space follows it unless it is empty). Shown on
/// macOS only; the parser is built on all systems, so it is tested everywhere.
pub fn mac_player_text(r: &ToolResult, length: usize, play: &[u8], pause: &[u8]) -> Vec<u8> {
    let line = player_line(r);
    let mut fields = line.split(|&b| b == b'\t');
    let icon = match fields.next() {
        Some(b"playing") => play,
        Some(b"paused") => pause,
        Some(b"stopped") => return b"stopped".to_vec(),
        Some(b"none") => return b"not running".to_vec(),
        _ => return Vec::new(),
    };
    let artist = fields.next().unwrap_or_default();
    let title = fields.next().unwrap_or_default();
    let song = cut_chars(&[artist, b" - ", title].concat(), length, true);
    if icon.is_empty() {
        song
    } else {
        labelled(icon, &song)
    }
}

/// The command that gives the batteries of a Mac.
#[cfg_attr(all(not(target_os = "macos"), not(test)), expect(dead_code))]
pub const PMSET_COMMAND: &[u8] = b"pmset -g batt";

/// The batteries in the output of `pmset -g batt`: a line with `InternalBattery` is
/// `... <n>%; <state>; ...`. The state is made one of the words of sysfs, as the Linux
/// battery text uses them. No such line: no battery.
#[cfg_attr(all(not(target_os = "macos"), not(test)), expect(dead_code))]
pub fn pmset_batteries(out: &[u8]) -> Vec<Battery> {
    out.split(|&b| b == b'\n')
        .filter(|line| line.windows(15).any(|w| w == b"InternalBattery"))
        .filter_map(|line| {
            let at = line.iter().position(|&b| b == b'%')?;
            let digits = line[..at]
                .iter()
                .rev()
                .take_while(|b| b.is_ascii_digit())
                .count();
            let percent = &line[at - digits..at];
            let state = line[at + 1..].split(|&b| b == b';').nth(1)?.trim_ascii();
            let state: &[u8] = match state.to_ascii_lowercase().as_slice() {
                b"discharging" => b"Discharging",
                b"charging" | b"finishing charge" => b"Charging",
                b"charged" => b"Full",
                b"ac attached" => b"Not charging",
                _ => b"",
            };
            parse_battery(percent, state)
        })
        .collect()
}

/// The command that finds out if Tailscale uses an exit node (127 when it is not installed).
pub const TAILSCALE_COMMAND: &[u8] =
    b"command -v tailscale >/dev/null || exit 127; tailscale status";

/// The text of `network-vpn` from `tailscale status`: the line of the exit node (`; exit node`)
/// gives its name (the 2nd field). Verbose: `<label><name>` (the label is `󰌘 ` when not set);
/// else the label, or `Tailscale`. No exit node, or a failed run: nothing.
pub fn tailscale_text(r: &ToolResult, label: Option<&[u8]>, verbose: bool) -> Vec<u8> {
    if r.exit != Some(0) {
        return Vec::new();
    }
    let node = r
        .output
        .split(|&b| b == b'\n')
        .find(|line| line.windows(11).any(|w| w == b"; exit node"))
        .and_then(|line| {
            line.split(u8::is_ascii_whitespace)
                .filter(|f| !f.is_empty())
                .nth(1)
        });
    match (node, verbose) {
        (None, _) => Vec::new(),
        (Some(node), true) => [label.unwrap_or("\u{f0318} ".as_bytes()), node].concat(),
        (Some(_), false) => label.unwrap_or(b"Tailscale").to_vec(),
    }
}

// ---- The line builder ----

/// The block text of a tool word for the client: padded and escaped, or empty when the word has
/// nothing to show (then the bar draws nothing for it). `ft` is a format tree of the client, with
/// no jobs.
pub fn tool_markup(word: BarWord, c: ClientId, ft: &FormatTree) -> Vec<u8> {
    let Some(oo) = with_client(c, ClientOptions::of) else {
        return Vec::new();
    };
    let name = data_name(word);
    let opt = |suffix: &str| format!("@bar-{name}-{suffix}");
    let default_interval = match word {
        BarWord::NetworkPublicIp | BarWord::Weather => SERVICE_INTERVAL,
        _ => DEFAULT_INTERVAL,
    };
    let interval: u64 = number_option(oo, &opt("interval"), default_interval);
    let dir = expand_bytes(ft, b"#{pane_current_path}");
    // These words run in the directory of the session (see `start_run`), not in that of the pane.
    let needs_dir = !matches!(
        word,
        BarWord::KubernetesContext
            | BarWord::Krbtgt
            | BarWord::Network
            | BarWord::NetworkPing
            | BarWord::NetworkPublicIp
            | BarWord::Weather
            | BarWord::GpuUsage
            | BarWord::GpuRamUsage
            | BarWord::GpuPowerDraw
            | BarWord::Mpc
            | BarWord::Playerctl
            | BarWord::SpotifyTui
            | BarWord::Spr
            | BarWord::MacPlayer
    );
    if needs_dir && dir.is_empty() {
        return Vec::new();
    }
    let run = |command: &[u8]| tool_result(name.as_bytes(), command, interval, c);
    let text = match word {
        BarWord::Git => {
            let o = vcs_options(oo, name);
            run(&git_command(&dir, o.no_untracked))
                .map_or_else(Vec::new, |result| git_text(&result, &o))
        }
        BarWord::Hg => {
            let o = vcs_options(oo, name);
            run(&hg_command(&dir, o.no_untracked))
                .map_or_else(Vec::new, |result| hg_text(&result, &o))
        }
        BarWord::Fossil => {
            let o = vcs_options(oo, name);
            run(&fossil_command(&dir)).map_or_else(Vec::new, |result| fossil_text(&result, &o))
        }
        BarWord::Terraform => {
            let label = text_option(oo, &opt("label"), "");
            let hide = flag_option(oo, &opt("hide"), false);
            run(&terraform_command(&dir))
                .map_or_else(Vec::new, |result| terraform_text(&result, &label, hide))
        }
        BarWord::KubernetesContext => {
            let o = KubeOptions {
                hide_arn: flag_option(oo, &opt("eks-hide-arn"), false),
                extract_account: flag_option(oo, &opt("eks-extract-account"), false),
                hide_user: flag_option(oo, &opt("hide-user"), false),
                only_context: flag_option(oo, &opt("show-only-context"), false),
                hide_no_config: flag_option(oo, &opt("hide-no-config"), false),
                label: text_option(oo, &opt("label"), ""),
            };
            run(KUBE_COMMAND).map_or_else(Vec::new, |result| kube_text(&result, &o))
        }
        BarWord::Krbtgt => {
            let principal = text_option(oo, &opt("principal"), "");
            let label = text_option(oo, &opt("label"), "");
            // No principal: no command, nothing to show.
            krbtgt_command(&principal)
                .and_then(|command| run(&command))
                .map_or_else(Vec::new, |result| {
                    krbtgt_text(&result, &with_at(&principal), &label)
                })
        }
        BarWord::Network => {
            let hosts = text_option(oo, &opt("hosts"), "google.com github.com example.com");
            let wifi = text_option(oo, &opt("wifi-label"), "");
            let ethernet = text_option(oo, &opt("ethernet-label"), "Ethernet");
            let offline = text_option(oo, &opt("offline-label"), "Offline");
            run(&network_command(&hosts, Os::current())).map_or_else(Vec::new, |result| {
                network_text(&result, &wifi, &ethernet, &offline)
            })
        }
        BarWord::NetworkPing => {
            let server = text_option(oo, &opt("server"), "google.com");
            run(&ping_command(&server, Os::current())).map_or_else(Vec::new, |r| ping_text(&r))
        }
        BarWord::NetworkPublicIp => {
            let label = text_option(oo, &opt("label"), "IP");
            run(PUBLIC_IP_COMMAND).map_or_else(Vec::new, |r| public_ip_text(&r, &label))
        }
        BarWord::Weather => {
            let fahrenheit = flag_option(oo, &opt("fahrenheit"), true);
            let show_location = flag_option(oo, &opt("show-location"), true);
            let location = text_option(oo, &opt("location"), "");
            let hide_errors = flag_option(oo, &opt("hide-errors"), false);
            run(&weather_command(&location, fahrenheit)).map_or_else(Vec::new, |result| {
                weather_text(&result, show_location, hide_errors)
            })
        }
        BarWord::GpuUsage | BarWord::GpuRamUsage | BarWord::GpuPowerDraw => {
            let o = GpuOptions {
                force: gpu_force(&text_option(oo, "@bar-gpu-force", "")),
                percent: flag_option(oo, &opt("percent"), false),
                used_accuracy: text_option(oo, &opt("used-accuracy"), "d"),
                total_accuracy: text_option(oo, &opt("total-accuracy"), "d"),
            };
            let default_label = if word == BarWord::GpuRamUsage {
                "VRAM"
            } else {
                "GPU"
            };
            let label = text_option(oo, &opt("label"), default_label);
            let body = gpu_body(word, &o, Os::current(), &run, &read_amd_cards);
            if label.is_empty() || body.is_empty() {
                body
            } else {
                labelled(&label, &body)
            }
        }
        BarWord::Mpc => {
            let format = text_option(oo, &opt("format"), "%title% - %artist%");
            run(&mpc_command(&format)).map_or_else(Vec::new, |r| mpc_text(&r))
        }
        BarWord::Playerctl => {
            let format = text_option(
                oo,
                &opt("format"),
                "Now playing: {{ artist }} - {{ album }} - {{ title }}",
            );
            let length = number_option(oo, &opt("length"), 25);
            run(&playerctl_command(&format)).map_or_else(Vec::new, |r| playerctl_text(&r, length))
        }
        BarWord::SpotifyTui => {
            let format = text_option(oo, &opt("format"), "%f %s %t - %a");
            let max_len = number_option(oo, &opt("max-len"), 0);
            run(&spotify_tui_command(&format))
                .map_or_else(Vec::new, |r| spotify_tui_text(&r, max_len))
        }
        BarWord::Spr => {
            let length = number_option(oo, &opt("length"), 25);
            let play = text_option(oo, &opt("play-icon"), "♪ ");
            let pause = text_option(oo, &opt("pause-icon"), "❚❚ ");
            run(SPR_COMMAND).map_or_else(Vec::new, |r| spr_text(&r, length, &play, &pause))
        }
        // Linux has no such player: no command and no text.
        BarWord::MacPlayer if Os::current() == Os::MacOs => {
            let length = number_option(oo, &opt("length"), 25);
            let play = text_option(oo, &opt("play-icon"), "♪");
            let pause = text_option(oo, &opt("pause-icon"), "❚❚ ");
            run(MAC_PLAYER_COMMAND)
                .map_or_else(Vec::new, |r| mac_player_text(&r, length, &play, &pause))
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
        let command = git_command(b"/tmp/a b", false);
        // rev-parse, config and status: each gets the directory as one word.
        assert_eq!(
            command
                .windows(14)
                .filter(|w| w == b"-C '/tmp/a b' ")
                .count(),
            3
        );
        assert!(command.starts_with(
            b"git -c core.fsmonitor=false -C '/tmp/a b' rev-parse --show-toplevel && "
        ));
        assert!(command.ends_with(b" --branch --ignore-submodules=dirty; }"));
        assert!(git_command(b"/r", true).ends_with(b" --ignore-submodules=dirty -uno; }"));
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

    fn text(bytes: Vec<u8>) -> String {
        String::from_utf8(bytes).unwrap()
    }

    #[test]
    fn hg_command_quotes_the_dir() {
        assert_eq!(
            hg_command(b"/r", false),
            [
                HG_SKIPS_REPO_HGRC.as_bytes(),
                b"HGRCSKIPREPO=1 hg --cwd '/r' branch && HGRCSKIPREPO=1 hg --cwd '/r' status -admru"
            ]
            .concat()
        );
        assert!(hg_command(b"/r", true).ends_with(b" status -admr"));
        assert!(
            hg_command(b"/it's", false)[HG_SKIPS_REPO_HGRC.len()..]
                .starts_with(b"HGRCSKIPREPO=1 hg --cwd '/it'\\''s' branch")
        );
    }

    #[test]
    fn hg_texts() {
        let d = VcsOptions::default();
        assert_eq!(
            text(hg_text(&ok("default\nA a\nM b\n! c\nR d\n? e\n"), &d)),
            "! 1A 1M 1D 1R 1? default"
        );
        assert_eq!(text(hg_text(&ok("default\n"), &d)), "✓ default");
        let failed = ToolResult {
            exit: Some(255),
            output: Vec::new(),
        };
        assert_eq!(hg_text(&failed, &d), b"");
        let message = VcsOptions {
            no_repo_message: b"no repo".to_vec(),
            ..VcsOptions::default()
        };
        assert_eq!(hg_text(&failed, &message), b"no repo");
        // A branch name with a # is text; the output of a run with no branch is no repository.
        assert_eq!(text(hg_text(&ok("fix#1\n"), &d)), "✓ fix#1");
        assert_eq!(hg_text(&ok(""), &message), b"no repo");
    }

    #[test]
    fn fossil_command_quotes_the_dir() {
        assert_eq!(
            fossil_command(b"/r"),
            b"cd '/r' && fossil branch current && fossil changes --differ".to_vec()
        );
        assert!(fossil_command(b"/it's").starts_with(b"cd '/it'\\''s' && "));
    }

    #[test]
    fn fossil_texts() {
        let d = VcsOptions::default();
        let all = "trunk\nEDITED     a.c\nADDED      b.c\nMISSING    c.c\nCONFLICT   d.c\nEXTRA      junk\n";
        assert_eq!(text(fossil_text(&ok(all), &d)), "! 1A 1M 1U 1D trunk");
        assert_eq!(
            text(fossil_text(
                &ok("trunk\nRENAMED    a.c\nDELETED    b.c\n"),
                &d
            )),
            "! 1M 1D trunk"
        );
        assert_eq!(
            text(fossil_text(&ok("trunk\nEXTRA      junk\n"), &d)),
            "! trunk"
        );
        let no_untracked = VcsOptions {
            no_untracked: true,
            ..VcsOptions::default()
        };
        assert_eq!(
            text(fossil_text(&ok("trunk\nEXTRA      junk\n"), &no_untracked)),
            "✓ trunk"
        );
        assert_eq!(text(fossil_text(&ok("trunk\n"), &d)), "✓ trunk");
        let failed = ToolResult {
            exit: Some(1),
            output: Vec::new(),
        };
        assert_eq!(fossil_text(&failed, &d), b"");
    }

    #[test]
    fn terraform_command_quotes_the_dir() {
        assert_eq!(
            terraform_command(b"/r"),
            b"cd '/r' && test -d .terraform && { [ -n \"$TF_WORKSPACE\" ] && printf '%s\\n' \"$TF_WORKSPACE\" || head -n 1 .terraform/environment 2>/dev/null || echo default; }".to_vec()
        );
        assert!(terraform_command(b"/it's").starts_with(b"cd '/it'\\''s' && test -d"));
    }

    #[test]
    fn terraform_texts() {
        assert_eq!(
            text(terraform_text(&ok("prod\n"), b"", false)),
            "⚙\u{fe0f} prod"
        );
        assert_eq!(
            text(terraform_text(&ok("prod\n"), b"TF", false)),
            "⚙\u{fe0f} TF prod"
        );
        assert_eq!(
            text(terraform_text(&ok(""), b"", false)),
            "⚙\u{fe0f} default"
        );
        assert_eq!(
            text(terraform_text(&ok("  stage \n"), b"", false)),
            "⚙\u{fe0f} stage"
        );
        let none = ToolResult {
            exit: Some(1),
            output: Vec::new(),
        };
        assert_eq!(text(terraform_text(&none, b"", false)), "⚙\u{fe0f} N/A");
        assert_eq!(terraform_text(&none, b"", true), b"");
    }

    #[test]
    fn kube_command_is_one_process() {
        assert_eq!(
            KUBE_COMMAND,
            br#"kubectl config view --minify -o 'jsonpath={.current-context}{"\n"}{.contexts[0].context.user}{"\n"}{.contexts[0].context.cluster}{"\n"}{.contexts[0].context.namespace}{"\n"}'"#
        );
    }

    #[test]
    fn kube_texts() {
        let kube = |out: &str, o: &KubeOptions| text(kube_text(&ok(out), o));
        let d = KubeOptions::default();
        assert_eq!(
            kube("ctx\nalice\nprod-cluster\ndefault\n", &d),
            "alice@prod-cluster:default"
        );
        assert_eq!(
            kube("ctx\nalice\nprod-cluster\n\n", &d),
            "alice@prod-cluster"
        );
        let no_user = KubeOptions {
            hide_user: true,
            ..KubeOptions::default()
        };
        assert_eq!(
            kube("ctx\nalice\nprod-cluster\ndefault\n", &no_user),
            "prod-cluster:default"
        );
        assert_eq!(
            kube("ctx\n\nprod-cluster\ndefault\n", &d),
            "prod-cluster:default"
        );
        let arn = "ctx\nalice\narn:aws:eks:eu-west-1:123456789012:cluster/prod\ndefault\n";
        let hide = KubeOptions {
            hide_arn: true,
            ..KubeOptions::default()
        };
        assert_eq!(kube(arn, &hide), "alice@prod:default");
        let account = KubeOptions {
            hide_arn: true,
            extract_account: true,
            ..KubeOptions::default()
        };
        assert_eq!(kube(arn, &account), "alice@123456789012/prod:default");
        assert_eq!(
            kube(
                "ctx\nalice\narn:aws-us-gov:eks:us-gov-west-1:123456789012:cluster/g\n\n",
                &hide
            ),
            "alice@g"
        );
        // Not a cluster ARN: left as it is.
        assert_eq!(
            kube("ctx\nalice\narn:aws:eks:x\n\n", &hide),
            "alice@arn:aws:eks:x"
        );
        assert_eq!(
            kube(arn, &d),
            "alice@arn:aws:eks:eu-west-1:123456789012:cluster/prod:default"
        );
        let only = KubeOptions {
            only_context: true,
            ..KubeOptions::default()
        };
        assert_eq!(kube("ctx\nalice\nprod-cluster\ndefault\n", &only), "ctx");
        let label = KubeOptions {
            label: b"K8s".to_vec(),
            ..KubeOptions::default()
        };
        assert_eq!(
            kube("ctx\nalice\nprod-cluster\ndefault\n", &label),
            "K8s alice@prod-cluster:default"
        );
        let both = KubeOptions {
            label: b"K8s".to_vec(),
            only_context: true,
            ..KubeOptions::default()
        };
        assert_eq!(
            kube("ctx\nalice\nprod-cluster\ndefault\n", &both),
            "K8s ctx"
        );
        // A failed run, and four empty lines, are no configuration.
        let failed = ToolResult {
            exit: Some(1),
            output: Vec::new(),
        };
        assert_eq!(text(kube_text(&failed, &d)), "kubeconfig not valid");
        assert_eq!(kube("\n\n\n\n", &d), "kubeconfig not valid");
        let hidden = KubeOptions {
            hide_no_config: true,
            ..KubeOptions::default()
        };
        assert_eq!(kube_text(&failed, &hidden), b"");
        assert_eq!(kube_text(&ok("\n\n\n\n"), &hidden), b"");
    }

    #[test]
    fn krbtgt_command_quotes_the_principal() {
        assert_eq!(krbtgt_command(b""), None);
        assert_eq!(
            krbtgt_command(b"alice").unwrap(),
            br#"cc=$(klist -l | awk -v p='alice@' 'index($1, p) == 1 { print $2; exit }') && [ -n "$cc" ] && LC_ALL=C klist "$cc""#.to_vec()
        );
        assert!(
            krbtgt_command(b"alice@EX.COM")
                .unwrap()
                .starts_with(b"cc=$(klist -l | awk -v p='alice@EX.COM' ")
        );
        assert!(
            krbtgt_command(b"x'; touch y")
                .unwrap()
                .starts_with(b"cc=$(klist -l | awk -v p='x'\\''; touch y@' ")
        );
    }

    #[test]
    fn krbtgt_texts() {
        let klist = "Ticket cache: KCM:1000\nValid starting     Expires            Service principal\n12/05/26 09:00:00  12/05/26 19:00:00  krbtgt/EX.COM@EX.COM\n";
        assert_eq!(
            text(krbtgt_text(&ok(klist), b"alice@", b"")),
            "alice@ 19:00:00"
        );
        assert_eq!(
            text(krbtgt_text(&ok(klist), b"alice@", b"KRB")),
            "KRB alice@ 19:00:00"
        );
        let failed = ToolResult {
            exit: Some(1),
            output: Vec::new(),
        };
        assert_eq!(text(krbtgt_text(&failed, b"alice@", b"")), "alice@ -");
        assert_eq!(
            text(krbtgt_text(&failed, b"alice@", b"KRB")),
            "KRB alice@ -"
        );
        // A cache with no krbtgt line has no time.
        assert_eq!(
            text(krbtgt_text(&ok("Ticket cache: KCM:1000\n"), b"alice@", b"")),
            "alice@ -"
        );
    }

    #[test]
    fn network_commands_quote_the_hosts() {
        assert_eq!(
            network_command(b"a.com  b.com", Os::Linux),
            br#"for h in 'a.com' 'b.com'; do if ping -c 1 -w 1 "$h" >/dev/null 2>&1; then echo online; if grep -qi microsoft /proc/version 2>/dev/null && command -v netsh.exe >/dev/null; then netsh.exe wlan show interfaces; else iw dev; fi; exit 0; fi; done; echo offline"#
        );
        assert_eq!(
            network_command(b"a.com", Os::MacOs),
            br#"for h in 'a.com'; do if ping -c 1 -t 1 "$h" >/dev/null 2>&1; then echo online; d=$(networksetup -listallhardwareports | awk '/Hardware Port: Wi-Fi/ { getline; print $2; exit }'); [ -n "$d" ] && ipconfig getsummary "$d"; exit 0; fi; done; echo offline"#
        );
        // A host that is shell text is one word (white space splits the list of hosts).
        assert!(
            network_command(b"x';touch", Os::Linux).starts_with(b"for h in 'x'\\'';touch'; do ")
        );
        assert_eq!(
            ping_command(b"x; touch F", Os::Linux),
            b"ping -c 1 -w 2 'x; touch F'"
        );
        assert_eq!(
            ping_command(b"x; touch F", Os::MacOs),
            b"ping -c 1 -t 2 'x; touch F'"
        );
    }

    #[test]
    fn network_texts() {
        let net =
            |out: &str, wifi: &[u8]| text(network_text(&ok(out), wifi, b"Ethernet", b"Offline"));
        let iw = "online\nphy#0\n\tInterface wlp0s20f3\n\t\tifindex 3\n\t\tssid HomeNet\n";
        assert_eq!(net(iw, b""), "HomeNet");
        assert_eq!(net(iw, b"W "), "W HomeNet");
        assert_eq!(net("online\n", b""), "Ethernet");
        assert_eq!(net("offline\n", b""), "Offline");
        let netsh = "online\r\n    SSID                   : Office\r\n    BSSID                  : aa:bb\r\n";
        assert_eq!(net(netsh, b""), "Office");
        // The BSSID alone is not a name.
        assert_eq!(
            net("online\r\n    BSSID                  : aa:bb\r\n", b""),
            "Ethernet"
        );
        assert_eq!(
            net("online\n<dictionary> {\n  SSID : Cafe\n}\n", b""),
            "Cafe"
        );
        let none = ToolResult {
            exit: None,
            output: Vec::new(),
        };
        assert_eq!(network_text(&none, b"", b"Ethernet", b"Offline"), b"");
    }

    #[test]
    fn ping_texts() {
        let ping = |out: &str| ping_text(&ok(out));
        assert_eq!(
            ping("...\nrtt min/avg/max/mdev = 11.123/12.345/13.000/0.500 ms\n"),
            b"12.345 ms"
        );
        assert_eq!(
            ping("round-trip min/avg/max/stddev = 1.1/2.2/3.3/0.1 ms\n"),
            b"2.2 ms"
        );
        assert_eq!(ping("no answer\n"), b"");
        let failed = ToolResult {
            exit: Some(1),
            output: b"rtt min/avg/max/mdev = 1/2/3/4 ms\n".to_vec(),
        };
        assert_eq!(ping_text(&failed), b"");
    }

    #[test]
    fn public_ip_texts() {
        assert_eq!(
            PUBLIC_IP_COMMAND,
            b"curl -sS --max-time 10 https://ifconfig.me"
        );
        let ip = |out: &str| public_ip_text(&ok(out), b"IP");
        assert_eq!(ip("203.0.113.7"), b"IP203.0.113.7");
        assert_eq!(ip("2001:db8::1\n"), b"IP2001:db8::1");
        assert_eq!(ip("<html>"), b"");
        assert_eq!(ip(&"1".repeat(46)), b"");
        assert_eq!(
            ip(&"1".repeat(45)),
            format!("IP{}", "1".repeat(45)).as_bytes()
        );
        assert_eq!(ip("1.2.3.4 5.6.7.8"), b"");
        assert_eq!(ip(""), b"");
        let failed = ToolResult {
            exit: Some(6),
            output: b"203.0.113.7".to_vec(),
        };
        assert_eq!(public_ip_text(&failed, b"IP"), b"");
    }

    #[test]
    fn url_encode_keeps_the_unreserved_bytes() {
        assert_eq!(url_encode(b"New York"), b"New%20York");
        assert_eq!(url_encode(b"a-b._~Z9"), b"a-b._~Z9");
        assert_eq!(url_encode("Zürich".as_bytes()), b"Z%C3%BCrich");
        assert_eq!(url_encode(b"a'b/c?"), b"a%27b%2Fc%3F");
    }

    #[test]
    fn weather_command_encodes_the_location() {
        assert_eq!(
            weather_command(b"New York", true),
            br"curl -sSL --max-time 10 -w '\n%{http_code}' 'https://wttr.in/New%20York?format=%C:%t:%l&u'"
        );
        assert_eq!(
            weather_command(b"", false),
            br"curl -sSL --max-time 10 -w '\n%{http_code}' 'https://wttr.in/?format=%C:%t:%l&m'"
        );
        // A quote in the location cannot leave the quotes of the URL.
        let hostile = weather_command(b"x'; touch y", true);
        assert!(hostile.windows(8).any(|w| w == b"x%27%3B%"));
        assert_eq!(hostile.iter().filter(|&&b| b == b'\'').count(), 4);
    }

    #[test]
    fn weather_texts() {
        let w = |out: &str, show: bool, hide: bool| text(weather_text(&ok(out), show, hide));
        assert_eq!(
            w(
                "Partly cloudy:+63°F:Houston, Texas, United States\n200",
                true,
                false
            ),
            "☁ 63°F Houston, Texas"
        );
        assert_eq!(
            w(
                "Partly cloudy:+63°F:Houston, Texas, United States\n200",
                false,
                false
            ),
            "☁ 63°F"
        );
        assert_eq!(
            w("Light rain:+8°C:Berlin\n200", true, false),
            "☂ 8°C Berlin"
        );
        assert_eq!(w("Heavy snow:-2°C:Oslo\n200", true, false), "❄ -2°C Oslo");
        assert_eq!(w("Clear:+20°C:X\n200", true, false), "☀ 20°C X");
        assert_eq!(w("na:+1°C:X\n200", true, false), "1°C X");
        assert_eq!(w("\n404", true, false), "Unknown Location");
        assert_eq!(w("x\n500", true, false), "Weather Unavailable");
        assert_eq!(w("\n404", true, true), "");
        assert_eq!(w("x\n500", true, true), "");
        let failed = ToolResult {
            exit: Some(6),
            output: Vec::new(),
        };
        assert_eq!(
            text(weather_text(&failed, true, false)),
            "Weather Unavailable"
        );
        assert_eq!(weather_text(&failed, true, true), b"");
        // A body that has no fields is not a weather.
        assert_eq!(w("junk\n200", true, false), "Weather Unavailable");
    }

    #[test]
    fn a_hostile_weather_body_is_text_not_a_command() {
        // The condition does not match any icon: the sun, and the text of it is dropped.
        assert_eq!(
            text(weather_text(&ok("#(touch x):+1°C:X\n200"), true, false)),
            "☀ 1°C X"
        );
        // A location with `#(` stays text: the block text is escaped as all tool text is.
        let t = weather_text(&ok("Clear:+1°C:#(touch x)\n200"), true, false);
        assert_eq!(text(escape_text(&t)), "☀ 1°C ####(touch x)");
    }

    #[test]
    fn gpu_commands_and_force() {
        assert_eq!(
            NVIDIA_USAGE,
            b"command -v nvidia-smi >/dev/null || exit 127; nvidia-smi --query-gpu=utilization.gpu --format=csv,noheader,nounits"
        );
        assert!(
            NVIDIA_RAM
                .ends_with(b"--query-gpu=memory.used,memory.total --format=csv,noheader,nounits")
        );
        assert!(
            NVIDIA_POWER
                .ends_with(b"--query-gpu=power.draw,power.limit --format=csv,noheader,nounits")
        );
        assert!(NVIDIA_RAM.starts_with(b"command -v nvidia-smi >/dev/null || exit 127; "));
        assert!(NVIDIA_POWER.starts_with(b"command -v nvidia-smi >/dev/null || exit 127; "));
        assert_eq!(gpu_force(b"NVIDIA"), GpuForce::Nvidia);
        assert_eq!(gpu_force(b"amd"), GpuForce::Amd);
        assert_eq!(gpu_force(b""), GpuForce::Auto);
        assert_eq!(gpu_force(b"intel"), GpuForce::Auto);
    }

    #[test]
    fn nvidia_texts() {
        assert_eq!(nvidia_usage_text(b"23\n45\n"), b"|23%|45%|");
        assert_eq!(nvidia_usage_text(b"[N/A]\n"), b"");
        assert_eq!(
            nvidia_ram_text(b"3072, 8192\n", false, b"d", b"d"),
            b"|3GB/8GB|"
        );
        assert_eq!(nvidia_ram_text(b"3072, 8192\n", true, b"d", b"d"), b"|37%|");
        assert_eq!(
            nvidia_ram_text(b"3072, 8192\n", false, b".1f", b".1f"),
            b"|3.0GB/8.0GB|"
        );
        // An accuracy that is not `d` or `.0f` to `.3f` is `d`.
        assert_eq!(
            nvidia_ram_text(b"3072, 8192\n", false, b".9f", b"x"),
            b"|3GB/8GB|"
        );
        assert_eq!(
            nvidia_ram_text(b"1536, 8192\n", false, b".0f", b".2f"),
            b"|2GB/8.00GB|"
        );
        // Two cards; a total of 0 has no percent.
        assert_eq!(
            nvidia_ram_text(b"4096, 8192\n3072, 0\n", true, b"d", b"d"),
            b"|50%|"
        );
        assert_eq!(nvidia_ram_text(b"x, y\n", false, b"d", b"d"), b"");
        assert_eq!(nvidia_power_text(b"95.37, 250.00\n", false), b"|95W/250W|");
        assert_eq!(nvidia_power_text(b"95.37, 250.00\n", true), b"|38%|");
        assert_eq!(nvidia_power_text(b"[N/A], 250.00\n", false), b"");
    }

    #[test]
    fn ioreg_texts() {
        assert_eq!(
            ioreg_usage_text(b"\"PerformanceStatistics\" = {\"Device Utilization %\"=37,\"X\"=1}"),
            Some(b"37%".to_vec())
        );
        assert_eq!(
            ioreg_usage_text(b"\"Device Utilization %\" = 5\n\"Device Utilization %\"=9"),
            Some(b"5%".to_vec())
        );
        assert_eq!(ioreg_usage_text(b"nothing"), None);
        assert_eq!(ioreg_usage_text(b"\"Device Utilization %\"=x"), None);
    }

    #[test]
    fn numfmt_iec_rules() {
        assert_eq!(numfmt_iec(1288490188), b"1.2GB");
        assert_eq!(numfmt_iec(8589934592), b"8.0GB");
        assert_eq!(numfmt_iec(10694468239), b"10GB");
        assert_eq!(numfmt_iec(1023), b"1023B");
        assert_eq!(numfmt_iec(1024), b"1.0KB");
        assert_eq!(numfmt_iec(0), b"0B");
        assert_eq!(numfmt_iec(u64::MAX), b"16EB");
        // A value that rounds up to 1024 of a unit is 1.0 of the next one, as numfmt prints it.
        assert_eq!(numfmt_iec(1048064), b"1.0MB");
        assert_eq!(numfmt_iec(1048535), b"1.0MB");
        assert_eq!(numfmt_iec(1073741823), b"1.0GB");
        assert_eq!(numfmt_iec(1022976), b"999KB");
    }

    #[test]
    fn amd_texts() {
        let card = |busy, used, total, avg, cap| AmdCard {
            busy,
            vram_used: used,
            vram_total: total,
            power_avg: avg,
            power_cap: cap,
        };
        let busy = [
            card(Some(42), None, None, None, None),
            card(Some(17), None, None, None, None),
        ];
        assert_eq!(amd_usage_text(&busy), b"42%|17%");
        let ram = [card(
            Some(1),
            Some(1288490188),
            Some(8589934592),
            None,
            None,
        )];
        assert_eq!(amd_ram_text(&ram), b"1.2GB/8.0GB");
        let power = [card(Some(1), None, None, Some(45000000), Some(250000000))];
        assert_eq!(amd_power_text(&power), b"45/250W");
        // A card that lacks a file is left out.
        assert_eq!(amd_ram_text(&busy), b"");
        assert_eq!(amd_power_text(&busy), b"");
    }

    #[test]
    fn the_gpu_flow_picks_the_source() {
        let o = |force| GpuOptions {
            force,
            percent: false,
            used_accuracy: b"d".to_vec(),
            total_accuracy: b"d".to_vec(),
        };
        let amd = || {
            vec![AmdCard {
                busy: Some(42),
                vram_used: None,
                vram_total: None,
                power_avg: None,
                power_cap: None,
            }]
        };
        let none = Vec::new;
        let run = |exit: Option<i32>, out: &'static str| {
            move |_: &[u8]| {
                Some(ToolResult {
                    exit,
                    output: out.as_bytes().to_vec(),
                })
            }
        };
        let flow = |force,
                    os,
                    r: &dyn Fn(&[u8]) -> Option<ToolResult>,
                    cards: &dyn Fn() -> Vec<AmdCard>| {
            text(gpu_body(BarWord::GpuUsage, &o(force), os, r, cards))
        };
        let (linux, mac) = (Os::Linux, Os::MacOs);
        let nvidia = run(Some(0), "23\n");
        assert_eq!(flow(GpuForce::Auto, linux, &nvidia, &amd), "|23%|");
        // No tool (127): the cards of AMD, else `unknown`.
        let missing = run(Some(127), "sh: nvidia-smi: not found\n");
        assert_eq!(flow(GpuForce::Auto, linux, &missing, &amd), "42%");
        assert_eq!(flow(GpuForce::Auto, linux, &missing, &none), "unknown");
        // A tool that fails, or ends by a signal, is `unknown`, never its error text.
        let failed = run(Some(9), "boom\n");
        assert_eq!(flow(GpuForce::Auto, linux, &failed, &amd), "unknown");
        let overdue = run(None, "");
        assert_eq!(flow(GpuForce::Auto, linux, &overdue, &amd), "unknown");
        // amd runs no tool; nvidia has no fallback.
        let never = |_: &[u8]| -> Option<ToolResult> { panic!("a tool ran") };
        assert_eq!(flow(GpuForce::Amd, linux, &never, &amd), "42%");
        assert_eq!(flow(GpuForce::Nvidia, linux, &missing, &amd), "unknown");
        // No result yet: nothing.
        let pending = |_: &[u8]| None;
        assert_eq!(flow(GpuForce::Auto, linux, &pending, &amd), "");
        // A Mac: ioreg for the usage; the other words are unknown.
        let ioreg = run(Some(0), "\"Device Utilization %\"=37");
        assert_eq!(flow(GpuForce::Auto, mac, &ioreg, &amd), "37%");
        assert_eq!(flow(GpuForce::Auto, mac, &failed, &amd), "unknown");
        assert_eq!(
            text(gpu_body(
                BarWord::GpuPowerDraw,
                &o(GpuForce::Auto),
                mac,
                &never,
                &amd
            )),
            "unknown"
        );
    }

    fn failed(exit: i32) -> ToolResult {
        ToolResult {
            exit: Some(exit),
            output: b"sh: tool: not found\n".to_vec(),
        }
    }

    #[test]
    fn cut_chars_cuts_at_characters() {
        assert_eq!(cut_chars("aé".as_bytes(), 1, true), b"a...");
        assert_eq!(cut_chars("aé".as_bytes(), 1, false), b"a");
        assert_eq!(cut_chars("aé".as_bytes(), 2, true), "aé".as_bytes());
        assert_eq!(cut_chars(b"ab", 2, true), b"ab");
        assert_eq!(cut_chars(b"ab", 0, true), b"ab");
        assert_eq!(cut_chars(b"", 3, true), b"");
    }

    #[test]
    fn mpc_command_and_text() {
        assert_eq!(
            mpc_command(b"%title% - %artist%"),
            b"mpc current -f '%title% - %artist%'".to_vec()
        );
        // A quote in the format stays inside the word.
        assert_eq!(
            mpc_command(b"x'; touch y"),
            b"mpc current -f 'x'\\''; touch y'".to_vec()
        );
        assert_eq!(text(mpc_text(&ok("Song  -   Artist\n"))), "Song - Artist");
        assert_eq!(text(mpc_text(&ok("  A\t B  \n"))), "A B");
        assert_eq!(text(mpc_text(&ok(""))), "");
        assert_eq!(text(mpc_text(&failed(127))), "");
        // A tool that fails shows nothing, never its text.
        assert_eq!(text(mpc_text(&failed(1))), "");
    }

    #[test]
    fn playerctl_command_and_text() {
        assert_eq!(
            playerctl_command(b"{{ title }}"),
            b"playerctl metadata --format '{{ title }}'".to_vec()
        );
        assert_eq!(
            text(playerctl_text(&ok("Now playing: A - B - C\n"), 25)),
            "Now playing: A - B - C"
        );
        let long = format!("{}\n", "x".repeat(30));
        assert_eq!(text(playerctl_text(&ok(&long), 25)), "x".repeat(25));
        // Only the first line, trimmed.
        assert_eq!(text(playerctl_text(&ok("  A \nB\n"), 25)), "A");
        assert_eq!(text(playerctl_text(&ok(""), 25)), "");
        assert_eq!(text(playerctl_text(&failed(127), 25)), "");
        assert_eq!(text(playerctl_text(&failed(1), 25)), "");
    }

    #[test]
    fn spotify_tui_command_and_text() {
        assert_eq!(
            spotify_tui_command(b"%t"),
            b"d=$(spt list --devices) && [ \"$d\" != 'No devices available' ] && spt playback -f '%t'"
                .to_vec()
        );
        assert_eq!(text(spotify_tui_text(&ok("Ünïcode title\n"), 3)), "Ünï");
        // 0 is no limit.
        assert_eq!(
            text(spotify_tui_text(&ok("Ünïcode title\nsecond\n"), 0)),
            "Ünïcode title"
        );
        assert_eq!(text(spotify_tui_text(&ok(""), 0)), "");
        assert_eq!(text(spotify_tui_text(&failed(127), 0)), "");
        assert_eq!(text(spotify_tui_text(&failed(1), 0)), "");
    }

    #[test]
    fn spr_texts() {
        assert_eq!(
            SPR_COMMAND,
            br#"spotify_player get key playback | jq -r '.is_playing, ((.item.artists // []) | map(.name) | join(", ")) + " - " + (.item.name // "")'"#
        );
        let spr = |out: &str, length| {
            text(spr_text(
                &ok(out),
                length,
                "♪ ".as_bytes(),
                "❚❚ ".as_bytes(),
            ))
        };
        assert_eq!(spr("true\nArtist - Song\n", 25), "♪ Artist - Song");
        assert_eq!(spr("false\nArtist - Song\n", 25), "❚❚ Artist - Song");
        assert_eq!(spr("null\n - \n", 25), "spotify not running");
        // Longer than the length: cut, and `...`. The compare is of numbers (9 < 13).
        assert_eq!(spr("true\nArtist - Song\n", 5), "♪ Artis...");
        assert_eq!(spr("true\nArtist - Song\n", 9), "♪ Artist - ...");
        assert_eq!(spr("true\nArtist - Song\n", 13), "♪ Artist - Song");
        assert_eq!(spr("true\nÜrtïst - Sóng\n", 3), "♪ Ürt...");
        // No output, a failed tool (jq missing is 127), or an error text of spotify_player (it is
        // on the same output, before the line of jq): nothing.
        assert_eq!(spr("", 25), "");
        assert_eq!(text(spr_text(&failed(127), 25, b"> ", b"|| ")), "");
        assert_eq!(spr("Error: no player\ntrue\nA - B\n", 25), "");
        // Empty icons give the bare text.
        assert_eq!(text(spr_text(&ok("true\nA - B\n"), 25, b"", b"")), "A - B");
    }

    #[test]
    fn mac_player_texts() {
        let mac = |out: &str, length| {
            text(mac_player_text(
                &ok(out),
                length,
                "♪".as_bytes(),
                "❚❚ ".as_bytes(),
            ))
        };
        assert_eq!(mac("playing\tArtist\tSong\n", 25), "♪ Artist - Song");
        assert_eq!(mac("paused\tArtist\tSong\n", 25), "❚❚  Artist - Song");
        assert_eq!(mac("playing\tArtist\tSong\n", 6), "♪ Artist...");
        assert_eq!(mac("stopped\n", 25), "stopped");
        assert_eq!(mac("none\n", 25), "not running");
        // Another state, no output or a failed tool: nothing.
        assert_eq!(mac("busy\tA\tB\n", 25), "");
        assert_eq!(mac("", 25), "");
        assert_eq!(text(mac_player_text(&failed(1), 25, b"> ", b"|| ")), "");
        // Empty icons give the bare text.
        assert_eq!(
            text(mac_player_text(&ok("playing\tA\tB\n"), 25, b"", b"")),
            "A - B"
        );
        // The shell checks which app runs, and only the script of that app is compiled: a tell
        // block with player terms does not compile on a Mac that lacks the app.
        let command = text(MAC_PLAYER_COMMAND.to_vec());
        let spotify = command.find("pgrep -x Spotify").expect("a Spotify check");
        let music = command.find("pgrep -x Music").expect("a Music check");
        assert!(spotify < music);
        assert!(command.ends_with("else echo none; fi"));
        let scripts: Vec<&str> = command.split("osascript -e '").skip(1).collect();
        assert_eq!(scripts.len(), 2);
        for (script, app) in scripts.iter().zip(["Spotify", "Music"]) {
            let script = &script[..script.find('\'').expect("a closing quote")];
            assert!(script.starts_with(&format!("tell application \"{app}\"\n")));
            assert!(!script.contains("Spotify") || app == "Spotify");
            assert!(!script.contains("Music") || app == "Music");
        }
    }

    #[test]
    fn a_length_of_zero_is_no_limit() {
        assert_eq!(cut_chars(b"abc", 0, true), b"abc");
        assert_eq!(
            text(playerctl_text(&ok("a long title\n"), 0)),
            "a long title"
        );
        assert_eq!(
            text(spr_text(&ok("true\nArtist - Song\n"), 0, b"> ", b"|| ")),
            "> Artist - Song"
        );
        assert_eq!(
            text(mac_player_text(&ok("playing\tA\tB\n"), 0, b">", b"||")),
            "> A - B"
        );
    }

    #[test]
    fn pmset_batteries_parse() {
        let line = |state: &str| {
            format!(
                "Now drawing from 'Battery Power'\n -InternalBattery-0 (id=1)\t85%; {state}; 3:12 remaining present: true\n"
            )
        };
        let one = |state: &[u8]| vec![parse_battery(b"85", state).unwrap()];
        assert_eq!(
            pmset_batteries(line("discharging").as_bytes()),
            one(b"Discharging")
        );
        assert_eq!(
            pmset_batteries(line("charging").as_bytes()),
            one(b"Charging")
        );
        assert_eq!(pmset_batteries(line("charged").as_bytes()), one(b"Full"));
        assert_eq!(
            pmset_batteries(line("finishing charge").as_bytes()),
            one(b"Charging")
        );
        assert_eq!(
            pmset_batteries(line("AC attached").as_bytes()),
            one(b"Not charging")
        );
        // No battery line (a desktop Mac), or a line without a percent: no battery.
        assert_eq!(pmset_batteries(b"Now drawing from 'AC Power'\n"), vec![]);
        assert_eq!(
            pmset_batteries(b" -InternalBattery-0 (id=1)\tno data\n"),
            vec![]
        );
        assert_eq!(pmset_batteries(b""), vec![]);
        // Two batteries stay two.
        let two = b" -InternalBattery-0 (id=1)\t10%; charging; 1:00 remaining\n -InternalBattery-1 (id=2)\t90%; charged; 0:00 remaining\n";
        assert_eq!(
            pmset_batteries(two),
            vec![
                parse_battery(b"10", b"Charging").unwrap(),
                parse_battery(b"90", b"Full").unwrap()
            ]
        );
        assert_eq!(PMSET_COMMAND, b"pmset -g batt");
    }

    #[test]
    fn tailscale_texts() {
        const STATUS: &str = "100.64.0.1  node-a  alice@  linux  -\n100.64.0.2  exit-1  alice@  linux  active; exit node; direct\n";
        let t =
            |r: &ToolResult, label: Option<&[u8]>, verbose| text(tailscale_text(r, label, verbose));
        assert_eq!(t(&ok(STATUS), None, true), "\u{f0318} exit-1");
        assert_eq!(t(&ok(STATUS), None, false), "Tailscale");
        assert_eq!(t(&ok(STATUS), Some(b"VPN"), false), "VPN");
        assert_eq!(t(&ok(STATUS), Some(b"V "), true), "V exit-1");
        // No exit node (also "offers exit node"), a failed tool, or no output: nothing.
        let none = "100.64.0.1  node-a  alice@  linux  -\n100.64.0.3  n  alice@  linux  idle; offers exit node\n";
        assert_eq!(t(&ok(none), None, true), "");
        assert_eq!(t(&failed(127), None, true), "");
        assert_eq!(t(&failed(1), None, false), "");
        assert_eq!(t(&ok(""), None, false), "");
        assert_eq!(
            TAILSCALE_COMMAND,
            b"command -v tailscale >/dev/null || exit 127; tailscale status"
        );
    }
}
