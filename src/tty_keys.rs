// Copyright (c) 2007 Nicholas Marriott <nicholas.marriott@gmail.com>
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
//! The keys, the mouse and the replies that come from the terminal of a client: the key tree built
//! from the terminal, and the parsers of the input.
//!
//! The code of the input is safe. `tty_keys_next` looks at the input of a client in one scope of
//! the table of clients (`tty_keys_scan`): the parsers get `&mut client` or `&mut tty`, and what
//! looks a client up by its ID (the replies for a request of a pane, the theme, the focus events
//! and the key itself) is left to run after the scope. The tests compare the parsers with `strtoul`
//! and `sscanf` of the C library through the functions of `libc.rs`.
#![forbid(unsafe_code)]

use crate::compat::b64::b64_pton;
use crate::options_::*;
use crate::*;

// Handle keys input from the outside terminal. tty_default_*_keys[] are a base
// table of supported keys which are looked up in terminfo(5) and translated
// into a ternary tree.

// A key tree entry.
pub struct tty_key {
    ch: u8,
    key: key_code,

    left: Option<Box<tty_key>>,
    right: Option<Box<tty_key>>,

    next: Option<Box<tty_key>>,
}

impl Drop for tty_key {
    /// Free the subtrees one node at a time: a key string of any length makes a chain of `next`
    /// nodes that is as long, and a drop that recurses would use the stack for each of them.
    fn drop(&mut self) {
        let mut todo: Vec<Box<tty_key>> = Vec::new();
        todo.extend(self.left.take());
        todo.extend(self.right.take());
        todo.extend(self.next.take());
        while let Some(mut tk) = todo.pop() {
            todo.extend(tk.left.take());
            todo.extend(tk.right.take());
            todo.extend(tk.next.take());
        }
    }
}

/// Default raw keys.
struct tty_default_key_raw {
    string: &'static CStr,
    key: key_code,
}
impl tty_default_key_raw {
    const fn new(string: &'static CStr, key: key_code) -> Self {
        Self { string, key }
    }
}

static TTY_DEFAULT_RAW_KEYS: [tty_default_key_raw; 102] = [
    // Application escape.
    tty_default_key_raw::new(c"\x1bO[", '\x1b' as u64),
    // Numeric keypad. Just use the vt100 escape sequences here and always
    // put the terminal into keypad_xmit mode. Translation of numbers
    // mode/applications mode is done in input-keys.c.
    tty_default_key_raw::new(c"\x1bOo", keyc::KEYC_KP_SLASH as u64 | KEYC_KEYPAD),
    tty_default_key_raw::new(c"\x1bOj", keyc::KEYC_KP_STAR as u64 | KEYC_KEYPAD),
    tty_default_key_raw::new(c"\x1bOm", keyc::KEYC_KP_MINUS as u64 | KEYC_KEYPAD),
    tty_default_key_raw::new(c"\x1bOw", keyc::KEYC_KP_SEVEN as u64 | KEYC_KEYPAD),
    tty_default_key_raw::new(c"\x1bOx", keyc::KEYC_KP_EIGHT as u64 | KEYC_KEYPAD),
    tty_default_key_raw::new(c"\x1bOy", keyc::KEYC_KP_NINE as u64 | KEYC_KEYPAD),
    tty_default_key_raw::new(c"\x1bOk", keyc::KEYC_KP_PLUS as u64 | KEYC_KEYPAD),
    tty_default_key_raw::new(c"\x1bOt", keyc::KEYC_KP_FOUR as u64 | KEYC_KEYPAD),
    tty_default_key_raw::new(c"\x1bOu", keyc::KEYC_KP_FIVE as u64 | KEYC_KEYPAD),
    tty_default_key_raw::new(c"\x1bOv", keyc::KEYC_KP_SIX as u64 | KEYC_KEYPAD),
    tty_default_key_raw::new(c"\x1bOq", keyc::KEYC_KP_ONE as u64 | KEYC_KEYPAD),
    tty_default_key_raw::new(c"\x1bOr", keyc::KEYC_KP_TWO as u64 | KEYC_KEYPAD),
    tty_default_key_raw::new(c"\x1bOs", keyc::KEYC_KP_THREE as u64 | KEYC_KEYPAD),
    tty_default_key_raw::new(c"\x1bOM", keyc::KEYC_KP_ENTER as u64 | KEYC_KEYPAD),
    tty_default_key_raw::new(c"\x1bOp", keyc::KEYC_KP_ZERO as u64 | KEYC_KEYPAD),
    tty_default_key_raw::new(c"\x1bOn", keyc::KEYC_KP_PERIOD as u64 | KEYC_KEYPAD),
    // Arrow keys.
    tty_default_key_raw::new(c"\x1bOA", keyc::KEYC_UP as u64 | KEYC_CURSOR),
    tty_default_key_raw::new(c"\x1bOB", keyc::KEYC_DOWN as u64 | KEYC_CURSOR),
    tty_default_key_raw::new(c"\x1bOC", keyc::KEYC_RIGHT as u64 | KEYC_CURSOR),
    tty_default_key_raw::new(c"\x1bOD", keyc::KEYC_LEFT as u64 | KEYC_CURSOR),
    tty_default_key_raw::new(c"\x1b[A", keyc::KEYC_UP as u64 | KEYC_CURSOR),
    tty_default_key_raw::new(c"\x1b[B", keyc::KEYC_DOWN as u64 | KEYC_CURSOR),
    tty_default_key_raw::new(c"\x1b[C", keyc::KEYC_RIGHT as u64 | KEYC_CURSOR),
    tty_default_key_raw::new(c"\x1b[D", keyc::KEYC_LEFT as u64 | KEYC_CURSOR),
    // Meta arrow keys. These do not get the IMPLIED_META flag so they
    // don't match the xterm-style meta keys in the output tree - Escape+Up
    // should stay as Escape+Up and not become M-Up.
    tty_default_key_raw::new(
        c"\x1b\x1bOA",
        keyc::KEYC_UP as u64 | KEYC_CURSOR | KEYC_META,
    ),
    tty_default_key_raw::new(
        c"\x1b\x1bOB",
        keyc::KEYC_DOWN as u64 | KEYC_CURSOR | KEYC_META,
    ),
    tty_default_key_raw::new(
        c"\x1b\x1bOC",
        keyc::KEYC_RIGHT as u64 | KEYC_CURSOR | KEYC_META,
    ),
    tty_default_key_raw::new(
        c"\x1b\x1bOD",
        keyc::KEYC_LEFT as u64 | KEYC_CURSOR | KEYC_META,
    ),
    tty_default_key_raw::new(
        c"\x1b\x1b[A",
        keyc::KEYC_UP as u64 | KEYC_CURSOR | KEYC_META,
    ),
    tty_default_key_raw::new(
        c"\x1b\x1b[B",
        keyc::KEYC_DOWN as u64 | KEYC_CURSOR | KEYC_META,
    ),
    tty_default_key_raw::new(
        c"\x1b\x1b[C",
        keyc::KEYC_RIGHT as u64 | KEYC_CURSOR | KEYC_META,
    ),
    tty_default_key_raw::new(
        c"\x1b\x1b[D",
        keyc::KEYC_LEFT as u64 | KEYC_CURSOR | KEYC_META,
    ),
    // Other xterm keys.
    tty_default_key_raw::new(c"\x1bOH", keyc::KEYC_HOME as u64),
    tty_default_key_raw::new(c"\x1bOF", keyc::KEYC_END as u64),
    tty_default_key_raw::new(
        c"\x1b\x1bOH",
        keyc::KEYC_HOME as u64 | KEYC_META | KEYC_IMPLIED_META,
    ),
    tty_default_key_raw::new(
        c"\x1b\x1bOF",
        keyc::KEYC_END as u64 | KEYC_META | KEYC_IMPLIED_META,
    ),
    tty_default_key_raw::new(c"\x1b[H", keyc::KEYC_HOME as u64),
    tty_default_key_raw::new(c"\x1b[F", keyc::KEYC_END as u64),
    tty_default_key_raw::new(
        c"\x1b\x1b[H",
        keyc::KEYC_HOME as u64 | KEYC_META | KEYC_IMPLIED_META,
    ),
    tty_default_key_raw::new(
        c"\x1b\x1b[F",
        keyc::KEYC_END as u64 | KEYC_META | KEYC_IMPLIED_META,
    ),
    // rxvt arrow keys.
    tty_default_key_raw::new(c"\x1bOa", keyc::KEYC_UP as u64 | KEYC_CTRL),
    tty_default_key_raw::new(c"\x1bOb", keyc::KEYC_DOWN as u64 | KEYC_CTRL),
    tty_default_key_raw::new(c"\x1bOc", keyc::KEYC_RIGHT as u64 | KEYC_CTRL),
    tty_default_key_raw::new(c"\x1bOd", keyc::KEYC_LEFT as u64 | KEYC_CTRL),
    tty_default_key_raw::new(c"\x1b[a", keyc::KEYC_UP as u64 | KEYC_SHIFT),
    tty_default_key_raw::new(c"\x1b[b", keyc::KEYC_DOWN as u64 | KEYC_SHIFT),
    tty_default_key_raw::new(c"\x1b[c", keyc::KEYC_RIGHT as u64 | KEYC_SHIFT),
    tty_default_key_raw::new(c"\x1b[d", keyc::KEYC_LEFT as u64 | KEYC_SHIFT),
    // rxvt function keys.
    tty_default_key_raw::new(c"\x1b[11~", keyc::KEYC_F1 as u64),
    tty_default_key_raw::new(c"\x1b[12~", keyc::KEYC_F2 as u64),
    tty_default_key_raw::new(c"\x1b[13~", keyc::KEYC_F3 as u64),
    tty_default_key_raw::new(c"\x1b[14~", keyc::KEYC_F4 as u64),
    tty_default_key_raw::new(c"\x1b[15~", keyc::KEYC_F5 as u64),
    tty_default_key_raw::new(c"\x1b[17~", keyc::KEYC_F6 as u64),
    tty_default_key_raw::new(c"\x1b[18~", keyc::KEYC_F7 as u64),
    tty_default_key_raw::new(c"\x1b[19~", keyc::KEYC_F8 as u64),
    tty_default_key_raw::new(c"\x1b[20~", keyc::KEYC_F9 as u64),
    tty_default_key_raw::new(c"\x1b[21~", keyc::KEYC_F10 as u64),
    tty_default_key_raw::new(c"\x1b[23~", keyc::KEYC_F1 as u64 | KEYC_SHIFT),
    tty_default_key_raw::new(c"\x1b[24~", keyc::KEYC_F2 as u64 | KEYC_SHIFT),
    tty_default_key_raw::new(c"\x1b[25~", keyc::KEYC_F3 as u64 | KEYC_SHIFT),
    tty_default_key_raw::new(c"\x1b[26~", keyc::KEYC_F4 as u64 | KEYC_SHIFT),
    tty_default_key_raw::new(c"\x1b[28~", keyc::KEYC_F5 as u64 | KEYC_SHIFT),
    tty_default_key_raw::new(c"\x1b[29~", keyc::KEYC_F6 as u64 | KEYC_SHIFT),
    tty_default_key_raw::new(c"\x1b[31~", keyc::KEYC_F7 as u64 | KEYC_SHIFT),
    tty_default_key_raw::new(c"\x1b[32~", keyc::KEYC_F8 as u64 | KEYC_SHIFT),
    tty_default_key_raw::new(c"\x1b[33~", keyc::KEYC_F9 as u64 | KEYC_SHIFT),
    tty_default_key_raw::new(c"\x1b[34~", keyc::KEYC_F10 as u64 | KEYC_SHIFT),
    tty_default_key_raw::new(c"\x1b[23$", keyc::KEYC_F11 as u64 | KEYC_SHIFT),
    tty_default_key_raw::new(c"\x1b[24$", keyc::KEYC_F12 as u64 | KEYC_SHIFT),
    tty_default_key_raw::new(c"\x1b[11^", keyc::KEYC_F1 as u64 | KEYC_CTRL),
    tty_default_key_raw::new(c"\x1b[12^", keyc::KEYC_F2 as u64 | KEYC_CTRL),
    tty_default_key_raw::new(c"\x1b[13^", keyc::KEYC_F3 as u64 | KEYC_CTRL),
    tty_default_key_raw::new(c"\x1b[14^", keyc::KEYC_F4 as u64 | KEYC_CTRL),
    tty_default_key_raw::new(c"\x1b[15^", keyc::KEYC_F5 as u64 | KEYC_CTRL),
    tty_default_key_raw::new(c"\x1b[17^", keyc::KEYC_F6 as u64 | KEYC_CTRL),
    tty_default_key_raw::new(c"\x1b[18^", keyc::KEYC_F7 as u64 | KEYC_CTRL),
    tty_default_key_raw::new(c"\x1b[19^", keyc::KEYC_F8 as u64 | KEYC_CTRL),
    tty_default_key_raw::new(c"\x1b[20^", keyc::KEYC_F9 as u64 | KEYC_CTRL),
    tty_default_key_raw::new(c"\x1b[21^", keyc::KEYC_F10 as u64 | KEYC_CTRL),
    tty_default_key_raw::new(c"\x1b[23^", keyc::KEYC_F11 as u64 | KEYC_CTRL),
    tty_default_key_raw::new(c"\x1b[24^", keyc::KEYC_F12 as u64 | KEYC_CTRL),
    tty_default_key_raw::new(c"\x1b[11@", keyc::KEYC_F1 as u64 | KEYC_CTRL | KEYC_SHIFT),
    tty_default_key_raw::new(c"\x1b[12@", keyc::KEYC_F2 as u64 | KEYC_CTRL | KEYC_SHIFT),
    tty_default_key_raw::new(c"\x1b[13@", keyc::KEYC_F3 as u64 | KEYC_CTRL | KEYC_SHIFT),
    tty_default_key_raw::new(c"\x1b[14@", keyc::KEYC_F4 as u64 | KEYC_CTRL | KEYC_SHIFT),
    tty_default_key_raw::new(c"\x1b[15@", keyc::KEYC_F5 as u64 | KEYC_CTRL | KEYC_SHIFT),
    tty_default_key_raw::new(c"\x1b[17@", keyc::KEYC_F6 as u64 | KEYC_CTRL | KEYC_SHIFT),
    tty_default_key_raw::new(c"\x1b[18@", keyc::KEYC_F7 as u64 | KEYC_CTRL | KEYC_SHIFT),
    tty_default_key_raw::new(c"\x1b[19@", keyc::KEYC_F8 as u64 | KEYC_CTRL | KEYC_SHIFT),
    tty_default_key_raw::new(c"\x1b[20@", keyc::KEYC_F9 as u64 | KEYC_CTRL | KEYC_SHIFT),
    tty_default_key_raw::new(c"\x1b[21@", keyc::KEYC_F10 as u64 | KEYC_CTRL | KEYC_SHIFT),
    tty_default_key_raw::new(c"\x1b[23@", keyc::KEYC_F11 as u64 | KEYC_CTRL | KEYC_SHIFT),
    tty_default_key_raw::new(c"\x1b[24@", keyc::KEYC_F12 as u64 | KEYC_CTRL | KEYC_SHIFT),
    // Focus tracking.
    tty_default_key_raw::new(c"\x1b[I", keyc::KEYC_FOCUS_IN as u64),
    tty_default_key_raw::new(c"\x1b[O", keyc::KEYC_FOCUS_OUT as u64),
    // Paste keys.
    tty_default_key_raw::new(
        c"\x1b[200~",
        keyc::KEYC_PASTE_START as u64 | KEYC_IMPLIED_META,
    ),
    tty_default_key_raw::new(
        c"\x1b[201~",
        keyc::KEYC_PASTE_END as u64 | KEYC_IMPLIED_META,
    ),
    // Extended keys.
    tty_default_key_raw::new(c"\x1b[1;5Z", '\x09' as u64 | KEYC_CTRL | KEYC_SHIFT),
    // Theme reporting.
    tty_default_key_raw::new(c"\x1b[?997;1n", keyc::KEYC_REPORT_DARK_THEME as u64),
    tty_default_key_raw::new(c"\x1b[?997;2n", keyc::KEYC_REPORT_LIGHT_THEME as u64),
];

/// Default xterm keys.
struct tty_default_key_xterm {
    template: &'static CStr,
    key: key_code,
}
impl tty_default_key_xterm {
    const fn new(template: &'static CStr, key: keyc) -> Self {
        Self {
            template,
            key: key as key_code,
        }
    }
}

static TTY_DEFAULT_XTERM_KEYS: [tty_default_key_xterm; 30] = [
    tty_default_key_xterm::new(c"\x1b[1;_P", keyc::KEYC_F1),
    tty_default_key_xterm::new(c"\x1bO1;_P", keyc::KEYC_F1),
    tty_default_key_xterm::new(c"\x1bO_P", keyc::KEYC_F1),
    tty_default_key_xterm::new(c"\x1b[1;_Q", keyc::KEYC_F2),
    tty_default_key_xterm::new(c"\x1bO1;_Q", keyc::KEYC_F2),
    tty_default_key_xterm::new(c"\x1bO_Q", keyc::KEYC_F2),
    tty_default_key_xterm::new(c"\x1b[1;_R", keyc::KEYC_F3),
    tty_default_key_xterm::new(c"\x1bO1;_R", keyc::KEYC_F3),
    tty_default_key_xterm::new(c"\x1bO_R", keyc::KEYC_F3),
    tty_default_key_xterm::new(c"\x1b[1;_S", keyc::KEYC_F4),
    tty_default_key_xterm::new(c"\x1bO1;_S", keyc::KEYC_F4),
    tty_default_key_xterm::new(c"\x1bO_S", keyc::KEYC_F4),
    tty_default_key_xterm::new(c"\x1b[15;_~", keyc::KEYC_F5),
    tty_default_key_xterm::new(c"\x1b[17;_~", keyc::KEYC_F6),
    tty_default_key_xterm::new(c"\x1b[18;_~", keyc::KEYC_F7),
    tty_default_key_xterm::new(c"\x1b[19;_~", keyc::KEYC_F8),
    tty_default_key_xterm::new(c"\x1b[20;_~", keyc::KEYC_F9),
    tty_default_key_xterm::new(c"\x1b[21;_~", keyc::KEYC_F10),
    tty_default_key_xterm::new(c"\x1b[23;_~", keyc::KEYC_F11),
    tty_default_key_xterm::new(c"\x1b[24;_~", keyc::KEYC_F12),
    tty_default_key_xterm::new(c"\x1b[1;_A", keyc::KEYC_UP),
    tty_default_key_xterm::new(c"\x1b[1;_B", keyc::KEYC_DOWN),
    tty_default_key_xterm::new(c"\x1b[1;_C", keyc::KEYC_RIGHT),
    tty_default_key_xterm::new(c"\x1b[1;_D", keyc::KEYC_LEFT),
    tty_default_key_xterm::new(c"\x1b[1;_H", keyc::KEYC_HOME),
    tty_default_key_xterm::new(c"\x1b[1;_F", keyc::KEYC_END),
    tty_default_key_xterm::new(c"\x1b[5;_~", keyc::KEYC_PPAGE),
    tty_default_key_xterm::new(c"\x1b[6;_~", keyc::KEYC_NPAGE),
    tty_default_key_xterm::new(c"\x1b[2;_~", keyc::KEYC_IC),
    tty_default_key_xterm::new(c"\x1b[3;_~", keyc::KEYC_DC),
];

