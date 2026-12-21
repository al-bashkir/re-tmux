//! The saved state of sessions (no C file): what the server keeps in `state.json` so that it can
//! build the sessions, windows and panes again, and the pure rules around it. Every name, path and
//! text is bytes: nothing here turns them into `String`.

#![forbid(unsafe_code)]

use crate::bar_plugin::sh_quote;

/// The version of the file format that `encode` writes and `decode` reads.
pub const STATE_VERSION: i64 = 1;

/// The string options of a window that its name depends on: the format of its automatic name, and
/// the mark of the tmux-window-name plugin (0: the user named the window, so the plugin does not).
/// Other options stay out: they can hold IDs of panes, which are other panes after a restore.
pub const NAME_OPTIONS: [&str; 2] = ["automatic-rename-format", "@tmux_window_name_enabled"];

/// The whole saved state of a server.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct PersistState {
    /// Unix time of the save.
    pub saved: i64,
    /// The name of the session that the last client used.
    pub last_session: Vec<u8>,
    pub sessions: Vec<SavedSession>,
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct SavedSession {
    pub name: Vec<u8>,
    /// The index of the active window.
    pub active: u32,
    /// The index of the last window.
    pub last: Option<u32>,
    pub windows: Vec<SavedWindow>,
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct SavedWindow {
    pub index: u32,
    pub name: Vec<u8>,
    /// False when the user named the window: `automatic-rename` is off for it.
    pub auto_rename: bool,
    /// The options of `NAME_OPTIONS` that the window itself has: name and value.
    pub options: Vec<(Vec<u8>, Vec<u8>)>,
    /// A `layout_dump` string.
    pub layout: Vec<u8>,
    pub zoomed: bool,
    /// The index of the active pane.
    pub active_pane: u32,
    /// In layout order.
    pub panes: Vec<SavedPane>,
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct SavedPane {
    pub index: u32,
    /// The title; empty if it is the host name, which every new pane gets.
    pub title: Vec<u8>,
    pub cwd: Vec<u8>,
    /// The argv of the foreground program, when it is one that is started again.
    pub program: Option<Vec<Vec<u8>>>,
    pub agent: Option<SavedAgent>,
    /// The name of the file in `text/` that holds the screen text.
    pub text: Option<Vec<u8>>,
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct SavedAgent {
    pub name: Vec<u8>,
    pub id: Vec<u8>,
}

const HEX: &[u8; 16] = b"0123456789abcdef";

/// A JSON string. Every byte that is not printable ASCII, and `"` and `\`, is one `\u00XX`
/// escape, so bytes that are not UTF-8 survive and the file is plain ASCII.
fn put_str(out: &mut Vec<u8>, value: &[u8]) {
    out.push(b'"');
    for &b in value {
        if (0x20..0x7f).contains(&b) && b != b'"' && b != b'\\' {
            out.push(b);
        } else {
            out.extend_from_slice(b"\\u00");
            out.push(HEX[usize::from(b >> 4)]);
            out.push(HEX[usize::from(b & 15)]);
        }
    }
    out.push(b'"');
}

/// `"key":` after a comma, unless it is the first key of its object.
fn put_key(out: &mut Vec<u8>, key: &str) {
    if out.last() != Some(&b'{') {
        out.push(b',');
    }
    put_str(out, key.as_bytes());
    out.push(b':');
}

fn put_pane(out: &mut Vec<u8>, pane: &SavedPane) {
    out.push(b'{');
    put_key(out, "index");
    out.extend_from_slice(pane.index.to_string().as_bytes());
    if !pane.title.is_empty() {
        put_key(out, "title");
        put_str(out, &pane.title);
    }
    put_key(out, "cwd");
    put_str(out, &pane.cwd);
    if let Some(argv) = &pane.program {
        put_key(out, "program");
        out.push(b'[');
        for (i, word) in argv.iter().enumerate() {
            if i > 0 {
                out.push(b',');
            }
            put_str(out, word);
        }
        out.push(b']');
    }
    if let Some(agent) = &pane.agent {
        put_key(out, "agent");
        out.push(b'{');
        put_key(out, "name");
        put_str(out, &agent.name);
        put_key(out, "id");
        put_str(out, &agent.id);
        out.push(b'}');
    }
    if let Some(text) = &pane.text {
        put_key(out, "text");
        put_str(out, text);
    }
    out.push(b'}');
}

fn put_window(out: &mut Vec<u8>, window: &SavedWindow) {
    out.push(b'{');
    put_key(out, "index");
    out.extend_from_slice(window.index.to_string().as_bytes());
    put_key(out, "name");
    put_str(out, &window.name);
    put_key(out, "auto_rename");
    out.extend_from_slice(if window.auto_rename {
        b"true"
    } else {
        b"false"
    });
    if !window.options.is_empty() {
        put_key(out, "options");
        out.push(b'[');
        for (i, (name, value)) in window.options.iter().enumerate() {
            if i > 0 {
                out.push(b',');
            }
            out.push(b'{');
            put_key(out, "name");
            put_str(out, name);
            put_key(out, "value");
            put_str(out, value);
            out.push(b'}');
        }
        out.push(b']');
    }
    put_key(out, "layout");
    put_str(out, &window.layout);
    put_key(out, "zoomed");
    out.extend_from_slice(if window.zoomed { b"true" } else { b"false" });
    put_key(out, "active_pane");
    out.extend_from_slice(window.active_pane.to_string().as_bytes());
    put_key(out, "panes");
    out.push(b'[');
    for (i, pane) in window.panes.iter().enumerate() {
        if i > 0 {
            out.push(b',');
        }
        put_pane(out, pane);
    }
    out.extend_from_slice(b"]}");
}

fn put_session(out: &mut Vec<u8>, session: &SavedSession) {
    out.push(b'{');
    put_key(out, "name");
    put_str(out, &session.name);
    put_key(out, "active");
    out.extend_from_slice(session.active.to_string().as_bytes());
    put_key(out, "last");
    out.extend_from_slice(session.last.map_or(-1, i64::from).to_string().as_bytes());
    put_key(out, "windows");
    out.push(b'[');
    for (i, window) in session.windows.iter().enumerate() {
        if i > 0 {
            out.push(b',');
        }
        put_window(out, window);
    }
    out.extend_from_slice(b"]}");
}

/// The bytes of `state.json` (one line of ASCII).
pub fn encode(state: &PersistState) -> Vec<u8> {
    let mut out = vec![b'{'];
    put_key(&mut out, "version");
    out.extend_from_slice(STATE_VERSION.to_string().as_bytes());
    put_key(&mut out, "saved");
    out.extend_from_slice(state.saved.to_string().as_bytes());
    put_key(&mut out, "last_session");
    put_str(&mut out, &state.last_session);
    put_key(&mut out, "sessions");
    out.push(b'[');
    for (i, session) in state.sessions.iter().enumerate() {
        if i > 0 {
            out.push(b',');
        }
        put_session(&mut out, session);
    }
    out.extend_from_slice(b"]}\n");
    out
}

/// A parsed JSON value. This reads what `encode` writes, plus white space and the usual string
/// escapes; it is not a general JSON reader (`src/json.rs` is not used: it has no empty strings
/// and no escapes).
enum Json {
    Null,
    Bool(bool),
    Num(i64),
    Str(Vec<u8>),
    Arr(Vec<Json>),
    Obj(Vec<(Vec<u8>, Json)>),
}

/// The deepest nesting that `decode` accepts (the real file has 5 levels).
const DEPTH_MAX: usize = 16;

struct Parser<'a> {
    bytes: &'a [u8],
    at: usize,
}

impl Parser<'_> {
    fn skip_space(&mut self) {
        while self.bytes.get(self.at).is_some_and(u8::is_ascii_whitespace) {
            self.at += 1;
        }
    }

    fn eat(&mut self, want: u8) -> Result<(), String> {
        self.skip_space();
        if self.bytes.get(self.at) == Some(&want) {
            self.at += 1;
            Ok(())
        } else {
            Err(format!("expected '{}' at byte {}", want as char, self.at))
        }
    }

    fn word(&mut self, word: &[u8], value: Json) -> Result<Json, String> {
        if self.bytes[self.at..].starts_with(word) {
            self.at += word.len();
            Ok(value)
        } else {
            Err(format!("bad value at byte {}", self.at))
        }
    }

    fn value(&mut self, depth: usize) -> Result<Json, String> {
        self.skip_space();
        match self.bytes.get(self.at) {
            Some(b'{') if depth < DEPTH_MAX => {
                self.at += 1;
                let mut fields = Vec::new();
                self.skip_space();
                if self.bytes.get(self.at) == Some(&b'}') {
                    self.at += 1;
                    return Ok(Json::Obj(fields));
                }
                loop {
                    self.skip_space();
                    let key = self.string()?;
                    self.eat(b':')?;
                    fields.push((key, self.value(depth + 1)?));
                    self.skip_space();
                    match self.bytes.get(self.at) {
                        Some(b',') => self.at += 1,
                        Some(b'}') => {
                            self.at += 1;
                            return Ok(Json::Obj(fields));
                        }
                        _ => return Err(format!("expected ',' or '}}' at byte {}", self.at)),
                    }
                }
            }
            Some(b'[') if depth < DEPTH_MAX => {
                self.at += 1;
                let mut items = Vec::new();
                self.skip_space();
                if self.bytes.get(self.at) == Some(&b']') {
                    self.at += 1;
                    return Ok(Json::Arr(items));
                }
                loop {
                    items.push(self.value(depth + 1)?);
                    self.skip_space();
                    match self.bytes.get(self.at) {
                        Some(b',') => self.at += 1,
                        Some(b']') => {
                            self.at += 1;
                            return Ok(Json::Arr(items));
                        }
                        _ => return Err(format!("expected ',' or ']' at byte {}", self.at)),
                    }
                }
            }
            Some(b'"') => Ok(Json::Str(self.string()?)),
            Some(b't') => self.word(b"true", Json::Bool(true)),
            Some(b'f') => self.word(b"false", Json::Bool(false)),
            Some(b'n') => self.word(b"null", Json::Null),
            Some(b'-' | b'0'..=b'9') => {
                let start = self.at;
                self.at += 1;
                while self.bytes.get(self.at).is_some_and(u8::is_ascii_digit) {
                    self.at += 1;
                }
                std::str::from_utf8(&self.bytes[start..self.at])
                    .ok()
                    .and_then(|s| s.parse().ok())
                    .map(Json::Num)
                    .ok_or_else(|| format!("bad number at byte {start}"))
            }
            _ => Err(format!("bad value at byte {}", self.at)),
        }
    }

    fn string(&mut self) -> Result<Vec<u8>, String> {
        self.eat(b'"')?;
        let mut out = Vec::new();
        loop {
            let &b = self.bytes.get(self.at).ok_or("string not closed")?;
            self.at += 1;
            match b {
                b'"' => return Ok(out),
                b'\\' => {
                    let &e = self.bytes.get(self.at).ok_or("string not closed")?;
                    self.at += 1;
                    out.push(match e {
                        b'"' | b'\\' | b'/' => e,
                        b'n' => b'\n',
                        b'r' => b'\r',
                        b't' => b'\t',
                        b'b' => 0x08,
                        b'f' => 0x0c,
                        b'u' => {
                            let digits =
                                self.bytes.get(self.at..self.at + 4).ok_or("bad escape")?;
                            let code = std::str::from_utf8(digits)
                                .ok()
                                .filter(|s| s.bytes().all(|d| d.is_ascii_hexdigit()))
                                .and_then(|s| u16::from_str_radix(s, 16).ok())
                                .and_then(|n| u8::try_from(n).ok());
                            self.at += 4;
                            code.ok_or("escape above \\u00ff")?
                        }
                        _ => return Err(format!("bad escape at byte {}", self.at - 1)),
                    });
                }
                _ => out.push(b),
            }
        }
    }
}

fn field<'a>(obj: &'a Json, key: &str) -> Result<Option<&'a Json>, String> {
    let Json::Obj(fields) = obj else {
        return Err(format!("expected an object around \"{key}\""));
    };
    Ok(fields
        .iter()
        .find(|(k, _)| k == key.as_bytes())
        .map(|(_, v)| v)
        .filter(|v| !matches!(v, Json::Null)))
}

