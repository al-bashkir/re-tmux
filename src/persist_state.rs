//! The saved state of sessions (no C file): what the server keeps in `state.json` so that it can
//! build the sessions, windows and panes again, and the pure rules around it. Every name, path and
//! text is bytes: nothing here turns them into `String`.
#![cfg_attr(
    not(test),
    expect(dead_code, reason = "the server code that uses this comes later")
)]

/// The version of the file format that `encode` writes and `decode` reads.
pub const STATE_VERSION: i64 = 1;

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
                            layout: b"abcd,80x24,0,0,1".to_vec(),
                            zoomed: true,
                            active_pane: 2,
                            panes: vec![
                                SavedPane {
                                    index: 0,
                                    cwd: b"/home/u".to_vec(),
                                    program: Some(vec![b"nvim".to_vec(), b"a b.txt".to_vec()]),
                                    agent: None,
                                    text: None,
                                },
                                SavedPane {
                                    index: 1,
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
}