static TTY_DEFAULT_XTERM_MODIFIERS: [key_code; 10] = [
    0,
    0,
    KEYC_SHIFT,
    KEYC_META | KEYC_IMPLIED_META,
    KEYC_SHIFT | KEYC_META | KEYC_IMPLIED_META,
    KEYC_CTRL,
    KEYC_SHIFT | KEYC_CTRL,
    KEYC_META | KEYC_IMPLIED_META | KEYC_CTRL,
    KEYC_SHIFT | KEYC_META | KEYC_IMPLIED_META | KEYC_CTRL,
    KEYC_META | KEYC_IMPLIED_META,
];

// Default terminfo(5) keys. Any keys that have builtin modifiers (that is,
// where the key itself contains the modifiers) has the KEYC_XTERM flag set so
// a leading escape is not treated as meta (and probably removed).
#[repr(C)]
struct tty_default_key_code {
    code: tty_code_code,
    key: key_code,
}
impl tty_default_key_code {
    const fn new(code: tty_code_code, key: key_code) -> Self {
        Self { code, key }
    }
}

static TTY_DEFAULT_CODE_KEYS: [tty_default_key_code; 136] = [
    // Function keys.
    tty_default_key_code::new(tty_code_code::TTYC_KF1, keyc::KEYC_F1 as key_code),
    tty_default_key_code::new(tty_code_code::TTYC_KF2, keyc::KEYC_F2 as key_code),
    tty_default_key_code::new(tty_code_code::TTYC_KF3, keyc::KEYC_F3 as key_code),
    tty_default_key_code::new(tty_code_code::TTYC_KF4, keyc::KEYC_F4 as key_code),
    tty_default_key_code::new(tty_code_code::TTYC_KF5, keyc::KEYC_F5 as key_code),
    tty_default_key_code::new(tty_code_code::TTYC_KF6, keyc::KEYC_F6 as key_code),
    tty_default_key_code::new(tty_code_code::TTYC_KF7, keyc::KEYC_F7 as key_code),
    tty_default_key_code::new(tty_code_code::TTYC_KF8, keyc::KEYC_F8 as key_code),
    tty_default_key_code::new(tty_code_code::TTYC_KF9, keyc::KEYC_F9 as key_code),
    tty_default_key_code::new(tty_code_code::TTYC_KF10, keyc::KEYC_F10 as key_code),
    tty_default_key_code::new(tty_code_code::TTYC_KF11, keyc::KEYC_F11 as key_code),
    tty_default_key_code::new(tty_code_code::TTYC_KF12, keyc::KEYC_F12 as key_code),
    tty_default_key_code::new(
        tty_code_code::TTYC_KF13,
        keyc::KEYC_F1 as key_code | KEYC_SHIFT,
    ),
    tty_default_key_code::new(
        tty_code_code::TTYC_KF14,
        keyc::KEYC_F2 as key_code | KEYC_SHIFT,
    ),
    tty_default_key_code::new(
        tty_code_code::TTYC_KF15,
        keyc::KEYC_F3 as key_code | KEYC_SHIFT,
    ),
    tty_default_key_code::new(
        tty_code_code::TTYC_KF16,
        keyc::KEYC_F4 as key_code | KEYC_SHIFT,
    ),
    tty_default_key_code::new(
        tty_code_code::TTYC_KF17,
        keyc::KEYC_F5 as key_code | KEYC_SHIFT,
    ),
    tty_default_key_code::new(
        tty_code_code::TTYC_KF18,
        keyc::KEYC_F6 as key_code | KEYC_SHIFT,
    ),
    tty_default_key_code::new(
        tty_code_code::TTYC_KF19,
        keyc::KEYC_F7 as key_code | KEYC_SHIFT,
    ),
    tty_default_key_code::new(
        tty_code_code::TTYC_KF20,
        keyc::KEYC_F8 as key_code | KEYC_SHIFT,
    ),
    tty_default_key_code::new(
        tty_code_code::TTYC_KF21,
        keyc::KEYC_F9 as key_code | KEYC_SHIFT,
    ),
    tty_default_key_code::new(
        tty_code_code::TTYC_KF22,
        keyc::KEYC_F10 as key_code | KEYC_SHIFT,
    ),
    tty_default_key_code::new(
        tty_code_code::TTYC_KF23,
        keyc::KEYC_F11 as key_code | KEYC_SHIFT,
    ),
    tty_default_key_code::new(
        tty_code_code::TTYC_KF24,
        keyc::KEYC_F12 as key_code | KEYC_SHIFT,
    ),
    tty_default_key_code::new(
        tty_code_code::TTYC_KF25,
        keyc::KEYC_F1 as key_code | KEYC_CTRL,
    ),
    tty_default_key_code::new(
        tty_code_code::TTYC_KF26,
        keyc::KEYC_F2 as key_code | KEYC_CTRL,
    ),
    tty_default_key_code::new(
        tty_code_code::TTYC_KF27,
        keyc::KEYC_F3 as key_code | KEYC_CTRL,
    ),
    tty_default_key_code::new(
        tty_code_code::TTYC_KF28,
        keyc::KEYC_F4 as key_code | KEYC_CTRL,
    ),
    tty_default_key_code::new(
        tty_code_code::TTYC_KF29,
        keyc::KEYC_F5 as key_code | KEYC_CTRL,
    ),
    tty_default_key_code::new(
        tty_code_code::TTYC_KF30,
        keyc::KEYC_F6 as key_code | KEYC_CTRL,
    ),
    tty_default_key_code::new(
        tty_code_code::TTYC_KF31,
        keyc::KEYC_F7 as key_code | KEYC_CTRL,
    ),
    tty_default_key_code::new(
        tty_code_code::TTYC_KF32,
        keyc::KEYC_F8 as key_code | KEYC_CTRL,
    ),
    tty_default_key_code::new(
        tty_code_code::TTYC_KF33,
        keyc::KEYC_F9 as key_code | KEYC_CTRL,
    ),
    tty_default_key_code::new(
        tty_code_code::TTYC_KF34,
        keyc::KEYC_F10 as key_code | KEYC_CTRL,
    ),
    tty_default_key_code::new(
        tty_code_code::TTYC_KF35,
        keyc::KEYC_F11 as key_code | KEYC_CTRL,
    ),
    tty_default_key_code::new(
        tty_code_code::TTYC_KF36,
        keyc::KEYC_F12 as key_code | KEYC_CTRL,
    ),
    tty_default_key_code::new(
        tty_code_code::TTYC_KF37,
        keyc::KEYC_F1 as key_code | KEYC_SHIFT | KEYC_CTRL,
    ),
    tty_default_key_code::new(
        tty_code_code::TTYC_KF38,
        keyc::KEYC_F2 as key_code | KEYC_SHIFT | KEYC_CTRL,
    ),
    tty_default_key_code::new(
        tty_code_code::TTYC_KF39,
        keyc::KEYC_F3 as key_code | KEYC_SHIFT | KEYC_CTRL,
    ),
    tty_default_key_code::new(
        tty_code_code::TTYC_KF40,
        keyc::KEYC_F4 as key_code | KEYC_SHIFT | KEYC_CTRL,
    ),
    tty_default_key_code::new(
        tty_code_code::TTYC_KF41,
        keyc::KEYC_F5 as key_code | KEYC_SHIFT | KEYC_CTRL,
    ),
    tty_default_key_code::new(
        tty_code_code::TTYC_KF42,
        keyc::KEYC_F6 as key_code | KEYC_SHIFT | KEYC_CTRL,
    ),
    tty_default_key_code::new(
        tty_code_code::TTYC_KF43,
        keyc::KEYC_F7 as key_code | KEYC_SHIFT | KEYC_CTRL,
    ),
    tty_default_key_code::new(
        tty_code_code::TTYC_KF44,
        keyc::KEYC_F8 as key_code | KEYC_SHIFT | KEYC_CTRL,
    ),
    tty_default_key_code::new(
        tty_code_code::TTYC_KF45,
        keyc::KEYC_F9 as key_code | KEYC_SHIFT | KEYC_CTRL,
    ),
    tty_default_key_code::new(
        tty_code_code::TTYC_KF46,
        keyc::KEYC_F10 as key_code | KEYC_SHIFT | KEYC_CTRL,
    ),
    tty_default_key_code::new(
        tty_code_code::TTYC_KF47,
        keyc::KEYC_F11 as key_code | KEYC_SHIFT | KEYC_CTRL,
    ),
    tty_default_key_code::new(
        tty_code_code::TTYC_KF48,
        keyc::KEYC_F12 as key_code | KEYC_SHIFT | KEYC_CTRL,
    ),
    tty_default_key_code::new(
        tty_code_code::TTYC_KF49,
        keyc::KEYC_F1 as key_code | KEYC_META | KEYC_IMPLIED_META,
    ),
    tty_default_key_code::new(
        tty_code_code::TTYC_KF50,
        keyc::KEYC_F2 as key_code | KEYC_META | KEYC_IMPLIED_META,
    ),
    tty_default_key_code::new(
        tty_code_code::TTYC_KF51,
        keyc::KEYC_F3 as key_code | KEYC_META | KEYC_IMPLIED_META,
    ),
    tty_default_key_code::new(
        tty_code_code::TTYC_KF52,
        keyc::KEYC_F4 as key_code | KEYC_META | KEYC_IMPLIED_META,
    ),
    tty_default_key_code::new(
        tty_code_code::TTYC_KF53,
        keyc::KEYC_F5 as key_code | KEYC_META | KEYC_IMPLIED_META,
    ),
    tty_default_key_code::new(
        tty_code_code::TTYC_KF54,
        keyc::KEYC_F6 as key_code | KEYC_META | KEYC_IMPLIED_META,
    ),
    tty_default_key_code::new(
        tty_code_code::TTYC_KF55,
        keyc::KEYC_F7 as key_code | KEYC_META | KEYC_IMPLIED_META,
    ),
    tty_default_key_code::new(
        tty_code_code::TTYC_KF56,
        keyc::KEYC_F8 as key_code | KEYC_META | KEYC_IMPLIED_META,
    ),
    tty_default_key_code::new(
        tty_code_code::TTYC_KF57,
        keyc::KEYC_F9 as key_code | KEYC_META | KEYC_IMPLIED_META,
    ),
    tty_default_key_code::new(
        tty_code_code::TTYC_KF58,
        keyc::KEYC_F10 as key_code | KEYC_META | KEYC_IMPLIED_META,
    ),
    tty_default_key_code::new(
        tty_code_code::TTYC_KF59,
        keyc::KEYC_F11 as key_code | KEYC_META | KEYC_IMPLIED_META,
    ),
    tty_default_key_code::new(
        tty_code_code::TTYC_KF60,
        keyc::KEYC_F12 as key_code | KEYC_META | KEYC_IMPLIED_META,
    ),
    tty_default_key_code::new(
        tty_code_code::TTYC_KF61,
        keyc::KEYC_F1 as key_code | KEYC_META | KEYC_IMPLIED_META | KEYC_SHIFT,
    ),
    tty_default_key_code::new(
        tty_code_code::TTYC_KF62,
        keyc::KEYC_F2 as key_code | KEYC_META | KEYC_IMPLIED_META | KEYC_SHIFT,
    ),
    tty_default_key_code::new(
        tty_code_code::TTYC_KF63,
        keyc::KEYC_F3 as key_code | KEYC_META | KEYC_IMPLIED_META | KEYC_SHIFT,
    ),
    tty_default_key_code::new(tty_code_code::TTYC_KICH1, keyc::KEYC_IC as key_code),
    tty_default_key_code::new(tty_code_code::TTYC_KDCH1, keyc::KEYC_DC as key_code),
    tty_default_key_code::new(tty_code_code::TTYC_KHOME, keyc::KEYC_HOME as key_code),
    tty_default_key_code::new(tty_code_code::TTYC_KEND, keyc::KEYC_END as key_code),
    tty_default_key_code::new(tty_code_code::TTYC_KNP, keyc::KEYC_NPAGE as key_code),
    tty_default_key_code::new(tty_code_code::TTYC_KPP, keyc::KEYC_PPAGE as key_code),
    tty_default_key_code::new(tty_code_code::TTYC_KCBT, keyc::KEYC_BTAB as key_code),
    // Arrow keys from terminfo.
    tty_default_key_code::new(
        tty_code_code::TTYC_KCUU1,
        keyc::KEYC_UP as key_code | KEYC_CURSOR,
    ),
    tty_default_key_code::new(
        tty_code_code::TTYC_KCUD1,
        keyc::KEYC_DOWN as key_code | KEYC_CURSOR,
    ),
    tty_default_key_code::new(
        tty_code_code::TTYC_KCUB1,
        keyc::KEYC_LEFT as key_code | KEYC_CURSOR,
    ),
    tty_default_key_code::new(
        tty_code_code::TTYC_KCUF1,
        keyc::KEYC_RIGHT as key_code | KEYC_CURSOR,
    ),
    // Key and modifier capabilities.
    tty_default_key_code::new(
        tty_code_code::TTYC_KDC2,
        keyc::KEYC_DC as key_code | KEYC_SHIFT,
    ),
    tty_default_key_code::new(
        tty_code_code::TTYC_KDC3,
        keyc::KEYC_DC as key_code | KEYC_META | KEYC_IMPLIED_META,
    ),
    tty_default_key_code::new(
        tty_code_code::TTYC_KDC4,
        keyc::KEYC_DC as key_code | KEYC_SHIFT | KEYC_META | KEYC_IMPLIED_META,
    ),
    tty_default_key_code::new(
        tty_code_code::TTYC_KDC5,
        keyc::KEYC_DC as key_code | KEYC_CTRL,
    ),
    tty_default_key_code::new(
        tty_code_code::TTYC_KDC6,
        keyc::KEYC_DC as key_code | KEYC_SHIFT | KEYC_CTRL,
    ),
    tty_default_key_code::new(
        tty_code_code::TTYC_KDC7,
        keyc::KEYC_DC as key_code | KEYC_META | KEYC_IMPLIED_META | KEYC_CTRL,
    ),
    tty_default_key_code::new(
        tty_code_code::TTYC_KIND,
        keyc::KEYC_DOWN as key_code | KEYC_SHIFT,
    ),
    tty_default_key_code::new(
        tty_code_code::TTYC_KDN2,
        keyc::KEYC_DOWN as key_code | KEYC_SHIFT,
    ),
    tty_default_key_code::new(
        tty_code_code::TTYC_KDN3,
        keyc::KEYC_DOWN as key_code | KEYC_META | KEYC_IMPLIED_META,
    ),
    tty_default_key_code::new(
        tty_code_code::TTYC_KDN4,
        keyc::KEYC_DOWN as key_code | KEYC_SHIFT | KEYC_META | KEYC_IMPLIED_META,
    ),
    tty_default_key_code::new(
        tty_code_code::TTYC_KDN5,
        keyc::KEYC_DOWN as key_code | KEYC_CTRL,
    ),
    tty_default_key_code::new(
        tty_code_code::TTYC_KDN6,
        keyc::KEYC_DOWN as key_code | KEYC_SHIFT | KEYC_CTRL,
    ),
    tty_default_key_code::new(
        tty_code_code::TTYC_KDN7,
        keyc::KEYC_DOWN as key_code | KEYC_META | KEYC_IMPLIED_META | KEYC_CTRL,
    ),
    tty_default_key_code::new(
        tty_code_code::TTYC_KEND2,
        keyc::KEYC_END as key_code | KEYC_SHIFT,
    ),
    tty_default_key_code::new(
        tty_code_code::TTYC_KEND3,
        keyc::KEYC_END as key_code | KEYC_META | KEYC_IMPLIED_META,
    ),
    tty_default_key_code::new(
        tty_code_code::TTYC_KEND4,
        keyc::KEYC_END as key_code | KEYC_SHIFT | KEYC_META | KEYC_IMPLIED_META,
    ),
    tty_default_key_code::new(
        tty_code_code::TTYC_KEND5,
        keyc::KEYC_END as key_code | KEYC_CTRL,
    ),
    tty_default_key_code::new(
        tty_code_code::TTYC_KEND6,
        keyc::KEYC_END as key_code | KEYC_SHIFT | KEYC_CTRL,
    ),
    tty_default_key_code::new(
        tty_code_code::TTYC_KEND7,
        keyc::KEYC_END as key_code | KEYC_META | KEYC_IMPLIED_META | KEYC_CTRL,
    ),
    tty_default_key_code::new(
        tty_code_code::TTYC_KHOM2,
        keyc::KEYC_HOME as key_code | KEYC_SHIFT,
    ),
    tty_default_key_code::new(
        tty_code_code::TTYC_KHOM3,
        keyc::KEYC_HOME as key_code | KEYC_META | KEYC_IMPLIED_META,
    ),
    tty_default_key_code::new(
        tty_code_code::TTYC_KHOM4,
        keyc::KEYC_HOME as key_code | KEYC_SHIFT | KEYC_META | KEYC_IMPLIED_META,
    ),
    tty_default_key_code::new(
        tty_code_code::TTYC_KHOM5,
        keyc::KEYC_HOME as key_code | KEYC_CTRL,
    ),
    tty_default_key_code::new(
        tty_code_code::TTYC_KHOM6,
        keyc::KEYC_HOME as key_code | KEYC_SHIFT | KEYC_CTRL,
    ),
    tty_default_key_code::new(
        tty_code_code::TTYC_KHOM7,
        keyc::KEYC_HOME as key_code | KEYC_META | KEYC_IMPLIED_META | KEYC_CTRL,
    ),
    tty_default_key_code::new(
        tty_code_code::TTYC_KIC2,
        keyc::KEYC_IC as key_code | KEYC_SHIFT,
    ),
    tty_default_key_code::new(
        tty_code_code::TTYC_KIC3,
        keyc::KEYC_IC as key_code | KEYC_META | KEYC_IMPLIED_META,
    ),
    tty_default_key_code::new(
        tty_code_code::TTYC_KIC4,
        keyc::KEYC_IC as key_code | KEYC_SHIFT | KEYC_META | KEYC_IMPLIED_META,
    ),
    tty_default_key_code::new(
        tty_code_code::TTYC_KIC5,
        keyc::KEYC_IC as key_code | KEYC_CTRL,
    ),
    tty_default_key_code::new(
        tty_code_code::TTYC_KIC6,
        keyc::KEYC_IC as key_code | KEYC_SHIFT | KEYC_CTRL,
    ),
    tty_default_key_code::new(
        tty_code_code::TTYC_KIC7,
        keyc::KEYC_IC as key_code | KEYC_META | KEYC_IMPLIED_META | KEYC_CTRL,
    ),
    tty_default_key_code::new(
        tty_code_code::TTYC_KLFT2,
        keyc::KEYC_LEFT as key_code | KEYC_SHIFT,
    ),
    tty_default_key_code::new(
        tty_code_code::TTYC_KLFT3,
        keyc::KEYC_LEFT as key_code | KEYC_META | KEYC_IMPLIED_META,
    ),
    tty_default_key_code::new(
        tty_code_code::TTYC_KLFT4,
        keyc::KEYC_LEFT as key_code | KEYC_SHIFT | KEYC_META | KEYC_IMPLIED_META,
    ),
    tty_default_key_code::new(
        tty_code_code::TTYC_KLFT5,
        keyc::KEYC_LEFT as key_code | KEYC_CTRL,
    ),
    tty_default_key_code::new(
        tty_code_code::TTYC_KLFT6,
        keyc::KEYC_LEFT as key_code | KEYC_SHIFT | KEYC_CTRL,
    ),
    tty_default_key_code::new(
        tty_code_code::TTYC_KLFT7,
        keyc::KEYC_LEFT as key_code | KEYC_META | KEYC_IMPLIED_META | KEYC_CTRL,
    ),
    tty_default_key_code::new(
        tty_code_code::TTYC_KNXT2,
        keyc::KEYC_NPAGE as key_code | KEYC_SHIFT,
    ),
    tty_default_key_code::new(
        tty_code_code::TTYC_KNXT3,
        keyc::KEYC_NPAGE as key_code | KEYC_META | KEYC_IMPLIED_META,
    ),
    tty_default_key_code::new(
        tty_code_code::TTYC_KNXT4,
        keyc::KEYC_NPAGE as key_code | KEYC_SHIFT | KEYC_META | KEYC_IMPLIED_META,
    ),
    tty_default_key_code::new(
        tty_code_code::TTYC_KNXT5,
        keyc::KEYC_NPAGE as key_code | KEYC_CTRL,
    ),
    tty_default_key_code::new(
        tty_code_code::TTYC_KNXT6,
        keyc::KEYC_NPAGE as key_code | KEYC_SHIFT | KEYC_CTRL,
    ),
    tty_default_key_code::new(
        tty_code_code::TTYC_KNXT7,
        keyc::KEYC_NPAGE as key_code | KEYC_META | KEYC_IMPLIED_META | KEYC_CTRL,
    ),
    tty_default_key_code::new(
        tty_code_code::TTYC_KPRV2,
        keyc::KEYC_PPAGE as key_code | KEYC_SHIFT,
    ),
    tty_default_key_code::new(
        tty_code_code::TTYC_KPRV3,
        keyc::KEYC_PPAGE as key_code | KEYC_META | KEYC_IMPLIED_META,
    ),
    tty_default_key_code::new(
        tty_code_code::TTYC_KPRV4,
        keyc::KEYC_PPAGE as key_code | KEYC_SHIFT | KEYC_META | KEYC_IMPLIED_META,
    ),
    tty_default_key_code::new(
        tty_code_code::TTYC_KPRV5,
        keyc::KEYC_PPAGE as key_code | KEYC_CTRL,
    ),
    tty_default_key_code::new(
        tty_code_code::TTYC_KPRV6,
        keyc::KEYC_PPAGE as key_code | KEYC_SHIFT | KEYC_CTRL,
    ),
    tty_default_key_code::new(
        tty_code_code::TTYC_KPRV7,
        keyc::KEYC_PPAGE as key_code | KEYC_META | KEYC_IMPLIED_META | KEYC_CTRL,
    ),
    tty_default_key_code::new(
        tty_code_code::TTYC_KRIT2,
        keyc::KEYC_RIGHT as key_code | KEYC_SHIFT,
    ),
    tty_default_key_code::new(
        tty_code_code::TTYC_KRIT3,
        keyc::KEYC_RIGHT as key_code | KEYC_META | KEYC_IMPLIED_META,
    ),
    tty_default_key_code::new(
        tty_code_code::TTYC_KRIT4,
        keyc::KEYC_RIGHT as key_code | KEYC_SHIFT | KEYC_META | KEYC_IMPLIED_META,
    ),
    tty_default_key_code::new(
        tty_code_code::TTYC_KRIT5,
        keyc::KEYC_RIGHT as key_code | KEYC_CTRL,
    ),
    tty_default_key_code::new(
        tty_code_code::TTYC_KRIT6,
        keyc::KEYC_RIGHT as key_code | KEYC_SHIFT | KEYC_CTRL,
    ),
    tty_default_key_code::new(
        tty_code_code::TTYC_KRIT7,
        keyc::KEYC_RIGHT as key_code | KEYC_META | KEYC_IMPLIED_META | KEYC_CTRL,
    ),
    tty_default_key_code::new(
        tty_code_code::TTYC_KRI,
        keyc::KEYC_UP as key_code | KEYC_SHIFT,
    ),
    tty_default_key_code::new(
        tty_code_code::TTYC_KUP2,
        keyc::KEYC_UP as key_code | KEYC_SHIFT,
    ),
    tty_default_key_code::new(
        tty_code_code::TTYC_KUP3,
        keyc::KEYC_UP as key_code | KEYC_META | KEYC_IMPLIED_META,
    ),
    tty_default_key_code::new(
        tty_code_code::TTYC_KUP4,
        keyc::KEYC_UP as key_code | KEYC_SHIFT | KEYC_META | KEYC_IMPLIED_META,
    ),
    tty_default_key_code::new(
        tty_code_code::TTYC_KUP5,
        keyc::KEYC_UP as key_code | KEYC_CTRL,
    ),
    tty_default_key_code::new(
        tty_code_code::TTYC_KUP6,
        keyc::KEYC_UP as key_code | KEYC_SHIFT | KEYC_CTRL,
    ),
    tty_default_key_code::new(
        tty_code_code::TTYC_KUP7,
        keyc::KEYC_UP as key_code | KEYC_META | KEYC_IMPLIED_META | KEYC_CTRL,
    ),
];