fn req<'a>(obj: &'a Json, key: &str) -> Result<&'a Json, String> {
    field(obj, key)?.ok_or_else(|| format!("missing \"{key}\""))
}

fn as_bytes(value: &Json, key: &str) -> Result<Vec<u8>, String> {
    match value {
        Json::Str(s) => Ok(s.clone()),
        _ => Err(format!("\"{key}\" is not a string")),
    }
}

fn as_num(value: &Json, key: &str) -> Result<i64, String> {
    match value {
        Json::Num(n) => Ok(*n),
        _ => Err(format!("\"{key}\" is not a number")),
    }
}

fn as_u32(value: &Json, key: &str) -> Result<u32, String> {
    u32::try_from(as_num(value, key)?).map_err(|_| format!("\"{key}\" is out of range"))
}

fn as_list<'a>(value: &'a Json, key: &str) -> Result<&'a [Json], String> {
    match value {
        Json::Arr(items) => Ok(items),
        _ => Err(format!("\"{key}\" is not a list")),
    }
}

fn str_or_empty(obj: &Json, key: &str) -> Result<Vec<u8>, String> {
    field(obj, key)?.map_or_else(|| Ok(Vec::new()), |v| as_bytes(v, key))
}

fn u32_or_zero(obj: &Json, key: &str) -> Result<u32, String> {
    field(obj, key)?.map_or(Ok(0), |v| as_u32(v, key))
}

