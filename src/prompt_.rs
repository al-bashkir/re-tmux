// Copyright (c) 2026 Nicholas Marriott <nicholas.marriott@gmail.com>
//
// Permission to use, copy, modify, and distribute this software for any
// purpose with or without fee is hereby granted, provided that the above
// copyright notice and this permission notice appear in all copies.
//
// THE SOFTWARE IS PROVIDED "AS IS" AND THE AUTHOR DISCLAIMS ALL WARRANTIES
// WITH REGARD TO THIS SOFTWARE INCLUDING ALL IMPLIED WARRANTIES OF
// MERCHANTABILITY AND FITNESS. IN NO EVENT SHALL THE AUTHOR BE LIABLE FOR
// ANY SPECIAL, DIRECT, INDIRECT, OR CONSEQUENTIAL DAMAGES OR ANY DAMAGES
// WHATSOEVER RESULTING FROM LOSS OF MIND, USE, DATA OR PROFITS, WHETHER
// IN AN ACTION OF CONTRACT, NEGLIGENCE OR OTHER TORTIOUS ACTION, ARISING
// OUT OF OR IN CONNECTION WITH THE USE OR PERFORMANCE OF THIS SOFTWARE.
//! The mechanics of a prompt (editing, history, completion, drawing). A prompt does not depend on
//! a client: the host (the status line of a client, a pane, a mode) owns it, passes the keys and
//! draws it. The input callback is called with the client the host gives to `prompt_key`.
//!
//! The prompts are in a table (`ServerState::prompts`) and the host holds the ID. A callback can
//! free the prompt (the host sets a new one, or clears it). `prompt_key` therefore holds no
//! reference to the prompt over a callback and writes to it after a callback only if the prompt
//! is still in the table (`prompt_is_open`).

#![forbid(unsafe_code)]

use std::borrow::Cow;
use std::ffi::CString;
use std::rc::Rc;

use crate::options_::*;
use crate::*;

const PROMPT_TYPE_STRINGS: [&str; PROMPT_NTYPES as usize] = ["command", "search"];

/// Return the type of the prompt as an enum.
pub fn prompt_type(type_: &str) -> prompt_type {
    PROMPT_TYPE_STRINGS
        .iter()
        .position(|&s| s == type_)
        .and_then(|i| prompt_type::try_from(i as u32).ok())
        .unwrap_or(prompt_type::PROMPT_TYPE_INVALID)
}

/// The name of the type of a prompt.
pub fn prompt_type_string(type_: prompt_type) -> &'static str {
    PROMPT_TYPE_STRINGS
        .get(type_ as usize)
        .copied()
        .unwrap_or("invalid")
}

/// Key codes used by the prompt.
mod code {
    use super::*;

    pub const A: u64 = 'a' as u64;
    pub const B: u64 = 'b' as u64;
    pub const D: u64 = 'd' as u64;
    pub const E: u64 = 'e' as u64;
    pub const H: u64 = 'h' as u64;
    pub const I: u64 = 'i' as u64;
    pub const J: u64 = 'j' as u64;
    pub const K: u64 = 'k' as u64;
    pub const L: u64 = 'l' as u64;
    pub const P: u64 = 'p' as u64;
    pub const Q: u64 = 'q' as u64;
    pub const S: u64 = 's' as u64;
    pub const W: u64 = 'w' as u64;
    pub const X: u64 = 'x' as u64;

    pub const DOLLAR: u64 = '$' as u64;
    pub const ZERO: u64 = '0' as u64;
    pub const CARET: u64 = '^' as u64;

    pub const A_UPPER: u64 = 'A' as u64;
    pub const B_UPPER: u64 = 'B' as u64;
    pub const C_UPPER: u64 = 'C' as u64;
    pub const D_UPPER: u64 = 'D' as u64;
    pub const E_UPPER: u64 = 'E' as u64;
    pub const I_UPPER: u64 = 'I' as u64;
    pub const S_UPPER: u64 = 'S' as u64;
    pub const W_UPPER: u64 = 'W' as u64;
    pub const X_UPPER: u64 = 'X' as u64;

    pub const TAB: u64 = b'\x09' as u64;
    pub const KEYC_BTAB: u64 = keyc::KEYC_BTAB as u64;
    pub const KEYC_HOME: u64 = keyc::KEYC_HOME as u64;
    pub const KEYC_END: u64 = keyc::KEYC_END as u64;
    pub const KEYC_UP: u64 = keyc::KEYC_UP as u64;
    pub const KEYC_DOWN: u64 = keyc::KEYC_DOWN as u64;
    pub const KEYC_LEFT: u64 = keyc::KEYC_LEFT as u64;
    pub const KEYC_RIGHT: u64 = keyc::KEYC_RIGHT as u64;
    pub const KEYC_PPAGE: u64 = keyc::KEYC_PPAGE as u64;
    pub const KEYC_NPAGE: u64 = keyc::KEYC_NPAGE as u64;
    pub const KEYC_BSPACE: u64 = keyc::KEYC_BSPACE as u64;
    pub const KEYC_DC: u64 = keyc::KEYC_DC as u64;

    pub const A_CTRL: u64 = 'a' as u64 | KEYC_CTRL;
    pub const B_CTRL: u64 = 'b' as u64 | KEYC_CTRL;
    pub const C_CTRL: u64 = 'c' as u64 | KEYC_CTRL;
    pub const D_CTRL: u64 = 'd' as u64 | KEYC_CTRL;
    pub const E_CTRL: u64 = 'e' as u64 | KEYC_CTRL;
    pub const F_CTRL: u64 = 'f' as u64 | KEYC_CTRL;
    pub const G_CTRL: u64 = 'g' as u64 | KEYC_CTRL;
    pub const H_CTRL: u64 = 'h' as u64 | KEYC_CTRL;
    pub const K_CTRL: u64 = 'k' as u64 | KEYC_CTRL;
    pub const N_CTRL: u64 = 'n' as u64 | KEYC_CTRL;
    pub const P_CTRL: u64 = 'p' as u64 | KEYC_CTRL;
    pub const R_CTRL: u64 = 'r' as u64 | KEYC_CTRL;
    pub const S_CTRL: u64 = 's' as u64 | KEYC_CTRL;
    pub const T_CTRL: u64 = 't' as u64 | KEYC_CTRL;
    pub const U_CTRL: u64 = 'u' as u64 | KEYC_CTRL;
    pub const V_CTRL: u64 = 'v' as u64 | KEYC_CTRL;
    pub const W_CTRL: u64 = 'w' as u64 | KEYC_CTRL;
    pub const Y_CTRL: u64 = 'y' as u64 | KEYC_CTRL;

    pub const LEFT_CTRL: u64 = keyc::KEYC_LEFT as u64 | KEYC_CTRL;
    pub const RIGHT_CTRL: u64 = keyc::KEYC_RIGHT as u64 | KEYC_CTRL;

    pub const B_META: u64 = 'b' as u64 | KEYC_META;
    pub const F_META: u64 = 'f' as u64 | KEYC_META;

    pub const E_UPPER_VI: u64 = 'E' as u64 | KEYC_VI;
    pub const E_VI: u64 = 'e' as u64 | KEYC_VI;
    pub const W_UPPER_VI: u64 = 'W' as u64 | KEYC_VI;
    pub const W_VI: u64 = 'w' as u64 | KEYC_VI;
    pub const B_UPPER_VI: u64 = 'B' as u64 | KEYC_VI;

    pub const CR: u64 = '\r' as u64;
    pub const LF: u64 = '\n' as u64;
    pub const ESC: u64 = '\x1b' as u64;
    pub const BRACKET_CTRL: u64 = '[' as u64 | KEYC_CTRL;
}

/// What to create a prompt from. The strings end at their first NUL byte, as C strings do.
pub struct prompt_create_data {
    /// The client of a prompt of the status line, for its formats. A prompt of a pane or of a
    /// mode is shared: it has none.
    pub client: Option<ClientId>,
    /// The target of the prompt (none: no target).
    pub fs: Option<cmd_find_state>,
    pub prompt: Vec<u8>,
    pub input: Vec<u8>,
    pub type_: prompt_type,
    pub flags: prompt_flags,

    pub style: grid_cell,
    pub command_style: grid_cell,
    pub style_str: Vec<u8>,
    pub command_style_str: Vec<u8>,
    pub cstyle: screen_cursor_style,
    pub command_cstyle: screen_cursor_style,
    pub ccolour: i32,
    pub command_ccolour: i32,
    pub cmode: mode_flag,
    pub command_cmode: mode_flag,
    pub message_format: Vec<u8>,
    pub completion_format: Vec<u8>,
    pub keys: modekey,
    pub word_separators: Vec<u8>,

    /// The owner of the prompt: it gets the input, and its drop is the free callback. None: the
    /// prompt closes at the first input.
    pub handler: Option<Rc<dyn PromptHandler>>,
}

impl prompt_create_data {
    pub fn new() -> Self {
        Self {
            client: None,
            fs: None,
            prompt: Vec::new(),
            input: Vec::new(),
            type_: prompt_type::default(),
            flags: prompt_flags::empty(),
            style: GRID_DEFAULT_CELL,
            command_style: GRID_DEFAULT_CELL,
            style_str: Vec::new(),
            command_style_str: Vec::new(),
            cstyle: screen_cursor_style::SCREEN_CURSOR_DEFAULT,
            command_cstyle: screen_cursor_style::SCREEN_CURSOR_DEFAULT,
            ccolour: 0,
            command_ccolour: 0,
            cmode: mode_flag::empty(),
            command_cmode: mode_flag::empty(),
            message_format: Vec::new(),
            completion_format: Vec::new(),
            keys: modekey::MODEKEY_EMACS,
            word_separators: Vec::new(),
            handler: None,
        }
    }
}

/// The owner of a prompt (a command, a mode). The prompt calls it with each input; the drop of the
/// handler is the free callback of C. The prompt holds the handler until it is freed, and a call
/// holds a clone: if the call frees the prompt, the free runs when the call returns.
pub trait PromptHandler {
    /// The text of the prompt changed or is done. `client` is the client that types (none: no
    /// client). `text` is none when the prompt is cancelled; it ends at its first NUL byte.
    fn input(
        &self,
        client: Option<ClientId>,
        text: Option<&[u8]>,
        key: prompt_key_result,
    ) -> prompt_result;
}

/// Where a prompt draws to: a writer that has a screen and a cursor (`ScreenWriter`, or a context
/// that a caller holds as a pointer).
pub trait PromptCanvas {
    /// Set the cursor style, the mode flags and the cursor colour that the screen has by default.
    fn set_default_cursor(&mut self, cstyle: screen_cursor_style, mode: mode_flag, ccolour: i32);
    /// Move the cursor to a column and a line of the screen.
    fn cursormove(&mut self, px: i32, py: i32);
    /// Clear `nx` cells from the cursor with a background colour.
    fn clearcharacter(&mut self, nx: u32, bg: u32);
    /// Write a cell at the cursor.
    fn cell(&mut self, gc: &grid_cell);
    /// Draw a format that is expanded already, `available` cells wide, at the cursor.
    fn draw_format(&mut self, base: &grid_cell, available: u32, text: &[u8], default_colours: i32);
}

#[derive(Clone)]
pub struct prompt {
    /// The client of the formats (see `prompt_create_data`); it can be gone.
    client: Option<ClientId>,
    string: CString,
    buffer: Vec<utf8_data>,
    state: cmd_find_state,
    last: Option<CString>,
    index: usize,

    /// The owner. Its drop (when the prompt and every call that holds it are gone) is the free
    /// callback.
    handler: Option<Rc<dyn PromptHandler>>,

    message_format: CString,
    keys: modekey,
    word_separators: CString,
    style: grid_cell,
    command_style: grid_cell,
    style_str: CString,
    command_style_str: CString,
    cstyle: screen_cursor_style,
    command_cstyle: screen_cursor_style,
    ccolour: i32,
    command_ccolour: i32,
    cmode: mode_flag,
    command_cmode: mode_flag,

    type_: prompt_type,
    flags: prompt_flags,
    closed: bool,

    hindex: [u32; PROMPT_NTYPES as usize],
    copied: Option<Vec<utf8_data>>,

    completion_format: CString,
    complete_list: Vec<Completion>,
    /// The item of the buffer where the word of the matches starts.
    complete_offset: usize,
    /// The selected match, one more than its place in the list, or 0 for none.
    complete_index: u32,
}

/// A match of a completion, and how it is shown.
#[derive(Clone)]
struct Completion {
    word: Vec<u8>,
    /// The word as `prompt-completion-format` shows it, and its width: not selected, selected.
    labels: [(Vec<u8>, u32); 2],
}

/// Get prompt flags as a string.
fn prompt_flags_to_string(flags: prompt_flags) -> String {
    const NAMES: [(prompt_flags, &str); 13] = [
        (prompt_flags::PROMPT_SINGLE, "SINGLE"),
        (prompt_flags::PROMPT_NUMERIC, "NUMERIC"),
        (prompt_flags::PROMPT_INCREMENTAL, "INCREMENTAL"),
        (prompt_flags::PROMPT_NOFORMAT, "NOFORMAT"),
        (prompt_flags::PROMPT_KEY, "KEY"),
        (prompt_flags::PROMPT_ACCEPT, "ACCEPT"),
        (prompt_flags::PROMPT_QUOTENEXT, "QUOTENEXT"),
        (prompt_flags::PROMPT_BSPACE_EXIT, "BSPACE_EXIT"),
        (prompt_flags::PROMPT_NOFREEZE, "NOFREEZE"),
        (prompt_flags::PROMPT_COMMANDMODE, "COMMANDMODE"),
        (prompt_flags::PROMPT_ISPANE, "ISPANE"),
        (prompt_flags::PROMPT_ISMODE, "ISMODE"),
        (prompt_flags::PROMPT_EDITARROWS, "EDITARROWS"),
    ];
    NAMES
        .iter()
        .filter(|(flag, _)| flags.intersects(*flag))
        .map(|(_, name)| *name)
        .collect::<Vec<_>>()
        .join(",")
}