/// Add key to tree.
fn tty_keys_add(tree: &mut Option<Box<tty_key>>, s: &[u8], key: key_code) {
    // An empty string is no key (a user key can be set to one; C reads past its end).
    if s.is_empty() {
        log_debug!("empty key string: 0x{:x}", key);
        return;
    }

    let keystr = key_string_lookup_key(key, 1);
    match tty_keys_find(tree, s).1 {
        None => {
            log_debug!(
                "new key {}: 0x{:x} ({})",
                String::from_utf8_lossy(s),
                key,
                _b(&keystr)
            );
            tty_keys_add1(tree, s, key);
        }
        Some(tk) => {
            log_debug!(
                "replacing key {}: 0x{:x} ({})",
                String::from_utf8_lossy(s),
                key,
                _b(&keystr)
            );
            tk.key = key;
        }
    }
}

/// Add the nodes of a key string (not empty) to the tree.
fn tty_keys_add1(mut tkp: &mut Option<Box<tty_key>>, mut s: &[u8], key: key_code) {
    while let Some(&ch) = s.first() {
        // Allocate a tree entry if there isn't one already.
        let tk = tkp.get_or_insert_with(|| {
            Box::new(tty_key {
                ch,
                key: KEYC_UNKNOWN,
                left: None,
                right: None,
                next: None,
            })
        });

        match ch.cmp(&tk.ch) {
            cmp::Ordering::Equal => {
                // Move forward in string.
                s = &s[1..];

                // If this is the end of the string, no more is necessary.
                if s.is_empty() {
                    tk.key = key;
                    return;
                }

                // Use the child tree for the next character.
                tkp = &mut tk.next;
            }
            cmp::Ordering::Less => tkp = &mut tk.left,
            cmp::Ordering::Greater => tkp = &mut tk.right,
        }
    }
}

/// Initialise a key tree from the table. The tty has a terminal.
pub fn tty_keys_build(tty: &mut tty) {
    // Free the old tree.
    tty.key_tree = None;

    for tdkx in &TTY_DEFAULT_XTERM_KEYS {
        for (j, tty_default_xterm_modifiers_j) in TTY_DEFAULT_XTERM_MODIFIERS
            .iter()
            .copied()
            .enumerate()
            .skip(2)
        {
            // The first _ of the template is the modifier.
            let mut copy = tdkx.template.to_bytes().to_vec();
            match copy.iter().position(|&b| b == b'_') {
                Some(at) => copy[at] = b'0' + j as u8,
                None => copy.push(b'0' + j as u8),
            }

            let key = tdkx.key | tty_default_xterm_modifiers_j;
            tty_keys_add(&mut tty.key_tree, &copy, key);
        }
    }

    for tdkr in &TTY_DEFAULT_RAW_KEYS {
        let s = tdkr.string.to_bytes();
        if !s.is_empty() {
            tty_keys_add(&mut tty.key_tree, s, tdkr.key);
        }
    }

    // The strings are copied out of the terminal, so that the tree can be changed while they are
    // added (the tree and the terminal are two parts of the tty). This runs when the tty opens
    // and when a key option changes.
    let code_keys: Vec<(Vec<u8>, key_code)> = TTY_DEFAULT_CODE_KEYS
        .iter()
        .map(|tdkc| (tty.term().string(tdkc.code).to_vec(), tdkc.key))
        .collect();
    for (s, key) in code_keys {
        if !s.is_empty() {
            tty_keys_add(&mut tty.key_tree, &s, key);
        }
    }

    // The texts are copied out of the options, then added.
    let user_keys = options_read(&[OptionsOwner::Server], |sets| {
        sets[0].find_with("user-keys", |o| {
            (0..=KEYC_NUSER as u32)
                .filter_map(|i| Some((i, o.array_item(i)?.bytes()?.to_vec())))
                .collect::<Vec<_>>()
        })
    })
    .flatten()
    .unwrap_or_default();
    for (i, s) in user_keys {
        tty_keys_add(&mut tty.key_tree, &s, KEYC_USER + i as u64);
    }
}

/// Free the entire key tree.
pub fn tty_keys_free(tty: &mut tty) {
    tty.key_tree = None;
}

/// Lookup a key in the tree: how many bytes of `buf` matched (also when no node is found), and
/// the node. A node is found when `buf` is used up, or at a leaf that has a key.
fn tty_keys_find<'a>(
    tree: &'a mut Option<Box<tty_key>>,
    mut buf: &[u8],
) -> (usize, Option<&'a mut tty_key>) {
    let mut size = 0;
    let mut cur = tree.as_deref_mut();
    while let Some(tk) = cur {
        // If no data, no match
        let Some((&ch, rest)) = buf.split_first() else {
            break;
        };

        // Pick the next in the sequence
        match tk.ch.cmp(&ch) {
            cmp::Ordering::Equal => {
                // Move forward in the string
                buf = rest;
                size += 1;

                // At the end of the string, return the current node
                if buf.is_empty() || (tk.next.is_none() && tk.key != KEYC_UNKNOWN) {
                    return (size, Some(tk));
                }

                // Move into the next tree for the following character
                cur = tk.next.as_deref_mut();
            }
            cmp::Ordering::Greater => cur = tk.left.as_deref_mut(),
            cmp::Ordering::Less => cur = tk.right.as_deref_mut(),
        }
    }
    // If the node is NULL, this is the end of the tree. No match
    (size, None)
}

/// Look for the end of a bracketed paste at the start of `buf`: its size.
fn tty_keys_paste_end(buf: &[u8]) -> Reply<usize> {
    const PASTE_END: &[u8] = b"\x1b[201~";

    tty_keys_prefix(buf, PASTE_END).map(|_| PASTE_END.len())
}

/// Look up the reply or key at the start of `buf`. `expired` is true when the timer of an
/// incomplete key has run out, so that the start of a longer key is a key as it is.
fn tty_keys_next1(c: &mut client, buf: &[u8], expired: bool) -> Reply<KeyParse> {
    let Some(&first) = buf.first() else {
        return Err(Stop::No);
    };

    // Inside a paste, look only for the end marker and UTF-8. Anything else,
    // also a terminal reply, is pasted text.
    if c.flags.intersects(client_flag::BRACKETPASTING) {
        match tty_keys_paste_end(buf) {
            Ok(size) => {
                let key = keyc::KEYC_PASTE_END as u64 | KEYC_IMPLIED_META;
                return Ok(KeyParse {
                    no_meta: true,
                    ..KeyParse::key(key, size)
                });
            }
            Err(Stop::Partial) if !expired => return Err(Stop::Partial),
            Err(_) => (),
        }
        return tty_keys_utf8(first, buf, expired);
    }

    // Is this a terminal reply, mouse event or extended key?
    match tty_keys_reply(c, buf) {
        Ok(parsed) => return Ok(parsed),
        Err(Stop::Partial) if !expired => return Err(Stop::Partial),
        Err(_) => (),
    }

    // Is this a known key?
    let tty = &mut c.tty;
    let (matched, tk) = tty_keys_find(&mut tty.key_tree, buf);
    if let Some(tk) = &tk
        && tk.key != KEYC_UNKNOWN
    {
        let mut tk1 = Some(&**tk);
        while let Some(k) = tk1 {
            log_debug!(
                "{}: keys in list: %#{}",
                _b(client_name_of(&tty.name)),
                k.key
            );
            tk1 = k.next.as_deref();
        }
        if tk.next.is_some() && !expired {
            return Err(Stop::Partial);
        }
        // A key with an implied Meta already includes its Escape, and focus and theme reports
        // never have a Meta modifier.
        let key = tk.key;
        let no_meta = key & KEYC_IMPLIED_META != 0
            || [
                keyc::KEYC_FOCUS_IN,
                keyc::KEYC_FOCUS_OUT,
                keyc::KEYC_REPORT_DARK_THEME,
                keyc::KEYC_REPORT_LIGHT_THEME,
            ]
            .into_iter()
            .any(|k| key == k as u64);
        return Ok(KeyParse {
            no_meta,
            ..KeyParse::key(key, matched)
        });
    }

    // Is this the start of a known key?
    if tk.is_some() && !expired {
        return Err(Stop::Partial);
    }

    tty_keys_utf8(first, buf, expired)
}

/// The key of a UTF-8 character of more than one byte at the start of `buf`.
fn tty_keys_utf8(first: u8, buf: &[u8], expired: bool) -> Reply<KeyParse> {
    // Is this valid UTF-8?
    let mut ud = utf8_data::new([], 0, 0, 0);
    let mut more = utf8_open(&mut ud, first);
    if more == utf8_state::UTF8_MORE {
        let size = ud.size as usize;
        if buf.len() < size {
            if !expired {
                return Err(Stop::Partial);
            }
            return Err(Stop::No);
        }
        for &b in buf.get(1..size).unwrap_or_default() {
            more = utf8_append(&mut ud, b);
        }
        if more != utf8_state::UTF8_DONE {
            return Err(Stop::No);
        }

        let (state, uc) = utf8_from_data(&ud);
        if state != utf8_state::UTF8_DONE {
            return Err(Stop::No);
        }

        return Ok(KeyParse::key(uc as u64, size));
    }

    Err(Stop::No)
}

/// Why a parser of a reply of the terminal gives no reply.
#[derive(Debug, Eq, PartialEq, Clone, Copy)]
enum Stop {
    /// The input is not this reply.
    No,
    /// The input is the start of this reply: more input is needed.
    Partial,
}

/// The result of a parser of a reply of the terminal: the reply, or why there is none.
type Reply<T> = Result<T, Stop>;

/// Skip `prefix` at the start of `buf`. The input is not the reply at the first byte that is not
/// the byte of the prefix, and it is the start of the reply if it ends first.
fn tty_keys_prefix<'a>(buf: &'a [u8], prefix: &[u8]) -> Reply<&'a [u8]> {
    for (i, &want) in prefix.iter().enumerate() {
        match buf.get(i) {
            None => return Err(Stop::Partial),
            Some(&b) if b != want => return Err(Stop::No),
            Some(_) => (),
        }
    }
    buf.get(prefix.len()..).ok_or(Stop::Partial)
}

/// The number that `strtoul(s, &end, 10)` reads, and the number of bytes it uses; none if there is
/// no number (C gives 0 and `end` is `s`). It skips white space and takes a sign, and a number
/// that does not fit gives `ULONG_MAX`, as in the C and the UTF-8 locales of glibc.
fn tty_keys_strtoul(s: &[u8]) -> Option<(u64, usize)> {
    let mut at = s
        .iter()
        .take_while(|&&b| matches!(b, b' ' | b'\t'..=b'\r'))
        .count();
    let negative = s.get(at) == Some(&b'-');
    if matches!(s.get(at), Some(b'-' | b'+')) {
        at += 1;
    }
    let digits = s[at..].iter().take_while(|b| b.is_ascii_digit()).count();
    if digits == 0 {
        return None;
    }
    let mut value: Option<u64> = Some(0);
    for &b in &s[at..at + digits] {
        value = value
            .and_then(|v| v.checked_mul(10))
            .and_then(|v| v.checked_add(u64::from(b - b'0')));
    }
    let value = match value {
        None => u64::MAX,
        Some(v) if negative => v.wrapping_neg(),
        Some(v) => v,
    };
    Some((value, at + digits))
}

/// What `sscanf(s, "%u")` reads: the number as the `unsigned int` of C stores it, and the number
/// of bytes it uses.
fn tty_keys_scan_u(s: &[u8]) -> Option<(u32, usize)> {
    tty_keys_strtoul(s).map(|(value, used)| (value as u32, used))
}

/// What `sscanf(s, "<prefix>%u;%u")` reads when it gives 2, where `prefix` is plain text.
fn tty_keys_scan_uu(s: &[u8], prefix: &[u8]) -> Option<(u32, u32)> {
    let s = s.strip_prefix(prefix)?;
    let (first, used) = tty_keys_scan_u(s)?;
    let s = s[used..].strip_prefix(b";")?;
    let (second, _) = tty_keys_scan_u(s)?;
    Some((first, second))
}

/// A reply of the terminal to the primary or secondary device attributes request: the size of the
/// reply and the numbers in it. `marker` is the byte after `\x1b[`: `?` or `>`. Only a reply that
/// ends in c is one, so a reply of another kind (such as a theme report) is not taken for it.
fn tty_keys_da_parse(buf: &[u8], marker: u8) -> Reply<(usize, Vec<u32>)> {
    let rest = tty_keys_prefix(buf, &[b'\x1b', b'[', marker])?;
    if rest.is_empty() {
        return Err(Stop::Partial);
    }

    // Copy the rest up to a c.
    for i in 0..128 {
        let b = *rest.get(i).ok_or(Stop::Partial)?;
        if b.is_ascii_lowercase() {
            if b != b'c' {
                return Err(Stop::No);
            }
            // Convert all arguments to numbers: C reads the text up to a NUL.
            let params = until_nul(&rest[..i])
                .split(|&b| b == b';')
                .take(32)
                .map(|token| match tty_keys_strtoul(token) {
                    Some((value, used)) if used == token.len() => value as u32,
                    _ => 0,
                })
                .collect();
            return Ok((4 + i, params));
        }
    }
    Err(Stop::No)
}

/// The features that the numbers of a primary device attributes reply give (a level from 1 to 5,
/// then the codes of the features).
fn tty_keys_da_features(params: &[u32]) -> Vec<&'static [u8]> {
    if !matches!(params.first(), Some(61..=65)) {
        return Vec::new();
    }
    params[1..]
        .iter()
        .filter_map(|p| match p {
            4 => Some(&b"sixel"[..]),
            21 => Some(b"margins"),
            28 => Some(b"rectfill"),
            52 => Some(b"clipboard"),
            _ => None,
        })
        .collect()
}

/// The terminal that the first number of a secondary device attributes reply names. C takes the
/// low byte of the number, so 77, 84 and 85 (and the numbers that end like them) are M, T and U.
fn tty_keys_da2_terminal(params: &[u32]) -> Option<&'static CStr> {
    match params.first().map(|&p| p as u8) {
        Some(b'M') => Some(c"mintty"),
        Some(b'T') => Some(c"tmux"),
        Some(b'U') => Some(c"rxvt-unicode"),
        _ => None,
    }
}

/// A synchronized update mode reply, \x1b[?2026;Ps$y: the size and Ps.
fn tty_keys_sync_parse(buf: &[u8]) -> Reply<(usize, u8)> {
    const PREFIX: &[u8] = b"\x1b[?2026;";

    let rest = tty_keys_prefix(buf, PREFIX)?;
    let (&status, rest) = rest.split_first().ok_or(Stop::Partial)?;
    if !(b'0'..=b'4').contains(&status) {
        return Err(Stop::No);
    }
    tty_keys_prefix(rest, b"$y")?;
    Ok((PREFIX.len() + 3, status - b'0'))
}

/// An OSC 7501 program status reply, \x1b]7501;? with keys or without, ended by BEL or ST: its
/// size. It is at most 4096 bytes.
fn tty_keys_program_status_parse(buf: &[u8]) -> Reply<usize> {
    const LIMIT: usize = 4096;
    let rest = tty_keys_prefix(buf, b"\x1b]7501;?")?;
    match rest.first() {
        None => return Err(Stop::Partial),
        Some(b':' | b'\x07') => (),
        Some(b'\x1b') if rest.get(1).is_none_or(|&b| b == b'\\') => (),
        Some(_) => return Err(Stop::No),
    }
    let text = &buf[..buf.len().min(LIMIT)];
    for end in text.len() - rest.len()..text.len() {
        if text[end] == b'\x07' {
            return Ok(end + 1);
        }
        if text[end] == b'\x1b' && text.get(end + 1) == Some(&b'\\') {
            return Ok(end + 2);
        }
    }
    Err(if buf.len() >= LIMIT {
        Stop::No
    } else {
        Stop::Partial
    })
}