fn flag_or(obj: &Json, key: &str, default: bool) -> Result<bool, String> {
    match field(obj, key)? {
        None => Ok(default),
        Some(Json::Bool(b)) => Ok(*b),
        Some(_) => Err(format!("\"{key}\" is not true or false")),
    }
}

fn read_pane(obj: &Json) -> Result<SavedPane, String> {
    let program = field(obj, "program")?
        .map(|v| {
            as_list(v, "program")?
                .iter()
                .map(|word| as_bytes(word, "program"))
                .collect::<Result<Vec<_>, _>>()
        })
        .transpose()?;
    let agent = field(obj, "agent")?
        .map(|a| {
            Ok::<_, String>(SavedAgent {
                name: as_bytes(req(a, "name")?, "name")?,
                id: as_bytes(req(a, "id")?, "id")?,
            })
        })
        .transpose()?;
    Ok(SavedPane {
        index: as_u32(req(obj, "index")?, "index")?,
        title: str_or_empty(obj, "title")?,
        cwd: str_or_empty(obj, "cwd")?,
        program,
        agent,
        text: field(obj, "text")?
            .map(|v| as_bytes(v, "text"))
            .transpose()?,
    })
}

fn read_window(obj: &Json) -> Result<SavedWindow, String> {
    Ok(SavedWindow {
        index: as_u32(req(obj, "index")?, "index")?,
        name: as_bytes(req(obj, "name")?, "name")?,
        auto_rename: flag_or(obj, "auto_rename", true)?,
        options: field(obj, "options")?
            .map_or(Ok(&[][..]), |v| as_list(v, "options"))?
            .iter()
            .map(|o| {
                Ok::<_, String>((
                    as_bytes(req(o, "name")?, "name")?,
                    as_bytes(req(o, "value")?, "value")?,
                ))
            })
            .collect::<Result<_, _>>()?,
        layout: str_or_empty(obj, "layout")?,
        zoomed: flag_or(obj, "zoomed", false)?,
        active_pane: u32_or_zero(obj, "active_pane")?,
        panes: as_list(req(obj, "panes")?, "panes")?
            .iter()
            .map(read_pane)
            .collect::<Result<_, _>>()?,
    })
}