/// A C string from bytes: it ends at the first NUL, as a C string does.
fn cstring(bytes: &[u8]) -> CString {
    let end = bytes.iter().position(|&b| b == 0).unwrap_or(bytes.len());
    CString::new(&bytes[..end]).unwrap_or_default()
}

/// A buffer item for a byte (not a character: a byte of 0x80 or more is not decoded).
fn item(b: u8) -> utf8_data {
    let mut ud = utf8_data::default();
    utf8_set(&mut ud, b);
    ud
}

/// The items of a string. A byte that does not start a UTF-8 character is an item of its own.
fn buffer_from(s: &[u8]) -> Vec<utf8_data> {
    utf8_from_bytes(cstring(s).to_bytes())
}

/// The text of the items, up to the first NUL.
fn buffer_bytes(buffer: &[utf8_data]) -> Vec<u8> {
    let mut out: Vec<u8> = buffer
        .iter()
        .flat_map(|ud| ud.initialized_slice().iter().copied())
        .collect();
    if let Some(nul) = out.iter().position(|&b| b == 0) {
        out.truncate(nul);
    }
    out
}

/// The width of the first `n` items.
fn buffer_width(buffer: &[utf8_data], n: usize) -> u32 {
    let mut rest = &buffer[..n.min(buffer.len())];
    let mut width = 0;
    loop {
        let (used, cell) = utf8_cellwidth(rest);
        if used == 0 {
            return width;
        }
        width += cell;
        rest = &rest[used..];
    }
}

/// The text and the width of an item. The C code reads the item after the end of the buffer (the
/// terminator): that is no item.
fn space(ud: Option<&utf8_data>) -> bool {
    ud.is_some_and(|ud| ud.size == 1 && ud.width == 1 && ud.data[0] == b' ')
}

/// Is this a separator?
fn in_list(ws: &[u8], ud: Option<&utf8_data>) -> bool {
    ud.is_some_and(|ud| {
        ud.size == 1 && ud.width == 1 && (ud.data[0] == 0 || ws.contains(&ud.data[0]))
    })
}

/// Is this a keypad key?
fn keypad_key(key: key_code) -> key_code {
    use keyc::*;

    const KEYPAD_TEXT: [(key_code, u8); 16] = [
        (KEYC_KP_SLASH as key_code, b'/'),
        (KEYC_KP_STAR as key_code, b'*'),
        (KEYC_KP_MINUS as key_code, b'-'),
        (KEYC_KP_SEVEN as key_code, b'7'),
        (KEYC_KP_EIGHT as key_code, b'8'),
        (KEYC_KP_NINE as key_code, b'9'),
        (KEYC_KP_PLUS as key_code, b'+'),
        (KEYC_KP_FOUR as key_code, b'4'),
        (KEYC_KP_FIVE as key_code, b'5'),
        (KEYC_KP_SIX as key_code, b'6'),
        (KEYC_KP_ONE as key_code, b'1'),
        (KEYC_KP_TWO as key_code, b'2'),
        (KEYC_KP_THREE as key_code, b'3'),
        (KEYC_KP_ENTER as key_code, b'\r'),
        (KEYC_KP_ZERO as key_code, b'0'),
        (KEYC_KP_PERIOD as key_code, b'.'),
    ];

    if key & KEYC_MASK_MODIFIERS != 0 {
        return key;
    }
    match KEYPAD_TEXT.iter().find(|(k, _)| *k == key) {
        Some(&(_, text)) => text as key_code,
        None => key,
    }
}

/// The items for the text of the paste buffer: it stops at the first control character or at a
/// byte that is not a part of a UTF-8 character.
fn parse_paste(data: &[u8]) -> Vec<utf8_data> {
    let mut out = Vec::new();
    let mut i = 0;
    while i != data.len() {
        let mut ud = utf8_data::default();
        let mut more = utf8_open(&mut ud, data[i]);
        if more == utf8_state::UTF8_MORE {
            loop {
                i += 1;
                if i == data.len() || more != utf8_state::UTF8_MORE {
                    break;
                }
                more = utf8_append(&mut ud, data[i]);
            }
            if more == utf8_state::UTF8_DONE {
                out.push(ud);
                continue;
            }
            i = i.saturating_sub(ud.have as usize);
        }
        if data[i] <= 31 || data[i] >= 127 {
            break;
        }
        out.push(item(data[i]));
        i += 1;
    }
    out
}

/// Find the longest prefix of the names, which all start with the word of `len` bytes. It ends
/// at a whole UTF-8 character.
fn complete_prefix(list: &[Vec<u8>], len: usize) -> Vec<u8> {
    let Some(first) = list.first() else {
        return Vec::new();
    };
    let mut prefix_len = first.len();
    for item in &list[1..] {
        let common = first[..prefix_len]
            .iter()
            .zip(item)
            .take_while(|(a, b)| a == b)
            .count();
        prefix_len = common;
        while prefix_len > len && first.get(prefix_len).is_some_and(|b| b & 0xc0 == 0x80) {
            prefix_len -= 1;
        }
    }
    first[..prefix_len].to_vec()
}

/// Add to the list of the names if it is not in it.
fn complete_add(list: &mut Vec<Vec<u8>>, s: &[u8]) {
    if !list.iter().any(|item| item == s) {
        list.push(s.to_vec());
    }
}

/// Build the list of the commands (the names in the table and the command aliases) that start
/// with the word. A command alias is its name up to the "=". Not at the start of the prompt,
/// option names and layout names are in the list too.
fn complete_commands(s: &[u8], aliases: &[&[u8]], at_start: bool) -> Vec<Vec<u8>> {
    let mut list = Vec::new();
    for cmdent in CMD_TABLE {
        if cmdent.name.as_bytes().starts_with(s) {
            complete_add(&mut list, cmdent.name.as_bytes());
        }
    }
    for value in aliases {
        let Some(valuelen) = value.iter().position(|&b| b == b'=') else {
            continue;
        };
        if s.len() > valuelen || !value.starts_with(s) {
            continue;
        }
        complete_add(&mut list, &value[..valuelen]);
    }
    if at_start {
        return list;
    }
    let options = OPTIONS_TABLE.iter().map(|oe| oe.name);
    for name in options.chain(COMPLETE_LAYOUTS) {
        if name.as_bytes().starts_with(s) {
            complete_add(&mut list, name.as_bytes());
        }
    }
    list
}

/// The layout names that the completion knows.
const COMPLETE_LAYOUTS: [&str; 7] = [
    "even-horizontal",
    "even-vertical",
    "main-horizontal",
    "main-horizontal-mirrored",
    "main-vertical",
    "main-vertical-mirrored",
    "tiled",
];

/// The keys that the insert mode of vi takes as the keys of emacs.
const INSERT_MODE_KEYS: [key_code; 26] = [
    code::A_CTRL,
    code::C_CTRL,
    code::E_CTRL,
    code::G_CTRL,
    code::H_CTRL,
    code::TAB,
    code::K_CTRL,
    code::N_CTRL,
    code::P_CTRL,
    code::T_CTRL,
    code::U_CTRL,
    code::V_CTRL,
    code::W_CTRL,
    code::Y_CTRL,
    code::LF,
    code::CR,
    code::LEFT_CTRL,
    code::RIGHT_CTRL,
    code::KEYC_BSPACE,
    code::KEYC_DC,
    code::KEYC_DOWN,
    code::KEYC_END,
    code::KEYC_HOME,
    code::KEYC_LEFT,
    code::KEYC_RIGHT,
    code::KEYC_UP,
];

/// The key of emacs for each key of the command mode of vi (the keys that change the mode, and the
/// ones that are kept as they are, are in `translate_key`).
const VI_COMMAND_KEYS: [(key_code, key_code); 29] = [
    (code::A_UPPER, code::KEYC_END),
    (code::DOLLAR, code::KEYC_END),
    (code::I_UPPER, code::KEYC_HOME),
    (code::ZERO, code::KEYC_HOME),
    (code::CARET, code::KEYC_HOME),
    (code::C_UPPER, code::K_CTRL),
    (code::D_UPPER, code::K_CTRL),
    (code::X_UPPER, code::KEYC_BSPACE),
    (code::B, code::B_META),
    (code::B_UPPER, code::B_UPPER_VI),
    (code::D, code::U_CTRL),
    (code::E, code::E_VI),
    (code::E_UPPER, code::E_UPPER_VI),
    (code::W, code::W_VI),
    (code::W_UPPER, code::W_UPPER_VI),
    (code::P, code::Y_CTRL),
    (code::Q, code::C_CTRL),
    (code::S, code::KEYC_DC),
    (code::KEYC_DC, code::KEYC_DC),
    (code::X, code::KEYC_DC),
    (code::KEYC_DOWN, code::KEYC_DOWN),
    (code::J, code::KEYC_DOWN),
    (code::KEYC_LEFT, code::KEYC_LEFT),
    (code::H, code::KEYC_LEFT),
    (code::A, code::KEYC_RIGHT),
    (code::KEYC_RIGHT, code::KEYC_RIGHT),
    (code::L, code::KEYC_RIGHT),
    (code::KEYC_UP, code::KEYC_UP),
    (code::K, code::KEYC_UP),
];

/// What `prompt_key` has to do after the edit of the buffer. The callback is called from
/// `prompt_key`, where no reference to the prompt is held.
enum Step {
    /// The result of the key.
    Return(prompt_key_result),
    /// A prompt that takes a key: the name of the key closes it.
    KeyClose(Vec<u8>),
    /// A numeric prompt gets a key that is not a digit: the text is done, the key is not used.
    Numeric(Vec<u8>),
    /// A movement key in an incremental prompt.
    Move(Vec<u8>),
    /// The text is done (None: the prompt is cancelled).
    Done(Option<Vec<u8>>),
    /// A single character prompt has its character; the text is done. An incremental prompt
    /// also sees the text after that.
    Single(Vec<u8>),
    /// The text changed. An incremental prompt gets the prefixed text.
    Changed {
        incremental: Option<Vec<u8>>,
        result: prompt_key_result,
    },
}

/// What a key does in the main switch.
enum Flow {
    /// Nothing changed in the text.
    Plain,
    /// The text changed.
    Changed(u8),
    /// The key is a character to insert.
    Append,
    Out(Step),
}

impl Flow {
    /// The text changed, or nothing did.
    fn from_changed(changed: bool) -> Flow {
        if changed {
            Flow::Changed(b'=')
        } else {
            Flow::Plain
        }
    }
}

impl prompt {
    /// Drop any inline completion matches.
    fn clear_complete(&mut self) {
        self.complete_list.clear();
        self.complete_index = 0;
    }

    /// The label of the match at `i`, as it shows with the present selection.
    fn complete_label(&self, i: usize) -> &(Vec<u8>, u32) {
        &self.complete_list[i].labels[usize::from(self.complete_index as usize == i + 1)]
    }

    /// Select the next match that has a label, or the one before, and wrap at the ends.
    fn cycle_complete(&mut self, backwards: bool) {
        let size = self.complete_list.len() as u32;
        let mut i = self.complete_index;
        for _ in 0..size {
            i = match (backwards, i) {
                (true, 0 | 1) => size,
                (true, i) => i - 1,
                (false, i) if i == size => 1,
                (false, i) => i + 1,
            };
            if self.complete_list[i as usize - 1].labels[1].1 != 0 {
                self.complete_index = i;
                break;
            }
        }
    }

    /// Insert the stored match at `i` in place of the word, and close the list.
    fn accept_complete(&mut self, i: usize) {
        let Some(m) = self.complete_list.get(i) else {
            return;
        };
        let replace = [m.word.as_slice(), b" "].concat();
        let last = self.index.min(self.buffer.len());
        self.replace_word(self.complete_offset.min(last), last, &replace);
        self.clear_complete();
    }

    /// Replace the items from `first` to `last` (not with it) with `word`, one item for each
    /// character, and put the cursor after it.
    fn replace_word(&mut self, first: usize, last: usize, word: &[u8]) {
        let word = buffer_from(word);
        self.index = first + word.len();
        self.buffer.splice(first..last, word);
    }

    /// Format and store the matches of the word `prefix`, for drawing and selection.
    fn store_complete(&mut self, list: Vec<Vec<u8>>, prefix: &[u8]) {
        let mut ft = prompt_format_tree(self);
        ft.add_bytes("completion_prefix", prefix);
        let format = self.completion_format.to_bytes();
        let matches: Vec<Completion> = list
            .into_iter()
            .map(|word| {
                ft.add_bytes(
                    "completion_suffix",
                    word.get(prefix.len()..).unwrap_or_default(),
                );
                let labels = [b"0", b"1"].map(|selected| {
                    ft.add_bytes("is_selected", selected);
                    let label = ft.expand(format);
                    let width = format_width(&label);
                    (label, width)
                });
                Completion { word, labels }
            })
            .collect();
        self.complete_list = matches;
    }

    /// Complete the word at the cursor: insert a unique match or the common start of the matches,
    /// and with several matches and the cursor at the end, keep them for the inline list. True if
    /// the text changed.
    fn complete(&mut self, aliases: &[&[u8]]) -> bool {
        if self.type_ != prompt_type::PROMPT_TYPE_COMMAND {
            return false;
        }
        let at_end = self.index == self.buffer.len();
        let Some((first, last)) = self.word_bounds() else {
            return false;
        };
        let Some(word) = self.word_text(first, last).filter(|word| !word.is_empty()) else {
            return false;
        };

        let mut list = complete_commands(&word, aliases, first == 0);
        if list.is_empty() {
            return false;
        }
        list.sort();
        for (i, name) in list.iter().enumerate() {
            log_debug!("complete {}: {}", i, String::from_utf8_lossy(name));
        }

        let out = if list.len() == 1 {
            [list[0].as_slice(), b" "].concat()
        } else {
            complete_prefix(&list, word.len())
        };
        let changed = out != word;
        if changed {
            self.replace_word(first, last, &out);
        }
        if list.len() > 1 && at_end {
            self.complete_offset = first;
            self.store_complete(list, &out);
        }
        changed
    }

