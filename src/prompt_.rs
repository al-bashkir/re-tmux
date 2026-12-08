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

use std::ffi::{CStr, CString};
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

/// What to create a prompt from. The strings are C strings that only have to live until the call.
pub struct prompt_create_data {
    pub fs: *mut cmd_find_state,
    pub prompt: *const u8,
    pub input: *const u8,
    pub type_: prompt_type,
    pub flags: prompt_flags,

    pub style: grid_cell,
    pub command_style: grid_cell,
    pub style_str: *const u8,
    pub command_style_str: *const u8,
    pub cstyle: screen_cursor_style,
    pub command_cstyle: screen_cursor_style,
    pub ccolour: i32,
    pub command_ccolour: i32,
    pub cmode: mode_flag,
    pub command_cmode: mode_flag,
    pub message_format: *const u8,
    pub keys: modekey,
    pub word_separators: *const u8,

    /// The owner of the prompt: it gets the input, and its drop is the free callback. None: the
    /// prompt closes at the first input.
    pub handler: Option<Rc<dyn PromptHandler>>,
}

impl prompt_create_data {
    pub fn new() -> Self {
        Self {
            fs: null_mut(),
            prompt: null(),
            input: null(),
            type_: prompt_type::default(),
            flags: prompt_flags::empty(),
            style: GRID_DEFAULT_CELL,
            command_style: GRID_DEFAULT_CELL,
            style_str: null(),
            command_style_str: null(),
            cstyle: screen_cursor_style::SCREEN_CURSOR_DEFAULT,
            command_cstyle: screen_cursor_style::SCREEN_CURSOR_DEFAULT,
            ccolour: 0,
            command_ccolour: 0,
            cmode: mode_flag::empty(),
            command_cmode: mode_flag::empty(),
            message_format: null(),
            keys: modekey::MODEKEY_EMACS,
            word_separators: null(),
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

/// A handler for the callbacks of C style that the modes still use (adapter for the mode tree and
/// the switch mode): the input function gets the pointer of the data, and the free function runs
/// when the handler drops.
pub struct RawPromptHandler {
    input: Box<dyn Fn(*mut client, *const u8, prompt_key_result) -> prompt_result>,
    free: Option<Box<dyn FnOnce()>>,
}

impl RawPromptHandler {
    /// A handler from the functions and the data of a host. Without data (null), the input closes
    /// the prompt and nothing is freed, as the prompt did when it had no data. `new` is the name
    /// of a function that makes a `Self`: this one gives the handler as a trait object.
    ///
    /// # Safety
    /// `data` is null, or `inputcb` and `freecb` can be called with it until the handler drops,
    /// and `freecb` is the last use of it.
    pub unsafe fn wrap<T: 'static>(
        inputcb: unsafe fn(*mut client, NonNull<T>, *const u8, prompt_key_result) -> prompt_result,
        freecb: unsafe fn(NonNull<T>),
        data: *mut T,
    ) -> Rc<dyn PromptHandler> {
        let data = NonNull::new(data);
        Rc::new(Self {
            input: Box::new(move |c, text, key| match data {
                // SAFETY: as the caller of `new` says.
                Some(data) => unsafe { inputcb(c, data, text, key) },
                None => prompt_result::PROMPT_CLOSE,
            }),
            free: data.map(|data| {
                // SAFETY: as the caller of `new` says.
                Box::new(move || unsafe { freecb(data) }) as Box<dyn FnOnce()>
            }),
        })
    }
}

impl PromptHandler for RawPromptHandler {
    fn input(
        &self,
        client: Option<ClientId>,
        text: Option<&[u8]>,
        key: prompt_key_result,
    ) -> prompt_result {
        let c = client.map_or(null_mut(), client_ptr_any);
        let text = text.map(cstring);
        (self.input)(c, text.as_ref().map_or(null(), |s| s.as_ptr().cast()), key)
    }
}

impl Drop for RawPromptHandler {
    fn drop(&mut self) {
        if let Some(free) = self.free.take() {
            free();
        }
    }
}

/// Where and how to draw a prompt.
pub struct prompt_draw_data {
    pub ctx: *mut screen_write_ctx,
    pub cursor_x: *mut u32,

    pub area_x: u32,
    pub area_width: u32,
    pub prompt_line: u32,
}

pub struct prompt {
    id: PromptId,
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

    complete_list: Vec<String>,
    complete_display: Option<String>,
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
    // SAFETY: utf8_set writes the whole item.
    unsafe {
        let mut ud: utf8_data = zeroed();
        utf8_set(&mut ud, b);
        ud
    }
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
    buffer.iter().take(n).map(|ud| u32::from(ud.width)).sum()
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
        // SAFETY: utf8_open and utf8_append only write to the item.
        unsafe {
            let mut ud: utf8_data = zeroed();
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
        }
        if data[i] <= 31 || data[i] >= 127 {
            break;
        }
        out.push(item(data[i]));
        i += 1;
    }
    out
}

/// Find the longest prefix of the names.
fn complete_prefix(list: &[String]) -> String {
    let Some(first) = list.first() else {
        return String::new();
    };
    let mut prefix_len = first.len();
    for item in &list[1..] {
        let common = first
            .bytes()
            .zip(item.bytes())
            .take_while(|(a, b)| a == b)
            .count();
        prefix_len = prefix_len.min(common);
    }

    // The common bytes can end inside a UTF-8 character (C copies the bytes as they are).
    while !first.is_char_boundary(prefix_len) {
        prefix_len -= 1;
    }
    first[..prefix_len].to_string()
}

/// Add to the list of the names if it is not in it.
fn complete_add(list: &mut Vec<String>, s: &str) {
    if !list.iter().any(|item| item == s) {
        list.push(s.to_string());
    }
}

/// Build the list of the commands (the names in the table and the command aliases) that start
/// with the word. A command alias is its name up to the "=".
fn complete_commands(s: &str, aliases: &[&[u8]]) -> Vec<String> {
    let mut list = Vec::new();
    for cmdent in CMD_TABLE {
        if cmdent.name.starts_with(s) {
            complete_add(&mut list, cmdent.name);
        }
    }
    for value in aliases {
        let Some(valuelen) = value.iter().position(|&b| b == b'=') else {
            continue;
        };
        if s.len() > valuelen || !value.starts_with(s.as_bytes()) {
            continue;
        }
        complete_add(&mut list, &String::from_utf8_lossy(&value[..valuelen]));
    }
    list
}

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
        self.complete_display = None;
    }

    /// Store the match list for inline display and build the string that is drawn after the
    /// text: a leading space, then the matches separated by spaces.
    fn store_complete(&mut self, list: Vec<String>) {
        self.complete_display = Some(list.iter().map(|s| format!(" {s}")).collect());
        self.complete_list = list;
    }

    /// Complete the word. Returns the text to insert when a unique match or a longer common prefix
    /// is available. Otherwise it stores the match list for inline display (and returns None) or
    /// returns None if there is nothing to do.
    fn complete(&mut self, word: &str, offset: usize, aliases: &[&[u8]]) -> Option<String> {
        if self.type_ != prompt_type::PROMPT_TYPE_COMMAND || offset != 0 || word.is_empty() {
            return None;
        }

        let mut list = complete_commands(word, aliases);
        if list.is_empty() {
            return None;
        }
        list.sort();
        for (i, name) in list.iter().enumerate() {
            log_debug!("complete {}: {}", i, name);
        }

        let mut out = if list.len() == 1 {
            Some(format!("{} ", list[0]))
        } else {
            Some(complete_prefix(&list))
        };
        if out.as_deref() == Some(word) {
            out = None;
        }
        // Inserting (or nothing to show): drop the list.
        if out.is_some() || list.len() <= 1 {
            return out;
        }

        // Multiple matches but nothing to insert: keep them for redraw.
        self.store_complete(list);
        None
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
    fn word_text(&self, first: usize, last: usize) -> Option<String> {
        let mut word = Vec::new();
        for ud in &self.buffer[first..last] {
            if word.len() + ud.size as usize >= 64 {
                return None;
            }
            word.extend_from_slice(ud.initialized_slice());
        }
        let word = String::from_utf8_lossy(&word);
        Some(word.split('\0').next().unwrap_or_default().to_string())
    }

    /// Finish completion: replace the word at the cursor with `s`, or with the completion of it.
    fn replace_complete(&mut self, s: Option<&str>, aliases: &[&[u8]]) -> bool {
        let Some((first, last)) = self.word_bounds() else {
            return false;
        };

        let completion;
        let s = match s {
            Some(s) => s,
            None => {
                let Some(word) = self.word_text(first, last) else {
                    return false;
                };
                // Try to complete it.
                completion = self.complete(&word, first, aliases);
                match &completion {
                    Some(completion) => completion,
                    None => return false,
                }
            }
        };

        // Trim out the word and insert the new one, one item for each byte.
        self.buffer.splice(first..last, s.bytes().map(item));
        self.index = first + s.len();
        true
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
                // SAFETY: the data of a paste buffer is `size` bytes.
                let data = unsafe {
                    let pb = paste_get_top(null_mut());
                    if pb.is_null() {
                        return false;
                    }
                    let mut size = 0;
                    let data = paste_buffer_data(pb, &raw mut size);
                    if size == 0 {
                        &[][..]
                    } else {
                        std::slice::from_raw_parts(data, size)
                    }
                };
                parse_paste(data)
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

    /// The text changed (the `changed:` label of C).
    fn changed(&self, prefix: u8, result: prompt_key_result, redraw: &mut bool) -> Step {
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
                self.replace_complete(None, &aliases)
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

        // Drop any inline completion matches; the Tab handler rebuilds them if completion is
        // still applicable.
        self.clear_complete();

        if self.flags.intersects(prompt_flags::PROMPT_KEY) {
            return Step::KeyClose(key_string_lookup_key(key, 0));
        }

        let mut key = key & !KEYC_MASK_FLAGS;
        key = keypad_key(key);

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
    let mut aliases = Vec::new();
    // SAFETY: the options are read in the server thread only.
    unsafe {
        let o = options_get_only(GLOBAL_OPTIONS, "command-alias");
        if o.is_null() {
            return aliases;
        }
        let mut a = options_array_first(o);
        while !a.is_null() {
            let value = (*options_array_item_value(a)).string_ptr();
            aliases.push(CStr::from_ptr(value.cast()).to_bytes().to_vec());
            a = options_array_next(a);
        }
    }
    aliases
}

/// Set prompt options from session options.
pub unsafe fn prompt_set_options(pd: &mut prompt_create_data, s: *mut session) {
    unsafe {
        let oo = if s.is_null() {
            GLOBAL_S_OPTIONS
        } else {
            (*s).options_ptr()
        };

        style_apply(&raw mut pd.style, oo, c!("message-style"), null_mut());
        style_apply(
            &raw mut pd.command_style,
            oo,
            c!("message-command-style"),
            null_mut(),
        );
        pd.style_str = options_get_string_(oo, "message-style");
        pd.command_style_str = options_get_string_(oo, "message-command-style");
        let n = options_get_number_(oo, "prompt-cursor-style");
        screen_set_cursor_style(n as u32, &mut pd.cstyle, &mut pd.cmode);
        let n = options_get_number_(oo, "prompt-command-cursor-style");
        screen_set_cursor_style(n as u32, &mut pd.command_cstyle, &mut pd.command_cmode);
        let mut gc: grid_cell = zeroed();
        style_apply(&raw mut gc, oo, c!("prompt-cursor-colour"), null_mut());
        pd.ccolour = gc.fg;
        style_apply(
            &raw mut gc,
            oo,
            c!("prompt-command-cursor-colour"),
            null_mut(),
        );
        pd.command_ccolour = gc.fg;
        pd.message_format = options_get_string_(oo, "message-format");
        pd.keys = modekey::try_from(options_get_number_(oo, "status-keys") as i32)
            .unwrap_or(modekey::MODEKEY_EMACS);
        pd.word_separators = options_get_string_(oo, "word-separators");
    }
}

/// The bytes of a C string, or nothing for NULL.
unsafe fn cstr_bytes<'a>(s: *const u8) -> &'a [u8] {
    unsafe {
        if s.is_null() {
            &[]
        } else {
            CStr::from_ptr(s.cast()).to_bytes()
        }
    }
}

/// Create prompt. The prompt is in the table until `prompt_free` removes it.
pub unsafe fn prompt_create(pd: &prompt_create_data) -> PromptId {
    unsafe {
        let id = take_next_prompt_id();
        let mut pr = Box::new(prompt {
            id,
            string: cstring(cstr_bytes(pd.prompt)),
            buffer: Vec::new(),
            state: cmd_find_state::default(),
            last: None,
            index: 0,
            handler: pd.handler.clone(),
            message_format: cstring(cstr_bytes(pd.message_format)),
            keys: pd.keys,
            word_separators: cstring(cstr_bytes(pd.word_separators)),
            style: pd.style,
            command_style: pd.command_style,
            style_str: cstring(cstr_bytes(pd.style_str)),
            command_style_str: cstring(cstr_bytes(pd.command_style_str)),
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
            complete_list: Vec::new(),
            complete_display: None,
        });

        let ft = if !pd.fs.is_null() {
            cmd_find_copy_state(&raw mut pr.state, pd.fs);
            format_create_from_state(null_mut(), null_mut(), pd.fs)
        } else {
            cmd_find_clear_state(&raw mut pr.state, cmd_find_flags::empty());
            format_create_defaults(null_mut(), null_mut(), null_mut(), null_mut(), null_mut())
        };

        let input = cstr_bytes(pd.input);
        let tmp = if pd.flags.intersects(prompt_flags::PROMPT_NOFORMAT) {
            input.to_vec()
        } else {
            expand_time(ft, input)
        };
        if pd.flags.intersects(prompt_flags::PROMPT_INCREMENTAL) {
            pr.last = Some(cstring(&tmp));
        } else {
            pr.buffer = buffer_from(&tmp);
        }
        pr.index = pr.buffer.len();

        format_free(ft);
        with_state(|st| st.prompts.insert(id, pr, 0));
        id
    }
}

/// Expand the format in a string that is not a C string, with the time.
unsafe fn expand_time(ft: *mut format_tree, s: &[u8]) -> Vec<u8> {
    unsafe {
        let s = cstring(s);
        let out = format_expand_time(ft, s.as_ptr().cast());
        let bytes = CStr::from_ptr(out.cast()).to_bytes().to_vec();
        free_(out);
        bytes
    }
}

/// Free prompt: it leaves the table, and its free callback is called.
pub fn prompt_free(id: PromptId) {
    // The prompt drops here, outside of the table (the free callback can call any server code).
    drop(with_state(|st| st.prompts.remove(id)));
}

/// Is the prompt still in the table? A callback can free it.
pub fn prompt_is_open(id: PromptId) -> bool {
    with_state(|st| st.prompts.find(id)).is_some()
}

/// The pointer of an open prompt, or null (adapter for the code that works on the pointer, and for
/// the mirror pointer of a host). It dereferences nothing.
pub fn prompt_ptr(id: PromptId) -> *mut prompt {
    with_state(|st| st.prompts.find(id)).map_or(null_mut(), NonNull::as_ptr)
}

/// Fire the input callback. Returns true if the prompt is finished or false if still open.
unsafe fn prompt_fire_callback(
    id: PromptId,
    c: *mut client,
    s: Option<&[u8]>,
    type_: prompt_key_result,
    redraw: Option<&mut bool>,
) -> bool {
    // The handler is cloned out of the table: the callback can free the prompt, and the free
    // callback then runs when this function ends.
    let Some(handler) = with_state(|st| st.prompts.with(id, |p| p.handler.clone())) else {
        return true;
    };
    // SAFETY: the caller gives a client that is null or live.
    let client = (!c.is_null()).then(|| unsafe { client_id_of(c) });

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

/// Start incremental prompt.
pub unsafe fn prompt_incremental_start(id: PromptId, c: *mut client) {
    unsafe {
        let pr = prompt_ptr(id);
        if pr.is_null() {
            return;
        }
        if (*pr).flags.intersects(prompt_flags::PROMPT_INCREMENTAL) {
            let cp = (*pr).incremental_text(b'=');
            prompt_fire_callback(
                id,
                c,
                Some(&cp),
                prompt_key_result::PROMPT_KEY_HANDLED,
                None,
            );
        }
    }
}

/// The format tree for the state of the prompt.
unsafe fn prompt_format(pr: *mut prompt) -> *mut format_tree {
    unsafe {
        if cmd_find_valid_state(&raw const (*pr).state) {
            format_create_from_state(null_mut(), null_mut(), &raw mut (*pr).state)
        } else {
            format_create_defaults(null_mut(), null_mut(), null_mut(), null_mut(), null_mut())
        }
    }
}

/// Update prompt.
pub unsafe fn prompt_update(id: PromptId, msg: *const u8, input: *const u8) {
    unsafe {
        let pr = prompt_ptr(id);
        if pr.is_null() {
            return;
        }
        let ft = prompt_format(pr);

        (*pr).string = cstring(cstr_bytes(msg));

        let input = cstr_bytes(input);
        let tmp = if (*pr).flags.intersects(prompt_flags::PROMPT_NOFORMAT) {
            input.to_vec()
        } else {
            expand_time(ft, input)
        };
        (*pr).buffer = buffer_from(&tmp);
        (*pr).index = (*pr).buffer.len();

        (*pr).hindex = [0; PROMPT_NTYPES as usize];
        (*pr).closed = false;
        (*pr).clear_complete();

        format_free(ft);
    }
}

/// Is this prompt closed? A prompt that is gone is not.
pub fn prompt_closed(id: PromptId) -> bool {
    with_state(|st| st.prompts.with(id, |p| p.closed)).unwrap_or(false)
}

/// The type of a prompt, or none if it is gone.
pub fn prompt_get_type(id: PromptId) -> Option<prompt_type> {
    with_state(|st| st.prompts.with(id, |p| p.type_))
}

/// Redraw character. Return true if can continue redrawing, false otherwise.
unsafe fn prompt_redraw_character(
    ctx: *mut screen_write_ctx,
    offset: u32,
    pwidth: u32,
    width: &mut u32,
    gc: &mut grid_cell,
    ud: &utf8_data,
) -> bool {
    unsafe {
        if *width < offset {
            *width += u32::from(ud.width);
            return true;
        }
        if *width >= offset + pwidth {
            return false;
        }
        *width += u32::from(ud.width);
        if *width > offset + pwidth {
            return false;
        }

        let ch = ud.data[0];
        if ud.size == 1 && (ch <= 0x1f || ch == 0x7f) {
            gc.data.data[0] = b'^';
            gc.data.data[1] = if ch == 0x7f { b'?' } else { ch | 0x40 };
            gc.data.size = 2;
            gc.data.have = 2;
            gc.data.width = 2;
        } else {
            utf8_copy(&mut gc.data, ud);
        }
        screen_write_cell(ctx, gc);
        true
    }
}

/// Redraw quote indicator '^' if necessary. Return true if can continue redrawing, false
/// otherwise.
unsafe fn prompt_redraw_quote(
    pr: &prompt,
    pcursor: u32,
    input_x: u32,
    ctx: *mut screen_write_ctx,
    offset: u32,
    pwidth: u32,
    width: &mut u32,
    gc: &mut grid_cell,
) -> bool {
    unsafe {
        if pr.flags.intersects(prompt_flags::PROMPT_QUOTENEXT)
            && pcursor >= offset
            && (*(*ctx).s).cx == input_x.wrapping_add(pcursor - offset)
        {
            return prompt_redraw_character(ctx, offset, pwidth, width, gc, &item(b'^'));
        }
        true
    }
}

/// Draw the stored completion matches.
unsafe fn prompt_draw_complete(
    pr: &prompt,
    ctx: *mut screen_write_ctx,
    ax: u32,
    aw: u32,
    cx: u32,
    py: u32,
    base: &grid_cell,
) {
    unsafe {
        let Some(display) = &pr.complete_display else {
            return;
        };
        if pr.index != pr.buffer.len() {
            return;
        }
        if cx < ax || cx - ax >= aw {
            return;
        }
        let avail = aw - (cx - ax);

        let mut gc = *base;
        gc.attr |= grid_attr::GRID_ATTR_UNDERSCORE;
        screen_write_cursormove(ctx, cx as i32, py as i32, 0);

        let mut width = 0;
        for ud in buffer_from(display.as_bytes()) {
            if width + u32::from(ud.width) > avail {
                break;
            }
            utf8_copy(&mut gc.data, &ud);
            screen_write_cell(ctx, &gc);
            width += u32::from(ud.width);
        }
    }
}

/// Create the prompt format tree using the current input.
unsafe fn prompt_format_tree(pr: *mut prompt) -> *mut format_tree {
    unsafe {
        let ft = prompt_format(pr);
        let tmp = buffer_bytes(&(*pr).buffer);
        format_add!(ft, "prompt_input", "{}", String::from_utf8_lossy(&tmp));

        format_add!(
            ft,
            "prompt_flags",
            "{}",
            prompt_flags_to_string((*pr).flags)
        );
        format_add!(ft, "prompt_type", "{}", prompt_type_string((*pr).type_));
        format_add!(
            ft,
            "command_prompt",
            "{}",
            (*pr).flags.intersects(prompt_flags::PROMPT_COMMANDMODE) as i32
        );
        ft
    }
}

/// Expand prompt string using the current input.
unsafe fn prompt_expand1(pr: *mut prompt, ft: *mut format_tree) -> String {
    unsafe {
        let prompt = format_expand_time(ft, (*pr).string.as_ptr().cast());
        format_add!(ft, "message", "{}", _s(prompt));
        let expanded = format_expand_time(ft, (*pr).message_format.as_ptr().cast());
        let out = cstr_to_str(expanded).into_owned();
        free_(expanded);
        free_(prompt);
        out
    }
}

/// Get the effective message style for the current prompt.
unsafe fn prompt_effective_style(pr: *mut prompt, sy: *mut style, ft: *mut format_tree) {
    unsafe {
        let (s, gc) = if (*pr).flags.intersects(prompt_flags::PROMPT_COMMANDMODE) {
            (&(*pr).command_style_str, &raw const (*pr).command_style)
        } else {
            (&(*pr).style_str, &raw const (*pr).style)
        };

        // SAFETY: the caller gives a valid style and the cell is valid; neither is the other.
        let (sy, gc) = (&mut *sy, &*gc);
        style_set(sy, gc);
        let expanded = format_expand_time(ft, s.as_ptr().cast());
        if style_parse(sy, &GRID_DEFAULT_CELL, cstr_bytes(expanded)).is_err() {
            style_set(sy, gc);
        }
        free_(expanded);
    }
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
}

/// Work out where the editable prompt content appears: the layout, the expanded label and the
/// effective style.
unsafe fn prompt_layout(pr: *mut prompt, ax: u32, aw: u32) -> (prompt_layout, String, style) {
    unsafe {
        let mut pl = prompt_layout::default();
        let mut sy: style = zeroed();

        let ft = prompt_format_tree(pr);
        prompt_effective_style(pr, &raw mut sy, ft);
        let expanded = prompt_expand1(pr, ft);
        format_free(ft);

        if aw == 0 {
            return (pl, expanded, sy);
        }

        pl.label_width = format_width(expanded.as_bytes()).min(aw);

        let p = &*pr;
        let pcursor = buffer_width(&p.buffer, p.index);
        let mut pwidth = buffer_width(&p.buffer, p.buffer.len());
        if p.flags.intersects(prompt_flags::PROMPT_QUOTENEXT) {
            pwidth += 1;
        }

        let mut avail = aw - pl.label_width;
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
        if let Some(display) = &p.complete_display
            && p.index == p.buffer.len()
            && pl.cursor_x < aw
        {
            avail = aw - pl.cursor_x;
            let width = text_width(display).min(avail);
            let end = pl.cursor_x + width;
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
}

/// Draw the prompt that a host keeps as a pointer (adapter for the host that gets the pointer of
/// the prompt, `prompt_draw_id` for the ones that have the ID).
///
/// # Safety
/// `pr` points to an open prompt. `pd` has a valid context and cursor.
pub unsafe fn prompt_draw(pr: *mut prompt, pd: &mut prompt_draw_data) {
    // SAFETY: the caller gives an open prompt.
    unsafe { prompt_draw_id((*pr).id, pd) }
}

/// Draw prompt.
///
/// # Safety
/// `pd` has a valid context and cursor.
pub unsafe fn prompt_draw_id(id: PromptId, pd: &mut prompt_draw_data) {
    unsafe {
        let pr = prompt_ptr(id);
        if pr.is_null() {
            return;
        }
        let ctx = pd.ctx;
        let s = (*ctx).s;
        let (ax, py, aw) = (pd.area_x, pd.prompt_line, pd.area_width);

        // Choose the cursor colour and style for this prompt.
        if (*pr).flags.intersects(prompt_flags::PROMPT_COMMANDMODE) {
            (*s).default_cstyle = (*pr).command_cstyle;
            (*s).default_mode = (*pr).command_cmode;
            (*s).default_ccolour = (*pr).command_ccolour;
        } else {
            (*s).default_cstyle = (*pr).cstyle;
            (*s).default_mode = (*pr).cmode;
            (*s).default_ccolour = (*pr).ccolour;
        }

        let (pl, expanded, sy) = prompt_layout(pr, ax, aw);
        let mut gc = sy.gc;
        *pd.cursor_x = pl.cursor_x;

        screen_write_cursormove(ctx, ax as i32, py as i32, 0);
        if sy.fill != 8 {
            screen_write_clearcharacter(ctx, aw, sy.fill as u32);
        }

        let p = &*pr;
        let pcursor = buffer_width(&p.buffer, p.index);

        if pl.content_width != 0 {
            screen_write_cursormove(ctx, pl.content_x as i32, py as i32, 0);
            if pl.label_width != 0 {
                format_draw(
                    ctx,
                    &raw const gc,
                    pl.label_width,
                    expanded.as_bytes(),
                    null_mut(),
                    0,
                );
            }

            screen_write_cursormove(ctx, pl.input_x as i32, py as i32, 0);
            let mut width = 0;
            for ud in &p.buffer {
                if !prompt_redraw_quote(
                    p,
                    pcursor,
                    pl.input_x,
                    ctx,
                    pl.input_offset,
                    pl.input_width,
                    &mut width,
                    &mut gc,
                ) {
                    break;
                }
                if !prompt_redraw_character(
                    ctx,
                    pl.input_offset,
                    pl.input_width,
                    &mut width,
                    &mut gc,
                    ud,
                ) {
                    break;
                }
            }
            prompt_redraw_quote(
                p,
                pcursor,
                pl.input_x,
                ctx,
                pl.input_offset,
                pl.input_width,
                &mut width,
                &mut gc,
            );

            prompt_draw_complete(p, ctx, pl.content_x, pl.content_width, pl.cursor_x, py, &gc);
        }
    }
}

/// The width of a string in cells.
fn text_width(s: &str) -> u32 {
    let items = buffer_from(s.as_bytes());
    buffer_width(&items, items.len())
}

/// What a click is on in the completions: nothing of them (None), a space between the names
/// (Some(None)) or a name. The click is `clicked` cells after the start of the completions (a space
/// before each name); `avail` cells of them are drawn.
fn clicked_completion(list: &[String], clicked: u32, avail: u32) -> Option<Option<&str>> {
    let width = list
        .iter()
        .map(|name| 1 + text_width(name))
        .sum::<u32>()
        .min(avail);
    if clicked >= width {
        return None;
    }

    let mut end = 0;
    for name in list {
        let start = end + 1;
        end = start + text_width(name);
        if (start..end).contains(&clicked) {
            return Some(Some(name));
        }
    }
    Some(None)
}

/// The index of the item that a click at `target` cells from the start of the text puts the cursor
/// on: the first item that starts at or after it.
fn click_index(buffer: &[utf8_data], target: u32) -> usize {
    let mut width = 0;
    for (idx, ud) in buffer.iter().enumerate() {
        if width >= target {
            return idx;
        }
        width += u32::from(ud.width);
    }
    buffer.len()
}

impl prompt {
    /// Choose a completion from a mouse position: `x` is the position of the click, `cx` where the
    /// cursor is, in an area that is `aw` wide at `ax`.
    fn mouse_complete(
        &mut self,
        x: u32,
        cx: u32,
        ax: u32,
        aw: u32,
        redraw: &mut bool,
    ) -> prompt_key_result {
        let not_handled = prompt_key_result::PROMPT_KEY_NOT_HANDLED;

        if self.complete_display.is_none() || self.complete_list.is_empty() {
            return not_handled;
        }
        if self.index != self.buffer.len() {
            return not_handled;
        }
        if cx < ax || cx - ax >= aw || x < cx {
            return not_handled;
        }

        let avail = aw - (cx - ax);
        match clicked_completion(&self.complete_list, x - cx, avail) {
            // Not on the completions.
            None => not_handled,
            // On a space between two of them: used, and nothing else.
            Some(None) => prompt_key_result::PROMPT_KEY_HANDLED,
            Some(Some(name)) => {
                let replace = format!("{name} ");
                if self.replace_complete(Some(&replace), &[]) {
                    self.clear_complete();
                    *redraw = true;
                }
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

    // SAFETY: the prompt is in the table, so the pointer is valid; no callback runs here, so
    // nothing frees it.
    unsafe {
        let pr = prompt_ptr(id);
        if pr.is_null() {
            return PROMPT_KEY_NOT_HANDLED;
        }
        if x < ax || x >= ax.saturating_add(aw) {
            return PROMPT_KEY_NOT_HANDLED;
        }

        let (pl, _, _) = prompt_layout(pr, ax, aw);

        if pl.input_width == 0 {
            return PROMPT_KEY_HANDLED;
        }

        let p = &mut *pr;
        let mut pwidth = buffer_width(&p.buffer, p.buffer.len());
        if p.flags.intersects(prompt_flags::PROMPT_QUOTENEXT) {
            pwidth += 1;
        }

        let result = p.mouse_complete(x, pl.cursor_x, pl.content_x, pl.content_width, redraw);
        if result != PROMPT_KEY_NOT_HANDLED {
            return result;
        }

        let target = if x <= pl.input_x {
            pl.input_offset
        } else {
            pl.input_offset + x - pl.input_x
        };
        let idx = click_index(&p.buffer, target.min(pwidth));
        if idx == p.index {
            return PROMPT_KEY_HANDLED;
        }

        p.index = idx;
        p.clear_complete();
        *redraw = true;
        PROMPT_KEY_HANDLED
    }
}

/// Fire the callback when done.
unsafe fn prompt_done(
    id: PromptId,
    c: *mut client,
    s: Option<&[u8]>,
    redraw: &mut bool,
) -> prompt_key_result {
    unsafe {
        if prompt_fire_callback(id, c, s, prompt_key_result::PROMPT_KEY_CLOSE, Some(redraw)) {
            prompt_key_result::PROMPT_KEY_CLOSE
        } else {
            prompt_key_result::PROMPT_KEY_HANDLED
        }
    }
}

/// Handle keys in prompt. `c` is passed to the callback. The prompt can be freed when this
/// returns (see `prompt_is_open`), and `redraw` is set when the prompt has to be drawn again.
pub unsafe fn prompt_key(
    id: PromptId,
    c: *mut client,
    key: key_code,
    redraw: &mut bool,
) -> prompt_key_result {
    use prompt_key_result::*;

    // Mark the prompt closed, if a callback did not free it.
    fn close(id: PromptId) {
        let pr = prompt_ptr(id);
        if !pr.is_null() {
            // SAFETY: the prompt is in the table, so the pointer is valid.
            unsafe { (*pr).closed = true };
        }
    }

    unsafe {
        let pr = prompt_ptr(id);
        if pr.is_null() {
            return PROMPT_KEY_NOT_HANDLED;
        }
        // The reference to the prompt ends here: the callbacks below can free it.
        let step = (*pr).handle_key(key, redraw);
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
                let pr = prompt_ptr(id);
                if !pr.is_null() && (*pr).flags.intersects(prompt_flags::PROMPT_INCREMENTAL) {
                    let cp = (*pr).incremental_text(b'=');
                    prompt_fire_callback(id, c, Some(&cp), PROMPT_KEY_HANDLED, None);
                }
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
}

#[cfg(test)]
mod tests {
    use super::*;

    fn make(text: &str, flags: prompt_flags, keys: modekey) -> prompt {
        let buffer = buffer_from(text.as_bytes());
        // SAFETY: a grid cell is plain data.
        let gc: grid_cell = unsafe { zeroed() };
        prompt {
            id: take_next_prompt_id(),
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
            complete_list: Vec::new(),
            complete_display: None,
        }
    }

    /// Put a prompt in the table, as `prompt_create` does.
    fn add(pr: prompt) -> PromptId {
        let id = pr.id;
        with_state(|st| st.prompts.insert(id, Box::new(pr), 0));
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
        // SAFETY: both locale names are NUL-terminated.
        unsafe {
            if crate::libc::setlocale(crate::libc::LC_CTYPE, c!("C.UTF-8")).is_null() {
                crate::libc::setlocale(crate::libc::LC_CTYPE, c!("en_US.UTF-8"));
            }
        }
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
        // The word is in the second place: only the first word is completed.
        assert!(!p.replace_complete(None, &[]));
        let mut p = emacs("new-w");
        assert!(p.replace_complete(None, &[]));
        assert_eq!(text(&p), "new-window ");
        assert_eq!(p.index, 11);
        // The cursor in the middle of the word.
        let mut p = emacs("new-w");
        p.index = 3;
        assert!(p.replace_complete(None, &[]));
        assert_eq!(text(&p), "new-window ");
        // A word of the command aliases.
        let mut p = emacs("fo");
        assert!(p.replace_complete(None, &[b"foo=new-window", b"bar=x"]));
        assert_eq!(text(&p), "foo ");
    }

    #[test]
    fn matches_that_cannot_be_inserted_are_shown_after_the_text() {
        let mut p = emacs("kill-");
        assert!(!p.replace_complete(None, &[]));
        assert_eq!(
            p.complete_display.as_deref(),
            Some(" kill-pane kill-server kill-session kill-window")
        );
        assert_eq!(p.complete_list.len(), 4);
        // The next key drops them.
        press(&mut p, 'x' as key_code);
        assert!(p.complete_display.is_none());
        assert!(p.complete_list.is_empty());
        // Names with a common prefix get that prefix when it is longer than the word.
        let mut p = emacs("new");
        assert!(p.replace_complete(None, &[]));
        assert_eq!(text(&p), "new-");
        assert!(p.complete_display.is_none());
        assert!(!p.replace_complete(None, &[]));
        assert!(p.complete_display.is_some());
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
            assert!(!p.replace_complete(None, &[]), "'{text}' {index}");
            assert_eq!(self::text(&p), text);
        }
        // A search prompt has no completion.
        let mut p = emacs("new-w");
        p.type_ = prompt_type::PROMPT_TYPE_SEARCH;
        assert!(!p.replace_complete(None, &[]));
        // A word of more than 63 bytes is not completed.
        let mut p = emacs(&"n".repeat(64));
        assert!(!p.replace_complete(None, &[]));
        assert_eq!(p.buffer.len(), 64);
    }

    #[test]
    fn a_word_is_replaced_with_a_given_text() {
        let mut p = emacs("");
        assert!(p.replace_complete(Some("abc "), &[]));
        assert_eq!(text(&p), "abc ");
        let mut p = emacs("ne foo");
        p.index = 2;
        assert!(p.replace_complete(Some("new-window "), &[]));
        assert_eq!(text(&p), "new-window  foo");
        assert_eq!(p.index, 11);
        // Each byte of the text is an item, as in C.
        let mut p = emacs("");
        assert!(p.replace_complete(Some("é"), &[]));
        assert_eq!(p.buffer.len(), 2);
        assert_eq!(text(&p), "é");
    }

    #[test]
    fn completion_lists_have_no_duplicates_and_a_common_prefix_on_a_character() {
        let mut list = Vec::new();
        complete_add(&mut list, "a");
        complete_add(&mut list, "b");
        complete_add(&mut list, "a");
        assert_eq!(list, ["a", "b"]);
        let prefix = |items: &[&str]| {
            complete_prefix(
                &items
                    .iter()
                    .map(std::string::ToString::to_string)
                    .collect::<Vec<_>>(),
            )
        };
        assert_eq!(prefix(&["new-window", "new-session"]), "new-");
        assert_eq!(prefix(&["list-keys"]), "list-keys");
        assert_eq!(prefix(&[]), "");
        assert_eq!(prefix(&["a", "b"]), "");
        // The common bytes of two names can end inside a character: the prefix stops before it.
        assert_eq!(prefix(&["xa-é", "xa-è"]), "xa-");
        assert_eq!(prefix(&["é", "è"]), "");
        assert_eq!(prefix(&["éa", "éb"]), "é");
    }

    #[test]
    fn the_name_of_a_command_alias_is_cut_by_bytes() {
        let aliases: [&[u8]; 3] = ["é=x".as_bytes(), "noequals".as_bytes(), "ab=cd".as_bytes()];
        let list = complete_commands("", &aliases);
        assert!(list.contains(&"é".to_string()));
        assert!(list.contains(&"ab".to_string()));
        assert!(!list.iter().any(|s| s.starts_with("noequals")));
        assert_eq!(complete_commands("a", &aliases), ["attach-session", "ab"]);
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
        assert_eq!(p.index, 3);
        press(&mut p, code::X);
        assert_eq!(text(&p), "abc");
        press(&mut p, code::ZERO);
        press(&mut p, code::X);
        assert_eq!(text(&p), "bc");
        // A key that is not a command is dropped.
        press(&mut p, 'z' as key_code);
        assert_eq!(text(&p), "bc");
        // D cuts to the end, i leaves the mode.
        press(&mut p, code::L);
        press(&mut p, code::D_UPPER);
        assert_eq!(text(&p), "b");
        press(&mut p, code::I);
        assert!(!p.flags.intersects(prompt_flags::PROMPT_COMMANDMODE));
        type_text(&mut p, "x");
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
        let list = ["new-pane".to_string(), "new-window".to_string()];
        // The text is " new-pane new-window": a space before each name.
        let at = |clicked, avail| clicked_completion(&list, clicked, avail);
        assert_eq!(at(0, 80), Some(None));
        assert_eq!(at(1, 80), Some(Some("new-pane")));
        assert_eq!(at(8, 80), Some(Some("new-pane")));
        assert_eq!(at(9, 80), Some(None));
        assert_eq!(at(10, 80), Some(Some("new-window")));
        assert_eq!(at(19, 80), Some(Some("new-window")));
        assert_eq!(at(20, 80), None);
        // Only the part that is drawn counts.
        assert_eq!(at(4, 5), Some(Some("new-pane")));
        assert_eq!(at(5, 5), None);
        assert_eq!(clicked_completion(&[], 0, 80), None);
    }

    #[test]
    fn a_click_on_a_completion_takes_it() {
        let mut p = emacs("new-");
        let list = vec!["new-pane".to_string(), "new-window".to_string()];
        p.store_complete(list);
        let mut redraw = false;
        // The cursor is in column 4 of an area at 0, 80 wide: the completions start there.
        let handled = prompt_key_result::PROMPT_KEY_HANDLED;
        let not_handled = prompt_key_result::PROMPT_KEY_NOT_HANDLED;
        // Before the completions and on the text.
        assert_eq!(p.mouse_complete(3, 4, 0, 80, &mut redraw), not_handled);
        // On a space.
        assert_eq!(p.mouse_complete(4, 4, 0, 80, &mut redraw), handled);
        assert!(!redraw && text(&p) == "new-");
        // Past the end of the completions.
        assert_eq!(p.mouse_complete(60, 4, 0, 80, &mut redraw), not_handled);
        // The cursor is not at the end of the text.
        p.index = 2;
        assert_eq!(p.mouse_complete(8, 4, 0, 80, &mut redraw), not_handled);
        p.index = 4;
        // On the second name.
        assert_eq!(p.mouse_complete(4 + 12, 4, 0, 80, &mut redraw), handled);
        assert!(redraw);
        assert_eq!(text(&p), "new-window ");
        assert!(p.complete_display.is_none());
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
        {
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
                let id = pr.id;
                handled(&mut pr, move || {
                    prompt_free(id);
                    prompt_result::PROMPT_CONTINUE
                });
                add(pr);
                let mut redraw = false;
                // SAFETY: no client.
                unsafe { prompt_key(id, null_mut(), key, &mut redraw) };
                assert!(!prompt_is_open(id), "{:x} {key:x}", flags.bits());
            }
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
        // SAFETY: the prompt is made and freed here.
        unsafe {
            let mut pr = make("", prompt_flags::empty(), modekey::MODEKEY_EMACS);
            handled(&mut pr, || prompt_result::PROMPT_CONTINUE);
            let id = add(pr);
            let mut redraw = false;
            assert!(
                prompt_key(id, null_mut(), 'a' as key_code, &mut redraw)
                    == prompt_key_result::PROMPT_KEY_HANDLED
            );
            assert!(redraw && !prompt_closed(id));
            // Enter calls the callback; it keeps the prompt open. (The text is empty: a line for
            // the history needs the options.)
            prompt_key(id, null_mut(), code::U_CTRL, &mut redraw);
            assert!(
                prompt_key(id, null_mut(), code::CR, &mut redraw)
                    == prompt_key_result::PROMPT_KEY_HANDLED
            );
            assert!(!prompt_closed(id));
            prompt_free(id);
        }
    }
}