/// A Kitty graphics query reply, `\x1b_Gi=31;text\x1b\`: the size and the text, which is printable
/// ASCII and not empty.
fn tty_keys_kitty_graphics_parse(buf: &[u8]) -> Reply<(usize, &[u8])> {
    let rest = tty_keys_prefix(buf, b"\x1b_Gi=31;")?;
    let end = rest
        .iter()
        .position(|&b| !(b' '..=b'~').contains(&b))
        .ok_or(Stop::Partial)?;
    if rest[end] != b'\x1b' {
        return Err(Stop::No);
    }
    let &after = rest.get(end + 1).ok_or(Stop::Partial)?;
    if end == 0 || after != b'\\' {
        return Err(Stop::No);
    }
    Ok((buf.len() - rest.len() + end + 2, &rest[..end]))
}

/// An extended device attributes reply, \x1bP>|text\x1b\: the size and the text, up to its first
/// NUL as C reads it.
fn tty_keys_xda_parse(buf: &[u8]) -> Reply<(usize, &[u8])> {
    let rest = tty_keys_prefix(buf, b"\x1bP>|")?;
    if rest.is_empty() {
        return Err(Stop::Partial);
    }

    // Copy the rest up to \x1b\.
    for i in 0..127 {
        let b = *rest.get(i).ok_or(Stop::Partial)?;
        if i > 0 && rest[i - 1] == b'\x1b' && b == b'\\' {
            return Ok((5 + i, until_nul(&rest[..i - 1])));
        }
    }
    Err(Stop::No)
}

/// The terminal that the text of an extended device attributes reply starts with. C compares as
/// many bytes as the name has, but 7 for `"WezTerm "` (no space is needed).
fn tty_keys_xda_terminal(text: &[u8]) -> Option<&'static CStr> {
    const TERMINALS: [(&[u8], &CStr); 9] = [
        (b"iTerm2 ", c"iTerm2"),
        (b"tmux ", c"tmux"),
        (b"XTerm(", c"XTerm"),
        (b"mintty ", c"mintty"),
        (b"foot(", c"foot"),
        (b"kitty(", c"kitty"),
        (b"WezTerm", c"WezTerm"),
        (b"ghostty ", c"ghostty"),
        (b"Rio ", c"Rio"),
    ];
    TERMINALS
        .iter()
        .find(|(prefix, _)| text.starts_with(prefix))
        .map(|&(_, name)| name)
}

/// A foreground or background colour reply, \x1b]10;colour or \x1b]11;colour, ended by \x1b\ or
/// \x07.
#[derive(Debug, Eq, PartialEq)]
struct ColoursReply {
    /// The size of the reply.
    size: usize,
    /// The reply is the foreground colour (10), not the background colour (11).
    fg: bool,
    /// The colour, none if the reply has no colour or the colour is not valid.
    colour: Option<i32>,
}

fn tty_keys_colours_parse(buf: &[u8]) -> Reply<ColoursReply> {
    // The start is always \x1b]1 and 0 or 1 and ;.
    let rest = tty_keys_prefix(buf, b"\x1b]1")?;
    let (&which, rest) = rest.split_first().ok_or(Stop::Partial)?;
    if which != b'0' && which != b'1' {
        return Err(Stop::No);
    }
    let rest = tty_keys_prefix(rest, b";")?;
    if rest.is_empty() {
        return Err(Stop::Partial);
    }

    // Copy the rest up to \x1b\ or \x07.
    for i in 0..127 {
        let b = *rest.get(i).ok_or(Stop::Partial)?;
        if (i > 0 && rest[i - 1] == b'\x1b' && b == b'\\') || b == b'\x07' {
            let mut text = &rest[..i];
            if let Some(&b'\x1b') = text.last() {
                text = &text[..i - 1];
            }
            let colour = if i == 0 { -1 } else { colour_parse_x11(text) };
            return Ok(ColoursReply {
                size: 6 + i,
                fg: which == b'0',
                colour: (colour != -1).then_some(colour),
            });
        }
    }
    Err(Stop::No)
}

/// A window size reply: \x1b[8;rows;columnst in characters, or \x1b[4;height;widtht in pixels.
#[derive(Debug, Eq, PartialEq)]
enum WinszReply {
    /// The size in characters.
    Chars { size: usize, sx: u32, sy: u32 },
    /// The size in pixels.
    Pixels {
        size: usize,
        xpixel: u32,
        ypixel: u32,
    },
    /// A reply of the right form that is neither: the text between \x1b[ and t.
    Unknown(Vec<u8>),
}

fn tty_keys_winsz_parse(buf: &[u8]) -> Reply<WinszReply> {
    // First two bytes are always \x1b[.
    let rest = tty_keys_prefix(buf, b"\x1b[")?;
    if rest.is_empty() {
        return Err(Stop::Partial);
    }

    // Stop at either 't' or anything that isn't a number or ';'. The text is at most 61 bytes.
    let mut end = 2;
    while end < buf.len() && end != 64 {
        if buf[end] == b't' || !(buf[end].is_ascii_digit() || buf[end] == b';') {
            break;
        }
        end += 1;
    }
    if end == buf.len() {
        return Err(Stop::Partial);
    }
    if end == 64 || buf[end] != b't' {
        return Err(Stop::No);
    }
    let text = &buf[2..end];

    // Try to parse the window size sequence.
    if let Some((sy, sx)) = tty_keys_scan_uu(text, b"8;") {
        Ok(WinszReply::Chars {
            size: end + 1,
            sx,
            sy,
        })
    } else if let Some((ypixel, xpixel)) = tty_keys_scan_uu(text, b"4;") {
        Ok(WinszReply::Pixels {
            size: end + 1,
            xpixel,
            ypixel,
        })
    } else {
        Ok(WinszReply::Unknown(text.to_vec()))
    }
}

/// The key of an extended key sequence, with the keys that C has for a number and the modifiers.
/// `bspace` is the erase character of the terminal (VERASE). None if the number is not a
/// character.
fn tty_keys_extended_key_code(
    number: u32,
    mut modifiers: u32,
    bspace: libc::cc_t,
) -> Option<key_code> {
    let mut nkey: key_code = if bspace != libc::_POSIX_VDISABLE && number == bspace as u32 {
        keyc::KEYC_BSPACE as key_code
    } else {
        number as key_code
    };

    // Convert UTF-32 codepoint into internal representation.
    if nkey != keyc::KEYC_BSPACE as key_code && (nkey & !0x7f) != 0 {
        let mut ud = utf8_data::new([], 0, 0, 0);
        if utf8_fromwc(nkey as wchar_t, &mut ud) != utf8_state::UTF8_DONE {
            return None;
        }
        let (state, uc) = utf8_from_data(&ud);
        if state != utf8_state::UTF8_DONE {
            return None;
        }
        nkey = uc as key_code;
    }

    // Update the modifiers.
    if modifiers > 0 {
        modifiers -= 1;
        if (modifiers & 1) != 0 {
            nkey |= KEYC_SHIFT;
        }
        if (modifiers & 2) != 0 {
            nkey |= KEYC_META | KEYC_IMPLIED_META; /* Alt */
        }
        if (modifiers & 4) != 0 {
            nkey |= KEYC_CTRL;
        }
        if (modifiers & 8) != 0 {
            nkey |= KEYC_META | KEYC_IMPLIED_META; /* Meta */
        }
    }

    // Convert S-Tab into Backtab.
    if (nkey & KEYC_MASK_KEY) == b'\x09' as key_code && (nkey & KEYC_SHIFT) != 0 {
        nkey = (keyc::KEYC_BTAB as u64) | (nkey & !KEYC_MASK_KEY & !KEYC_SHIFT);
    }

    // Deal with the Shift modifier when present alone. The problem is that
    // in mode 2 some terminals would report shifted keys, like S-a, as
    // just A, and some as S-A.
    //
    // Because we need an unambiguous internal representation, and because
    // restoring the Shift modifier when it's missing would require knowing
    // the keyboard layout, and because S-A would cause a lot of issues
    // downstream, we choose to lose the Shift for all printable
    // characters.
    //
    // That still leaves some ambiguity, such as C-S-A vs. C-A, but that's
    // OK, and applications can handle that.
    let onlykey: key_code = nkey & KEYC_MASK_KEY;
    if ((onlykey > 0x20 && onlykey < 0x7f) || KEYC_IS_UNICODE(nkey))
        && (nkey & KEYC_MASK_MODIFIERS) == KEYC_SHIFT
    {
        nkey &= !KEYC_SHIFT;
    }

    Some(nkey)
}

/// An extended key sequence: \x1b[27;m;k~ or \x1b[k;mu, where k is the key as a number and m is a
/// modifier. The size of the sequence, k and m.
fn tty_keys_extended_key_parse(buf: &[u8]) -> Reply<(usize, u32, u32)> {
    // First two bytes are always \x1b[.
    let rest = tty_keys_prefix(buf, b"\x1b[")?;
    if rest.is_empty() {
        return Err(Stop::Partial);
    }

    // Look for a terminator. Stop at either '~' or anything that isn't a
    // number or ';'. The text is at most 61 bytes.
    let mut end = 2;
    while end < buf.len() && end != 64 {
        if buf[end] == b'~' || !(buf[end].is_ascii_digit() || buf[end] == b';') {
            break;
        }
        end += 1;
    }
    if end == buf.len() {
        return Err(Stop::Partial);
    }
    if end == 64 || (buf[end] != b'~' && buf[end] != b'u') {
        return Err(Stop::No);
    }
    let text = &buf[2..end];

    // Try to parse either form of key.
    let (number, modifiers) = if buf[end] == b'~' {
        let (modifiers, number) = tty_keys_scan_uu(text, b"27;").ok_or(Stop::No)?;
        (number, modifiers)
    } else {
        tty_keys_scan_uu(text, b"").ok_or(Stop::No)?
    };
    Ok((end + 1, number, modifiers))
}

/// A mouse sequence: its size and the event in it.
#[derive(Debug, Eq, PartialEq)]
struct MouseSeq {
    /// The size of the sequence.
    size: usize,
    /// The sequence is the SGR form (\x1b[<), not the old one (\x1b[M).
    sgr: bool,
    /// The event, none for a sequence that is dropped (a button or position that is out of range,
    /// or the release of a wheel).
    event: Option<MouseFields>,
}

#[derive(Debug, Eq, PartialEq)]
struct MouseFields {
    x: u32,
    y: u32,
    b: u32,
    sgr_type: u8,
    sgr_b: u32,
}

/// Read the digits of a number at `at` up to a byte for which `end` is true: the number (it wraps
/// as the `u_int` of C does) and the byte. `at` is after that byte.
fn tty_keys_mouse_number(buf: &[u8], at: &mut usize, end: impl Fn(u8) -> bool) -> Reply<(u32, u8)> {
    let mut number: u32 = 0;
    loop {
        let ch = *buf.get(*at).ok_or(Stop::Partial)?;
        *at += 1;
        if end(ch) {
            return Ok((number, ch));
        }
        if !ch.is_ascii_digit() {
            return Err(Stop::No);
        }
        number = number.wrapping_mul(10).wrapping_add(u32::from(ch - b'0'));
    }
}

/// Standard mouse sequences are \x1b[M followed by three characters indicating button, X and Y,
/// all based at 32 with 1,1 top-left.
///
/// UTF-8 mouse sequences are similar but the three are expressed as UTF-8 characters.
///
/// SGR extended mouse sequences are \x1b[< followed by three numbers in decimal and separated by
/// semicolons indicating button, X and Y. A trailing 'M' is click or scroll and trailing 'm'
/// release. All are based at 0 with 1,1 top-left.
fn tty_keys_mouse_parse(buf: &[u8]) -> Reply<MouseSeq> {
    // First two bytes are always \x1b[.
    let rest = tty_keys_prefix(buf, b"\x1b[")?;

    // Third byte is M in old standard (and UTF-8 extension which we do not
    // support), < in SGR extension.
    match rest.first().ok_or(Stop::Partial)? {
        b'M' => {
            // Read the three inputs.
            let &[b, x, y] = buf.get(3..6).ok_or(Stop::Partial)? else {
                return Err(Stop::Partial);
            };
            let (b, x, y) = (u32::from(b), u32::from(x), u32::from(y));

            // Check and return the mouse input.
            let event =
                (b >= MOUSE_PARAM_BTN_OFF && x >= MOUSE_PARAM_POS_OFF && y >= MOUSE_PARAM_POS_OFF)
                    .then(|| MouseFields {
                        x: x - MOUSE_PARAM_POS_OFF,
                        y: y - MOUSE_PARAM_POS_OFF,
                        b: b - MOUSE_PARAM_BTN_OFF,
                        sgr_type: b' ',
                        sgr_b: 0,
                    });
            Ok(MouseSeq {
                size: 6,
                sgr: false,
                event,
            })
        }
        b'<' => {
            // Read the three inputs.
            let mut at = 3;
            let (sgr_b, _) = tty_keys_mouse_number(buf, &mut at, |ch| ch == b';')?;
            let (x, _) = tty_keys_mouse_number(buf, &mut at, |ch| ch == b';')?;
            let (y, sgr_type) = tty_keys_mouse_number(buf, &mut at, |ch| ch == b'M' || ch == b'm')?;

            // Check and return the mouse input. Some terminals (like PuTTY 0.63)
            // mistakenly send button-release events for scroll-wheel button-press
            // event. Discard it before it reaches any program running inside
            // tmux.
            let event =
                (x >= 1 && y >= 1 && !(sgr_type == b'm' && MOUSE_WHEEL(sgr_b))).then(|| {
                    MouseFields {
                        x: x - 1,
                        y: y - 1,
                        // Type is M for press, m for release.
                        b: if sgr_type == b'm' { 3 } else { sgr_b },
                        sgr_type,
                        sgr_b,
                    }
                });
            Ok(MouseSeq {
                size: at,
                sgr: true,
                event,
            })
        }
        _ => Err(Stop::No),
    }
}

/// An OSC 52 clipboard reply, \x1b]52;clipboards;base64 ended by \x07 or \x1b\.
#[derive(Debug, Eq, PartialEq)]
struct ClipboardReply {
    /// The size of the reply.
    size: usize,
    /// The clipboard that was used, 0 if none or more than one is named, and the data that the
    /// reply carries, none if there is none or it is not base64.
    data: Option<(u8, Vec<u8>)>,
}

fn tty_keys_clipboard_parse(buf: &[u8]) -> Reply<ClipboardReply> {
    // First five bytes are always \x1b]52;.
    let rest = tty_keys_prefix(buf, b"\x1b]52;")?;
    if rest.is_empty() {
        return Err(Stop::Partial);
    }

    // Find the terminator if any: its start is `end` in `rest`, and `terminator` is its length.
    let (end, terminator) = (0..rest.len())
        .find_map(|i| {
            if rest[i] == b'\x07' {
                Some((i, 1))
            } else if i > 0 && rest[i - 1] == b'\x1b' && rest[i] == b'\\' {
                Some((i, 2))
            } else {
                None
            }
        })
        .ok_or(Stop::Partial)?;
    let size = 5 + end + 1;
    // The data ends where the terminator starts.
    let mut rest = &rest[..end + 1 - terminator];

    // Save which clipboard was used from the second argument. If more than one is specified
    // (should not happen), ignore the argument.
    let mut clip = 0;
    if let [first, b';', ..] = rest
        && *first != b';'
    {
        clip = *first;
    }

    // Skip the second argument.
    while let Some((&first, tail)) = rest.split_first()
        && first != b';'
    {
        rest = tail;
    }
    // No second `;` gives no reply; nothing after it is an empty clipboard.
    if rest.is_empty() {
        return Ok(ClipboardReply { size, data: None });
    }
    // The base64 text is read as a C string: up to the first NUL.
    let text = until_nul(&rest[1..]);

    // Convert from base64.
    Ok(ClipboardReply {
        size,
        data: b64_pton(text).map(|decoded| (clip, decoded)),
    })
}

/// The largest size that a terminal can report.
const CLIENT_MAX_TERM_SIZE: u32 = 10000;

/// Process window size change escape sequences.
fn tty_keys_winsz(tty: &mut tty, buf: &[u8], effects: &mut Vec<Effect>) -> Reply<usize> {
    // If we did not request this, ignore it.
    if !tty
        .flags
        .intersects(tty_flags::TTY_WINSIZEQUERY | tty_flags::TTY_WINSZPIXELS)
    {
        return Err(Stop::No);
    }

    match tty_keys_winsz_parse(buf)? {
        WinszReply::Chars { size, sx, sy } => {
            if !tty.flags.intersects(tty_flags::TTY_WINSIZEQUERY) {
                return Err(Stop::No);
            }
            let resize = tty.flags.intersects(tty_flags::TTY_WINSZAPPLY);
            tty.flags &= !(tty_flags::TTY_WINSIZEQUERY | tty_flags::TTY_WINSZAPPLY);

            // Window size in characters.
            let range = 1..=CLIENT_MAX_TERM_SIZE;
            if !range.contains(&sx) || !range.contains(&sy) {
                log_debug!("ignoring reported size {sx}x{sy}");
                return Ok(size);
            }
            let (xpixel, ypixel) = (tty.xpixel, tty.ypixel);
            if resize {
                effects.push(Effect::Size { sx, sy });
            } else if tty_set_size(tty, sx, sy, xpixel, ypixel) {
                effects.push(Effect::Redraw);
            }
            Ok(size)
        }
        WinszReply::Pixels {
            size,
            xpixel,
            ypixel,
        } => {
            if !tty.flags.intersects(tty_flags::TTY_WINSZPIXELS) {
                return Err(Stop::No);
            }
            tty.flags &= !tty_flags::TTY_WINSZPIXELS;

            // Window size in pixels.
            let char_x = if xpixel != 0 && tty.sx != 0 {
                xpixel / tty.sx
            } else {
                0
            };
            let char_y = if ypixel != 0 && tty.sy != 0 {
                ypixel / tty.sy
            } else {
                0
            };
            let (sx, sy) = (tty.sx, tty.sy);
            if tty_set_size(tty, sx, sy, char_x, char_y) {
                effects.push(Effect::Redraw);
            }
            tty_invalidate(tty);
            effects.push(Effect::Sizes);
            Ok(size)
        }
        WinszReply::Unknown(text) => {
            log_debug!(
                "{}: unrecognized window size sequence: {}",
                _b(client_name_of(&tty.name)),
                _b(&text)
            );
            Err(Stop::No)
        }
    }
}

/// A reply of the terminal. It is found without side effects (`check`) and applied when it is
/// complete and not part of a longer key (`apply`).
#[derive(Clone, Copy)]
enum ReplyKind {
    Clipboard,
    ProgramStatus,
    Sync,
    DeviceAttributes,
    DeviceAttributes2,
    ExtendedDeviceAttributes,
    Colours,
    Palette,
    WindowSize,
    KittyGraphics,
}

impl ReplyKind {
    /// The replies in the order they are looked for.
    const ALL: [ReplyKind; 10] = [
        ReplyKind::Clipboard,
        ReplyKind::ProgramStatus,
        ReplyKind::Sync,
        ReplyKind::DeviceAttributes,
        ReplyKind::DeviceAttributes2,
        ReplyKind::ExtendedDeviceAttributes,
        ReplyKind::Colours,
        ReplyKind::Palette,
        ReplyKind::WindowSize,
        ReplyKind::KittyGraphics,
    ];