    /// Where the word at the cursor begins and ends (the items from the first to the last, not
    /// with it). None if there is no word.
    fn word_bounds(&self) -> Option<(usize, usize)> {
        let size = self.buffer.len();
        let sp = |i: usize| space(self.buffer.get(i));

        // Work out where the cursor currently is.
        let idx = self.index.saturating_sub(1).min(size);

        // Find the word we are in.
        let mut first = idx;
        while first > 0 && !sp(first) {
            first -= 1;
        }
        let first = self.skip_spaces(first);
        let mut last = idx;
        while last < size && !sp(last) {
            last += 1;
        }
        while last > 0 && sp(last) {
            last -= 1;
        }
        if last < size {
            last += 1;
        }
        (last >= first).then_some((first, last))
    }

    /// The text of the word that is to be completed: the word has to fit in 64 bytes (with the
    /// terminator of C); it is cut at a NUL.
    fn word_text(&self, first: usize, last: usize) -> Option<Vec<u8>> {
        let mut word = Vec::new();
        for ud in &self.buffer[first..last] {
            if word.len() + ud.size as usize >= 64 {
                return None;
            }
            word.extend_from_slice(ud.initialized_slice());
        }
        let end = word.iter().position(|&b| b == 0).unwrap_or(word.len());
        Some(word[..end].to_vec())
    }

    /// The index of the first item at or after `idx` that is not a space.
    fn skip_spaces(&self, mut idx: usize) -> usize {
        while idx < self.buffer.len() && space(self.buffer.get(idx)) {
            idx += 1;
        }
        idx
    }

    /// Prompt forward to the next beginning of a word.
    fn forward_word(&mut self, vi: bool, separators: &[u8]) {
        let size = self.buffer.len();
        let mut idx = self.index;

        // In emacs mode, skip until the first non-whitespace character.
        if !vi {
            idx = self.skip_spaces(idx);
        }

        // Can't move forward if we're already at the end.
        if idx == size {
            self.index = idx;
            return;
        }

        // Determine the current character class (separators or not).
        let word_is_separators =
            in_list(separators, self.buffer.get(idx)) && !space(self.buffer.get(idx));

        // Skip ahead until the first space or opposite character class.
        loop {
            idx += 1;
            if space(self.buffer.get(idx)) {
                // In vi mode, go to the start of the next word.
                if vi {
                    idx = self.skip_spaces(idx);
                }
                break;
            }
            if idx == size || word_is_separators != in_list(separators, self.buffer.get(idx)) {
                break;
            }
        }
        self.index = idx;
    }

    /// Prompt forward to the next end of a word.
    fn end_word(&mut self, separators: &[u8]) {
        let size = self.buffer.len();
        let mut idx = self.index;

        // Can't move forward if we're already at the end.
        if idx == size {
            return;
        }

        // Find the next word.
        loop {
            idx += 1;
            if idx == size {
                self.index = idx;
                return;
            }
            if !space(self.buffer.get(idx)) {
                break;
            }
        }

        // Determine the character class (separators or not).
        let word_is_separators = in_list(separators, self.buffer.get(idx));

        // Skip ahead until the next space or opposite character class.
        loop {
            idx += 1;
            if idx == size {
                break;
            }
            if space(self.buffer.get(idx))
                || word_is_separators != in_list(separators, self.buffer.get(idx))
            {
                break;
            }
        }

        // Back up to the previous character to stop at the end of the word.
        self.index = idx - 1;
    }

    /// Where a word that ends before `from` begins.
    fn word_start(&self, from: usize, separators: &[u8]) -> usize {
        let mut idx = from;

        // Find non-whitespace.
        while idx != 0 {
            idx -= 1;
            if !space(self.buffer.get(idx)) {
                break;
            }
        }
        let word_is_separators = in_list(separators, self.buffer.get(idx));

        // Find the character before the beginning of the word.
        while idx != 0 {
            idx -= 1;
            if space(self.buffer.get(idx))
                || word_is_separators != in_list(separators, self.buffer.get(idx))
            {
                // Go back to the word.
                idx += 1;
                break;
            }
        }
        idx
    }

    /// Paste into prompt: the text that was cut with C-w, or the top paste buffer.
    fn paste(&mut self) -> bool {
        let ud = match &self.copied {
            Some(copied) => copied.clone(),
            None => {
                let Some(data) = with_paste(|store| store.top().map(|pb| pb.data.clone())) else {
                    return false;
                };
                parse_paste(&data)
            }
        };
        let n = ud.len();
        self.buffer.splice(self.index..self.index, ud);
        self.index += n;
        true
    }

    /// Translate key from vi to emacs. Return 0 to drop key, 1 to process the key as an emacs
    /// key; return 2 to append to the buffer. Set `redraw` if the translation changed something
    /// the host needs to redraw (such as switching between insert and command mode).
    fn translate_key(&mut self, key: key_code, new_key: &mut key_code, redraw: &mut bool) -> i32 {
        if !self.flags.intersects(prompt_flags::PROMPT_COMMANDMODE) {
            if matches!(key, code::ESC | code::BRACKET_CTRL) {
                self.flags |= prompt_flags::PROMPT_COMMANDMODE;
                self.index = self.index.saturating_sub(1);
                *redraw = true;
                return 0;
            }
            *new_key = key;
            // The keys of emacs work as they are; any other key is text.
            return if INSERT_MODE_KEYS.contains(&key) {
                1
            } else {
                2
            };
        }

        match key {
            code::KEYC_BSPACE => {
                *new_key = code::KEYC_LEFT;
                return 1;
            }
            code::A_UPPER | code::I_UPPER | code::C_UPPER | code::S | code::A => {
                self.flags &= !prompt_flags::PROMPT_COMMANDMODE;
                *redraw = true;
            }
            code::S_UPPER => {
                self.flags &= !prompt_flags::PROMPT_COMMANDMODE;
                *redraw = true;
                *new_key = code::U_CTRL;
                return 1;
            }
            code::I => {
                self.flags &= !prompt_flags::PROMPT_COMMANDMODE;
                *redraw = true;
                return 0;
            }
            code::ESC | code::BRACKET_CTRL => return 0,
            _ => (),
        }

        if matches!(key, code::H_CTRL | code::C_CTRL | code::CR | code::LF) {
            return 1;
        }
        match VI_COMMAND_KEYS.iter().find(|(vi, _)| *vi == key) {
            Some((_, emacs)) => {
                *new_key = *emacs;
                1
            }
            None => 0,
        }
    }

    /// The text for a callback of an incremental prompt.
    fn incremental_text(&self, prefix: u8) -> Vec<u8> {
        let mut cp = vec![prefix];
        cp.extend(buffer_bytes(&self.buffer));
        cp
    }

    /// In command mode the cursor is on a character, not after the last one.
    fn clamp_command_cursor(&mut self) {
        if self.flags.intersects(prompt_flags::PROMPT_COMMANDMODE)
            && self.index != 0
            && self.index >= self.buffer.len()
        {
            self.index -= 1;
        }
    }

    /// The text changed (the `changed:` label of C).
    fn changed(&mut self, prefix: u8, result: prompt_key_result, redraw: &mut bool) -> Step {
        self.clamp_command_cursor();
        *redraw = true;
        Step::Changed {
            incremental: self
                .flags
                .intersects(prompt_flags::PROMPT_INCREMENTAL)
                .then(|| self.incremental_text(prefix)),
            result,
        }
    }

    /// The edit of the main switch of `prompt_key`: the first group of keys that has the key.
    fn switch_key(&mut self, key: key_code) -> Flow {
        self.move_key(key)
            .or_else(|| self.delete_key(key))
            .or_else(|| self.word_key(key))
            .or_else(|| self.history_key(key))
            .or_else(|| self.edit_key(key))
            .or_else(|| self.finish_key(key))
            .unwrap_or(Flow::Append)
    }

    /// The keys that move the cursor by a character.
    fn move_key(&mut self, key: key_code) -> Option<Flow> {
        let size = self.buffer.len();

        match key {
            code::KEYC_LEFT | code::B_CTRL => self.index = self.index.saturating_sub(1),
            code::KEYC_RIGHT | code::F_CTRL => self.index = (self.index + 1).min(size),
            code::KEYC_HOME | code::A_CTRL => self.index = 0,
            code::KEYC_END | code::E_CTRL => self.index = size,
            _ => return None,
        }
        Some(Flow::Plain)
    }

    /// The keys that delete text.
    fn delete_key(&mut self, key: key_code) -> Option<Flow> {
        let size = self.buffer.len();

        let changed = match key {
            code::KEYC_BSPACE | code::H_CTRL => {
                if self.flags.intersects(prompt_flags::PROMPT_BSPACE_EXIT) && size == 0 {
                    return Some(Flow::Out(Step::Done(None)));
                }
                self.index != 0 && {
                    self.buffer.remove(self.index - 1);
                    self.index -= 1;
                    true
                }
            }
            code::KEYC_DC | code::D_CTRL => {
                self.index != size && {
                    self.buffer.remove(self.index);
                    true
                }
            }
            code::U_CTRL => {
                self.buffer.clear();
                self.index = 0;
                true
            }
            code::K_CTRL => {
                self.index < size && {
                    self.buffer.truncate(self.index);
                    true
                }
            }
            code::W_CTRL => {
                let separators = self.word_separators.as_bytes().to_vec();
                let idx = self.word_start(self.index, &separators).min(self.index);
                self.copied = Some(self.buffer.drain(idx..self.index).collect());
                self.index = idx;
                true
            }
            _ => return None,
        };
        Some(Flow::from_changed(changed))
    }

    /// The keys that move the cursor by a word.
    fn word_key(&mut self, key: key_code) -> Option<Flow> {
        let separators = self.word_separators.as_bytes().to_vec();

        match key {
            code::RIGHT_CTRL | code::F_META => self.forward_word(false, &separators),
            code::E_UPPER_VI => self.end_word(b""),
            code::E_VI => self.end_word(&separators),
            code::W_UPPER_VI => self.forward_word(true, b""),
            code::W_VI => self.forward_word(true, &separators),
            code::B_UPPER_VI => self.index = self.word_start(self.index, b""),
            code::LEFT_CTRL | code::B_META => {
                self.index = self.word_start(self.index, &separators);
            }
            _ => return None,
        }
        Some(Flow::Changed(b'='))
    }

    /// The keys that take a line of the history.
    fn history_key(&mut self, key: key_code) -> Option<Flow> {
        let hist = match key {
            code::KEYC_UP | code::P_CTRL => prompt_up_history(&mut self.hindex, self.type_),
            code::KEYC_DOWN | code::N_CTRL => {
                Some(prompt_down_history(&mut self.hindex, self.type_))
            }
            _ => return None,
        };
        Some(match hist {
            Some(hist) => {
                self.buffer = buffer_from(&hist);
                self.index = self.buffer.len();
                Flow::Changed(b'=')
            }
            None => Flow::Plain,
        })
    }

    /// The other keys that change the text, and the key to quote the next one.
    fn edit_key(&mut self, key: key_code) -> Option<Flow> {
        let changed = match key {
            code::TAB => {
                let aliases = command_aliases();
                let aliases: Vec<&[u8]> = aliases.iter().map(Vec::as_slice).collect();
                self.complete(&aliases)
            }
            code::Y_CTRL => self.paste(),
            code::T_CTRL => {
                // The character at the cursor goes with the one before it (at the end: the last
                // two).
                let idx = (self.index + 1).min(self.buffer.len());
                idx >= 2 && {
                    self.buffer.swap(idx - 2, idx - 1);
                    self.index = idx;
                    true
                }
            }
            code::V_CTRL => {
                self.flags |= prompt_flags::PROMPT_QUOTENEXT;
                false
            }
            _ => return None,
        };
        Some(Flow::from_changed(changed))
    }

    /// The keys that end the prompt, and the ones that search again in an incremental prompt.
    fn finish_key(&mut self, key: key_code) -> Option<Flow> {
        match key {
            code::CR | code::LF => {
                let s = buffer_bytes(&self.buffer);
                if !s.is_empty() {
                    prompt_add_history(&s, self.type_);
                }
                Some(Flow::Out(Step::Done(Some(s))))
            }
            code::ESC | code::BRACKET_CTRL | code::C_CTRL | code::G_CTRL => {
                Some(Flow::Out(Step::Done(None)))
            }
            code::R_CTRL | code::S_CTRL => {
                if !self.flags.intersects(prompt_flags::PROMPT_INCREMENTAL) {
                    return Some(Flow::Plain);
                }
                if !self.buffer.is_empty() {
                    return Some(Flow::Changed(if key == code::R_CTRL { b'-' } else { b'+' }));
                }
                // With no text the last search comes back.
                let last = self.last.as_ref().map_or(&[][..], |last| last.as_bytes());
                self.buffer = buffer_from(last);
                self.index = self.buffer.len();
                Some(Flow::Changed(b'='))
            }
            _ => None,
        }
    }

    /// Insert the character of the key.
    fn append_key(&mut self, key: key_code, redraw: &mut bool) -> Step {
        let mut tmp;
        if key <= 0x7f {
            tmp = item(key as u8);
            if key <= 0x1f || key == 0x7f {
                tmp.width = 2;
            }
        } else if KEYC_IS_UNICODE(key) {
            tmp = utf8_to_data(key as utf8_char);
            // A byte that is not valid UTF-8 is a key with no character: ignore it (C would put
            // an empty character in the middle of the buffer).
            if tmp.size == 0 {
                return Step::Return(prompt_key_result::PROMPT_KEY_HANDLED);
            }
        } else {
            return Step::Return(prompt_key_result::PROMPT_KEY_HANDLED);
        }

        self.buffer.insert(self.index, tmp);
        self.index += 1;

        if self.flags.intersects(prompt_flags::PROMPT_SINGLE) {
            if self.buffer.len() != 1 {
                self.closed = true;
                return self.changed(b'=', prompt_key_result::PROMPT_KEY_CLOSE, redraw);
            }
            return Step::Single(buffer_bytes(&self.buffer));
        }
        self.changed(b'=', prompt_key_result::PROMPT_KEY_HANDLED, redraw)
    }

