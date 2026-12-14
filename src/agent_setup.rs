//! `retmux setup-agents` (no C file): find the coding agents on this machine and install the
//! retmux hook that reports their session ID to their pane (docs/persist.md), so `@persist` can
//! bring them back in their conversation. It runs in the client and needs no server. The hook
//! files are the ones of `contrib/agents/`, built in. A JSON config is merged with `jq` (the hooks
//! need `jq` anyway); a changed file keeps its old content in `FILE.retmux-backup` and is written
//! in place, so a symlink or a hard link stays one.

#![forbid(unsafe_code)]

use std::ffi::{CStr, OsStr, OsString};
use std::io::Write as _;
use std::os::unix::ffi::OsStrExt;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use crate::persist_saves::tilde;
use crate::{c_eprintln, c_println, find_home};

const CLAUDE: &str = include_str!("../contrib/agents/claude-code-settings.json");
const CODEX: &str = include_str!("../contrib/agents/codex-hooks.json");
const GEMINI: &str = include_str!("../contrib/agents/gemini-settings.json");
const AGY: &str = include_str!("../contrib/agents/antigravity-hooks.json");
const PI_EXTENSION: &str = include_str!("../contrib/agents/retmux-agent-state.ts");
const OPENCODE_PLUGIN: &str = include_str!("../contrib/agents/retmux-tui-session.js");
/// The entry of the opencode plugin in the `plugin` list of `tui.jsonc`, as JSON.
const OPENCODE_ENTRY: &str = "\"./retmux-tui-session.js\"";

/// Merge the events of `$add.hooks` into `.hooks` (Claude Code, Codex, gemini): every hook entry
/// that runs `retmux set-agent-state` goes first (an older retmux line), a group left with no
/// hooks goes, then the groups of `$add` are added. Other keys, events and hooks stay.
const EVENT_FILTER: &str = r#"def ours: type == "object" and ((.command // "") | type == "string" and contains("retmux set-agent-state"));
def clean: if (.hooks | type) == "array" and any(.hooks[]; ours)
  then .hooks |= map(select(ours | not)) | select(.hooks | length > 0) else . end;