    /// The size of this reply at the start of `buf`. A reply that the terminal has given already,
    /// or that was not asked for, is not one.
    fn check(self, tty: &tty, buf: &[u8]) -> Reply<usize> {
        let have = |flag| {
            if tty.flags.intersects(flag) {
                Err(Stop::No)
            } else {
                Ok(())
            }
        };
        match self {
            ReplyKind::Clipboard => tty_keys_clipboard_parse(buf).map(|r| r.size),
            ReplyKind::ProgramStatus => tty_keys_program_status_parse(buf),
            ReplyKind::Sync => {
                have(tty_flags::TTY_HAVESYNC)?;
                tty_keys_sync_parse(buf).map(|(size, _)| size)
            }
            ReplyKind::DeviceAttributes => {
                have(tty_flags::TTY_HAVEDA)?;
                tty_keys_da_parse(buf, b'?').map(|(size, _)| size)
            }
            ReplyKind::DeviceAttributes2 => {
                have(tty_flags::TTY_HAVEDA2)?;
                tty_keys_da_parse(buf, b'>').map(|(size, _)| size)
            }
            ReplyKind::ExtendedDeviceAttributes => {
                have(tty_flags::TTY_HAVEXDA)?;
                tty_keys_xda_parse(buf).map(|(size, _)| size)
            }
            ReplyKind::Colours => tty_keys_colours_parse(buf).map(|r| r.size),
            ReplyKind::KittyGraphics => {
                // A build without images has no such reply.
                if !cfg!(feature = "images") {
                    return Err(Stop::No);
                }
                have(tty_flags::TTY_HAVEKITTYGRAPHICS)?;
                tty_keys_kitty_graphics_parse(buf).map(|(size, _)| size)
            }
            ReplyKind::Palette => match tty_keys_palette_parse(buf) {
                palette_parse::No => Err(Stop::No),
                palette_parse::Partial => Err(Stop::Partial),
                palette_parse::Yes { size, .. } => Ok(size),
            },
            ReplyKind::WindowSize => {
                let chars = tty.flags.intersects(tty_flags::TTY_WINSIZEQUERY);
                let pixels = tty.flags.intersects(tty_flags::TTY_WINSZPIXELS);
                if !chars && !pixels {
                    return Err(Stop::No);
                }
                match tty_keys_winsz_parse(buf)? {
                    WinszReply::Chars { size, .. } if chars => Ok(size),
                    WinszReply::Pixels { size, .. } if pixels => Ok(size),
                    WinszReply::Chars { .. } | WinszReply::Pixels { .. } => Err(Stop::No),
                    WinszReply::Unknown(text) => {
                        log_debug!(
                            "{}: unrecognized window size sequence: {}",
                            _b(client_name_of(&tty.name)),
                            _b(&text)
                        );
                        Err(Stop::No)
                    }
                }
            }
        }
    }

    /// Do what this complete reply at the start of `buf` says, except for what looks a client up
    /// by its ID: that goes to `effects`, which the caller runs when the client is not borrowed
    /// any more.
    fn apply(self, c: &mut client, buf: &[u8], effects: &mut Vec<Effect>) {
        // `check` found the reply, so the handlers cannot fail.
        let _ = match self {
            ReplyKind::Clipboard => tty_keys_clipboard(c, buf, effects),
            ReplyKind::ProgramStatus => tty_keys_program_status(c, buf, effects),
            ReplyKind::Sync => tty_keys_sync(c, buf),
            ReplyKind::DeviceAttributes => tty_keys_device_attributes(c, buf),
            ReplyKind::DeviceAttributes2 => tty_keys_device_attributes2(c, buf),
            ReplyKind::ExtendedDeviceAttributes => tty_keys_extended_device_attributes(c, buf),
            ReplyKind::Colours => {
                let bg = c.tty.bg;
                let reply = tty_keys_colours_reply(&mut c.tty, buf);
                effects.push(Effect::Theme {
                    session: c.session,
                    colours: c.tty.bg != bg,
                });
                reply
            }
            ReplyKind::Palette => tty_keys_palette(buf, effects),
            ReplyKind::WindowSize => tty_keys_winsz(&mut c.tty, buf, effects),
            ReplyKind::KittyGraphics => tty_keys_kitty_graphics(c, buf),
        };
    }
}

/// What a `KeyParse` has besides the key.
enum Parsed {
    Key,
    Mouse(mouse_event),
    Reply(ReplyKind),
}

/// A key or a reply of the terminal at the start of the input.
struct KeyParse {
    /// The key: `KEYC_UNKNOWN` for a reply and for a mouse sequence that is dropped.
    key: key_code,
    /// The number of bytes of the input that it uses.
    size: usize,
    what: Parsed,
    /// An Escape before it is a key of its own, not the Meta modifier.
    no_meta: bool,
}

impl KeyParse {
    fn key(key: key_code, size: usize) -> Self {
        KeyParse {
            key,
            size,
            what: Parsed::Key,
            no_meta: false,
        }
    }
}

/// Look for a terminal reply, mouse event or extended key. These sequences carry their own
/// modifiers, so none can follow an Escape as a Meta prefix.
fn tty_keys_reply(c: &client, buf: &[u8]) -> Reply<KeyParse> {
    let no_meta = |key, size, what| KeyParse {
        key,
        size,
        what,
        no_meta: true,
    };

    for kind in ReplyKind::ALL {
        match kind.check(&c.tty, buf) {
            Ok(size) => return Ok(no_meta(KEYC_UNKNOWN, size, Parsed::Reply(kind))),
            Err(Stop::No) => (),
            Err(Stop::Partial) => return Err(Stop::Partial),
        }
    }

    let mut m = mouse_event::default();
    match tty_keys_mouse(&c.tty, buf, &mut m) {
        Ok(Mouse::Event(size)) => {
            return Ok(no_meta(keyc::KEYC_MOUSE as u64, size, Parsed::Mouse(m)));
        }
        Ok(Mouse::Dropped(size)) => return Ok(no_meta(KEYC_UNKNOWN, size, Parsed::Key)),
        Err(Stop::No) => (),
        Err(Stop::Partial) => return Err(Stop::Partial),
    }

    tty_keys_extended_key(&c.tty, buf).map(|(size, key)| no_meta(key, size, Parsed::Key))
}

/// Look at the start of `input`: a reply of the terminal, a mouse event, a key, or none if it is
/// the start of one and more input is needed. `expired` is true when the timer of an incomplete
/// key has run out, so that the start of a longer key is a key as it is. Nothing is changed: see
/// `tty_keys_apply`.
fn tty_keys_parse(c: &mut client, input: &[u8], expired: bool) -> Option<KeyParse> {
    match tty_keys_next1(c, input, expired) {
        Ok(parsed) => return Some(parsed),
        Err(Stop::Partial) => return None,
        Err(Stop::No) => (),
    }

    // If not a complete key, look for key with an escape prefix (meta modifier).
    if input.first() == Some(&b'\x1b')
        && let Some(rest) = input.get(1..).filter(|rest| !rest.is_empty())
    {
        // Look for a key without the escape.
        match tty_keys_next1(c, rest, expired) {
            Ok(mut parsed) => {
                if parsed.no_meta {
                    // We want the escape key as well as the xterm key, because the xterm
                    // sequence implicitly includes the escape (so if we see \x1b\x1b[1;3D we
                    // know it is an Escape followed by M-Left, not just M-Left). The same
                    // applies to terminal replies, mouse events and extended keys.
                    return Some(KeyParse::key(b'\x1b' as u64, 1));
                }
                parsed.key |= KEYC_META;
                parsed.size += 1;
                return Some(parsed);
            }
            Err(Stop::Partial) => return None,
            Err(Stop::No) => (),
        }
    }

    // At this point, we know the key is not partial (with or without escape). So pass it through
    // even if the timer has not expired.
    let (mut key, size) = match *input {
        [b'\x1b', second, ..] => (second as u64 | KEYC_META, 2),
        [first, ..] => (first as u64, 1),
        [] => return None,
    };

    // C-Space is special.
    if (key & KEYC_MASK_KEY) == c0::C0_NUL as u64 {
        key = b' ' as u64 | KEYC_CTRL | (key & KEYC_META);
    }

    // Check for backspace key using termios VERASE - the terminfo kbs entry is extremely
    // unreliable, so cannot be safely used. termios should have a better idea.
    let bspace: libc::cc_t = c.tty.tio.c_cc[libc::VERASE];
    if bspace != libc::_POSIX_VDISABLE {
        if key == bspace as u64 {
            log_debug!("{}: key {:#x} is BSpace", _b(client_name_of(&c.name)), key);
            key = keyc::KEYC_BSPACE as u64;
        }
        if key == (bspace as u64 | KEYC_META) {
            log_debug!(
                "{}: key {:#x} is M-BSpace",
                _b(client_name_of(&c.name)),
                key
            );
            key = keyc::KEYC_BSPACE as u64 | KEYC_META;
        }
    }

    // Fix up all C0 control codes that don't have a dedicated key into corresponding Ctrl keys.
    // Convert characters in the A-Z range into lowercase, so ^A becomes a|CTRL.
    let mut onlykey = key & KEYC_MASK_KEY;
    if onlykey < 0x20
        && onlykey != c0::C0_HT as u64
        && onlykey != c0::C0_CR as u64
        && onlykey != c0::C0_ESC as u64
    {
        onlykey |= 0x40;
        if onlykey >= b'A' as u64 && onlykey <= b'Z' as u64 {
            onlykey |= 0x20;
        }
        key = onlykey | KEYC_CTRL | (key & KEYC_META);
    }

    Some(KeyParse::key(key, size))
}

/// Apply a complete key or reply at the start of `input`: the terminal reply, or the last mouse
/// state. It gives the mouse event of the key.
fn tty_keys_apply(
    c: &mut client,
    input: &[u8],
    what: Parsed,
    effects: &mut Vec<Effect>,
) -> mouse_event {
    match what {
        Parsed::Key => (),
        Parsed::Mouse(m) => {
            c.tty.mouse_last_x = m.x;
            c.tty.mouse_last_y = m.y;
            c.tty.mouse_last_b = m.b;
            let b = if m.sgr_type != u32::from(b' ') {
                m.sgr_b
            } else {
                m.b
            };
            c.tty.mouse_last_modifiers = (b & MOUSE_MASK_MODIFIERS) as i32;
            return m;
        }
        Parsed::Reply(kind) => kind.apply(c, input, effects),
    }
    mouse_event::default()
}

/// Start the timer of a key that is not complete. When it runs out, the start of the input is
/// taken as a key.
fn tty_keys_start_timer(c: &mut client, input: &[u8]) {
    let mut tv: timeval = timeval {
        tv_sec: 0,
        tv_usec: 0,
    };

    // Get the time period.
    let mut delay = options_global_number("escape-time");
    if delay == 0 {
        delay = 1;
    }
    // Some terminals send the end of a paste in parts: wait longer for the rest.
    if c.flags.intersects(client_flag::BRACKETPASTING)
        && tty_keys_paste_end(input) == Err(Stop::Partial)
    {
        log_debug!(
            "{}: increasing delay (partial paste end)",
            _b(client_name_of(&c.name))
        );
        delay = delay.max(500);
    }
    // Some terminals are slow to answer a query, so wait longer while one is
    // active.
    let id = ClientId(c.id);
    let tty = &mut c.tty;
    // The store of requests is not the table of clients: this reads no client by its ID.
    if tty
        .flags
        .intersects(tty_flags::TTY_WAITFG | tty_flags::TTY_WAITBG)
        || tty.flags.intersects(
            tty_flags::TTY_OSC52QUERY | tty_flags::TTY_WINSIZEQUERY | tty_flags::TTY_WINSZPIXELS,
        )
        || !tty.flags.contains(TTY_ALL_REQUEST_FLAGS)
        || input_client_has_requests(id)
    {
        log_debug!(
            "{}: increasing delay (active query)",
            _b(client_name_of(&c.name))
        );
        delay = delay.max(500);
    }
    tv.tv_sec = delay / 1000;
    tv.tv_usec = ((delay % 1000) * 1000) as libc::suseconds_t;

    // Start the timer: its argument is the ID of the client, which the callback looks up.
    let tty = &mut c.tty;
    tty.key_timer.set(tty_keys_callback, id_bits(id));
    tty.key_timer.add(Some(&tv));

    tty.flags |= tty_flags::TTY_TIMER;
}

/// What a read of the input of a terminal has to do after the client is not borrowed any more:
/// the code that looks a client up by its ID cannot run while the parser has it.
enum Effect {
    /// The reply of the terminal to a clipboard request: give it to the request of a pane, and
    /// make a paste buffer of it if the client asked for one (`paste`).
    Clipboard {
        decoded: Vec<u8>,
        clip: u8,
        paste: bool,
    },
    /// The reply of the terminal with a palette colour.
    Palette { idx: i32, colour: i32 },
    /// The reply of the terminal with its colours: the theme colours of the client change if its
    /// background did (`colours`), and the panes of its session show that the theme changed.
    Theme {
        session: Option<SessionId>,
        colours: bool,
    },
    /// The size that `refresh-client -q` asked for: the client takes it.
    Size { sx: u32, sy: u32 },
    /// The size of the terminal changed: draw the client again.
    Redraw,
    /// The pixel size arrived: work out the window sizes again.
    Sizes,
    /// The terminal takes a program status: give it the one of the active pane.
    ProgramStatus,
}

/// A key of the input of a terminal: the key, its mouse event and the bytes it came from.
type ScanKey = (key_code, mouse_event, Option<std::rc::Rc<[u8]>>);

/// What `tty_keys_scan` found in the input of a terminal.
struct Scan {
    /// The result of `tty_keys_next`.
    result: i32,
    /// The effects of the replies in the input, in order.
    effects: Vec<Effect>,
    /// The key of the input, if there is one.
    key: Option<ScanKey>,
}

/// Look at the input of the terminal of a client, and take what is used out of the buffer.
///
/// The input is looked at first (`tty_keys_parse`), and then taken out of the buffer; the key
/// goes to the client when nothing of the input is held any more. The client is borrowed for
/// all of this (see `tty_keys_parse` for what runs), and the buffer is out of the tty while it is
/// read, so the parsers can change the tty.
fn tty_keys_scan(c: &mut client) -> Scan {
    let mut scan = Scan {
        result: 0,
        effects: Vec::new(),
        key: None,
    };

    // Get key buffer.
    let Some(mut in_) = c.tty.in_.take() else {
        return scan;
    };
    scan.result = tty_keys_scan_buffer(c, &mut in_, &mut scan.effects, &mut scan.key);
    c.tty.in_ = Some(in_);
    scan
}

/// The part of `tty_keys_scan` that reads the buffer `in_` of the tty.
fn tty_keys_scan_buffer(
    c: &mut client,
    in_: &mut EvBuffer,
    effects: &mut Vec<Effect>,
    found: &mut Option<ScanKey>,
) -> i32 {
    let len = in_.len();
    if len == 0 {
        return 0;
    }
    let input = in_.data();
    // log_debug("%s: keys are %zu (%.*s)", (*c).name, len, (int)len, buf);

    // If the client has no session, there is nowhere to send input.
    if c.session.is_none() {
        log_debug!(
            "{}: discard keys with no session",
            _b(client_name_of(&c.name))
        );
        c.tty.key_timer.del();
        c.tty.flags &= !tty_flags::TTY_TIMER;
        in_.drain(len);
        return 1;
    }

    // A paste that takes too long ends.
    if c.flags
        .intersects(client_flag::BRACKETPASTING | client_flag::ASSUMEPASTING)
        && libc::time(null_mut()) - c.paste_time > CLIENT_PASTE_TIME_LIMIT
    {
        log_debug!("{}: paste time limit exceeded", _b(client_name_of(&c.name)));
        c.flags &= !(client_flag::BRACKETPASTING | client_flag::ASSUMEPASTING);
    }

    let mut expired = false;
    let parsed = loop {
        if let Some(parsed) = tty_keys_parse(c, input, expired) {
            break parsed;
        }
        // If timer is going, check for expiration.
        if c.tty.flags.intersects(tty_flags::TTY_TIMER) {
            if c.tty.key_timer.initialized() && !c.tty.key_timer.pending() {
                expired = true;
                continue;
            }
            return 0;
        }
        tty_keys_start_timer(c, input);
        return 0;
    };
    let KeyParse {
        key, size, what, ..
    } = parsed;

    // Remove key timer.
    c.tty.key_timer.del();
    c.tty.flags &= !tty_flags::TTY_TIMER;

    // Apply the terminal reply or the mouse state.
    let m = tty_keys_apply(c, input, what, effects);

    // Check for bracketed paste.
    if (key & KEYC_MASK_KEY) == keyc::KEYC_PASTE_START as u64 {
        c.flags &= !client_flag::ASSUMEPASTING;
        c.flags |= client_flag::BRACKETPASTING;
        c.paste_time = libc::time(null_mut());
        log_debug!("{}: bracket paste on", _b(client_name_of(&c.name)));
    } else if (key & KEYC_MASK_KEY) == keyc::KEYC_PASTE_END as u64 {
        c.flags &= !client_flag::BRACKETPASTING;
        log_debug!("{}: bracket paste off", _b(client_name_of(&c.name)));
    }
    // The keys of a paste, with its markers (the flag is clear after the end one).
    let paste = c.flags.intersects(client_flag::BRACKETPASTING) || KEYC_IS_PASTE(key);

    // Keep the bytes the key came from, so a paste can be written as received.
    let copy: Option<std::rc::Rc<[u8]>> =
        (key != KEYC_UNKNOWN).then(|| std::rc::Rc::from(input.get(..size).unwrap_or_default()));

    // Remove data from buffer, as C does before the key goes to the client: the handler can
    // lose the client and its terminal.
    in_.drain(size);

    // Check for focus events: the flag changes here, and the rest is done after the scope.
    if key == keyc::KEYC_FOCUS_OUT as u64 {
        c.flags &= !client_flag::FOCUSED;
    } else if key == keyc::KEYC_FOCUS_IN as u64 {
        c.flags |= client_flag::FOCUSED;
    }

    let flagged = if paste && key != KEYC_UNKNOWN {
        key | KEYC_PASTE
    } else {
        key
    };
    *found = Some((flagged, m, copy));
    1
}

/// Process at least one key in the buffer of the terminal of a client: 0 if no keys are present, or
/// the client is gone. The key handler can lose the client, whose entry then stays in the table
/// until it is freed, so the client is looked up again for each call.
///
/// The client is borrowed to look at the input (`tty_keys_scan`). The replies that need the client
/// by its ID, the focus events and the key are handled after that, in the order of C.
pub fn tty_keys_next(id: ClientId) -> i32 {
    let Some(scan) = with_state(|st| st.clients.with_mut_any(id, tty_keys_scan)) else {
        return 0;
    };

    for effect in scan.effects {
        match effect {
            Effect::Clipboard {
                decoded,
                clip,
                paste,
            } => {
                input_request_reply(
                    id,
                    InputReply::Clipboard {
                        buf: &decoded,
                        clip,
                    },
                );
                if paste {
                    paste_add_bytes(b"buffer", &decoded);
                }
            }
            Effect::Palette { idx, colour } => {
                input_request_reply(id, InputReply::Palette { idx, c: colour });
            }
            Effect::Size { sx, sy } => server_client_size_changed(id, sx, sy),
            Effect::Redraw => server_redraw_client_id(id),
            Effect::Sizes => recalculate_sizes(),
            Effect::ProgramStatus => server_client_set_program_status(id),
            Effect::Theme { session, colours } => {
                if colours {
                    server_client_update_theme_colours(id);
                    with_state(|st| {
                        st.clients.with_mut_any(id, |c| {
                            if c.tty.flags.intersects(tty_flags::TTY_OPENED) {
                                tty_invalidate(&mut c.tty);
                            }
                        })
                    });
                    server_redraw_client_id(id);
                }
                // A session that is gone has no panes.
                if let Some(session) = session {
                    session_theme_changed(session);
                }
            }
        }
    }

    let Some((key, m, copy)) = scan.key else {
        return scan.result;
    };

    // Check for focus events.
    let plain = key & !KEYC_PASTE;
    if plain == keyc::KEYC_FOCUS_OUT as u64 {
        if let Some(w) = client_window(id) {
            window_update_focus_id(w);
        }
        events_fire_client("client-focus-out", id);
    } else if plain == keyc::KEYC_FOCUS_IN as u64 {
        events_fire_client("client-focus-in", id);
        if let Some(w) = client_window(id) {
            window_update_focus_id(w);
        }
    }

    // Fire the key.
    if key != KEYC_UNKNOWN {
        // A key that is not queued is dropped.
        let _ = server_client_handle_key(
            id,
            Box::new(key_event {
                client: None,
                key,
                m,
                buf: copy,
            }),
        );
    }

    scan.result
}