fn read_session(obj: &Json) -> Result<SavedSession, String> {
    Ok(SavedSession {
        name: as_bytes(req(obj, "name")?, "name")?,
        active: u32_or_zero(obj, "active")?,
        last: field(obj, "last")?
            .map(|v| as_num(v, "last"))
            .transpose()?
            .and_then(|n| u32::try_from(n).ok()),
        windows: as_list(req(obj, "windows")?, "windows")?
            .iter()
            .map(read_window)
            .collect::<Result<_, _>>()?,
    })
}

/// The state in the bytes of a `state.json`. An error says what is wrong; the file is not
/// used then (the server moves it to `state.json.bad`).
pub fn decode(bytes: &[u8]) -> Result<PersistState, String> {
    let mut parser = Parser { bytes, at: 0 };
    let root = parser.value(0)?;
    parser.skip_space();
    if parser.at != bytes.len() {
        return Err(format!("data after the end at byte {}", parser.at));
    }
    let version = as_num(req(&root, "version")?, "version")?;
    if version != STATE_VERSION {
        return Err(format!("state version {version} is not {STATE_VERSION}"));
    }
    Ok(PersistState {
        saved: field(&root, "saved")?.map_or(Ok(0), |v| as_num(v, "saved"))?,
        last_session: str_or_empty(&root, "last_session")?,
        sessions: as_list(req(&root, "sessions")?, "sessions")?
            .iter()
            .map(read_session)
            .collect::<Result<_, _>>()?,
    })
}

/// The name of the directory for the state of the server on `socket_path`: the path without its
/// leading `/`, every byte outside `[A-Za-z0-9._-]` as `_`.
pub fn state_key(socket_path: &[u8]) -> Vec<u8> {
    let path = socket_path.strip_prefix(b"/").unwrap_or(socket_path);
    path.iter()
        .map(|&b| {
            if b.is_ascii_alphanumeric() || matches!(b, b'.' | b'_' | b'-') {
                b
            } else {
                b'_'
            }
        })
        .collect()
}

/// Is the program `name` in `list` (the words of `@persist-programs`, white space between)?
pub fn program_listed(list: &[u8], name: &[u8]) -> bool {
    !name.is_empty() && list.split(u8::is_ascii_whitespace).any(|word| word == name)
}

/// The line typed into the shell to start a program again: the saved `argv`, every word quoted.
/// vi, vim and nvim take `-S Session.vim` when the pane's directory has that file
/// (`has_session_vim`), and then no other word of the saved argv.
pub fn program_command(argv: &[Vec<u8>], has_session_vim: bool) -> Vec<u8> {
    let Some(first) = argv.first() else {
        return Vec::new();
    };
    let base = first.rsplit(|&b| b == b'/').next().unwrap_or_default();
    if has_session_vim && matches!(base, b"vi" | b"vim" | b"nvim") {
        let mut line = sh_quote(first);
        line.extend_from_slice(b" -S Session.vim");
        return line;
    }
    let mut line = Vec::new();
    for word in argv {
        if !line.is_empty() {
            line.push(b' ');
        }
        line.extend_from_slice(&sh_quote(word));
    }
    line
}