    /// Handle a key: change the text and say what is left to do.
    fn handle_key(&mut self, key: key_code, redraw: &mut bool) -> Step {
        let handled = prompt_key_result::PROMPT_KEY_HANDLED;

        self.closed = false;
        self.index = self.index.min(self.buffer.len());

        if self.flags.intersects(prompt_flags::PROMPT_KEY) {
            return Step::KeyClose(key_string_lookup_key(key, 0));
        }

        let mut key = key & !KEYC_MASK_FLAGS;
        key = keypad_key(key);

        // With the list of matches: Tab and BTab move in it, Enter takes the selected match, and
        // every other key closes the list and does its own work.
        if !self.complete_list.is_empty() {
            *redraw = true;
            if key == code::TAB || key == code::KEYC_BTAB {
                self.cycle_complete(key == code::KEYC_BTAB);
                return Step::Return(handled);
            }
            if (key == code::CR || key == code::LF) && self.complete_index != 0 {
                self.accept_complete(self.complete_index as usize - 1);
                return self.changed(b'=', handled, redraw);
            }
            self.clear_complete();
        }

        let mut append = false;
        if self.flags.intersects(prompt_flags::PROMPT_NUMERIC) {
            if !(b'0' as key_code..=b'9' as key_code).contains(&key) {
                return Step::Numeric(buffer_bytes(&self.buffer));
            }
            append = true;
        } else if self
            .flags
            .intersects(prompt_flags::PROMPT_SINGLE | prompt_flags::PROMPT_QUOTENEXT)
        {
            let Some(character) = quoted_key(key) else {
                return Step::Return(handled);
            };
            key = character;
            self.flags &= !prompt_flags::PROMPT_QUOTENEXT;
            append = true;
        } else if self.keys == modekey::MODEKEY_VI {
            let mut new_key = key;
            match self.translate_key(key, &mut new_key, redraw) {
                1 => key = new_key,
                2 => {
                    key = new_key;
                    append = true;
                }
                _ => return Step::Return(handled),
            }
        }

        if !append {
            // A movement key is for the owner of an incremental prompt.
            if self.flags.intersects(prompt_flags::PROMPT_INCREMENTAL)
                && is_movement_key(key, self.flags)
            {
                return Step::Move(buffer_bytes(&self.buffer));
            }

            match self.switch_key(key) {
                Flow::Plain => {
                    self.clamp_command_cursor();
                    *redraw = true;
                    return Step::Return(handled);
                }
                Flow::Changed(prefix) => return self.changed(prefix, handled, redraw),
                Flow::Out(step) => return step,
                Flow::Append => (),
            }
        }
        self.append_key(key, redraw)
    }
}

/// The character of a key that is quoted (after C-v) or typed in a prompt of one character: a
/// control key is the control character. None for a key that is not a character.
fn quoted_key(key: key_code) -> Option<key_code> {
    if key & KEYC_MASK_KEY == code::KEYC_BSPACE {
        Some(0x7f)
    } else if key & KEYC_MASK_KEY > 0x7f {
        KEYC_IS_UNICODE(key).then_some(key & KEYC_MASK_KEY)
    } else if key & KEYC_CTRL != 0 {
        Some(key & 0x1f)
    } else {
        Some(key & KEYC_MASK_KEY)
    }
}

/// Is this a key that moves the cursor of an incremental prompt by a line or a page? The keys Left
/// and Right edit the text instead if the prompt has the flag `PROMPT_EDITARROWS`.
fn is_movement_key(key: key_code, flags: prompt_flags) -> bool {
    match key {
        code::KEYC_UP | code::KEYC_DOWN | code::KEYC_PPAGE | code::KEYC_NPAGE => true,
        code::KEYC_LEFT | code::KEYC_RIGHT => !flags.intersects(prompt_flags::PROMPT_EDITARROWS),
        _ => false,
    }
}

/// The values of the command-alias option.
fn command_aliases() -> Vec<Vec<u8>> {
    options_global_array("command-alias")
}

/// The options that a prompt of a session reads: its session options, or the global ones for no
/// session (or a session that is gone from the table).
fn prompt_options(s: Option<SessionId>) -> OptionsSource {
    match s {
        Some(s) if with_state(|st| st.sessions.with_any(s, |_| ())).is_some() => {
            OptionsSource::Session(s)
        }
        _ => OptionsSource::GlobalSession,
    }
}

/// Set prompt options from the options of a session (none: the global ones).
pub fn prompt_set_options_id(pd: &mut prompt_create_data, s: Option<SessionId>) {
    let source = prompt_options(s);
    // The cell that a style option gives.
    let style_of = |name: &CStr| {
        let mut gc = grid_cell::ZERO;
        let mut ft = FormatTree::new(None, None, FORMAT_NONE, format_flags::FORMAT_NOJOBS);
        source.style_apply(&mut gc, name, &mut ft);
        gc
    };
    let text = |name: &str| {
        let value = source.string(name).unwrap_or_default();
        until_nul(&value).to_vec()
    };
    let number = |name: &str| source.number(name).unwrap_or_default();

    pd.style = style_of(c"message-style");
    pd.command_style = style_of(c"message-command-style");
    pd.ccolour = style_of(c"prompt-cursor-colour").fg;
    pd.command_ccolour = style_of(c"prompt-command-cursor-colour").fg;

    pd.style_str = text("message-style");
    pd.command_style_str = text("message-command-style");
    screen_set_cursor_style(
        number("prompt-cursor-style") as u32,
        &mut pd.cstyle,
        &mut pd.cmode,
    );
    screen_set_cursor_style(
        number("prompt-command-cursor-style") as u32,
        &mut pd.command_cstyle,
        &mut pd.command_cmode,
    );
    pd.message_format = text("message-format");
    pd.completion_format = text("prompt-completion-format");
    pd.keys = modekey::try_from(number("status-keys") as i32).unwrap_or(modekey::MODEKEY_EMACS);
    pd.word_separators = text("word-separators");
}

/// The format tree for the client and the state of the prompt: the defaults of the client and of
/// the objects of the state (a state that is not valid gives none).
fn prompt_format(pr: &prompt, flags: format_flags) -> FormatTree {
    let client = pr.client.filter(|&c| client_exists_any(c));
    let mut ft = FormatTree::new(client, None, FORMAT_NONE, flags);
    match pr.state.is_valid().then_some(&pr.state) {
        Some(fs) => ft.defaults(client, fs.s, fs.wl, fs.wp),
        None => ft.defaults(client, None, None, None),
    }
    ft
}

/// Create prompt. The prompt is in the table until `prompt_free` removes it.
pub fn prompt_create(pd: &prompt_create_data) -> PromptId {
    let id = take_next_prompt_id();
    let mut state = cmd_find_state::default();
    match &pd.fs {
        Some(fs) => state.copy_from(fs),
        None => state = cmd_find_state::cleared(cmd_find_flags::empty()),
    }
    let mut pr = Box::new(prompt {
        client: pd.client,
        string: cstring(&pd.prompt),
        buffer: Vec::new(),
        state,
        last: None,
        index: 0,
        handler: pd.handler.clone(),
        message_format: cstring(&pd.message_format),
        keys: pd.keys,
        word_separators: cstring(&pd.word_separators),
        style: pd.style,
        command_style: pd.command_style,
        style_str: cstring(&pd.style_str),
        command_style_str: cstring(&pd.command_style_str),
        cstyle: pd.cstyle,
        command_cstyle: pd.command_cstyle,
        ccolour: pd.ccolour,
        command_ccolour: pd.command_ccolour,
        cmode: pd.cmode,
        command_cmode: pd.command_cmode,
        type_: pd.type_,
        flags: pd.flags,
        closed: false,
        hindex: [0; PROMPT_NTYPES as usize],
        copied: None,
        completion_format: cstring(&pd.completion_format),
        complete_list: Vec::new(),
        complete_offset: 0,
        complete_index: 0,
    });

    let ft = prompt_format(&pr, format_flags::empty());
    let tmp = if pd.flags.intersects(prompt_flags::PROMPT_NOFORMAT) {
        until_nul(&pd.input).to_vec()
    } else {
        ft.expand_time(&pd.input)
    };
    if pd.flags.intersects(prompt_flags::PROMPT_INCREMENTAL) {
        pr.last = Some(cstring(&tmp));
    } else {
        pr.buffer = buffer_from(&tmp);
    }
    pr.index = pr.buffer.len();

    drop(ft);
    with_state(|st| st.prompts.insert(id, pr, 0));
    id
}

/// Free prompt: it leaves the table, and its free callback is called.
pub fn prompt_free(id: PromptId) {
    // The prompt drops here, outside of the table (the free callback can call any server code).
    drop(with_state(|st| st.prompts.remove(id)));
}

/// Is the prompt still in the table? A callback can free it.
pub fn prompt_is_open(id: PromptId) -> bool {
    with_state(|st| st.prompts.contains(id))
}

/// Fire the input callback. Returns true if the prompt is finished or false if still open.
fn prompt_fire_callback(
    id: PromptId,
    client: Option<ClientId>,
    s: Option<&[u8]>,
    type_: prompt_key_result,
    redraw: Option<&mut bool>,
) -> bool {
    // The handler is cloned out of the table: the callback can free the prompt, and the free
    // callback then runs when this function ends.
    let Some(handler) = with_state(|st| st.prompts.with(id, |p| p.handler.clone())) else {
        return true;
    };

    let result = match &handler {
        Some(handler) => handler.input(client, s.map(until_nul), type_),
        None => prompt_result::PROMPT_CLOSE,
    };
    if result == prompt_result::PROMPT_CLOSE {
        with_state(|st| st.prompts.with_mut(id, |p| p.closed = true));
        return true;
    }
    if let Some(redraw) = redraw {
        *redraw = true;
    }
    false
}

/// Start incremental prompt: fire the callback with the text, if the prompt is one.
pub fn prompt_incremental_start(id: PromptId, client: Option<ClientId>) {
    let text = with_state(|st| {
        st.prompts.with(id, |p| {
            p.flags
                .intersects(prompt_flags::PROMPT_INCREMENTAL)
                .then(|| p.incremental_text(b'='))
        })
    })
    .flatten();
    if let Some(text) = text {
        prompt_fire_callback(
            id,
            client,
            Some(&text),
            prompt_key_result::PROMPT_KEY_HANDLED,
            None,
        );
    }
}

/// A copy of a prompt for code that reads it for a long time, or calls other server code (the
/// format code, a draw): the table is not held. The copy has no handler. None if the prompt is
/// gone.
fn prompt_snapshot(id: PromptId) -> Option<prompt> {
    let mut copy = with_state(|st| st.prompts.with(id, prompt::clone))?;
    copy.handler = None;
    Some(copy)
}

/// Update prompt. The strings end at their first NUL byte.
pub fn prompt_update(id: PromptId, msg: &[u8], input: &[u8]) {
    let Some(pr) = prompt_snapshot(id) else {
        return;
    };
    let ft = prompt_format(&pr, format_flags::empty());
    let tmp = if pr.flags.intersects(prompt_flags::PROMPT_NOFORMAT) {
        until_nul(input).to_vec()
    } else {
        ft.expand_time(input)
    };
    drop(ft);

    with_state(|st| {
        st.prompts.with_mut(id, |p| {
            p.string = cstring(msg);
            p.buffer = buffer_from(&tmp);
            p.index = p.buffer.len();
            p.clamp_command_cursor();

            p.hindex = [0; PROMPT_NTYPES as usize];
            p.closed = false;
            p.clear_complete();
        })
    });
}

/// Is this prompt closed? A prompt that is gone is not.
pub fn prompt_closed(id: PromptId) -> bool {
    with_state(|st| st.prompts.with(id, |p| p.closed)).unwrap_or(false)
}

/// The type of a prompt, or none if it is gone.
pub fn prompt_get_type(id: PromptId) -> Option<prompt_type> {
    with_state(|st| st.prompts.with(id, |p| p.type_))
}

/// Draw the items of one cell, `cell` wide, if all of it is in the visible columns. Return true if
/// can continue redrawing, false otherwise.
fn prompt_redraw_cell(
    w: &mut impl PromptCanvas,
    offset: u32,
    pwidth: u32,
    width: &mut u32,
    gc: &mut grid_cell,
    items: &[utf8_data],
    cell: u32,
) -> bool {
    if *width < offset {
        *width += cell;
        return true;
    }
    if *width >= offset + pwidth {
        return false;
    }
    *width += cell;
    if *width > offset + pwidth {
        return false;
    }

    for ud in items {
        let ch = ud.data[0];
        if ud.size == 1 && ch == b' ' {
            prompt_draw_space(w, gc);
            continue;
        }
        if ud.size == 1 && (ch <= 0x1f || ch == 0x7f) {
            gc.data.data[0] = b'^';
            gc.data.data[1] = if ch == 0x7f { b'?' } else { ch | 0x40 };
            gc.data.size = 2;
            gc.data.have = 2;
            gc.data.width = 2;
        } else {
            utf8_copy(&mut gc.data, ud);
        }
        w.cell(gc);
    }
    true
}

/// Write a space that the terminal gets as a space, so that a cursor which takes the foreground
/// colour of its cell has it.
fn prompt_draw_space(w: &mut impl PromptCanvas, base: &grid_cell) {
    let mut gc = *base;
    gc.flags |= grid_flag::NOERASE;
    gc.data = item(b' ');
    w.cell(&gc);
}

/// The input as it is shown: with the quote indicator '^' at the cursor.
fn prompt_display_buffer(p: &prompt) -> Cow<'_, [utf8_data]> {
    if !p.flags.intersects(prompt_flags::PROMPT_QUOTENEXT) {
        return Cow::Borrowed(&p.buffer);
    }
    let mut input = p.buffer.clone();
    input.insert(p.index.min(input.len()), item(b'^'));
    Cow::Owned(input)
}