/// Key timer callback. The argument holds the ID of the client.
extern "C-unwind" fn tty_keys_callback(_fd: i32, _events: i16, arg: *mut c_void) {
    let id: ClientId = id_from_bits(arg);
    if with_client(id, |c| c.tty.flags.intersects(tty_flags::TTY_TIMER)) != Some(true) {
        return;
    }
    while tty_keys_next(id) != 0 {}
}

/// Handle extended key input: the size and the key. This has two forms: \x1b[27;m;k~ and
/// \x1b[k;mu, where k is key as a number and m is a modifier.
fn tty_keys_extended_key(tty: &tty, buf: &[u8]) -> Reply<(usize, key_code)> {
    let (size, number, modifiers) = tty_keys_extended_key_parse(buf)?;

    // Store the key.
    let bspace: libc::cc_t = tty.tio.c_cc[libc::VERASE];
    let nkey = tty_keys_extended_key_code(number, modifiers, bspace).ok_or(Stop::No)?;

    if log_get_level() != 0 {
        log_debug!(
            "{}: extended key {} is {:#x} ({})",
            _b(client_name_of(&tty.name)),
            _b(buf.get(..size).unwrap_or_default()),
            nkey,
            _b(&key_string_lookup_key(nkey, 1))
        );
    }

    Ok((size, nkey))
}

/// The mouse event of a sequence that was handled: its size.
enum Mouse {
    /// The event is in the `mouse_event`.
    Event(usize),
    /// The sequence is a mouse sequence that is not used: a button or position out of range, or
    /// the release of the wheel.
    Dropped(usize),
}

/// Handle mouse key input. The reply is the size of a mouse sequence, with its event in `m`, or
/// that it is a mouse sequence that is dropped.
fn tty_keys_mouse(tty: &tty, buf: &[u8], m: &mut mouse_event) -> Reply<Mouse> {
    let seq = tty_keys_mouse_parse(buf)?;
    log_debug!(
        "{}: {}: {}",
        _b(client_name_of(&tty.name)),
        if seq.sgr {
            "mouse input (SGR)"
        } else {
            "mouse input"
        },
        _b(buf.get(..seq.size).unwrap_or_default())
    );
    let Some(e) = seq.event else {
        return Ok(Mouse::Dropped(seq.size));
    };

    // Fill mouse event. The last mouse state is updated when the event is applied.
    m.lx = tty.mouse_last_x;
    m.x = e.x;
    m.ly = tty.mouse_last_y;
    m.y = e.y;
    m.lb = tty.mouse_last_b;
    m.b = e.b;
    m.sgr_type = e.sgr_type as u32;
    m.sgr_b = e.sgr_b;

    Ok(Mouse::Event(seq.size))
}

/// Handle the OSC 7501 reply: the terminal takes a program status.
fn tty_keys_program_status(c: &mut client, buf: &[u8], effects: &mut Vec<Effect>) -> Reply<usize> {
    let size = tty_keys_program_status_parse(buf)?;

    let features = c.term_features;
    tty_parse_features(
        b"programstatus",
        b",",
        &mut c.term_features,
        Some(&mut c.term_nofeatures),
    );
    if c.term_features != features {
        tty_update_features(c);
        effects.push(Effect::ProgramStatus);
    }
    c.tty.flags |= tty_flags::TTY_HAVEPROGRAMSTATUS;

    Ok(size)
}

/// Handle OSC 52 clipboard input. The reply for the request of a pane, and the paste buffer, go to
/// `effects`.
fn tty_keys_clipboard(c: &mut client, buf: &[u8], effects: &mut Vec<Effect>) -> Reply<usize> {
    let reply = tty_keys_clipboard_parse(buf)?;
    let Some((clip, decoded)) = reply.data else {
        return Ok(reply.size);
    };

    // Create a buffer if requested.
    let paste = c.tty.flags.intersects(tty_flags::TTY_OSC52QUERY);
    if paste {
        c.tty.clipboard_timer.del();
        c.tty.flags &= !tty_flags::TTY_OSC52QUERY;
    }

    // Set reply if any.
    effects.push(Effect::Clipboard {
        decoded,
        clip,
        paste,
    });

    Ok(reply.size)
}

/// Handle primary device attributes input.
fn tty_keys_device_attributes(c: &mut client, buf: &[u8]) -> Reply<usize> {
    if c.tty.flags.intersects(tty_flags::TTY_HAVEDA) {
        return Err(Stop::No);
    }
    let (size, params) = tty_keys_da_parse(buf, b'?')?;

    // Add terminal features.
    for feature in tty_keys_da_features(&params) {
        tty_parse_features(
            feature,
            b",",
            &mut c.term_features,
            Some(&mut c.term_nofeatures),
        );
    }

    tty_update_features(c);
    // The request for DA is the last one: no other reply comes, so nothing waits for one.
    c.tty.flags |= TTY_ALL_REQUEST_FLAGS;
    c.tty.flags &= !(tty_flags::TTY_WAITBG | tty_flags::TTY_WAITFG);

    Ok(size)
}

/// Handle a synchronized update mode response.
fn tty_keys_sync(c: &mut client, buf: &[u8]) -> Reply<usize> {
    if c.tty.flags.intersects(tty_flags::TTY_HAVESYNC) {
        return Err(Stop::No);
    }
    let (size, status) = tty_keys_sync_parse(buf)?;

    if matches!(status, 1..=3) {
        tty_parse_features(
            b"sync",
            b",",
            &mut c.term_features,
            Some(&mut c.term_nofeatures),
        );
        tty_update_features(c);
    }
    log_debug!(
        "{}: received DECRPM {}",
        _b(client_name_of(&c.name)),
        _b(buf.get(..size).unwrap_or_default())
    );
    c.tty.flags |= tty_flags::TTY_HAVESYNC;

    Ok(size)
}

/// Handle a Kitty graphics query response: "OK" says that the terminal has the protocol.
fn tty_keys_kitty_graphics(c: &mut client, buf: &[u8]) -> Reply<usize> {
    if c.tty.flags.intersects(tty_flags::TTY_HAVEKITTYGRAPHICS) {
        return Err(Stop::No);
    }
    let (size, text) = tty_keys_kitty_graphics_parse(buf)?;

    if text == b"OK" {
        tty_parse_features(
            b"kittygraphics",
            b",",
            &mut c.term_features,
            Some(&mut c.term_nofeatures),
        );
        tty_update_features(c);
    }
    log_debug!(
        "{}: received Kitty graphics response {}",
        _b(client_name_of(&c.name)),
        _b(buf.get(..size).unwrap_or_default())
    );
    c.tty.flags |= tty_flags::TTY_HAVEKITTYGRAPHICS;

    Ok(size)
}

/// Handle secondary device attributes input.
fn tty_keys_device_attributes2(c: &mut client, buf: &[u8]) -> Reply<usize> {
    if c.tty.flags.intersects(tty_flags::TTY_HAVEDA2) {
        return Err(Stop::No);
    }
    let (size, params) = tty_keys_da_parse(buf, b'>')?;

    // Add terminal features. We add DECSLRM and DECFRA for some
    // identification codes here, notably 64 will catch VT520, even though
    // we can't use level 5 from DA because of VTE.
    if let Some(name) = tty_keys_da2_terminal(&params) {
        tty_default_features(&mut c.term_features, &mut c.term_nofeatures, name, 0);
    }

    tty_update_features(c);
    c.tty.flags |= tty_flags::TTY_HAVEDA2;

    Ok(size)
}

/// Handle extended device attributes input.
fn tty_keys_extended_device_attributes(c: &mut client, buf: &[u8]) -> Reply<usize> {
    if c.tty.flags.intersects(tty_flags::TTY_HAVEXDA) {
        return Err(Stop::No);
    }
    let (size, text) = tty_keys_xda_parse(buf)?;

    // Add terminal features.
    if let Some(name) = tty_keys_xda_terminal(text) {
        tty_default_features(&mut c.term_features, &mut c.term_nofeatures, name, 0);
    }

    // The string is a C string: it ends at the first NUL.
    let end = text.iter().position(|&b| b == 0).unwrap_or(text.len());
    c.term_type = Some(Box::from(&text[..end]));

    tty_update_features(c);
    c.tty.flags |= tty_flags::TTY_HAVEXDA;

    Ok(size)
}

/// Handle foreground or background input: the size of the reply. The colour goes to the
/// foreground or the background of the tty.
fn tty_keys_colours_reply(tty: &mut tty, buf: &[u8]) -> Reply<usize> {
    tty_keys_colours_set(&mut tty.flags, &mut tty.fg, &mut tty.bg, buf)
}

/// Handle foreground or background input: the size of the reply. The colour goes to `fg` or `bg`,
/// and the flag of the wait for it goes from `flags`.
fn tty_keys_colours_set(
    flags: &mut tty_flags,
    fg: &mut i32,
    bg: &mut i32,
    buf: &[u8],
) -> Reply<usize> {
    let reply = tty_keys_colours_parse(buf)?;
    if let Some(colour) = reply.colour {
        if reply.fg {
            *fg = colour;
            *flags &= !tty_flags::TTY_WAITFG;
        } else {
            *bg = colour;
            *flags &= !tty_flags::TTY_WAITBG;
        }
    }
    Ok(reply.size)
}

/// Read a reply with the foreground or background colour of the terminal of a client (for the
/// commands that have a client ID). It gives 0 for success, -1 for failure and 1 for partial, and
/// sets `fg` or `bg` when the colour is valid. A client that is gone gives -1.
pub fn tty_keys_colours_id(c: ClientId, text: &[u8], fg: &mut i32, bg: &mut i32) -> i32 {
    // C reads the first byte of a string that is empty: it is NUL, not an escape. A slice that is
    // empty has no byte to read.
    if text.is_empty() {
        return -1;
    }
    let reply = with_state(|st| {
        st.clients
            .with_mut_any(c, |c| tty_keys_colours_set(&mut c.tty.flags, fg, bg, text))
    });
    match reply {
        Some(Ok(_)) => 0,
        Some(Err(Stop::Partial)) => 1,
        Some(Err(Stop::No)) | None => -1,
    }
}

/// The answer of `tty_keys_palette_parse`.
#[derive(Debug, Eq, PartialEq)]
enum palette_parse {
    /// Not a palette response.
    No,
    /// The start of a palette response: more input is needed.
    Partial,
    /// A response of `size` bytes: `text` is the colour of palette entry `idx`.
    Yes {
        size: usize,
        idx: i32,
        text: Vec<u8>,
    },
}

/// Look for an OSC 4 palette response, \x1b]4;idx;colour, ended by \x1b\ or \x07, at the start of
/// `buf`.
fn tty_keys_palette_parse(buf: &[u8]) -> palette_parse {
    // The start is always \x1b]4;.
    for (i, &want) in b"\x1b]4;".iter().enumerate() {
        match buf.get(i) {
            None => return palette_parse::Partial,
            Some(&b) if b != want => return palette_parse::No,
            Some(_) => (),
        }
    }
    if buf.len() == 4 {
        return palette_parse::Partial;
    }

    // Parse the index, up to 255.
    let digits = buf[4..].iter().take_while(|b| b.is_ascii_digit()).count();
    if digits == 0 || digits > 3 {
        return palette_parse::No;
    }
    let start = 4 + digits + 1;
    match buf.get(4 + digits) {
        None => return palette_parse::Partial,
        Some(&b';') => (),
        Some(_) => return palette_parse::No,
    }
    let Ok(idx) = std::str::from_utf8(&buf[4..4 + digits])
        .unwrap_or_default()
        .parse::<i32>()
    else {
        return palette_parse::No;
    };
    if idx > 255 {
        return palette_parse::No;
    }

    // The rest up to \x1b\ or \x07.
    for i in start..buf.len() {
        if i - start >= 128 {
            return palette_parse::No;
        }
        if (buf[i] == b'\\' && buf[i - 1] == b'\x1b') || buf[i] == b'\x07' {
            let mut end = i;
            if end > start && buf[end - 1] == b'\x1b' {
                end -= 1;
            }
            return palette_parse::Yes {
                size: i + 1,
                idx,
                text: buf[start..end].to_vec(),
            };
        }
    }
    palette_parse::Partial
}