/// The agents that can be resumed: the names of one agent (the first is its main name, the
/// others are aliases in `KNOWN_NAMES`), and the command, `{id}` for the session ID.
pub(crate) const AGENT_COMMANDS: &[(&[&[u8]], &[u8])] = &[
    (&[b"claude", b"claude-code"], b"claude --resume {id}"),
    (&[b"codex"], b"codex resume {id}"),
    (&[b"gemini"], b"gemini --resume {id}"),
    (&[b"pi"], b"pi --session {id}"),
    (
        &[b"agy", b"antigravity", b"antigravity-cli"],
        b"agy --conversation {id}",
    ),
    (&[b"omp"], b"omp --resume={id}"),
    (&[b"cursor-agent", b"cursor"], b"cursor-agent --resume {id}"),
    (&[b"grok", b"grok-build"], b"grok --resume {id}"),
    (
        &[b"copilot", b"github-copilot", b"ghcs"],
        b"copilot --resume={id}",
    ),
    (&[b"devin", b"devin-cli"], b"devin --resume {id}"),
    (&[b"droid"], b"droid --resume {id}"),
    (&[b"kimi", b"kimi-code"], b"kimi --session {id}"),
    (
        &[b"qodercli", b"qoderclicn", b"qoder", b"qodercn"],
        b"qodercli --resume {id}",
    ),
    (&[b"qwen", b"qwen-code"], b"qwen --resume {id}"),
    (&[b"letta", b"letta-code"], b"letta --conversation {id}"),
    (
        &[b"opencode", b"opencode2", b"open-code"],
        b"opencode --session {id}",
    ),
    (&[b"kilo", b"kilo-code"], b"kilo --session {id}"),
    (&[b"hermes", b"hermes-agent"], b"hermes --resume {id}"),
    (
        &[b"mastracode", b"mastra-code"],
        b"mastracode --thread {id}",
    ),
];

/// The main name of the agent `name` (`claude` for `claude-code`); a name that is not in
/// `AGENT_COMMANDS` is its own main name.
pub(crate) fn main_agent_name(name: &[u8]) -> &[u8] {
    AGENT_COMMANDS
        .iter()
        .find(|(names, _)| names.contains(&name))
        .map_or(name, |(names, _)| names[0])
}

/// The line that resumes agent `name` in its session `id`; None for an agent that is not in the
/// table, and for an `id` that `valid_agent_id` refuses (the file can be edited by hand).
pub fn agent_command(name: &[u8], id: &[u8]) -> Option<Vec<u8>> {
    if !valid_agent_id(id) {
        return None;
    }
    let (_, template) = AGENT_COMMANDS
        .iter()
        .find(|(names, _)| names.contains(&name))?;
    Some(template_command(template, Some(id)))
}

/// An agent session ID, or a session file path: 1 to 256 bytes of `[A-Za-z0-9._:/=-]`.
pub fn valid_agent_id(id: &[u8]) -> bool {
    (1..=256).contains(&id.len())
        && id
            .iter()
            .all(|&b| b.is_ascii_alphanumeric() || b"._:/=-".contains(&b))
}

/// The command of `@persist-<name>-command`: each `{id}` in it becomes the quoted `id`. With
/// no `id`, the template is returned as it is.
pub fn template_command(template: &[u8], id: Option<&[u8]>) -> Vec<u8> {
    let Some(id) = id else {
        return template.to_vec();
    };
    let mut line = Vec::with_capacity(template.len());
    let mut rest = template;
    while let Some(at) = rest.windows(4).position(|w| w == b"{id}") {
        line.extend_from_slice(&rest[..at]);
        line.extend_from_slice(&sh_quote(id));
        rest = &rest[at + 4..];
    }
    line.extend_from_slice(rest);
    line
}

/// The end of the escape sequence that starts at `text[0]` (an ESC), and whether it is a
/// colour (SGR) sequence to keep.
fn escape_len(text: &[u8]) -> (usize, bool) {
    match text.get(1) {
        None => (1, false),
        Some(b'[') => {
            let params = text[2..]
                .iter()
                .take_while(|b| (0x20..=0x3f).contains(*b))
                .count();
            let end = 2 + params;
            match text.get(end) {
                Some(b'm') => (
                    end + 1,
                    text[2..end]
                        .iter()
                        .all(|b| b.is_ascii_digit() || *b == b';' || *b == b':'),
                ),
                Some(b'@'..=b'~') => (end + 1, false),
                // Not closed, or broken by a control: what was read is dropped.
                _ => (end, false),
            }
        }
        // A string up to BEL or ST. An ESC that is not ST starts a new sequence.
        Some(b']' | b'P' | b'X' | b'^' | b'_') => {
            let mut at = 2;
            while let Some(&b) = text.get(at) {
                match b {
                    0x07 => return (at + 1, false),
                    0x1b if text.get(at + 1) == Some(&b'\\') => return (at + 2, false),
                    0x1b => return (at, false),
                    _ => at += 1,
                }
            }
            (at, false)
        }
        // ESC, intermediates, a final byte.
        Some(_) => {
            let mut at = 1;
            while text.get(at).is_some_and(|b| (0x20..=0x2f).contains(b)) {
                at += 1;
            }
            (text.len().min(at + 1), false)
        }
    }
}