/// The label of a match cut to whole characters in `avail` cells, and its width.
fn prompt_trim_complete(text: &[u8], avail: u32) -> (Vec<u8>, u32) {
    let label = format_trim_left(text, avail);
    let width = format_width(&label);
    (label, width)
}

/// Draw the stored completion matches.
fn prompt_draw_complete(
    pr: &prompt,
    w: &mut impl PromptCanvas,
    pl: &prompt_layout,
    py: u32,
    base: &grid_cell,
) {
    let (mut avail, mut cx) = (pl.completion_width, pl.cursor_x);
    for i in pl.completion_start..pr.complete_list.len() {
        if avail == 0 {
            break;
        }
        let text = &pr.complete_label(i).0;
        let width = pr.complete_label(i).1;
        if width == 0 {
            continue;
        }
        if !pl.completion_only {
            w.cursormove(cx as i32, py as i32);
            prompt_draw_space(w, base);
            cx += 1;
            avail -= 1;
            if avail == 0 {
                break;
            }
        }
        w.cursormove(cx as i32, py as i32);
        if width > avail {
            let (label, width) = prompt_trim_complete(text, avail);
            if width != 0 {
                w.draw_format(base, width, &label, 0);
            }
            break;
        }
        w.draw_format(base, width, text, 0);
        cx += width;
        avail -= width;
    }
}

/// Create the prompt format tree using the current input.
fn prompt_format_tree(pr: &prompt) -> FormatTree {
    let flags = if pr.client.is_some() {
        format_flags::FORMAT_STATUS
    } else {
        format_flags::empty()
    };
    let mut ft = prompt_format(pr, flags);
    let tmp = buffer_bytes(&pr.buffer);
    ft.add_bytes("prompt_input", &tmp);

    ft.add("prompt_flags", prompt_flags_to_string(pr.flags));
    ft.add("prompt_type", prompt_type_string(pr.type_));
    ft.add(
        "command_prompt",
        pr.flags.intersects(prompt_flags::PROMPT_COMMANDMODE) as i32,
    );
    ft
}

/// Expand prompt string using the current input.
fn prompt_expand1(pr: &prompt, ft: &mut FormatTree) -> Vec<u8> {
    let prompt = ft.expand_time(pr.string.to_bytes());
    ft.add_bytes("message", &prompt);
    ft.expand_time(pr.message_format.to_bytes())
}

/// Get the effective message style for the current prompt.
fn prompt_effective_style(pr: &prompt, ft: &FormatTree) -> style {
    let (s, gc) = if pr.flags.intersects(prompt_flags::PROMPT_COMMANDMODE) {
        (&pr.command_style_str, &pr.command_style)
    } else {
        (&pr.style_str, &pr.style)
    };

    let mut sy = style::ZERO;
    style_set(&mut sy, gc);
    let expanded = ft.expand_time(s.to_bytes());
    if style_parse(&mut sy, &GRID_DEFAULT_CELL, &expanded).is_err() {
        style_set(&mut sy, gc);
    }
    sy
}

/// Where the editable content of a prompt is in its area.
#[derive(Default)]
struct prompt_layout {
    content_x: u32,
    content_width: u32,

    label_width: u32,
    input_x: u32,
    cursor_x: u32,

    input_offset: u32,
    input_width: u32,
    /// The first match that is drawn, and the columns of the matches.
    completion_start: usize,
    completion_width: u32,
    /// The selected match fills the whole area: no label, no input and no space before it.
    completion_only: bool,
}

/// Work out where the editable prompt content appears: the layout, the expanded label and the
/// effective style.
fn prompt_layout(p: &prompt, ax: u32, aw: u32) -> (prompt_layout, Vec<u8>, style) {
    let mut pl = prompt_layout::default();

    let mut ft = prompt_format_tree(p);
    let sy = prompt_effective_style(p, &ft);
    let expanded = prompt_expand1(p, &mut ft);
    drop(ft);

    if aw == 0 {
        return (pl, expanded, sy);
    }

    // Leave room for the selected match or the first match that shows.
    let mut avail = aw;
    pl.label_width = format_width(&expanded);
    let selected = p.complete_index as usize;
    for i in selected.saturating_sub(1)..p.complete_list.len() {
        let mw = p.complete_label(i).1;
        if mw == 0 {
            continue;
        }
        if mw >= aw {
            pl.completion_only = true;
            pl.completion_start = i;
            (pl.content_width, pl.completion_width) = (aw, aw);
            (pl.input_x, pl.cursor_x, pl.content_x) = (ax, ax, ax);
            pl.label_width = 0;
            return (pl, expanded, sy);
        }
        avail -= mw;
        if pl.label_width >= avail {
            pl.label_width = avail - 1;
        }
        break;
    }
    pl.label_width = pl.label_width.min(avail);

    let input = prompt_display_buffer(p);
    let pcursor = buffer_width(&input, p.index);
    let pwidth = buffer_width(&input, input.len());

    avail -= pl.label_width;
    if avail == 0 {
        pl.input_offset = 0;
        pl.input_width = 0;
        pl.cursor_x = pl.label_width;
    } else {
        let (offset, mut width) = if pcursor >= avail {
            ((pcursor - avail) + 1, avail)
        } else {
            (0, pwidth)
        };
        if width > avail {
            width = avail;
        }

        pl.input_offset = offset;
        pl.input_width = width;
        pl.cursor_x = pl.label_width + pcursor - offset;
    }

    pl.content_width = pl.label_width + pl.input_width;
    // The cell of a cursor after the last character is part of the content.
    if p.index >= input.len() && pl.cursor_x == pl.content_width && pl.content_width < aw {
        pl.content_width += 1;
    }
    if !p.complete_list.is_empty() && pl.cursor_x < aw {
        avail = aw - pl.cursor_x;
        let mut width = 0;
        for i in 0..p.complete_list.len() {
            let mw = p.complete_label(i).1;
            if mw == 0 {
                continue;
            }
            // Start a new group of matches to keep the selection in sight.
            if i < selected && width + 1 + mw > avail {
                pl.completion_start = i;
                width = 0;
            }
            width += 1 + mw;
            if width >= avail && i + 1 >= selected {
                break;
            }
        }
        pl.completion_width = width.min(avail);
        let end = pl.cursor_x + pl.completion_width;
        if end > pl.content_width {
            pl.content_width = end;
        }
    }
    if pl.content_width > aw {
        pl.content_width = aw;
    }

    pl.content_x = match sy.align {
        style_align::STYLE_ALIGN_CENTRE | style_align::STYLE_ALIGN_ABSOLUTE_CENTRE => {
            ax + (aw - pl.content_width) / 2
        }
        style_align::STYLE_ALIGN_RIGHT => ax + aw - pl.content_width,
        _ => ax,
    };

    pl.input_x = pl.content_x + pl.label_width;
    pl.cursor_x += pl.content_x;
    (pl, expanded, sy)
}

/// The cursor style and colour of a prompt, in command mode or not.
fn prompt_cursor_of(pr: &prompt) -> (screen_cursor_style, mode_flag, i32) {
    if pr.flags.intersects(prompt_flags::PROMPT_COMMANDMODE) {
        (pr.command_cstyle, pr.command_cmode, pr.command_ccolour)
    } else {
        (pr.cstyle, pr.cmode, pr.ccolour)
    }
}

/// The cursor style, mode flags and cursor colour of a prompt. None if the prompt is gone.
pub fn prompt_default_cursor(id: PromptId) -> Option<(screen_cursor_style, mode_flag, i32)> {
    with_state(|st| st.prompts.with(id, prompt_cursor_of))
}

/// Draw prompt in the line `prompt_line`, in the columns that begin at `area_x` and are
/// `area_width` wide. `cursor_x` gets the column of the cursor of the prompt.
pub fn prompt_draw_to(
    id: PromptId,
    w: &mut impl PromptCanvas,
    cursor_x: &mut u32,
    area_x: u32,
    area_width: u32,
    prompt_line: u32,
) {
    // The prompt is copied: the layout calls the format code, and the table is not held.
    let Some(copy) = prompt_snapshot(id) else {
        return;
    };
    let (ax, py, aw) = (area_x, prompt_line, area_width);

    let (cstyle, cmode, ccolour) = prompt_cursor_of(&copy);
    w.set_default_cursor(cstyle, cmode, ccolour);

    let (pl, expanded, sy) = prompt_layout(&copy, ax, aw);
    let mut gc = sy.gc;
    *cursor_x = pl.cursor_x;

    w.cursormove(ax as i32, py as i32);
    if sy.fill != 8 {
        w.clearcharacter(aw, sy.fill as u32);
    }

    let p = &copy;
    let input = prompt_display_buffer(p);

    // C counts in u_int: a cursor left of the area is not in it.
    if p.index >= input.len() && pl.cursor_x.wrapping_sub(ax) < aw {
        w.cursormove(pl.cursor_x as i32, py as i32);
        prompt_draw_space(w, &gc);
    }

    if pl.content_width != 0 {
        w.cursormove(pl.content_x as i32, py as i32);
        if pl.label_width != 0 {
            w.draw_format(&gc, pl.label_width, &expanded, 0);
        }

        w.cursormove(pl.input_x as i32, py as i32);
        let mut width = 0;
        let mut rest: &[utf8_data] = &input;
        loop {
            let (used, cell) = utf8_cellwidth(rest);
            if used == 0 {
                break;
            }
            let (items, next) = rest.split_at(used);
            rest = next;
            if !prompt_redraw_cell(
                w,
                pl.input_offset,
                pl.input_width,
                &mut width,
                &mut gc,
                items,
                cell,
            ) {
                break;
            }
        }

        prompt_draw_complete(p, w, &pl, py, &gc);
    }
}

/// What a click is on in the completions: nothing of them (None), no match (Some(None)) or the
/// match at a place of the list. The click is `clicked` cells after the start of the completions
/// (a space before each label, but not for a label that fills the area), as `pl` draws them.
fn clicked_completion(pr: &prompt, clicked: u32, pl: &prompt_layout) -> Option<Option<usize>> {
    let width = pl.completion_width;
    if clicked >= width {
        return None;
    }

    let mut end = 0;
    for i in pl.completion_start..pr.complete_list.len() {
        let (text, label_width) = pr.complete_label(i);
        if *label_width == 0 {
            continue;
        }
        let start = end + u32::from(!pl.completion_only);
        end = start + label_width;
        if !(start..end).contains(&clicked) {
            continue;
        }
        // A label that is cut can end before the last column.
        if end > width && clicked - start >= prompt_trim_complete(text, width - start).1 {
            break;
        }
        return Some(Some(i));
    }
    Some(None)
}

/// The index of the item that a click at `target` cells from the start of the text puts the cursor
/// on: the first item that starts at or after it.
fn click_index(buffer: &[utf8_data], target: u32) -> usize {
    let mut width = 0;
    let mut idx = 0;
    while width < target {
        let (used, cell) = utf8_cellwidth(buffer.get(idx..).unwrap_or_default());
        if used == 0 {
            break;
        }
        idx += used;
        width += cell;
    }
    idx
}

impl prompt {
    /// Choose a completion from a mouse position: `x` is the position of the click, and `pl`
    /// says where the completions are.
    fn mouse_complete(
        &mut self,
        x: u32,
        pl: &prompt_layout,
        redraw: &mut bool,
    ) -> prompt_key_result {
        let not_handled = prompt_key_result::PROMPT_KEY_NOT_HANDLED;

        if x < pl.cursor_x {
            return not_handled;
        }
        match clicked_completion(self, x - pl.cursor_x, pl) {
            // Not on the completions.
            None => not_handled,
            // On no match: used, and nothing else.
            Some(None) => prompt_key_result::PROMPT_KEY_HANDLED,
            Some(Some(i)) => {
                self.accept_complete(i);
                *redraw = true;
                prompt_key_result::PROMPT_KEY_HANDLED
            }
        }
    }
}

/// Move the cursor in the prompt from a mouse position `x`; the prompt is drawn in the area that is
/// `aw` wide at `ax`. A click on a completion takes it.
pub fn prompt_mouse(
    id: PromptId,
    x: u32,
    ax: u32,
    aw: u32,
    redraw: &mut bool,
) -> prompt_key_result {
    use prompt_key_result::*;

    // The layout calls the format code, so it works on a copy; nothing changes the prompt before
    // the click is applied below.
    let Some(copy) = prompt_snapshot(id) else {
        return PROMPT_KEY_NOT_HANDLED;
    };
    if x < ax || x >= ax.saturating_add(aw) {
        return PROMPT_KEY_NOT_HANDLED;
    }

    let (pl, _, _) = prompt_layout(&copy, ax, aw);

    let input = prompt_display_buffer(&copy);
    let pwidth = buffer_width(&input, input.len());

    with_state(|st| {
        st.prompts.with_mut(id, |p| {
            let result = p.mouse_complete(x, &pl, redraw);
            if result != PROMPT_KEY_NOT_HANDLED {
                return result;
            }
            if pl.input_width == 0 {
                return PROMPT_KEY_HANDLED;
            }

            let target = if x <= pl.input_x {
                pl.input_offset
            } else {
                pl.input_offset + x - pl.input_x
            };
            let mut idx = click_index(&input, target.min(pwidth));
            // A click after the quote indicator is one item further in the buffer.
            if p.flags.intersects(prompt_flags::PROMPT_QUOTENEXT) && idx > p.index {
                idx -= 1;
            }
            // In command mode a click after the text goes to the last character.
            if p.flags.intersects(prompt_flags::PROMPT_COMMANDMODE)
                && idx != 0
                && idx >= p.buffer.len()
            {
                idx -= 1;
            }
            if idx == p.index {
                return PROMPT_KEY_HANDLED;
            }

            p.index = idx;
            p.clear_complete();
            *redraw = true;
            PROMPT_KEY_HANDLED
        })
    })
    .unwrap_or(PROMPT_KEY_NOT_HANDLED)
}