/// Handle OSC 4 palette colour responses. The reply for the request of a pane goes to `effects`.
fn tty_keys_palette(buf: &[u8], effects: &mut Vec<Effect>) -> Reply<usize> {
    match tty_keys_palette_parse(buf) {
        palette_parse::No => Err(Stop::No),
        palette_parse::Partial => Err(Stop::Partial),
        palette_parse::Yes {
            size,
            idx,
            mut text,
        } => {
            // Work out the colour.
            text.truncate(text.iter().position(|&b| b == 0).unwrap_or(text.len()));
            text.push(0);
            let colour = colour_parse_x11(&text);
            if colour == -1 {
                return Ok(size);
            }
            effects.push(Effect::Palette { idx, colour });

            Ok(size)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn paste_end() {
        for partial in [&b"\x1b"[..], b"\x1b[20", b"\x1b[201"] {
            assert_eq!(tty_keys_paste_end(partial), Err(Stop::Partial));
        }
        assert_eq!(tty_keys_paste_end(b"\x1b[201~"), Ok(6));
        assert_eq!(tty_keys_paste_end(b"\x1b[201~a"), Ok(6));
        assert_eq!(tty_keys_paste_end(b"\x1b[202"), Err(Stop::No));
        assert_eq!(tty_keys_paste_end(b"a"), Err(Stop::No));
    }

    #[test]
    fn palette_parse_complete() {
        let p = |buf: &[u8]| tty_keys_palette_parse(buf);
        assert_eq!(
            p(b"\x1b]4;1;rgb:ffff/0000/0000\x1b\\x"),
            palette_parse::Yes {
                size: 26,
                idx: 1,
                text: b"rgb:ffff/0000/0000".to_vec()
            }
        );
        assert_eq!(
            p(b"\x1b]4;255;rgb:11/22/33\x07"),
            palette_parse::Yes {
                size: 21,
                idx: 255,
                text: b"rgb:11/22/33".to_vec()
            }
        );
    }

    #[test]
    fn palette_parse_partial() {
        for buf in [
            &b"\x1b"[..],
            b"\x1b]",
            b"\x1b]4",
            b"\x1b]4;",
            b"\x1b]4;12",
            b"\x1b]4;12;",
            b"\x1b]4;12;rgb:ff",
            b"\x1b]4;12;rgb:ff\x1b",
        ] {
            assert_eq!(
                tty_keys_palette_parse(buf),
                palette_parse::Partial,
                "{buf:?}"
            );
        }
    }

    #[test]
    fn palette_parse_no() {
        for buf in [
            &b"x"[..],
            b"\x1b[",
            b"\x1b]5;",
            b"\x1b]4x",
            b"\x1b]4;x",
            b"\x1b]4;1x",
            b"\x1b]4;256;rgb:ff/ff/ff\x07",
            b"\x1b]4;1234;rgb:ff/ff/ff\x07",
        ] {
            assert_eq!(tty_keys_palette_parse(buf), palette_parse::No, "{buf:?}");
        }
        // Too long a value is not a response, without a terminator in 128 bytes.
        let mut long = b"\x1b]4;1;".to_vec();
        long.extend(std::iter::repeat_n(b'a', 200));
        assert_eq!(tty_keys_palette_parse(&long), palette_parse::No);
    }

    /// A client in the table of this thread whose terminal holds `input`, with a session ID (no
    /// session has it) if `session` is true. `drop_client` takes it out.
    fn client_with_input(id: u64, input: &[u8], session: bool) -> ClientId {
        options_ensure_global_defaults();
        let mut c = client::new(id);
        c.references = 1;
        c.session = session.then_some(SessionId(900));
        c.tty.term = Some(Box::new(tty_term::blank()));
        let mut buffer = EvBuffer::new();
        buffer.add(input);
        c.tty.in_ = Some(buffer);
        with_state(|st| st.clients.insert(ClientId(id), c, 0));
        ClientId(id)
    }

    fn drop_client(id: ClientId) {
        drop(with_state(|st| st.clients.remove(id)));
    }

    #[test]
    fn input_of_a_client_with_no_session_is_discarded() {
        let id = client_with_input(1, b"abc", false);
        with_state(|st| {
            st.clients
                .with_mut(id, |c| c.tty.flags |= tty_flags::TTY_TIMER)
        });
        assert_eq!(tty_keys_next(id), 1);
        let left = with_client(id, |c| {
            (
                c.tty.in_.as_ref().map(EvBuffer::len),
                c.tty.flags.intersects(tty_flags::TTY_TIMER),
            )
        });
        assert_eq!(left, Some((Some(0), false)));
        // There is nothing more to read, and a client that is gone gives 0.
        assert_eq!(tty_keys_next(id), 0);
        drop_client(id);
        assert_eq!(tty_keys_next(id), 0);
    }

    #[test]
    fn a_reply_that_reads_the_client_by_its_id_runs_after_the_scope() {
        // The reply with the background colour makes the client update its theme colours, which
        // reads the client by its ID: the table is not borrowed any more when that runs.
        let id = client_with_input(2, b"\x1b]11;rgb:ffff/ffff/ffff\x1b\\", true);
        with_state(|st| {
            st.clients
                .with_mut(id, |c| c.tty.flags |= tty_flags::TTY_WAITBG)
        });
        assert_eq!(tty_keys_next(id), 1);
        let (bg, waiting, left, colours) = with_client(id, |c| {
            (
                c.tty.bg,
                c.tty.flags.intersects(tty_flags::TTY_WAITBG),
                c.tty.in_.as_ref().map(EvBuffer::len),
                c.tty.theme_colours,
            )
        })
        .expect("the client is there");
        assert!(bg != -1 && bg & COLOUR_FLAG_RGB != 0);
        assert!(!waiting);
        assert_eq!(left, Some(0));
        assert!(colours.iter().any(|&colour| colour != 8));
        drop_client(id);
    }

    #[test]
    fn a_palette_reply_with_no_request_is_taken_out_of_the_buffer() {
        let id = client_with_input(3, b"\x1b]4;1;rgb:ff/00/00\x07", true);
        assert_eq!(tty_keys_next(id), 1);
        assert_eq!(
            with_client(id, |c| c.tty.in_.as_ref().map(EvBuffer::len)),
            Some(Some(0))
        );
        drop_client(id);
    }

    /// The C result of a handler of a reply (0, -1 or 1) and the size (0 if there is no reply).
    fn code(reply: Reply<usize>) -> (i32, usize) {
        match reply {
            Ok(size) => (0, size),
            Err(Stop::No) => (-1, 0),
            Err(Stop::Partial) => (1, 0),
        }
    }

    /// Run `tty_keys_winsz` on `input` for a tty of 80x24 cells.
    fn winsz(input: &[u8], query: bool) -> (i32, usize, tty) {
        let mut c = client::new(1);
        c.tty.sx = 80;
        c.tty.sy = 24;
        if query {
            c.tty.flags |= tty_flags::TTY_WINSIZEQUERY | tty_flags::TTY_WINSZPIXELS;
        }
        let (rc, size) = code(tty_keys_winsz(&mut c.tty, input, &mut Vec::new()));
        (rc, size, c.tty)
    }

    /// Run `tty_keys_device_attributes` or the secondary one on `input`: the return value.
    fn da(input: &[u8], secondary: bool) -> i32 {
        let mut c = client::new(1);
        // Only the parser is run, and the tests only use input which it does not accept or which
        // is partial (it does not touch the terminal).
        if secondary {
            code(tty_keys_device_attributes2(&mut c, input)).0
        } else {
            code(tty_keys_device_attributes(&mut c, input)).0
        }
    }

    /// Run `tty_keys_sync` on `input`: the return value, the size and the tty. Only a status that
    /// adds no feature is used for a complete reply (a feature updates the terminal).
    fn sync(input: &[u8], have: bool) -> (i32, usize, tty) {
        let mut c = client::new(1);
        if have {
            c.tty.flags |= tty_flags::TTY_HAVESYNC;
        }
        // A reply that adds no feature does not touch the terminal.
        let (rc, size) = code(tty_keys_sync(&mut c, input));
        (rc, size, c.tty)
    }

    #[test]
    fn kitty_graphics_reply_is_checked_byte_by_byte() {
        let parse = |buf| match tty_keys_kitty_graphics_parse(buf) {
            Ok((size, text)) => (0, size, text.to_vec()),
            Err(Stop::No) => (-1, 0, Vec::new()),
            Err(Stop::Partial) => (1, 0, Vec::new()),
        };
        let reply = b"\x1b_Gi=31;OK\x1b\\";
        for n in 0..reply.len() {
            assert_eq!(parse(&reply[..n]).0, 1, "prefix {n}");
        }
        assert_eq!(parse(reply), (0, reply.len(), b"OK".to_vec()));
        // Any printable text is a reply, and what follows it is not part of it.
        assert_eq!(parse(b"\x1b_Gi=31; ~\x1b\\Z"), (0, 12, b" ~".to_vec()));
        for wrong in [
            &b"\x1b_Gi=32;OK\x1b\\"[..],
            b"\x1b_Gi=31;\x1b\\",
            b"\x1b_Gi=31;OK\x07",
            b"\x1b_Gi=31;OK\x7f\x1b\\",
            b"\x1b_Gi=31;OK\x1bx",
        ] {
            assert_eq!(parse(wrong).0, -1, "{wrong:?}");
        }
    }

    #[test]
    fn sync_reply_is_checked_byte_by_byte() {
        let reply = b"\x1b[?2026;0$y";
        // A prefix of the reply is partial, all of it is complete.
        for n in 1..reply.len() {
            assert_eq!(sync(&reply[..n], false).0, 1, "prefix {n}");
        }
        let (rc, size, t) = sync(reply, false);
        assert_eq!((rc, size), (0, 11));
        assert!(t.flags.intersects(tty_flags::TTY_HAVESYNC));
        // Status 4 is also known and gives no feature.
        assert_eq!(sync(b"\x1b[?2026;4$y", false).0, 0);
        // Other input, a status above 4 or a reply after the first one is not for this parser.
        assert_eq!(sync(b"\x1b[?2027;0$y", false).0, -1);
        assert_eq!(sync(b"\x1b[?2026;5$y", false).0, -1);
        assert_eq!(sync(b"\x1b[?2026;0$z", false).0, -1);
        assert_eq!(sync(b"\x1b[?2026;0x", false).0, -1);
        let (rc, size, _) = sync(reply, true);
        assert_eq!((rc, size), (-1, 0));
    }

    #[test]
    fn da_ends_in_c_only() {
        // A theme report ends in n, not c: not a device attributes reply.
        assert_eq!(da(b"\x1b[?997;1n", false), -1);
        assert_eq!(da(b"\x1b[>997;1n", true), -1);
        // Any other lower case letter is not either.
        assert_eq!(da(b"\x1b[?62;4x", false), -1);
        assert_eq!(da(b"\x1b[>1;2;3z", true), -1);
        // Still waiting for the c.
        assert_eq!(da(b"\x1b[?62;4", false), 1);
        assert_eq!(da(b"\x1b[>1;2", true), 1);
    }

    #[test]
    fn winsz_ignored_when_not_requested() {
        assert_eq!(winsz(b"\x1b[8;30;100t", false).0, -1);
    }

    #[test]
    fn winsz_chars() {
        let (rc, size, t) = winsz(b"\x1b[8;30;100t", true);
        assert_eq!((rc, size, t.sx, t.sy), (0, 11, 100, 30));
        // Only the pixel reply is still waited for.
        assert!(!t.flags.intersects(tty_flags::TTY_WINSIZEQUERY));
        assert!(t.flags.intersects(tty_flags::TTY_WINSZPIXELS));
    }

    #[test]
    fn winsz_chars_outside_the_limit_are_ignored() {
        let (rc, _, t) = winsz(b"\x1b[8;10000;10000t", true);
        assert_eq!((rc, t.sx, t.sy), (0, 10000, 10000));
        for reply in [
            &b"\x1b[8;24;10001t"[..],
            b"\x1b[8;10001;80t",
            b"\x1b[8;0;80t",
            b"\x1b[8;24;0t",
            b"\x1b[8;4294967295;4294967295t",
        ] {
            let (rc, size, t) = winsz(reply, true);
            assert_eq!((rc, size, t.sx, t.sy), (0, reply.len(), 80, 24));
        }
    }

    #[test]
    fn winsz_pixels_clear_the_query() {
        let (rc, size, t) = winsz(b"\x1b[4;480;800t", true);
        assert_eq!((rc, size, t.xpixel, t.ypixel), (0, 12, 10, 20));
        assert!(!t.flags.intersects(tty_flags::TTY_WINSZPIXELS));
        assert!(t.flags.intersects(tty_flags::TTY_WINSIZEQUERY));
    }

    #[test]
    fn winsz_partial_and_invalid() {
        assert_eq!(winsz(b"\x1b", true).0, 1);
        assert_eq!(winsz(b"\x1b[8;3", true).0, 1);
        assert_eq!(winsz(b"x", true).0, -1);
        assert_eq!(winsz(b"\x1b[8;3x", true).0, -1);
        assert_eq!(winsz(b"\x1b[9;3;4t", true).0, -1);
    }

    // The reply of a client by ID: 0 and the colour for a good reply (the wait flag of the colour
    // goes), 1 for a partial one, -1 for a bad or empty one and for a client that is gone.
    #[test]
    fn colours_by_id_gives_the_result_and_sets_the_colour() {
        let id = ClientId(9101);
        let mut c = client::new(id.0);
        c.tty.flags |= tty_flags::TTY_WAITFG | tty_flags::TTY_WAITBG;
        with_state(|st| st.clients.insert(id, c, 0));
        let waits = |flag| {
            with_state(|st| st.clients.with_any(id, |c| c.tty.flags.intersects(flag))) == Some(true)
        };

        let (mut fg, mut bg) = (-1, -1);
        let red = b"\x1b]10;rgb:ff/00/00\x1b\\";
        assert_eq!(tty_keys_colours_id(id, red, &mut fg, &mut bg), 0);
        assert_ne!(fg, -1);
        assert_eq!(bg, -1);
        assert!(!waits(tty_flags::TTY_WAITFG) && waits(tty_flags::TTY_WAITBG));
        assert_eq!(tty_keys_colours_id(id, b"\x1b]11", &mut fg, &mut bg), 1);
        assert_eq!(tty_keys_colours_id(id, b"x", &mut fg, &mut bg), -1);
        assert_eq!(tty_keys_colours_id(id, b"", &mut fg, &mut bg), -1);

        drop(with_state(|st| st.clients.remove(id)));
        assert_eq!(tty_keys_colours_id(id, red, &mut fg, &mut bg), -1);
    }

    #[test]
    fn strtoul_is_the_one_of_libc() {
        // What libc gives for a text, and for `sscanf(text, "%u")`.
        use crate::libc::{sscanf_u_oracle as libc_scan_u, strtoul_oracle as libc_strtoul};
        let texts: [&[u8]; 28] = [
            b"",
            b"0",
            b"7",
            b"62;4",
            b"  12",
            b"\t\n\x0b\x0c\r5",
            b"+5",
            b"-5",
            b"-0",
            b"- 5",
            b"x5",
            b"5x",
            b"0x10",
            b"007",
            b"4294967295",
            b"4294967296",
            b"4294967297",
            b"18446744073709551615",
            b"18446744073709551616",
            b"-18446744073709551615",
            b"-18446744073709551616",
            b"99999999999999999999999",
            b"-99999999999999999999999",
            b"\x0b",
            b"+",
            b"-",
            b" ",
            b"1;2",
        ];
        for text in texts {
            assert_eq!(tty_keys_strtoul(text), libc_strtoul(text), "{text:?}");
            assert_eq!(
                tty_keys_scan_u(text).map(|(value, _)| value),
                libc_scan_u(text),
                "{text:?}"
            );
        }
        // Texts made of a few kinds of bytes, in a fixed order of generation.
        let alphabet = b" +-09;x";
        let mut state: u32 = 12345;
        for _ in 0..2000 {
            let mut text = Vec::new();
            state = state.wrapping_mul(1103515245).wrapping_add(12345);
            for _ in 0..(state >> 16) % 24 {
                state = state.wrapping_mul(1103515245).wrapping_add(12345);
                text.push(alphabet[(state >> 16) as usize % alphabet.len()]);
            }
            assert_eq!(tty_keys_strtoul(&text), libc_strtoul(&text), "{text:?}");
            assert_eq!(
                tty_keys_scan_u(&text).map(|(value, _)| value),
                libc_scan_u(&text),
                "{text:?}"
            );
        }
    }

    #[test]
    fn scan_two_numbers_is_sscanf() {
        let libc_scan = crate::libc::sscanf_uu_oracle;
        for (text, prefix, format) in [
            (&b"8;30;100"[..], &b"8;"[..], c"8;%u;%u"),
            (b"8;30", b"8;", c"8;%u;%u"),
            (b"8;30;", b"8;", c"8;%u;%u"),
            (b"8;;1", b"8;", c"8;%u;%u"),
            (b"9;3;4", b"8;", c"8;%u;%u"),
            (b"4;480;800;1", b"4;", c"4;%u;%u"),
            (b"27;5;65", b"27;", c"27;%u;%u"),
            (b"27;5", b"27;", c"27;%u;%u"),
            (b"270;5;65", b"27;", c"27;%u;%u"),
            (b"65;5", b"", c"%u;%u"),
            (b"65", b"", c"%u;%u"),
            (b"65;", b"", c"%u;%u"),
            (b";5", b"", c"%u;%u"),
            (b"4294967296;4294967297", b"", c"%u;%u"),
            (b"99999999999999999999;1", b"", c"%u;%u"),
        ] {
            assert_eq!(
                tty_keys_scan_uu(text, prefix),
                libc_scan(text, format),
                "{text:?}"
            );
        }
    }

    #[test]
    fn prefix_is_no_or_partial() {
        assert_eq!(tty_keys_prefix(b"\x1b[A", b"\x1b["), Ok(&b"A"[..]));
        assert_eq!(tty_keys_prefix(b"\x1b[", b"\x1b["), Ok(&b""[..]));
        assert_eq!(tty_keys_prefix(b"\x1b", b"\x1b["), Err(Stop::Partial));
        assert_eq!(tty_keys_prefix(b"", b"\x1b["), Err(Stop::Partial));
        assert_eq!(tty_keys_prefix(b"\x1bO", b"\x1b["), Err(Stop::No));
        assert_eq!(tty_keys_prefix(b"x\x1b", b"\x1b["), Err(Stop::No));
    }

    #[test]
    fn da_parse() {
        assert_eq!(
            tty_keys_da_parse(b"\x1b[?62;4;21;28;52cxy", b'?'),
            Ok((17, vec![62, 4, 21, 28, 52]))
        );
        assert_eq!(tty_keys_da_parse(b"\x1b[?c", b'?'), Ok((4, vec![0])));
        assert_eq!(
            tty_keys_da_parse(b"\x1b[>84;0;0c", b'>'),
            Ok((10, vec![84, 0, 0]))
        );
        // A number that is not all digits is 0, a big one is the u_int that C takes from it.
        assert_eq!(
            tty_keys_da_parse(b"\x1b[?6;;99999999999;-1;+7; 8;9 ;0X1c", b'?'),
            Ok((34, vec![6, 0, 1_215_752_191, 0xffff_ffff, 7, 8, 0, 0]))
        );
        // The marker has to be the one asked for, and only c ends the reply.
        assert_eq!(tty_keys_da_parse(b"\x1b[>1c", b'?'), Err(Stop::No));
        assert_eq!(tty_keys_da_parse(b"\x1b[?997;1n", b'?'), Err(Stop::No));
        assert_eq!(tty_keys_da_parse(b"\x1b[?62;4", b'?'), Err(Stop::Partial));
        assert_eq!(tty_keys_da_parse(b"\x1b[?", b'?'), Err(Stop::Partial));
        assert_eq!(tty_keys_da_parse(b"", b'?'), Err(Stop::Partial));
        // No letter in 128 bytes is not a reply, and more than 32 numbers are cut.
        let mut long = b"\x1b[?".to_vec();
        long.extend([b'1'; 128]);
        long.push(b'c');
        assert_eq!(tty_keys_da_parse(&long, b'?'), Err(Stop::No));
        let mut many = b"\x1b[?".to_vec();
        for n in 0..40 {
            many.extend(format!("{n};").bytes());
        }
        many.push(b'c');
        let (size, params) = tty_keys_da_parse(&many, b'?').unwrap();
        assert_eq!((size, params.len(), params[31]), (many.len(), 32, 31));
    }

    #[test]
    fn da_features_and_terminals() {
        assert_eq!(
            tty_keys_da_features(&[64, 4, 7, 21, 28, 52, 4]),
            [
                &b"sixel"[..],
                b"margins",
                b"rectfill",
                b"clipboard",
                b"sixel"
            ]
        );
        // Only a level from 61 to 65 gives features.
        assert!(tty_keys_da_features(&[60, 4]).is_empty());
        assert!(tty_keys_da_features(&[66, 4]).is_empty());
        assert!(tty_keys_da_features(&[]).is_empty());
        assert_eq!(tty_keys_da2_terminal(&[77]), Some(c"mintty"));
        assert_eq!(tty_keys_da2_terminal(&[84, 1]), Some(c"tmux"));
        assert_eq!(tty_keys_da2_terminal(&[85 + 256]), Some(c"rxvt-unicode"));
        assert_eq!(tty_keys_da2_terminal(&[1, 77]), None);
        assert_eq!(tty_keys_da2_terminal(&[]), None);
    }

    #[test]
    fn sync_parse() {
        assert_eq!(tty_keys_sync_parse(b"\x1b[?2026;1$yx"), Ok((11, 1)));
        assert_eq!(tty_keys_sync_parse(b"\x1b[?2026;5$y"), Err(Stop::No));
        assert_eq!(tty_keys_sync_parse(b"\x1b[?2026;1$"), Err(Stop::Partial));
        assert_eq!(tty_keys_sync_parse(b"\x1b[?2027;1$y"), Err(Stop::No));
    }

    #[test]
    fn xda_parse() {
        assert_eq!(
            tty_keys_xda_parse(b"\x1bP>|XTerm(370)\x1b\\x"),
            Ok((16, &b"XTerm(370)"[..]))
        );
        // C reads the text up to a NUL.
        assert_eq!(
            tty_keys_xda_parse(b"\x1bP>|ab\0cd\x1b\\"),
            Ok((11, &b"ab"[..]))
        );
        assert_eq!(tty_keys_xda_parse(b"\x1bP>|\x1b\\"), Ok((6, &b""[..])));
        assert_eq!(tty_keys_xda_parse(b"\x1bP>|abc\x1b"), Err(Stop::Partial));
        assert_eq!(tty_keys_xda_parse(b"\x1bP>x"), Err(Stop::No));
        assert_eq!(tty_keys_xda_parse(b"\x1bP>|"), Err(Stop::Partial));
        // No end in 127 bytes.
        let mut long = b"\x1bP>|".to_vec();
        long.extend([b'a'; 200]);
        assert_eq!(tty_keys_xda_parse(&long), Err(Stop::No));
        for (text, name) in [
            (&b"iTerm2 3.5"[..], Some(c"iTerm2")),
            (b"tmux 3.8", Some(c"tmux")),
            (b"XTerm(370)", Some(c"XTerm")),
            (b"mintty 3.6", Some(c"mintty")),
            (b"foot(1.2)", Some(c"foot")),
            (b"WezTerm 2024", Some(c"WezTerm")),
            (b"WezTermX", Some(c"WezTerm")),
            (b"ghostty 1.0", Some(c"ghostty")),
            (b"Rio 0.1", Some(c"Rio")),
            (b"iTerm2", None),
            (b"tmux", None),
            (b"xterm(1)", None),
            (b"", None),
        ] {
            assert_eq!(tty_keys_xda_terminal(text), name, "{text:?}");
        }
    }

    #[test]
    fn colours_parse() {
        let reply = |size, fg, colour| Ok(ColoursReply { size, fg, colour });
        assert_eq!(
            tty_keys_colours_parse(b"\x1b]10;rgb:ff/00/00\x1b\\z"),
            reply(19, true, Some(colour_parse_x11(b"rgb:ff/00/00\0")))
        );
        assert_eq!(
            tty_keys_colours_parse(b"\x1b]11;#00ff00\x07z"),
            reply(13, false, Some(colour_parse_x11(b"#00ff00\0")))
        );
        // A colour that is not valid, and no colour.
        assert_eq!(
            tty_keys_colours_parse(b"\x1b]11;notacolour\x07"),
            reply(16, false, None)
        );
        assert_eq!(
            tty_keys_colours_parse(b"\x1b]10;\x07"),
            reply(6, true, None)
        );
        assert_eq!(
            tty_keys_colours_parse(b"\x1b]10;\x1b\\"),
            reply(7, true, None)
        );
        assert_eq!(tty_keys_colours_parse(b"\x1b]12;x\x07"), Err(Stop::No));
        assert_eq!(tty_keys_colours_parse(b"\x1b]10"), Err(Stop::Partial));
        assert_eq!(tty_keys_colours_parse(b"\x1b]10;"), Err(Stop::Partial));
        assert_eq!(tty_keys_colours_parse(b"\x1b]10;rgb:"), Err(Stop::Partial));
        assert_eq!(
            tty_keys_colours_parse(b"\x1b]10;rgb:\x1b"),
            Err(Stop::Partial)
        );
        let mut long = b"\x1b]10;".to_vec();
        long.extend([b'a'; 200]);
        assert_eq!(tty_keys_colours_parse(&long), Err(Stop::No));
    }

    #[test]
    fn winsz_parse() {
        assert_eq!(
            tty_keys_winsz_parse(b"\x1b[8;30;100tx"),
            Ok(WinszReply::Chars {
                size: 11,
                sx: 100,
                sy: 30
            })
        );
        assert_eq!(
            tty_keys_winsz_parse(b"\x1b[4;480;800t"),
            Ok(WinszReply::Pixels {
                size: 12,
                xpixel: 800,
                ypixel: 480
            })
        );
        assert_eq!(
            tty_keys_winsz_parse(b"\x1b[9;3;4t"),
            Ok(WinszReply::Unknown(b"9;3;4".to_vec()))
        );
        assert_eq!(tty_keys_winsz_parse(b"\x1b[8;3"), Err(Stop::Partial));
        assert_eq!(tty_keys_winsz_parse(b"\x1b["), Err(Stop::Partial));
        assert_eq!(tty_keys_winsz_parse(b"\x1b[8;3x"), Err(Stop::No));
        assert_eq!(tty_keys_winsz_parse(b"x"), Err(Stop::No));
        // At most 61 bytes between \x1b[ and t.
        let mut long = b"\x1b[".to_vec();
        long.extend([b'1'; 61]);
        long.push(b't');
        assert!(matches!(
            tty_keys_winsz_parse(&long),
            Ok(WinszReply::Unknown(_))
        ));
        let mut longer = b"\x1b[".to_vec();
        longer.extend([b'1'; 62]);
        longer.push(b't');
        assert_eq!(tty_keys_winsz_parse(&longer), Err(Stop::No));
    }

    #[test]
    fn extended_key_parse() {
        assert_eq!(
            tty_keys_extended_key_parse(b"\x1b[27;5;97~x"),
            Ok((10, 97, 5))
        );
        assert_eq!(tty_keys_extended_key_parse(b"\x1b[97;5ux"), Ok((7, 97, 5)));
        assert_eq!(
            tty_keys_extended_key_parse(b"\x1b[97;5"),
            Err(Stop::Partial)
        );
        assert_eq!(tty_keys_extended_key_parse(b"\x1b["), Err(Stop::Partial));
        assert_eq!(tty_keys_extended_key_parse(b"\x1b[97u"), Err(Stop::No));
        assert_eq!(tty_keys_extended_key_parse(b"\x1b[28;5;97~"), Err(Stop::No));
        assert_eq!(tty_keys_extended_key_parse(b"\x1b[97;5A"), Err(Stop::No));
        assert_eq!(tty_keys_extended_key_parse(b"\x1bOA"), Err(Stop::No));
        // At most 61 bytes between \x1b[ and the end.
        let mut long = b"\x1b[".to_vec();
        long.extend([b'1'; 59]);
        long.extend(b";1u");
        assert_eq!(tty_keys_extended_key_parse(&long).map(|k| k.0), Ok(64));
        let mut longer = b"\x1b[".to_vec();
        longer.extend([b'1'; 60]);
        longer.extend(b";1u");
        assert_eq!(tty_keys_extended_key_parse(&longer), Err(Stop::No));
    }

    #[test]
    fn extended_key_code() {
        const NONE: libc::cc_t = libc::_POSIX_VDISABLE;
        let key = |number, modifiers| tty_keys_extended_key_code(number, modifiers, NONE);
        assert_eq!(key(97, 0), Some(97));
        assert_eq!(key(97, 1), Some(97));
        // Shift alone is lost for a printable character, and kept for another one.
        assert_eq!(key(97, 2), Some(97));
        assert_eq!(key(13, 2), Some(13 | KEYC_SHIFT));
        assert_eq!(key(97, 5), Some(97 | KEYC_CTRL));
        assert_eq!(key(97, 3), Some(97 | KEYC_META | KEYC_IMPLIED_META));
        assert_eq!(key(97, 9), Some(97 | KEYC_META | KEYC_IMPLIED_META));
        // S-Tab is Backtab.
        assert_eq!(key(9, 2), Some(keyc::KEYC_BTAB as key_code));
        assert_eq!(key(9, 6), Some(keyc::KEYC_BTAB as key_code | KEYC_CTRL));
        // The erase character of the terminal is Backspace.
        assert_eq!(
            tty_keys_extended_key_code(127, 1, 127),
            Some(keyc::KEYC_BSPACE as key_code)
        );
    }

    #[test]
    fn mouse_parse() {
        let fields = |x, y, b, sgr_type, sgr_b| {
            Some(MouseFields {
                x,
                y,
                b,
                sgr_type,
                sgr_b,
            })
        };
        // Old form: three bytes, with the offsets of 32 and 33.
        assert_eq!(
            tty_keys_mouse_parse(b"\x1b[M #\"z"),
            Ok(MouseSeq {
                size: 6,
                sgr: false,
                event: fields(2, 1, 0, b' ', 0)
            })
        );
        // A button or position below the offset is dropped.
        assert_eq!(
            tty_keys_mouse_parse(b"\x1b[M\x1f#\""),
            Ok(MouseSeq {
                size: 6,
                sgr: false,
                event: None
            })
        );
        assert_eq!(
            tty_keys_mouse_parse(b"\x1b[M #\x20"),
            Ok(MouseSeq {
                size: 6,
                sgr: false,
                event: None
            })
        );
        // SGR form: press, release, and a release of the wheel.
        assert_eq!(
            tty_keys_mouse_parse(b"\x1b[<0;10;5Mz"),
            Ok(MouseSeq {
                size: 10,
                sgr: true,
                event: fields(9, 4, 0, b'M', 0)
            })
        );
        assert_eq!(
            tty_keys_mouse_parse(b"\x1b[<2;10;5m"),
            Ok(MouseSeq {
                size: 10,
                sgr: true,
                event: fields(9, 4, 3, b'm', 2)
            })
        );
        assert_eq!(
            tty_keys_mouse_parse(b"\x1b[<64;10;5m"),
            Ok(MouseSeq {
                size: 11,
                sgr: true,
                event: None
            })
        );
        assert_eq!(
            tty_keys_mouse_parse(b"\x1b[<64;10;5M").map(|m| m.event.is_some()),
            Ok(true)
        );
        // A position of 0 is dropped.
        assert_eq!(
            tty_keys_mouse_parse(b"\x1b[<0;0;5M").map(|m| m.event),
            Ok(None)
        );
        // A number that is too big wraps as a u_int does.
        assert_eq!(
            tty_keys_mouse_parse(b"\x1b[<4294967297;2;3M").map(|m| m.event),
            Ok(fields(1, 2, 1, b'M', 1))
        );
        assert_eq!(tty_keys_mouse_parse(b"\x1b[M #"), Err(Stop::Partial));
        assert_eq!(tty_keys_mouse_parse(b"\x1b[<0;10"), Err(Stop::Partial));
        assert_eq!(tty_keys_mouse_parse(b"\x1b[<0;1x;5M"), Err(Stop::No));
        assert_eq!(tty_keys_mouse_parse(b"\x1b[<"), Err(Stop::Partial));
        assert_eq!(tty_keys_mouse_parse(b"\x1b["), Err(Stop::Partial));
        assert_eq!(tty_keys_mouse_parse(b"\x1b[A"), Err(Stop::No));
    }

    #[test]
    fn clipboard_parse() {
        let reply = |size, data: Option<(u8, &[u8])>| {
            Ok(ClipboardReply {
                size,
                data: data.map(|(clip, data)| (clip, data.to_vec())),
            })
        };
        assert_eq!(
            tty_keys_clipboard_parse(b"\x1b]52;c;Zm9v\x07x"),
            reply(12, Some((b'c', b"foo")))
        );
        assert_eq!(
            tty_keys_clipboard_parse(b"\x1b]52;;Zm9v\x1b\\"),
            reply(12, Some((0, b"foo")))
        );
        // More than one clipboard is none.
        assert_eq!(
            tty_keys_clipboard_parse(b"\x1b]52;cp;Zm9v\x07"),
            reply(13, Some((0, b"foo")))
        );
        // The text is cut at a NUL, and has to be base64.
        assert_eq!(
            tty_keys_clipboard_parse(b"\x1b]52;c;Zm9v\0YmFy\x07"),
            reply(17, Some((b'c', b"foo")))
        );
        assert_eq!(
            tty_keys_clipboard_parse(b"\x1b]52;c;!!!!\x07"),
            reply(12, None)
        );
        // No text.
        assert_eq!(
            tty_keys_clipboard_parse(b"\x1b]52;c;\x07"),
            reply(8, Some((b'c', b"")))
        );
        assert_eq!(tty_keys_clipboard_parse(b"\x1b]52;c\x07"), reply(7, None));
        assert_eq!(tty_keys_clipboard_parse(b"\x1b]52;\x07"), reply(6, None));
        assert_eq!(
            tty_keys_clipboard_parse(b"\x1b]52;c;Zm9v"),
            Err(Stop::Partial)
        );
        assert_eq!(tty_keys_clipboard_parse(b"\x1b]52;"), Err(Stop::Partial));
        assert_eq!(tty_keys_clipboard_parse(b"\x1b]5"), Err(Stop::Partial));
        assert_eq!(tty_keys_clipboard_parse(b"\x1b]53;"), Err(Stop::No));
    }

    fn tree(keys: &[(&[u8], key_code)]) -> Option<Box<tty_key>> {
        let mut tree = None;
        for &(s, key) in keys {
            tty_keys_add(&mut tree, s, key);
        }
        tree
    }

    /// The key that `tty_keys_find` finds for `s`, and how many bytes matched.
    fn find(tree: &mut Option<Box<tty_key>>, s: &[u8]) -> (usize, Option<key_code>) {
        let (size, tk) = tty_keys_find(tree, s);
        (size, tk.map(|tk| tk.key))
    }

    #[test]
    fn tree_find_longest_and_partial() {
        let mut t = tree(&[
            (b"\x1b[A", 1),
            (b"\x1b[B", 2),
            (b"\x1b[1;5A", 3),
            (b"\x1bOA", 4),
        ]);
        assert_eq!(find(&mut t, b"\x1b[A"), (3, Some(1)));
        assert_eq!(find(&mut t, b"\x1b[B"), (3, Some(2)));
        assert_eq!(find(&mut t, b"\x1bOA"), (3, Some(4)));
        assert_eq!(find(&mut t, b"\x1b[1;5A"), (6, Some(3)));
        // A leaf that has a key ends the match, with the rest of the input left over.
        assert_eq!(find(&mut t, b"\x1b[Axyz"), (3, Some(1)));
        // The input ends inside the tree: the node has no key yet.
        assert_eq!(find(&mut t, b"\x1b["), (2, Some(KEYC_UNKNOWN)));
        assert_eq!(find(&mut t, b"\x1b[1;"), (4, Some(KEYC_UNKNOWN)));
        // No match: how far the input matched, and no node. An empty input matches nothing.
        assert_eq!(find(&mut t, b"\x1b[C"), (2, None));
        assert_eq!(find(&mut t, b"x"), (0, None));
        assert_eq!(find(&mut t, b""), (0, None));
        assert_eq!(find(&mut None, b"x"), (0, None));
    }

    #[test]
    fn tree_add_replaces_as_c_does() {
        // The same string again gives the key a new value.
        let mut t = tree(&[(b"ab", 1), (b"ab", 2)]);
        assert_eq!(find(&mut t, b"ab"), (2, Some(2)));
        // A prefix of a key is the node of that key: its key is set.
        tty_keys_add(&mut t, b"a", 3);
        assert_eq!(find(&mut t, b"a"), (1, Some(3)));
        assert_eq!(find(&mut t, b"ab"), (2, Some(2)));
        // A string that goes on after a leaf that has a key finds that leaf, so it replaces the key
        // of the leaf and adds no node.
        let mut t = tree(&[(b"ab", 1), (b"abc", 2)]);
        assert_eq!(find(&mut t, b"ab"), (2, Some(2)));
        assert_eq!(find(&mut t, b"abc"), (2, Some(2)));
        // An empty string adds nothing.
        tty_keys_add(&mut t, b"", 9);
        assert_eq!(find(&mut t, b"ab"), (2, Some(2)));
    }

    #[test]
    fn tree_siblings_in_any_order() {
        let keys: Vec<(&[u8], key_code)> =
            vec![(b"m", 1), (b"c", 2), (b"x", 3), (b"a", 4), (b"d", 5)];
        let mut t = tree(&keys);
        for &(s, key) in &keys {
            assert_eq!(find(&mut t, s), (1, Some(key)));
        }
        assert_eq!(find(&mut t, b"b"), (0, None));
    }

    #[test]
    fn tree_long_key_does_not_use_the_stack() {
        let long = vec![b'a'; 1_000_000];
        let mut t = tree(&[(&long, 7)]);
        assert_eq!(find(&mut t, &long), (long.len(), Some(7)));
        drop(t);
    }

    // Every key in the default tables is a key of the new layout with a name.
    fn check_named(key: key_code) {
        assert_eq!(
            key & !(KEYC_MASK_KEY | KEYC_MASK_MODIFIERS | KEYC_MASK_FLAGS),
            0
        );
        let base = key & KEYC_MASK_KEY;
        assert!(base < 0x80 || KEYC_IS_SPECIAL(base), "key {key:#x}");
        let s = String::from_utf8_lossy(&key_string_lookup_key(base, 0)).into_owned();
        assert!(!s.starts_with("Invalid#"), "key {key:#x} is {s}");
    }

    #[test]
    fn default_keys_have_names() {
        for e in &TTY_DEFAULT_RAW_KEYS {
            check_named(e.key);
        }
        for e in &TTY_DEFAULT_XTERM_KEYS {
            check_named(e.key);
            for m in &TTY_DEFAULT_XTERM_MODIFIERS {
                check_named(e.key | m);
            }
        }
        for e in &TTY_DEFAULT_CODE_KEYS {
            check_named(e.key);
        }
    }

    /// A small generator of numbers (a linear congruential one), so that a run gives the same
    /// input every time.
    struct Lcg(u64);

    impl Lcg {
        fn next(&mut self) -> u32 {
            self.0 = self
                .0
                .wrapping_mul(6364136223846793005)
                .wrapping_add(1442695040888963407);
            (self.0 >> 33) as u32
        }

        fn below(&mut self, n: usize) -> usize {
            self.next() as usize % n
        }
    }

    /// Replies and keys of the terminal: the generator cuts them, joins them and changes bytes.
    const SAMPLES: [&[u8]; 24] = [
        b"\x1b]52;c;Zm9v\x07",
        b"\x1b]52;;Zm9v\x1b\\",
        b"\x1b[?2026;1$y",
        b"\x1b[?62;4;21;28;52c",
        b"\x1b[>84;0;0c",
        b"\x1bP>|XTerm(370)\x1b\\",
        b"\x1b]10;rgb:ff/00/00\x1b\\",
        b"\x1b]11;#00ff00\x07",
        b"\x1b]4;1;rgb:ffff/0000/0000\x1b\\",
        b"\x1b[8;30;100t",
        b"\x1b[4;480;800t",
        b"\x1b[M #\"",
        b"\x1b[<0;10;5M",
        b"\x1b[<64;10;5m",
        b"\x1b[27;5;97~",
        b"\x1b[97;5u",
        b"\x1b[1;5A",
        b"\x1bOA",
        b"\x1b[200~",
        b"\x1b[201~",
        b"\x1b[?997;1n",
        b"\x1b\x1b[A",
        b"\xc3\xa9",
        b"\xf0\x9f\x98\x80",
    ];

    /// Bytes that start, end or separate the sequences above.
    const PIECES: &[u8] = b"\x1b[]OP>?<Mmctuy~;|$\\\x07\x00 0123456789-+xA";

    /// The next input: a sample cut short or with a changed byte, or sample after sample, or bytes
    /// from the pieces, or any bytes.
    fn generate(rng: &mut Lcg) -> Vec<u8> {
        let mut buf = Vec::new();
        match rng.below(4) {
            0 => {
                let s = SAMPLES[rng.below(SAMPLES.len())];
                buf.extend(&s[..rng.below(s.len() + 1)]);
            }
            1 => {
                for _ in 0..1 + rng.below(3) {
                    buf.extend(SAMPLES[rng.below(SAMPLES.len())]);
                }
            }
            2 => {
                for _ in 0..rng.below(80) {
                    buf.push(PIECES[rng.below(PIECES.len())]);
                }
            }
            _ => {
                for _ in 0..rng.below(80) {
                    buf.push(rng.next() as u8);
                }
            }
        }
        // Change a byte, or add 200 bytes, so that there are inputs that are over the limits of
        // the sequences.
        if !buf.is_empty() && rng.below(3) == 0 {
            let at = rng.below(buf.len());
            buf[at] = PIECES[rng.below(PIECES.len())];
        }
        if rng.below(32) == 0 {
            for _ in 0..200 {
                buf.push(PIECES[rng.below(PIECES.len())]);
            }
        }
        buf
    }

    /// The tree of the default keys that need no terminal.
    fn default_tree() -> Option<Box<tty_key>> {
        let mut tree = None;
        for e in &TTY_DEFAULT_RAW_KEYS {
            tty_keys_add(&mut tree, e.string.to_bytes(), e.key);
        }
        for e in &TTY_DEFAULT_XTERM_KEYS {
            for (j, m) in TTY_DEFAULT_XTERM_MODIFIERS.iter().enumerate().skip(2) {
                let mut s = e.template.to_bytes().to_vec();
                match s.iter().position(|&b| b == b'_') {
                    Some(at) => s[at] = b'0' + j as u8,
                    None => s.push(b'0' + j as u8),
                }
                tty_keys_add(&mut tree, &s, e.key | m);
            }
        }
        tree
    }

    /// Run the parsers on `rounds` inputs: none stops, and the size of a reply is not more than the
    /// length of its input.
    fn parse_generated_bytes(seed: u64, rounds: usize) {
        let mut rng = Lcg(seed);
        let mut tree = default_tree();

        for _ in 0..rounds {
            let buf = generate(&mut rng);
            let len = buf.len();
            let used = |size: usize| assert!(size <= len, "{size} > {len} for {buf:?}");

            if let Ok((size, _)) = tty_keys_da_parse(&buf, b'?') {
                used(size);
            }
            if let Ok((size, _)) = tty_keys_da_parse(&buf, b'>') {
                used(size);
            }
            if let Ok((size, _)) = tty_keys_sync_parse(&buf) {
                used(size);
            }
            if let Ok((size, _)) = tty_keys_xda_parse(&buf) {
                used(size);
            }
            if let Ok(r) = tty_keys_colours_parse(&buf) {
                used(r.size);
            }
            if let Ok(r) = tty_keys_winsz_parse(&buf) {
                match r {
                    WinszReply::Chars { size, .. } | WinszReply::Pixels { size, .. } => used(size),
                    WinszReply::Unknown(_) => (),
                }
            }
            if let Ok((size, number, modifiers)) = tty_keys_extended_key_parse(&buf) {
                used(size);
                let _ = tty_keys_extended_key_code(number, modifiers, 0x7f);
                let _ = tty_keys_extended_key_code(number, modifiers, libc::_POSIX_VDISABLE);
            }
            if let Ok(r) = tty_keys_mouse_parse(&buf) {
                used(r.size);
            }
            if let Ok(r) = tty_keys_clipboard_parse(&buf) {
                used(r.size);
            }
            if let palette_parse::Yes { size, .. } = tty_keys_palette_parse(&buf) {
                used(size);
            }
            // The key lookup, and the lookup of the key without its escape.
            let (matched, _) = tty_keys_find(&mut tree, &buf);
            used(matched);
            if let [b'\x1b', rest @ ..] = &buf[..] {
                let (matched, _) = tty_keys_find(&mut tree, rest);
                assert!(
                    matched <= rest.len(),
                    "{matched} > {} for {rest:?}",
                    rest.len()
                );
            }
            let _ = tty_keys_paste_end(&buf);
        }
    }

    #[test]
    fn generated_bytes_do_not_stop_the_parsers() {
        parse_generated_bytes(1, 20_000);
    }

    #[test]
    #[ignore = "long: run with --ignored"]
    fn generated_bytes_do_not_stop_the_parsers_long() {
        for seed in 2..12 {
            parse_generated_bytes(seed, 500_000);
        }
    }
}