/// The text of a saved screen as it may be replayed into a pane: text and SGR colours stay, every
/// other escape sequence goes, and so does every control byte but `\n`, `\r` and `\t`. Bytes
/// that are not UTF-8 and C1 characters go too. The file can be edited by hand, and a replay must
/// not move the cursor, set a title or reach the clipboard.
pub fn replay_filter(text: &[u8]) -> Vec<u8> {
    let mut kept = Vec::with_capacity(text.len());
    let mut at = 0;
    while at < text.len() {
        match text[at] {
            0x1b => {
                let (len, sgr) = escape_len(&text[at..]);
                if sgr {
                    kept.extend_from_slice(&text[at..at + len]);
                }
                at += len;
            }
            b @ (b'\n' | b'\r' | b'\t') => {
                kept.push(b);
                at += 1;
            }
            0..=0x1f | 0x7f => at += 1,
            b => {
                kept.push(b);
                at += 1;
            }
        }
    }
    let mut out = Vec::with_capacity(kept.len());
    for chunk in kept.utf8_chunks() {
        for c in chunk.valid().chars() {
            if !('\u{80}'..='\u{9f}').contains(&c) {
                out.extend_from_slice(c.encode_utf8(&mut [0; 4]).as_bytes());
            }
        }
    }
    out
}

/// Milliseconds that a structural change must be old before it is written.
pub const SETTLE_MS: u64 = 5000;
/// Milliseconds between two saves that are only for changed screen text.
pub const TEXT_MS: u64 = 60000;