/// Fire the callback when done.
fn prompt_done(
    id: PromptId,
    c: Option<ClientId>,
    s: Option<&[u8]>,
    redraw: &mut bool,
) -> prompt_key_result {
    if prompt_fire_callback(id, c, s, prompt_key_result::PROMPT_KEY_CLOSE, Some(redraw)) {
        prompt_key_result::PROMPT_KEY_CLOSE
    } else {
        prompt_key_result::PROMPT_KEY_HANDLED
    }
}

/// Handle keys in prompt. `c` is passed to the callback. The prompt can be freed when this
/// returns (see `prompt_is_open`), and `redraw` is set when the prompt has to be drawn again.
pub fn prompt_key(
    id: PromptId,
    c: Option<ClientId>,
    key: key_code,
    redraw: &mut bool,
) -> prompt_key_result {
    use prompt_key_result::*;

    // Mark the prompt closed, if a callback did not free it.
    fn close(id: PromptId) {
        with_state(|st| st.prompts.with_mut(id, |p| p.closed = true));
    }

    // The edit of the text reads the paste buffers and the options, so it runs on a copy of the
    // prompt with no scope of the table open. Then the copy takes the place of the prompt in a
    // short scope (nothing else changes the prompt in between: the edit calls no callback), and the
    // old prompt drops outside the scope. The scope ends before the callbacks below: they can free
    // the prompt.
    let Some(mut edited) = with_state(|st| st.prompts.with(id, prompt::clone)) else {
        return PROMPT_KEY_NOT_HANDLED;
    };
    let step = edited.handle_key(key, redraw);
    let written = with_state(|st| st.prompts.with_mut(id, |p| std::mem::swap(p, &mut edited)));
    drop(edited);
    if written.is_none() {
        return PROMPT_KEY_NOT_HANDLED;
    }
    match step {
        Step::Return(result) => result,
        Step::KeyClose(ks) => {
            prompt_fire_callback(id, c, Some(&ks), PROMPT_KEY_CLOSE, None);
            close(id);
            PROMPT_KEY_CLOSE
        }
        Step::Numeric(s) => {
            prompt_fire_callback(id, c, Some(&s), PROMPT_KEY_CLOSE, None);
            close(id);
            PROMPT_KEY_NOT_HANDLED
        }
        Step::Move(s) => {
            if prompt_fire_callback(id, c, Some(&s), PROMPT_KEY_MOVE, None) {
                PROMPT_KEY_CLOSE
            } else {
                PROMPT_KEY_MOVE
            }
        }
        Step::Done(s) => prompt_done(id, c, s.as_deref(), redraw),
        Step::Single(s) => {
            let result = prompt_done(id, c, Some(&s), redraw);
            // The callback can free the prompt, or change the flags.
            *redraw = true;
            prompt_incremental_start(id, c);
            result
        }
        Step::Changed {
            incremental,
            result,
        } => {
            if let Some(cp) = incremental {
                prompt_fire_callback(id, c, Some(&cp), PROMPT_KEY_HANDLED, None);
            }
            result
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn make(text: &str, flags: prompt_flags, keys: modekey) -> prompt {
        let buffer = buffer_from(text.as_bytes());
        let gc = grid_cell::ZERO;
        prompt {
            client: None,
            string: CString::default(),
            index: buffer.len(),
            buffer,
            state: cmd_find_state::default(),
            last: None,
            handler: None,
            message_format: CString::default(),
            keys,
            word_separators: CString::new("-/").unwrap(),
            style: gc,
            command_style: gc,
            style_str: CString::default(),
            command_style_str: CString::default(),
            cstyle: screen_cursor_style::SCREEN_CURSOR_DEFAULT,
            command_cstyle: screen_cursor_style::SCREEN_CURSOR_DEFAULT,
            ccolour: -1,
            command_ccolour: -1,
            cmode: mode_flag::empty(),
            command_cmode: mode_flag::empty(),
            type_: prompt_type::PROMPT_TYPE_COMMAND,
            flags,
            closed: false,
            hindex: [0; PROMPT_NTYPES as usize],
            copied: None,
            completion_format: CString::default(),
            complete_list: Vec::new(),
            complete_offset: 0,
            complete_index: 0,
        }
    }

    /// The words of the stored matches.
    fn matches(p: &prompt) -> Vec<&[u8]> {
        p.complete_list.iter().map(|m| m.word.as_slice()).collect()
    }

    /// Put a prompt in the table, as `prompt_create` does.
    fn add_as(id: PromptId, pr: prompt) {
        with_state(|st| st.prompts.insert(id, Box::new(pr), 0));
    }

    /// Put a prompt in the table with a new ID.
    fn add(pr: prompt) -> PromptId {
        let id = take_next_prompt_id();
        add_as(id, pr);
        id
    }

    fn emacs(text: &str) -> prompt {
        make(text, prompt_flags::empty(), modekey::MODEKEY_EMACS)
    }

    fn vi(text: &str) -> prompt {
        make(text, prompt_flags::empty(), modekey::MODEKEY_VI)
    }

    /// Characters of more than one byte need a UTF-8 locale for their width.
    fn utf8_locale() {
        crate::libc::set_utf8_locale();
    }

    /// The key of a character of more than one byte: its UTF-8 character number.
    fn unicode_key(ch: &str) -> key_code {
        let ud = buffer_from(ch.as_bytes())[0];
        let (_, uc) = utf8_from_data(&ud);
        uc as key_code
    }

    fn press(p: &mut prompt, key: key_code) -> Step {
        p.handle_key(key, &mut false)
    }

    fn text(p: &prompt) -> String {
        String::from_utf8_lossy(&buffer_bytes(&p.buffer)).into_owned()
    }

    fn type_text(p: &mut prompt, s: &str) {
        for ch in s.chars() {
            press(p, ch as key_code);
        }
    }

    #[test]
    fn the_types_are_command_and_search() {
        assert_eq!(prompt_type("command"), prompt_type::PROMPT_TYPE_COMMAND);
        assert_eq!(prompt_type("search"), prompt_type::PROMPT_TYPE_SEARCH);
        for s in ["target", "window-target", "", "Command", "invalid"] {
            assert_eq!(prompt_type(s), prompt_type::PROMPT_TYPE_INVALID, "{s}");
        }
        assert_eq!(
            prompt_type_string(prompt_type::PROMPT_TYPE_SEARCH),
            "search"
        );
        assert_eq!(
            prompt_type_string(prompt_type::PROMPT_TYPE_INVALID),
            "invalid"
        );
    }

    #[test]
    fn flags_are_listed_by_name() {
        assert_eq!(prompt_flags_to_string(prompt_flags::empty()), "");
        let flags = prompt_flags::PROMPT_SINGLE
            | prompt_flags::PROMPT_COMMANDMODE
            | prompt_flags::PROMPT_ISPANE
            | prompt_flags::PROMPT_ISMODE;
        assert_eq!(
            prompt_flags_to_string(flags),
            "SINGLE,COMMANDMODE,ISPANE,ISMODE"
        );
    }

    #[test]
    fn text_is_typed_where_the_cursor_is() {
        utf8_locale();
        let mut p = emacs("");
        type_text(&mut p, "ac");
        press(&mut p, code::KEYC_LEFT);
        type_text(&mut p, "b");
        assert_eq!(text(&p), "abc");
        assert_eq!(p.index, 2);
        // A character of more than one byte.
        press(&mut p, unicode_key("é"));
        assert_eq!(text(&p), "abéc");
        assert_eq!(p.buffer[2].width, 1);
    }

    #[test]
    fn the_cursor_stops_at_the_ends() {
        let mut p = emacs("abc");
        press(&mut p, code::A_CTRL);
        assert_eq!(p.index, 0);
        press(&mut p, code::B_CTRL);
        press(&mut p, code::KEYC_LEFT);
        assert_eq!(p.index, 0);
        press(&mut p, code::E_CTRL);
        assert_eq!(p.index, 3);
        press(&mut p, code::F_CTRL);
        press(&mut p, code::KEYC_RIGHT);
        assert_eq!(p.index, 3);
        press(&mut p, code::KEYC_HOME);
        press(&mut p, code::KEYC_END);
        assert_eq!(p.index, 3);
    }

    #[test]
    fn delete_removes_the_character_at_the_cursor() {
        let mut p = emacs("abc");
        p.index = 2;
        press(&mut p, code::KEYC_DC);
        assert_eq!(text(&p), "ab");
        // At the end there is nothing to delete.
        press(&mut p, code::KEYC_DC);
        press(&mut p, code::D_CTRL);
        assert_eq!(text(&p), "ab");
        // Before the last character: C moves the terminator one place too far.
        p.index = 1;
        press(&mut p, code::D_CTRL);
        assert_eq!(text(&p), "a");
        assert_eq!(p.index, 1);
    }

    #[test]
    fn backspace_removes_the_character_before_the_cursor() {
        let mut p = emacs("abc");
        p.index = 2;
        press(&mut p, code::KEYC_BSPACE);
        assert_eq!(text(&p), "ac");
        assert_eq!(p.index, 1);
        press(&mut p, code::H_CTRL);
        press(&mut p, code::KEYC_BSPACE);
        assert_eq!(text(&p), "c");
        assert_eq!(p.index, 0);
        press(&mut p, code::KEYC_BSPACE);
        assert_eq!(text(&p), "c");
    }

    #[test]
    fn backspace_on_an_empty_prompt_leaves_it_with_the_flag() {
        let mut p = make("", prompt_flags::PROMPT_BSPACE_EXIT, modekey::MODEKEY_EMACS);
        assert!(matches!(press(&mut p, code::KEYC_BSPACE), Step::Done(None)));
        let mut p = make(
            "a",
            prompt_flags::PROMPT_BSPACE_EXIT,
            modekey::MODEKEY_EMACS,
        );
        assert!(!matches!(
            press(&mut p, code::KEYC_BSPACE),
            Step::Done(None)
        ));
    }

    #[test]
    fn kill_keys_cut_the_line() {
        let mut p = emacs("abcd");
        p.index = 2;
        press(&mut p, code::K_CTRL);
        assert_eq!(text(&p), "ab");
        // At the end of the text C-k changes nothing.
        press(&mut p, code::K_CTRL);
        assert_eq!(text(&p), "ab");
        press(&mut p, code::U_CTRL);
        assert_eq!(text(&p), "");
        assert_eq!(p.index, 0);
        press(&mut p, code::U_CTRL);
        press(&mut p, code::K_CTRL);
        assert_eq!(text(&p), "");
    }

    #[test]
    fn words_are_cut_and_pasted_back() {
        let mut p = emacs("foo bar");
        press(&mut p, code::W_CTRL);
        assert_eq!(text(&p), "foo ");
        press(&mut p, code::W_CTRL);
        assert_eq!(text(&p), "");
        // The text that was cut last comes back at the cursor.
        press(&mut p, code::Y_CTRL);
        assert_eq!(text(&p), "foo ");
        press(&mut p, code::A_CTRL);
        press(&mut p, code::Y_CTRL);
        assert_eq!(text(&p), "foo foo ");
        assert_eq!(p.index, 4);
        // C-w at the start cuts nothing.
        press(&mut p, code::A_CTRL);
        press(&mut p, code::W_CTRL);
        assert_eq!(text(&p), "foo foo ");
        assert!(p.copied.as_ref().unwrap().is_empty());
        // The separators of words are an extra border: "/" is a word of its own.
        let mut p = emacs("a/b");
        press(&mut p, code::W_CTRL);
        assert_eq!(text(&p), "a/");
    }

    #[test]
    fn transpose_swaps_the_two_characters_before_the_cursor() {
        let mut p = emacs("abc");
        press(&mut p, code::T_CTRL);
        assert_eq!(text(&p), "acb");
        // In the middle, the character at the cursor goes with the one before it.
        p.index = 1;
        press(&mut p, code::T_CTRL);
        assert_eq!(text(&p), "cab");
        assert_eq!(p.index, 2);
        let mut p = emacs("ab");
        p.index = 0;
        press(&mut p, code::T_CTRL);
        assert_eq!(text(&p), "ab");
        let mut p = emacs("");
        press(&mut p, code::T_CTRL);
        assert_eq!(text(&p), "");
    }

    #[test]
    fn emacs_word_motions() {
        let mut p = emacs("foo-bar  baz");
        p.index = 0;
        p.switch_key(code::F_META);
        assert_eq!(p.index, 3);
        p.switch_key(code::F_META);
        assert_eq!(p.index, 4);
        p.switch_key(code::F_META);
        assert_eq!(p.index, 7);
        p.switch_key(code::F_META);
        assert_eq!(p.index, 12);
        p.switch_key(code::F_META);
        assert_eq!(p.index, 12);
        p.switch_key(code::B_META);
        assert_eq!(p.index, 9);
        p.switch_key(code::B_META);
        assert_eq!(p.index, 4);
        p.switch_key(code::B_META);
        assert_eq!(p.index, 3);
        p.switch_key(code::B_META);
        assert_eq!(p.index, 0);
        p.switch_key(code::B_META);
        assert_eq!(p.index, 0);
    }

    #[test]
    fn vi_word_motions() {
        let mut p = vi("foo-bar  baz");
        p.index = 0;
        p.switch_key(code::W_VI);
        assert_eq!(p.index, 3);
        p.switch_key(code::W_VI);
        assert_eq!(p.index, 4);
        p.switch_key(code::W_VI);
        assert_eq!(p.index, 9);
        p.switch_key(code::W_VI);
        assert_eq!(p.index, 12);
        p.index = 0;
        p.switch_key(code::W_UPPER_VI);
        assert_eq!(p.index, 9);
        p.index = 0;
        p.switch_key(code::E_VI);
        assert_eq!(p.index, 2);
        p.switch_key(code::E_VI);
        assert_eq!(p.index, 3);
        p.switch_key(code::E_VI);
        assert_eq!(p.index, 6);
        p.index = 0;
        p.switch_key(code::E_UPPER_VI);
        assert_eq!(p.index, 6);
        p.switch_key(code::E_UPPER_VI);
        assert_eq!(p.index, 11);
        // At the last character the cursor goes to the end.
        p.switch_key(code::E_UPPER_VI);
        assert_eq!(p.index, 12);
        p.switch_key(code::E_UPPER_VI);
        assert_eq!(p.index, 12);
        p.index = 12;
        p.switch_key(code::B_UPPER_VI);
        assert_eq!(p.index, 9);
        p.switch_key(code::B_UPPER_VI);
        assert_eq!(p.index, 0);
    }

    #[test]
    fn word_motions_in_a_buffer_that_is_empty_or_blank() {
        for text in ["", " ", "   "] {
            for key in [
                code::F_META,
                code::B_META,
                code::W_VI,
                code::W_UPPER_VI,
                code::E_VI,
                code::E_UPPER_VI,
                code::B_UPPER_VI,
                code::W_CTRL,
            ] {
                for index in [0, text.len()] {
                    let mut p = vi(text);
                    p.index = index;
                    p.switch_key(key);
                    assert!(p.index <= text.len(), "'{text}' key {key:x} index {index}");
                }
            }
        }
    }

    #[test]
    fn a_word_is_replaced_by_its_completion() {
        let mut p = emacs("ls new-w");
        // A word after the first is completed too.
        assert!(p.complete(&[]));
        assert_eq!(text(&p), "ls new-window ");
        let mut p = emacs("new-w");
        assert!(p.complete(&[]));
        assert_eq!(text(&p), "new-window ");
        assert_eq!(p.index, 11);
        // The cursor in the middle of the word.
        let mut p = emacs("new-w");
        p.index = 3;
        assert!(p.complete(&[]));
        assert_eq!(text(&p), "new-window ");
        // A word of the command aliases.
        let mut p = emacs("fo");
        assert!(p.complete(&[b"foo=new-window", b"bar=x"]));
        assert_eq!(text(&p), "foo ");
    }

    #[test]
    fn matches_that_cannot_be_inserted_are_shown_after_the_text() {
        let mut p = emacs("kill-");
        assert!(!p.complete(&[]));
        let want: [&[u8]; 4] = [
            b"kill-pane",
            b"kill-server",
            b"kill-session",
            b"kill-window",
        ];
        assert_eq!(matches(&p), want);
        // The next key drops them.
        press(&mut p, 'x' as key_code);
        assert!(p.complete_list.is_empty() && p.complete_index == 0);
        // Names with a common prefix get that prefix when it is longer than the word, and their
        // list at once.
        let mut p = emacs("new");
        assert!(p.complete(&[]));
        assert_eq!(text(&p), "new-");
        assert!(!p.complete_list.is_empty());
        // With the cursor before the end there is no list.
        let mut p = emacs("kill- x");
        p.index = 5;
        assert!(!p.complete(&[]));
        assert!(p.complete_list.is_empty());
    }

    #[test]
    fn tab_goes_through_the_matches_and_enter_takes_one() {
        let mut p = emacs("x; kill-");
        p.completion_format = c"#{completion_suffix}".into();
        // The first Tab reads the command aliases of the server, which a unit test has not.
        assert!(!p.complete(&[]));
        for (key, index) in [
            (code::TAB, 1),
            (code::TAB, 2),
            (code::KEYC_BTAB, 1),
            (code::KEYC_BTAB, 4),
            (code::TAB, 1),
        ] {
            press(&mut p, key);
            assert_eq!(p.complete_index, index);
        }
        press(&mut p, code::CR);
        assert_eq!(text(&p), "x; kill-pane ");
        assert!(p.complete_list.is_empty() && p.complete_index == 0);
    }

    #[test]
    fn there_is_nothing_to_complete_in_an_empty_or_blank_prompt() {
        for (text, index) in [
            ("", 0),
            ("  ", 0),
            ("  ", 1),
            ("  ", 2),
            (" a", 0),
            ("a ", 2),
        ] {
            let mut p = emacs(text);
            p.index = index;
            assert!(!p.complete(&[]), "'{text}' {index}");
            assert_eq!(self::text(&p), text);
        }
        // A search prompt has no completion.
        let mut p = emacs("new-w");
        p.type_ = prompt_type::PROMPT_TYPE_SEARCH;
        assert!(!p.complete(&[]));
        // A word of more than 63 bytes is not completed.
        let mut p = emacs(&"n".repeat(64));
        assert!(!p.complete(&[]));
        assert_eq!(p.buffer.len(), 64);
    }

    #[test]
    fn a_word_is_replaced_with_a_given_text() {
        let mut p = emacs("");
        p.replace_word(0, 0, b"abc ");
        assert_eq!(text(&p), "abc ");
        let mut p = emacs("ne foo");
        p.replace_word(0, 2, b"new-window ");
        assert_eq!(text(&p), "new-window  foo");
        assert_eq!(p.index, 11);
        // Each character of the text is an item.
        utf8_locale();
        let mut p = emacs("");
        p.replace_word(0, 0, "é".as_bytes());
        assert_eq!(p.buffer.len(), 1);
        assert_eq!(p.index, 1);
        assert_eq!(text(&p), "é");
    }

    #[test]
    fn completion_lists_have_no_duplicates_and_a_common_prefix_on_a_character() {
        let mut list = Vec::new();
        complete_add(&mut list, b"a");
        complete_add(&mut list, b"b");
        complete_add(&mut list, b"a");
        let list: Vec<String> = list
            .iter()
            .map(|name| String::from_utf8_lossy(name).into_owned())
            .collect();
        assert_eq!(list, ["a", "b"]);
        let prefix = |items: &[&str]| {
            let items: Vec<Vec<u8>> = items.iter().map(|name| name.as_bytes().to_vec()).collect();
            String::from_utf8(complete_prefix(&items, 0)).unwrap()
        };
        assert_eq!(prefix(&["new-window", "new-session"]), "new-");
        assert_eq!(prefix(&["list-keys"]), "list-keys");
        assert_eq!(prefix(&[]), "");
        assert_eq!(prefix(&["a", "b"]), "");
        // The common bytes of two names can end inside a character: the prefix ends before it.
        assert_eq!(prefix(&["xa-é", "xa-è"]), "xa-");
        assert_eq!(prefix(&["é", "è"]), "");
        assert_eq!(prefix(&["éa", "éb"]), "é");
    }

    #[test]
    fn a_word_and_a_name_with_bytes_that_are_not_utf_8_match_as_they_are() {
        utf8_locale();
        let aliases: [&[u8]; 3] = [b"a\x80y=x", b"q\xe9z=y", b"q\xe9w=y"];
        assert_eq!(
            complete_commands(b"a\x80", &aliases, true),
            [b"a\x80y".to_vec()]
        );
        assert_eq!(
            complete_commands(b"a\xef", &aliases, true),
            Vec::<Vec<u8>>::new()
        );
        let complete = |word: &[u8]| {
            let mut p = emacs("");
            p.buffer = buffer_from(word);
            p.index = p.buffer.len();
            assert!(p.complete(&aliases));
            buffer_bytes(&p.buffer)
        };
        assert_eq!(complete(b"a\x80"), b"a\x80y ");
        // The common start of two names is cut as bytes.
        assert_eq!(complete(b"q"), b"q\xe9");
        // The list of the matches keeps the bytes.
        let mut p = emacs("");
        p.buffer = buffer_from(b"q\xe9");
        p.index = p.buffer.len();
        assert!(!p.complete(&aliases));
        assert_eq!(matches(&p), [&b"q\xe9w"[..], b"q\xe9z"]);
    }

    #[test]
    fn the_name_of_a_command_alias_is_cut_by_bytes() {
        let aliases: [&[u8]; 3] = ["é=x".as_bytes(), "noequals".as_bytes(), "ab=cd".as_bytes()];
        let names = |word: &str| -> Vec<String> {
            complete_commands(word.as_bytes(), &aliases, true)
                .iter()
                .map(|name| String::from_utf8_lossy(name).into_owned())
                .collect()
        };
        let list = names("");
        assert!(list.contains(&"é".to_string()));
        assert!(list.contains(&"ab".to_string()));
        assert!(!list.iter().any(|s| s.starts_with("noequals")));
        assert_eq!(names("a"), ["attach-session", "ab"]);
    }

    #[test]
    fn items_and_bytes() {
        utf8_locale();
        // A byte that is not UTF-8 is an item of its own and comes back as it was.
        let items = buffer_from(b"a\xffb\xc3");
        assert_eq!(items.len(), 4);
        assert_eq!(buffer_bytes(&items), b"a\xffb\xc3");
        // The text of a buffer ends at the first NUL, as a C string.
        let mut items = buffer_from(b"ab");
        items.insert(1, item(0));
        assert_eq!(buffer_bytes(&items), b"a");
        assert_eq!(buffer_bytes(&[]), b"");
        assert_eq!(buffer_from(b"a\0b").len(), 1);
        assert_eq!(
            buffer_bytes(&buffer_from("aé世b".as_bytes())),
            "aé世b".as_bytes()
        );
        assert_eq!(buffer_width(&buffer_from("aé世".as_bytes()), 3), 4);
        assert_eq!(buffer_width(&buffer_from("aé世".as_bytes()), 2), 2);
        assert_eq!(buffer_width(&[], 5), 0);
    }

    #[test]
    fn a_key_with_no_character_adds_nothing() {
        let mut p = emacs("ab");
        // A byte of 0x80 or more that starts no character, the keys of a mouse, a function key.
        for key in [
            0x80,
            0xff,
            keyc::KEYC_F1 as key_code,
            keyc::KEYC_MOUSE as key_code,
        ] {
            assert!(matches!(
                press(&mut p, key),
                Step::Return(prompt_key_result::PROMPT_KEY_HANDLED)
            ));
        }
        assert_eq!(text(&p), "ab");
        assert_eq!(p.buffer.len(), 2);
    }

    #[test]
    fn a_control_key_is_typed_as_two_cells_after_c_v() {
        let mut p = emacs("");
        press(&mut p, code::V_CTRL);
        assert!(p.flags.intersects(prompt_flags::PROMPT_QUOTENEXT));
        press(&mut p, 'a' as key_code | KEYC_CTRL);
        assert_eq!(p.buffer[0].data[0], 1);
        assert_eq!(p.buffer[0].width, 2);
        assert!(!p.flags.intersects(prompt_flags::PROMPT_QUOTENEXT));
        // An escape and a delete.
        press(&mut p, code::V_CTRL);
        press(&mut p, code::KEYC_BSPACE);
        assert_eq!(p.buffer[1].data[0], 0x7f);
        assert_eq!(p.buffer[1].width, 2);
        // A key that is not a character is dropped, the mode is left.
        press(&mut p, code::V_CTRL);
        press(&mut p, keyc::KEYC_UP as key_code);
        assert!(!p.flags.intersects(prompt_flags::PROMPT_QUOTENEXT) || p.buffer.len() == 2);
    }

    #[test]
    fn a_single_prompt_is_done_with_its_character() {
        let mut p = make("", prompt_flags::PROMPT_SINGLE, modekey::MODEKEY_EMACS);
        match press(&mut p, 'y' as key_code) {
            Step::Single(s) => assert_eq!(s, b"y"),
            _ => panic!("not done"),
        }
        // More than one character closes it with no text.
        let mut p = make("a", prompt_flags::PROMPT_SINGLE, modekey::MODEKEY_EMACS);
        assert!(matches!(
            press(&mut p, 'b' as key_code),
            Step::Changed {
                result: prompt_key_result::PROMPT_KEY_CLOSE,
                ..
            }
        ));
        assert!(p.closed);
    }

    #[test]
    fn a_numeric_prompt_takes_digits_only() {
        let mut p = make("", prompt_flags::PROMPT_NUMERIC, modekey::MODEKEY_EMACS);
        type_text(&mut p, "12");
        assert_eq!(text(&p), "12");
        match press(&mut p, 'x' as key_code) {
            Step::Numeric(s) => assert_eq!(s, b"12"),
            _ => panic!("not done"),
        }
        // The digits of the keypad count.
        let mut p = make("", prompt_flags::PROMPT_NUMERIC, modekey::MODEKEY_EMACS);
        press(&mut p, keyc::KEYC_KP_SEVEN as key_code);
        assert_eq!(text(&p), "7");
    }

    #[test]
    fn an_incremental_prompt_sends_the_text_with_a_prefix() {
        let mut p = make("", prompt_flags::PROMPT_INCREMENTAL, modekey::MODEKEY_EMACS);
        p.last = Some(CString::new("old").unwrap());
        match press(&mut p, 'a' as key_code) {
            Step::Changed { incremental, .. } => assert_eq!(incremental.unwrap(), b"=a"),
            _ => panic!("no change"),
        }
        match press(&mut p, code::R_CTRL) {
            Step::Changed { incremental, .. } => assert_eq!(incremental.unwrap(), b"-a"),
            _ => panic!("no change"),
        }
        match press(&mut p, code::S_CTRL) {
            Step::Changed { incremental, .. } => assert_eq!(incremental.unwrap(), b"+a"),
            _ => panic!("no change"),
        }
        // With no text the last search comes back.
        press(&mut p, code::U_CTRL);
        match press(&mut p, code::S_CTRL) {
            Step::Changed { incremental, .. } => assert_eq!(incremental.unwrap(), b"=old"),
            _ => panic!("no change"),
        }
        assert_eq!(text(&p), "old");
        // The keys of movement are for the owner.
        for key in [
            code::KEYC_UP,
            code::KEYC_DOWN,
            code::KEYC_LEFT,
            code::KEYC_RIGHT,
            code::KEYC_PPAGE,
            code::KEYC_NPAGE,
        ] {
            assert!(matches!(press(&mut p, key), Step::Move(_)));
        }
        // Without the flag the keys R and S do nothing.
        let mut p = emacs("a");
        assert!(matches!(
            press(&mut p, code::R_CTRL),
            Step::Return(prompt_key_result::PROMPT_KEY_HANDLED)
        ));
    }

    #[test]
    fn arrows_edit_the_text_when_the_prompt_asks_for_it() {
        let flags = prompt_flags::PROMPT_INCREMENTAL | prompt_flags::PROMPT_EDITARROWS;
        let mut p = make("ab", flags, modekey::MODEKEY_EMACS);
        // The keys for a line or a page are still for the owner.
        for key in [
            code::KEYC_UP,
            code::KEYC_DOWN,
            code::KEYC_PPAGE,
            code::KEYC_NPAGE,
        ] {
            assert!(matches!(press(&mut p, key), Step::Move(_)));
        }
        // Left and Right move the cursor in the text, which the owner sees as a change only when
        // a character is typed.
        assert!(matches!(
            press(&mut p, code::KEYC_LEFT),
            Step::Return(prompt_key_result::PROMPT_KEY_HANDLED)
        ));
        assert_eq!(p.index, 1);
        assert!(matches!(
            press(&mut p, 'X' as key_code),
            Step::Changed { .. }
        ));
        assert_eq!(text(&p), "aXb");
        assert!(matches!(
            press(&mut p, code::KEYC_RIGHT),
            Step::Return(prompt_key_result::PROMPT_KEY_HANDLED)
        ));
        assert_eq!(p.index, 3);
        // Without the flag they are for the owner.
        let mut p = make(
            "ab",
            prompt_flags::PROMPT_INCREMENTAL,
            modekey::MODEKEY_EMACS,
        );
        assert!(matches!(press(&mut p, code::KEYC_LEFT), Step::Move(_)));
        assert_eq!(p.index, 2);
    }

    #[test]
    fn vi_command_mode_and_back() {
        let mut p = vi("abc");
        // Escape goes to the command mode and one place left.
        assert!(matches!(
            press(&mut p, code::ESC),
            Step::Return(prompt_key_result::PROMPT_KEY_HANDLED)
        ));
        assert!(p.flags.intersects(prompt_flags::PROMPT_COMMANDMODE));
        assert_eq!(p.index, 2);
        press(&mut p, code::H);
        assert_eq!(p.index, 1);
        press(&mut p, code::L);
        press(&mut p, code::ZERO);
        assert_eq!(p.index, 0);
        press(&mut p, code::DOLLAR);
        // The cursor stays on the last character, and x cuts it.
        assert_eq!(p.index, 2);
        press(&mut p, code::X);
        assert_eq!((text(&p).as_str(), p.index), ("ab", 1));
        press(&mut p, code::ZERO);
        press(&mut p, code::X);
        assert_eq!(text(&p), "b");
        // A key that is not a command is dropped.
        press(&mut p, 'z' as key_code);
        assert_eq!(text(&p), "b");
        // D cuts to the end, i leaves the mode.
        press(&mut p, code::D_UPPER);
        assert_eq!(text(&p), "");
        press(&mut p, code::I);
        assert!(!p.flags.intersects(prompt_flags::PROMPT_COMMANDMODE));
        type_text(&mut p, "bx");
        assert_eq!(text(&p), "bx");
        // C-u in insert mode, S in command mode clear the line.
        press(&mut p, code::U_CTRL);
        assert_eq!(text(&p), "");
        type_text(&mut p, "ab");
        press(&mut p, code::ESC);
        press(&mut p, code::S_UPPER);
        assert_eq!(text(&p), "");
        assert!(!p.flags.intersects(prompt_flags::PROMPT_COMMANDMODE));
        // The keys A, I, C, s and a leave the mode and move or cut.
        type_text(&mut p, "abc");
        press(&mut p, code::ESC);
        press(&mut p, code::I_UPPER);
        assert_eq!(
            (
                p.index,
                p.flags.intersects(prompt_flags::PROMPT_COMMANDMODE)
            ),
            (0, false)
        );
        press(&mut p, code::ESC);
        press(&mut p, code::A_UPPER);
        assert_eq!(
            (
                p.index,
                p.flags.intersects(prompt_flags::PROMPT_COMMANDMODE)
            ),
            (3, false)
        );
        press(&mut p, code::ESC);
        press(&mut p, code::A);
        assert_eq!(text(&p), "abc");
        assert!(!p.flags.intersects(prompt_flags::PROMPT_COMMANDMODE));
    }

    #[test]
    fn history_walks_back_and_forth() {
        let mut p = emacs("typed");
        p.type_ = prompt_type::PROMPT_TYPE_SEARCH;
        add_to(b"one", prompt_type::PROMPT_TYPE_SEARCH, 10);
        add_to(b"two", prompt_type::PROMPT_TYPE_SEARCH, 10);
        press(&mut p, code::KEYC_UP);
        assert_eq!(text(&p), "two");
        press(&mut p, code::P_CTRL);
        assert_eq!(text(&p), "one");
        // At the oldest line the key does nothing.
        press(&mut p, code::KEYC_UP);
        assert_eq!(text(&p), "one");
        press(&mut p, code::KEYC_DOWN);
        assert_eq!(text(&p), "two");
        press(&mut p, code::N_CTRL);
        assert_eq!(text(&p), "");
        assert_eq!(p.index, 0);
        // Keys that are not in the history of the type.
        p.type_ = prompt_type::PROMPT_TYPE_COMMAND;
        press(&mut p, code::KEYC_UP);
        assert_eq!(text(&p), "");
    }

    #[test]
    fn a_line_of_the_history_that_is_not_utf8_is_a_line() {
        let mut p = emacs("");
        p.type_ = prompt_type::PROMPT_TYPE_SEARCH;
        add_to(b"a\xffb", prompt_type::PROMPT_TYPE_SEARCH, 10);
        press(&mut p, code::KEYC_UP);
        assert_eq!(p.buffer.len(), 3);
        assert_eq!(buffer_bytes(&p.buffer), b"a\xffb");
    }

    #[test]
    fn paste_stops_at_a_control_character_and_keeps_characters() {
        utf8_locale();
        let items = parse_paste("ab\tcd".as_bytes());
        assert_eq!(buffer_bytes(&items), b"ab");
        assert_eq!(
            buffer_bytes(&parse_paste("aé世b".as_bytes())),
            "aé世b".as_bytes()
        );
        // A byte that starts no character ends the text; so does an incomplete character.
        assert_eq!(buffer_bytes(&parse_paste(b"ab\xffcd")), b"ab");
        assert_eq!(buffer_bytes(&parse_paste(b"ab\xc3")), b"ab");
        assert_eq!(buffer_bytes(&parse_paste(b"ab\xc3(")), b"ab");
        assert_eq!(buffer_bytes(&parse_paste(b"\x7f")), b"");
        assert!(parse_paste(b"").is_empty());
        // A long text is as long as it is.
        assert_eq!(parse_paste(&vec![b'x'; 8000]).len(), 8000);
    }

    #[test]
    fn a_long_line_is_typed_and_edited() {
        let mut p = emacs("");
        for _ in 0..8000 {
            press(&mut p, 'a' as key_code);
        }
        assert_eq!(p.buffer.len(), 8000);
        press(&mut p, code::A_CTRL);
        press(&mut p, code::F_META);
        assert_eq!(p.index, 8000);
        press(&mut p, code::W_CTRL);
        assert!(p.buffer.is_empty());
        assert_eq!(p.copied.as_ref().unwrap().len(), 8000);
        press(&mut p, code::Y_CTRL);
        assert_eq!(p.buffer.len(), 8000);
    }

    #[test]
    fn a_click_puts_the_cursor_on_the_item_at_the_cell() {
        utf8_locale();
        // a, e acute and b are one cell wide, the CJK character is two.
        let items = buffer_from("a\u{e9}\u{4e16}b".as_bytes());
        let at = |target| click_index(&items, target);
        assert_eq!(
            [at(0), at(1), at(2), at(3), at(4), at(5), at(50)],
            [0, 1, 2, 3, 3, 4, 4]
        );
        assert_eq!(click_index(&[], 7), 0);
    }

    #[test]
    fn a_click_on_the_completions() {
        utf8_locale();
        let mut p = emacs("");
        p.complete_list = [("new-pane", 8), ("", 0), ("new-window", 10)]
            .map(|(name, width)| Completion {
                word: name.into(),
                labels: [(name.into(), width), (name.into(), width)],
            })
            .into();
        // The text is " new-pane new-window": a space before each name that has a label.
        let at = |clicked, avail: u32| {
            let pl = prompt_layout {
                completion_width: avail.min(20),
                ..prompt_layout::default()
            };
            clicked_completion(&p, clicked, &pl)
        };
        assert_eq!(at(0, 80), Some(None));
        assert_eq!(at(1, 80), Some(Some(0)));
        assert_eq!(at(8, 80), Some(Some(0)));
        assert_eq!(at(9, 80), Some(None));
        assert_eq!(at(10, 80), Some(Some(2)));
        assert_eq!(at(19, 80), Some(Some(2)));
        assert_eq!(at(20, 80), None);
        // Only the part that is drawn counts.
        assert_eq!(at(4, 5), Some(Some(0)));
        assert_eq!(at(5, 5), None);
        assert_eq!(at(0, 0), None);
    }

    #[test]
    fn a_click_on_a_completion_takes_it() {
        let mut p = emacs("new-");
        let list = vec![b"new-pane".to_vec(), b"new-window".to_vec()];
        p.completion_format = c"#{completion_prefix}#{completion_suffix}".into();
        p.store_complete(list, b"new-");
        let mut redraw = false;
        // The completions start in column 4 and are all drawn.
        let pl = prompt_layout {
            cursor_x: 4,
            completion_width: 20,
            ..prompt_layout::default()
        };
        let handled = prompt_key_result::PROMPT_KEY_HANDLED;
        let not_handled = prompt_key_result::PROMPT_KEY_NOT_HANDLED;
        // Before the completions and on the text.
        assert_eq!(p.mouse_complete(3, &pl, &mut redraw), not_handled);
        // On a space.
        assert_eq!(p.mouse_complete(4, &pl, &mut redraw), handled);
        assert!(!redraw && text(&p) == "new-");
        // Past the end of the completions.
        assert_eq!(p.mouse_complete(60, &pl, &mut redraw), not_handled);
        // On the second name.
        assert_eq!(p.mouse_complete(4 + 12, &pl, &mut redraw), handled);
        assert!(redraw);
        assert_eq!(text(&p), "new-window ");
        assert!(p.complete_list.is_empty());
    }

    #[test]
    fn the_index_is_kept_in_the_buffer() {
        let mut p = emacs("ab");
        p.index = 50;
        press(&mut p, code::KEYC_BSPACE);
        assert_eq!(text(&p), "a");
        assert_eq!(p.index, 1);
    }

    /// A handler for the tests: `input` is what a call does, and `drops` counts the drops of the
    /// handler (the free callback).
    struct TestHandler {
        input: Box<dyn Fn() -> prompt_result>,
        drops: std::rc::Rc<std::cell::Cell<u32>>,
    }

    impl PromptHandler for TestHandler {
        fn input(
            &self,
            _: Option<ClientId>,
            _: Option<&[u8]>,
            _: prompt_key_result,
        ) -> prompt_result {
            (self.input)()
        }
    }

    impl Drop for TestHandler {
        fn drop(&mut self) {
            self.drops.set(self.drops.get() + 1);
        }
    }

    /// Give the prompt a handler, and the count of its drops.
    fn handled(
        pr: &mut prompt,
        input: impl Fn() -> prompt_result + 'static,
    ) -> std::rc::Rc<std::cell::Cell<u32>> {
        let drops = std::rc::Rc::new(std::cell::Cell::new(0));
        pr.handler = Some(Rc::new(TestHandler {
            input: Box::new(input),
            drops: drops.clone(),
        }));
        drops
    }

    #[test]
    fn a_callback_can_free_the_prompt() {
        for (flags, key) in [
            (prompt_flags::empty(), code::CR),
            (prompt_flags::PROMPT_SINGLE, 'y' as key_code),
            (prompt_flags::PROMPT_NUMERIC, 'x' as key_code),
            (prompt_flags::PROMPT_INCREMENTAL, 'x' as key_code),
            (prompt_flags::PROMPT_INCREMENTAL, code::KEYC_UP),
            (
                prompt_flags::PROMPT_SINGLE | prompt_flags::PROMPT_INCREMENTAL,
                'y' as key_code,
            ),
        ] {
            // The history is global to the thread: no line is added for an empty text.
            let mut pr = make("", flags, modekey::MODEKEY_EMACS);
            let id = take_next_prompt_id();
            handled(&mut pr, move || {
                prompt_free(id);
                prompt_result::PROMPT_CONTINUE
            });
            add_as(id, pr);
            let mut redraw = false;
            prompt_key(id, None, key, &mut redraw);
            assert!(!prompt_is_open(id), "{:x} {key:x}", flags.bits());
        }
    }

    #[test]
    fn the_free_callback_runs_once_when_the_prompt_goes() {
        let mut pr = make("", prompt_flags::empty(), modekey::MODEKEY_EMACS);
        let count = handled(&mut pr, || prompt_result::PROMPT_CONTINUE);
        let id = add(pr);
        assert!(prompt_is_open(id));
        prompt_free(id);
        assert!(!prompt_is_open(id));
        // A prompt that is gone has nothing to free.
        prompt_free(id);
        assert_eq!(count.get(), 1);
    }

    #[test]
    fn a_prompt_that_stays_open_is_not_closed() {
        let mut pr = make("", prompt_flags::empty(), modekey::MODEKEY_EMACS);
        handled(&mut pr, || prompt_result::PROMPT_CONTINUE);
        let id = add(pr);
        let mut redraw = false;
        assert!(
            prompt_key(id, None, 'a' as key_code, &mut redraw)
                == prompt_key_result::PROMPT_KEY_HANDLED
        );
        assert!(redraw && !prompt_closed(id));
        // Enter calls the callback; it keeps the prompt open. (The text is empty: a line for
        // the history needs the options.)
        prompt_key(id, None, code::U_CTRL, &mut redraw);
        assert!(
            prompt_key(id, None, code::CR, &mut redraw) == prompt_key_result::PROMPT_KEY_HANDLED
        );
        assert!(!prompt_closed(id));
        prompt_free(id);
    }
}