reduce ($add.hooks | to_entries[]) as $e (.; .hooks[$e.key] = ([(.hooks[$e.key] // [])[] | clean] + $e.value))"#;
/// agy: the named hook `retmux`.
const AGY_FILTER: &str = ".retmux = $add.retmux";
/// opencode: the plugin entry, once.
const TUI_FILTER: &str =
    r#"if any((.plugin // [])[]; . == $add) then . else .plugin = ((.plugin // []) + [$add]) end"#;

/// A file that an agent's setup writes.
enum Target {
    /// A JSON file: `filter` of `jq`, with `$add` = `snippet`. A missing file is `{}`.
    Merge {
        path: PathBuf,
        snippet: &'static str,
        filter: &'static str,
    },
    /// A file with this content.
    File {
        path: PathBuf,
        content: &'static str,
    },
}

impl Target {
    fn path(&self) -> &Path {
        match self {
            Target::Merge { path, .. } | Target::File { path, .. } => path,
        }
    }
}

pub(crate) struct Agent {
    /// Its name, which is also its command.
    pub name: &'static str,
    /// A directory or file whose presence means the agent is here.
    mark: PathBuf,
    targets: Vec<Target>,
}

/// Why the content of a target could not be made.
enum Fail {
    /// The agent needs `jq`, and there is none.
    NoJq,
    Msg(String),
}

/// A target whose content changes.
struct Change {
    path: PathBuf,
    old: Option<Vec<u8>>,
    new: Vec<u8>,
}

/// The 7 agents, with the places of `$HOME`, `$CLAUDE_CONFIG_DIR`, `$CODEX_HOME` and
/// `$XDG_CONFIG_HOME`.
pub(crate) fn agents() -> Result<Vec<Agent>, String> {
    let home = find_home()
        .map(|h| PathBuf::from(OsStr::from_bytes(CStr::to_bytes(h))))
        .ok_or("no home directory")?;
    let var = |name: &str| {
        std::env::var_os(name)
            .filter(|v| !v.is_empty())
            .map(PathBuf::from)
    };
    let claude = var("CLAUDE_CONFIG_DIR").unwrap_or_else(|| home.join(".claude"));
    let codex = var("CODEX_HOME").unwrap_or_else(|| home.join(".codex"));
    let opencode = var("XDG_CONFIG_HOME")
        .filter(|p| p.is_absolute())
        .unwrap_or_else(|| home.join(".config"))
        .join("opencode");
    let tui = if opencode.join("tui.jsonc").exists() {
        "tui.jsonc"
    } else {
        "tui.json"
    };
    let gemini = home.join(".gemini");
    let merge = |path: PathBuf, snippet, filter| Target::Merge {
        path,
        snippet,
        filter,
    };
    let file = |path: PathBuf, content| Target::File { path, content };
    let pi_like = |name: &'static str, dir: PathBuf| Agent {
        name,
        targets: vec![file(
            dir.join("extensions/retmux-agent-state.ts"),
            PI_EXTENSION,
        )],
        mark: dir,
    };
    Ok(vec![
        Agent {
            name: "claude",
            targets: vec![merge(claude.join("settings.json"), CLAUDE, EVENT_FILTER)],
            mark: claude,
        },
        Agent {
            name: "codex",
            targets: vec![merge(codex.join("hooks.json"), CODEX, EVENT_FILTER)],
            mark: codex,
        },
        pi_like("pi", home.join(".pi/agent")),
        pi_like("omp", home.join(".omp/agent")),
        Agent {
            name: "gemini",
            targets: vec![merge(gemini.join("settings.json"), GEMINI, EVENT_FILTER)],
            mark: gemini.join("settings.json"),
        },
        Agent {
            name: "agy",
            targets: vec![merge(gemini.join("config/hooks.json"), AGY, AGY_FILTER)],
            mark: gemini.join("antigravity-cli"),
        },
        Agent {
            name: "opencode",
            targets: vec![
                merge(opencode.join(tui), OPENCODE_ENTRY, TUI_FILTER),
                file(opencode.join("retmux-tui-session.js"), OPENCODE_PLUGIN),
            ],
            mark: opencode,
        },
    ])
}

/// Is `command` an executable file in a directory of `$PATH`?
fn on_path(command: &str) -> bool {
    std::env::var_os("PATH").is_some_and(|path| {
        std::env::split_paths(&path).any(|dir| {
            std::fs::metadata(dir.join(command))
                .is_ok_and(|m| m.is_file() && m.permissions().mode() & 0o111 != 0)
        })
    })
}

/// Where `agent` was found (its directory, its command on `$PATH`); None when it is not here.
pub(crate) fn found(agent: &Agent) -> Option<String> {
    let mut places = Vec::new();
    if agent.mark.exists() {
        places.push(tilde(&agent.mark));
    }
    if on_path(agent.name) {
        places.push(format!("{} on PATH", agent.name));
    }
    (!places.is_empty()).then(|| places.join(", "))
}

/// Run `jq --indent 2 --argjson add ADD FILTER` with `input` on stdin; no shell.
fn jq(input: &[u8], add: &str, filter: &str) -> Result<Vec<u8>, Fail> {
    let mut child = Command::new("jq")
        .args(["--indent", "2", "--argjson", "add", add, filter])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|e| match e.kind() {
            std::io::ErrorKind::NotFound => Fail::NoJq,
            _ => Fail::Msg(format!("jq: {e}")),
        })?;
    let mut stdin = child
        .stdin
        .take()
        .ok_or_else(|| Fail::Msg("jq: no stdin".into()))?;
    let data = input.to_vec();
    // A thread writes, so a large file cannot block on a full pipe while jq writes.
    let writer = crate::sys::spawn_thread(None, move || stdin.write_all(&data))
        .expect("failed to spawn thread");
    let out = child
        .wait_with_output()
        .map_err(|e| Fail::Msg(format!("jq: {e}")))?;
    let _ = writer.join();
    if !out.status.success() {
        let err = String::from_utf8_lossy(&out.stderr);
        return Err(Fail::Msg(
            err.lines().next().unwrap_or("jq failed").to_string(),
        ));
    }
    Ok(out.stdout)
}

/// The content of `path`; None when there is no such file.
fn read_old(path: &Path) -> Result<Option<Vec<u8>>, Fail> {
    match std::fs::read(path) {
        Ok(bytes) => Ok(Some(bytes)),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(Fail::Msg(e.to_string())),
    }
}

/// The change of `target`, or None when it has its retmux content already. A merge is unchanged
/// when the JSON is the same after the filter, whatever the layout of the file.
fn change(target: &Target) -> Result<Option<Change>, Fail> {
    let path = target.path().to_path_buf();
    let old = read_old(&path)?;
    let new = match target {
        Target::File { content, .. } => {
            if old.as_deref() == Some(content.as_bytes()) {
                return Ok(None);
            }
            content.as_bytes().to_vec()
        }
        Target::Merge {
            snippet, filter, ..
        } => {
            // jq prints nothing for an empty file, so an empty file is the empty object.
            let input = match old.as_deref() {
                Some(o) if !o.iter().all(u8::is_ascii_whitespace) => o,
                _ => b"{}",
            };
            if old.is_some() && jq(input, snippet, &format!("({filter}) == ."))? == b"true\n" {
                return Ok(None);
            }
            jq(input, snippet, filter)?
        }
    };
    Ok(Some(Change { path, old, new }))
}

/// The changes of all targets of `agent`, or the first failure (with its path).
fn changes(agent: &Agent) -> Result<Vec<Change>, (Fail, PathBuf)> {
    agent
        .targets
        .iter()
        .filter_map(|t| {
            change(t)
                .map_err(|f| (f, t.path().to_path_buf()))
                .transpose()
        })
        .collect()
}

/// `path` with `.retmux-backup` added.
fn backup_path(path: &Path) -> PathBuf {
    let mut name = OsString::from(path.as_os_str());
    name.push(".retmux-backup");
    PathBuf::from(name)
}

/// Write one change: the old content to the backup file, then the new content in place.
fn write(change: &Change) -> std::io::Result<String> {
    let shown = tilde(&change.path);
    if change.old.is_some() {
        let backup = backup_path(&change.path);
        // copy gives the backup the mode of the file before it writes the content: a settings
        // file of mode 600 can hold tokens.
        std::fs::copy(&change.path, &backup)?;
        std::fs::write(&change.path, &change.new)?;
        return Ok(format!("changed {shown} (old file: {})", tilde(&backup)));
    }
    if let Some(dir) = change.path.parent() {
        std::fs::create_dir_all(dir)?;
    }
    std::fs::write(&change.path, &change.new)?;
    Ok(format!("wrote {shown}"))
}

/// Install the hook of `agent`: the lines to print, each with the name first. All targets are
/// made before any is written, so a target that fails leaves the agent's files as they were.
pub(crate) fn install(agent: &Agent) -> Result<Vec<String>, String> {
    let name = agent.name;
    let list = changes(agent).map_err(|(fail, path)| match fail {
        Fail::NoJq => format!("{name}: failed: needs jq"),
        Fail::Msg(msg) => format!("{name}: failed: {}: {msg}", tilde(&path)),
    })?;
    if list.is_empty() {
        return Ok(vec![format!("{name}: already installed")]);
    }
    list.iter()
        .map(|c| {
            write(c)
                .map(|done| format!("{name}: {done}"))
                .map_err(|e| format!("{name}: failed: {}: {e}", tilde(&c.path)))
        })
        .collect()
}

/// The state of the retmux hook of `agent` for the table.
fn status_word(agent: &Agent) -> &'static str {
    match changes(agent) {
        Ok(list) if list.is_empty() => "installed",
        // An old file that names retmux is an older retmux hook.
        Ok(list)
            if list.iter().any(|c| {
                c.old
                    .as_ref()
                    .is_some_and(|o| o.windows(6).any(|w| w == b"retmux"))
            }) =>
        {
            "update"
        }
        Ok(_) => "not installed",
        Err((Fail::NoJq, _)) => "needs jq",
        Err((Fail::Msg(_), _)) => "cannot read",
    }
}

/// The indexes into `found` of an answer: numbers from 1 or names, split by white space or
/// commas, or `all`; each once, in the order given. An empty answer picks none.
fn parse_answer(answer: &str, found: &[&str]) -> Result<Vec<usize>, String> {
    let mut picked = Vec::new();
    for word in answer
        .split(|c: char| c.is_whitespace() || c == ',')
        .filter(|w| !w.is_empty())
    {
        let indexes: Vec<usize> = if word == "all" {
            (0..found.len()).collect()
        } else if let Ok(n) = word.parse::<usize>() {
            if n == 0 || n > found.len() {
                return Err(format!("{word}: no agent has this number"));
            }
            vec![n - 1]
        } else {
            vec![
                found
                    .iter()
                    .position(|name| *name == word)
                    .ok_or_else(|| format!("{word}: not one of the agents found"))?,
            ]
        };
        for i in indexes {
            if !picked.contains(&i) {
                picked.push(i);
            }
        }
    }
    Ok(picked)
}

/// With no name: print the table of the agents in `here`, the names of the others in `all`, ask
/// which to set up, read the answer from stdin, and set them up.
fn ask(all: &[Agent], here: &[&Agent]) -> i32 {
    if here.is_empty() {
        c_println!("No known agent found.");
        return 0;
    }
    let rows: Vec<(String, &str)> = here
        .iter()
        .map(|a| (found(a).unwrap_or_default(), status_word(a)))
        .collect();
    let width = rows
        .iter()
        .map(|(f, _)| f.len() + 2)
        .max()
        .unwrap_or(0)
        .max(30);
    c_println!(
        "{:<2}{:<10}{:<width$}{}",
        "",
        "Agent",
        "Found",
        "retmux hook"
    );
    for (n, (agent, (place, word))) in here.iter().zip(&rows).enumerate() {
        c_println!("{:<2}{:<10}{:<width$}{}", n + 1, agent.name, place, word);
    }
    let missing: Vec<&str> = all
        .iter()
        .filter(|a| !here.iter().any(|h| h.name == a.name))
        .map(|a| a.name)
        .collect();
    if !missing.is_empty() {
        c_println!("Not found: {}", missing.join(", "));
    }
    let mut out = std::io::stdout();
    let _ = out.write_all(b"Set up which agents? Numbers or names, \"all\", Enter for none: ");
    let _ = out.flush();
    let mut answer = String::new();
    // An error or the end of the input is an empty answer.
    let _ = std::io::stdin().read_line(&mut answer);
    let names: Vec<&str> = here.iter().map(|a| a.name).collect();
    match parse_answer(&answer, &names) {
        Ok(picked) => run(&picked.iter().map(|&i| here[i]).collect::<Vec<_>>()),
        Err(e) => {
            c_eprintln!("setup-agents: {e}");
            1
        }
    }
}

/// True when `config.toml` of Codex turns hooks on (a line `hooks = true`).
fn codex_hooks_on(config: &Path) -> bool {
    std::fs::read_to_string(config).is_ok_and(|text| {
        text.lines()
            .any(|line| line.split_whitespace().collect::<String>() == "hooks=true")
    })
}

/// `retmux setup-agents [NAME...]`.
pub fn setup_agents(args: &[Vec<u8>]) -> i32 {
    let all = match agents() {
        Ok(all) => all,
        Err(e) => {
            c_eprintln!("setup-agents: {e}");
            return 1;
        }
    };
    let here: Vec<&Agent> = all.iter().filter(|a| found(a).is_some()).collect();
    if args.is_empty() {
        return ask(&all, &here);
    }
    let mut picked: Vec<&Agent> = Vec::new();
    for arg in args {
        let arg = String::from_utf8_lossy(arg);
        if arg == "all" {
            picked.extend(here.iter().copied());
            continue;
        }
        match all.iter().find(|a| a.name == arg) {
            None => {
                c_eprintln!("setup-agents: {arg}: unknown agent");
                return 1;
            }
            Some(a) if found(a).is_none() => {
                c_eprintln!("setup-agents: {arg}: not found");
                return 1;
            }
            Some(a) => picked.push(a),
        }
    }
    let mut seen = Vec::new();
    picked.retain(|a| {
        let new = !seen.contains(&a.name);
        seen.push(a.name);
        new
    });
    run(&picked)
}

/// Install the hooks of `picked`, print what happened and the notes; the exit status.
fn run(picked: &[&Agent]) -> i32 {
    let mut status = 0;
    let mut wrote = false;
    for agent in picked {
        match install(agent) {
            Ok(lines) => {
                let changed = !lines.iter().all(|l| l.ends_with(": already installed"));
                wrote |= changed;
                for line in lines {
                    c_println!("{line}");
                }
                if changed && agent.name == "codex" {
                    c_println!("Codex asks you to trust the changed hooks at its next start.");
                    let config = agent.mark.join("config.toml");
                    if !codex_hooks_on(&config) {
                        c_println!(
                            "Codex hooks are off: add \"hooks = true\" under [features] in {}.",
                            tilde(&config)
                        );
                    }
                }
            }
            Err(line) => {
                c_println!("{line}");
                status = 1;
            }
        }
    }
    if wrote {
        c_println!("Start these agents again: an agent reads its hooks when it starts.");
    }
    status
}

#[cfg(test)]
mod tests {
    use super::*;

    const FOUND: [&str; 3] = ["claude", "codex", "gemini"];

    #[test]
    fn parse_answer_takes_numbers_and_names() {
        assert_eq!(parse_answer("", &FOUND), Ok(vec![]));
        assert_eq!(parse_answer("  \n", &FOUND), Ok(vec![]));
        assert_eq!(parse_answer("1 3", &FOUND), Ok(vec![0, 2]));
        assert_eq!(parse_answer("1,3", &FOUND), Ok(vec![0, 2]));
        assert_eq!(parse_answer("claude gemini\n", &FOUND), Ok(vec![0, 2]));
        assert_eq!(parse_answer("all", &FOUND), Ok(vec![0, 1, 2]));
        assert_eq!(parse_answer("3 3", &FOUND), Ok(vec![2]));
    }

    #[test]
    fn parse_answer_refuses_what_is_not_in_the_list() {
        assert!(parse_answer("4", &FOUND).is_err());
        assert!(parse_answer("0", &FOUND).is_err());
        assert!(parse_answer("nosuch", &FOUND).is_err());
        assert!(parse_answer("1 x", &FOUND).is_err());
    }
}