/// Is a save due at `now` (milliseconds)? `last_change` is the time of the newest change that
/// the file does not have yet: it is written when it is `settle` old and no newer change came.
/// With no such change, changed text (`text_dirty`) is written when `text_every` has passed since
/// the last save.
pub fn save_due(
    now: u64,
    last_change: Option<u64>,
    last_save: u64,
    text_dirty: bool,
    settle: u64,
    text_every: u64,
) -> bool {
    match last_change {
        Some(at) => now.saturating_sub(at) >= settle,
        None => text_dirty && now.saturating_sub(last_save) >= text_every,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample() -> PersistState {
        PersistState {
            saved: 1_700_000_000,
            last_session: b"notes".to_vec(),
            sessions: vec![
                SavedSession {
                    name: b"work".to_vec(),
                    active: 1,
                    last: Some(0),
                    windows: vec![
                        SavedWindow {
                            index: 0,
                            name: b"edit".to_vec(),
                            auto_rename: false,
                            options: vec![
                                (b"automatic-rename-format".to_vec(), b"edit".to_vec()),
                                (b"@tmux_window_name_enabled".to_vec(), b"0".to_vec()),
                            ],
                            layout: b"abcd,80x24,0,0,1".to_vec(),
                            zoomed: true,
                            active_pane: 2,
                            panes: vec![
                                SavedPane {
                                    index: 0,
                                    title: b"build".to_vec(),
                                    cwd: b"/home/u".to_vec(),
                                    program: Some(vec![b"nvim".to_vec(), b"a b.txt".to_vec()]),
                                    agent: None,
                                    text: None,
                                },
                                SavedPane {
                                    index: 1,
                                    title: Vec::new(),
                                    cwd: b"/tmp".to_vec(),
                                    program: None,
                                    agent: Some(SavedAgent {
                                        name: b"claude".to_vec(),
                                        id: b"0b1c-2d".to_vec(),
                                    }),
                                    text: None,
                                },
                                SavedPane {
                                    index: 2,
                                    title: Vec::new(),
                                    cwd: b"/".to_vec(),
                                    program: None,
                                    agent: None,
                                    text: Some(b"3.txt".to_vec()),
                                },
                            ],
                        },
                        SavedWindow {
                            index: 1,
                            auto_rename: true,
                            ..SavedWindow::default()
                        },
                    ],
                },
                SavedSession {
                    name: b"notes".to_vec(),
                    active: 0,
                    last: None,
                    windows: Vec::new(),
                },
            ],
        }
    }

    #[test]
    fn state_round_trips() {
        let s = sample();
        assert_eq!(decode(&encode(&s)), Ok(s));
    }

    #[test]
    fn bytes_round_trip() {
        let odd: &[&[u8]] = &[
            b"it's a #work",
            b"dir $x",
            b"\"quoted\"",
            b"back\\slash",
            b"line\nbreak",
            b"tab\there",
            b"\x1b[0m",
            b"\xff\xfe",
            b"",
        ];
        for word in odd {
            let mut s = sample();
            s.last_session = word.to_vec();
            s.sessions[0].name = word.to_vec();
            s.sessions[0].windows[0].name = word.to_vec();
            s.sessions[0].windows[0].options[0].1 = word.to_vec();
            s.sessions[0].windows[0].panes[0].title = word.to_vec();
            s.sessions[0].windows[0].panes[0].cwd = word.to_vec();
            s.sessions[0].windows[0].panes[0].program = Some(vec![word.to_vec(), Vec::new()]);
            s.sessions[0].windows[0].panes[1].agent = Some(SavedAgent {
                name: word.to_vec(),
                id: word.to_vec(),
            });
            let bytes = encode(&s);
            assert!(
                bytes
                    .iter()
                    .all(|b| (0x20..0x7f).contains(b) || *b == b'\n'),
                "the file is printable ASCII for {word:?}"
            );
            assert_eq!(decode(&bytes), Ok(s), "round trip of {word:?}");
        }
    }

    #[test]
    fn decode_rejects() {
        assert!(decode(b"").is_err());
        assert!(decode(b"{").is_err());
        let ok = encode(&sample());
        assert!(decode(&ok).is_ok());
        let v2 = String::from_utf8(ok)
            .unwrap()
            .replace("\"version\":1", "\"version\":2");
        assert!(v2.contains("\"version\":2"));
        assert!(decode(v2.as_bytes()).is_err());
        assert!(decode(br#"{"version":1,"saved":0,"sessions":[{"windows":[]}]}"#).is_err());
        assert!(decode(br#"{"version":1,"saved":0,"sessions":[]} x"#).is_err());
    }

    #[test]
    fn state_key_rule() {
        assert_eq!(
            state_key(b"/tmp/retmux-1000/default"),
            b"tmp_retmux-1000_default"
        );
        assert_eq!(state_key(b"/a/b c/test"), b"a_b_c_test");
        assert_ne!(state_key(b"/tmp/x/test"), state_key(b"/tmp/y/test"));
    }

    fn argv(words: &[&[u8]]) -> Vec<Vec<u8>> {
        words.iter().map(|w| w.to_vec()).collect()
    }

    #[test]
    fn programs_list() {
        assert!(program_listed(b"vi vim nvim", b"nvim"));
        assert!(program_listed(b"vi\tvim\n nvim ", b"vim"));
        assert!(!program_listed(b"vi vim nvim", b"nvi"));
        assert!(!program_listed(b"", b"nvim"));
        assert!(!program_listed(b"vi", b""));
    }

    #[test]
    fn vim_rules() {
        assert_eq!(
            program_command(&argv(&[b"nvim"]), true),
            b"'nvim' -S Session.vim"
        );
        assert_eq!(
            program_command(&argv(&[b"/usr/bin/vim", b"a.txt"]), true),
            b"'/usr/bin/vim' -S Session.vim"
        );
        assert_eq!(
            program_command(&argv(&[b"vi"]), true),
            b"'vi' -S Session.vim"
        );
        assert_eq!(
            program_command(&argv(&[b"nvim", b"a b.txt"]), false),
            b"'nvim' 'a b.txt'"
        );
        assert_eq!(
            program_command(&argv(&[b"less", b"it's"]), true),
            b"'less' 'it'\\''s'"
        );
        assert_eq!(program_command(&[], true), b"");
    }

    #[test]
    fn agent_table() {
        assert_eq!(
            agent_command(b"claude", b"abc"),
            Some(b"claude --resume 'abc'".to_vec())
        );
        assert_eq!(
            agent_command(b"claude-code", b"abc"),
            agent_command(b"claude", b"abc")
        );
        assert_eq!(
            agent_command(b"codex", b"abc"),
            Some(b"codex resume 'abc'".to_vec())
        );
        assert_eq!(
            agent_command(b"pi", b"/h/x.jsonl"),
            Some(b"pi --session '/h/x.jsonl'".to_vec())
        );
        assert_eq!(
            agent_command(b"omp", b"abc"),
            Some(b"omp --resume='abc'".to_vec())
        );
        assert_eq!(
            agent_command(b"opencode", b"abc"),
            Some(b"opencode --session 'abc'".to_vec())
        );
        assert_eq!(
            agent_command(b"ghcs", b"abc"),
            Some(b"copilot --resume='abc'".to_vec())
        );
        assert_eq!(agent_command(b"aider", b"x"), None);
        assert_eq!(agent_command(b"claude", b"a b"), None);
    }

    #[test]
    fn gemini_resumes_by_id() {
        assert_eq!(
            agent_command(b"gemini", b"abc"),
            Some(b"gemini --resume 'abc'".to_vec())
        );
    }

    #[test]
    fn agent_names_are_known() {
        for (names, _) in AGENT_COMMANDS {
            for name in *names {
                assert!(
                    crate::agent_detect::KNOWN_NAMES.contains(name),
                    "{}",
                    String::from_utf8_lossy(name)
                );
            }
        }
    }

    #[test]
    fn agent_ids() {
        for ok in [
            &b"0b1c-2d"[..],
            b"/home/u/.pi/agent/sessions/x.jsonl",
            b"a:b=c.d_e",
        ] {
            assert!(valid_agent_id(ok), "{ok:?}");
        }
        let long = vec![b'a'; 257];
        for bad in [
            &b""[..],
            &long,
            b"a b",
            b"a;b",
            b"$(x)",
            b"`x`",
            b"a'b",
            b"a\nb",
        ] {
            assert!(!valid_agent_id(bad), "{bad:?}");
        }
        assert!(valid_agent_id(&long[..256]));
    }

    #[test]
    fn templates() {
        assert_eq!(
            template_command(b"claude -r {id}", Some(b"x y")),
            b"claude -r 'x y'"
        );
        assert_eq!(
            template_command(b"a {id} b {id}", Some(b"it's")),
            b"a 'it'\\''s' b 'it'\\''s'"
        );
        assert_eq!(template_command(b"nvim -S", None), b"nvim -S");
        assert_eq!(template_command(b"nvim -S", Some(b"x")), b"nvim -S");
        assert_eq!(template_command(b"run {id}", None), b"run {id}");
    }

    #[test]
    fn replay() {
        assert_eq!(
            replay_filter(b"\x1b[1;31mred\x1b[0m\n"),
            b"\x1b[1;31mred\x1b[0m\n"
        );
        assert_eq!(replay_filter(b"a\tb\r\nc"), b"a\tb\r\nc");
        assert_eq!(replay_filter(b"a\x1b]52;c;ZXZpbA==\x07b"), b"ab");
        assert_eq!(replay_filter(b"a\x1b]0;title\x1b\\b"), b"ab");
        assert_eq!(replay_filter(b"a\x1b[2Jb\x1b[3;4Hc\x1b[?1049hd"), b"abcd");
        assert_eq!(replay_filter(b"a\x1bPq#0;2;0;0;0\x1b\\b"), b"ab");
        assert_eq!(replay_filter(b"a\x1b_x\x07b\x1b^y\x1b\\c"), b"abc");
        assert_eq!(replay_filter(b"a\x1b7b\x1b(0c\x1bcd"), b"abcd");
        assert_eq!(replay_filter(b"a\x07\x08\x00\x0b\x7fb"), b"ab");
        // An escape that ends the text, and one that is not closed, leave nothing behind.
        assert_eq!(replay_filter(b"a\x1b"), b"a");
        assert_eq!(replay_filter(b"a\x1b]0;never ends"), b"a");
        assert_eq!(replay_filter(b"a\x1b[1;3"), b"a");
        // An SGR with a bad parameter byte, an escape inside an escape.
        assert_eq!(replay_filter(b"a\x1b[1?mb"), b"ab");
        assert_eq!(replay_filter(b"a\x1b[1\x1b[0mb"), b"a\x1b[0mb");
        // UTF-8 stays; bytes that are not UTF-8 and C1 characters go.
        assert_eq!(
            replay_filter("a\u{e9}\u{4e2d}b".as_bytes()),
            "a\u{e9}\u{4e2d}b".as_bytes()
        );
        assert_eq!(replay_filter(b"a\xffb\xc2\x9bc"), b"abc");
    }

    #[test]
    fn save_rule() {
        let (s, t) = (SETTLE_MS, TEXT_MS);
        assert!(!save_due(4999, Some(0), 0, false, s, t));
        assert!(save_due(5000, Some(0), 0, false, s, t));
        // A newer change moves the time.
        assert!(!save_due(5000, Some(1), 0, false, s, t));
        // A pending change waits for its settle time, also when text is due.
        assert!(!save_due(70_000, Some(69_999), 0, true, s, t));
        assert!(!save_due(59_999, None, 0, true, s, t));
        assert!(save_due(60_000, None, 0, true, s, t));
        assert!(!save_due(999_999, None, 0, false, s, t));
        // A clock that went back does not save.
        assert!(!save_due(10, Some(20), 0, false, s, t));
    }
}
