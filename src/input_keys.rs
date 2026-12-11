// Copyright (c) 2007 Nicholas Marriott <nichu8gmail.com>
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
//! The bytes that a key sends to a program. `input_key_bytes` makes them from the mode of a screen
//! and the options, and has no side effect; the functions of a pane find its mode by ID and write
//! the bytes with `window_pane_write_id`. `input_key` is the only unsafe code of the file: it is
//! the adapter for the code that holds a screen and a buffer event (`job_.rs`).
#![deny(unsafe_code)]

use std::collections::BTreeMap;
use std::sync::OnceLock;

use crate::format_ptr::with_pane_screen;
use crate::options_::options_global_number;
use crate::*;

/// A default key and the bytes that it sends. In the bytes of a key that has
/// `KEYC_BUILD_MODIFIERS`, the first `_` stands for the digit of the modifiers.
struct DefaultKey {
    key: key_code,
    data: &'static [u8],
}

impl DefaultKey {
    const fn new(key: key_code, data: &'static CStr) -> Self {
        Self {
            key,
            data: data.to_bytes(),
        }
    }
}

const INPUT_KEY_DEFAULTS: [DefaultKey; 85] = [
    // Paste keys.
    DefaultKey::new(keyc::KEYC_PASTE_START as u64, c"\x1b[200~"),
    DefaultKey::new(
        keyc::KEYC_PASTE_START as u64 | KEYC_IMPLIED_META,
        c"\x1b[200~",
    ),
    DefaultKey::new(keyc::KEYC_PASTE_END as u64, c"\x1b[201~"),
    DefaultKey::new(
        keyc::KEYC_PASTE_END as u64 | KEYC_IMPLIED_META,
        c"\x1b[201~",
    ),
    // Function keys.
    DefaultKey::new(keyc::KEYC_F1 as u64, c"\x1bOP"),
    DefaultKey::new(keyc::KEYC_F2 as u64, c"\x1bOQ"),
    DefaultKey::new(keyc::KEYC_F3 as u64, c"\x1bOR"),
    DefaultKey::new(keyc::KEYC_F4 as u64, c"\x1bOS"),
    DefaultKey::new(keyc::KEYC_F5 as u64, c"\x1b[15~"),
    DefaultKey::new(keyc::KEYC_F6 as u64, c"\x1b[17~"),
    DefaultKey::new(keyc::KEYC_F7 as u64, c"\x1b[18~"),
    DefaultKey::new(keyc::KEYC_F8 as u64, c"\x1b[19~"),
    DefaultKey::new(keyc::KEYC_F9 as u64, c"\x1b[20~"),
    DefaultKey::new(keyc::KEYC_F10 as u64, c"\x1b[21~"),
    DefaultKey::new(keyc::KEYC_F11 as u64, c"\x1b[23~"),
    DefaultKey::new(keyc::KEYC_F12 as u64, c"\x1b[24~"),
    DefaultKey::new(keyc::KEYC_IC as u64, c"\x1b[2~"),
    DefaultKey::new(keyc::KEYC_DC as u64, c"\x1b[3~"),
    DefaultKey::new(keyc::KEYC_HOME as u64, c"\x1b[1~"),
    DefaultKey::new(keyc::KEYC_END as u64, c"\x1b[4~"),
    DefaultKey::new(keyc::KEYC_NPAGE as u64, c"\x1b[6~"),
    DefaultKey::new(keyc::KEYC_PPAGE as u64, c"\x1b[5~"),
    DefaultKey::new(keyc::KEYC_BTAB as u64, c"\x1b[Z"),
    // Arrow keys.
    DefaultKey::new(keyc::KEYC_UP as u64 | KEYC_CURSOR, c"\x1bOA"),
    DefaultKey::new(keyc::KEYC_DOWN as u64 | KEYC_CURSOR, c"\x1bOB"),
    DefaultKey::new(keyc::KEYC_RIGHT as u64 | KEYC_CURSOR, c"\x1bOC"),
    DefaultKey::new(keyc::KEYC_LEFT as u64 | KEYC_CURSOR, c"\x1bOD"),
    DefaultKey::new(keyc::KEYC_UP as u64, c"\x1b[A"),
    DefaultKey::new(keyc::KEYC_DOWN as u64, c"\x1b[B"),
    DefaultKey::new(keyc::KEYC_RIGHT as u64, c"\x1b[C"),
    DefaultKey::new(keyc::KEYC_LEFT as u64, c"\x1b[D"),
    // Keypad keys.
    DefaultKey::new(keyc::KEYC_KP_SLASH as u64 | KEYC_KEYPAD, c"\x1bOo"),
    DefaultKey::new(keyc::KEYC_KP_STAR as u64 | KEYC_KEYPAD, c"\x1bOj"),
    DefaultKey::new(keyc::KEYC_KP_MINUS as u64 | KEYC_KEYPAD, c"\x1bOm"),
    DefaultKey::new(keyc::KEYC_KP_SEVEN as u64 | KEYC_KEYPAD, c"\x1bOw"),
    DefaultKey::new(keyc::KEYC_KP_EIGHT as u64 | KEYC_KEYPAD, c"\x1bOx"),
    DefaultKey::new(keyc::KEYC_KP_NINE as u64 | KEYC_KEYPAD, c"\x1bOy"),
    DefaultKey::new(keyc::KEYC_KP_PLUS as u64 | KEYC_KEYPAD, c"\x1bOk"),
    DefaultKey::new(keyc::KEYC_KP_FOUR as u64 | KEYC_KEYPAD, c"\x1bOt"),
    DefaultKey::new(keyc::KEYC_KP_FIVE as u64 | KEYC_KEYPAD, c"\x1bOu"),
    DefaultKey::new(keyc::KEYC_KP_SIX as u64 | KEYC_KEYPAD, c"\x1bOv"),
    DefaultKey::new(keyc::KEYC_KP_ONE as u64 | KEYC_KEYPAD, c"\x1bOq"),
    DefaultKey::new(keyc::KEYC_KP_TWO as u64 | KEYC_KEYPAD, c"\x1bOr"),
    DefaultKey::new(keyc::KEYC_KP_THREE as u64 | KEYC_KEYPAD, c"\x1bOs"),
    DefaultKey::new(keyc::KEYC_KP_ENTER as u64 | KEYC_KEYPAD, c"\x1bOM"),
    DefaultKey::new(keyc::KEYC_KP_ZERO as u64 | KEYC_KEYPAD, c"\x1bOp"),
    DefaultKey::new(keyc::KEYC_KP_PERIOD as u64 | KEYC_KEYPAD, c"\x1bOn"),
    DefaultKey::new(keyc::KEYC_KP_SLASH as u64, c"/"),
    DefaultKey::new(keyc::KEYC_KP_STAR as u64, c"*"),
    DefaultKey::new(keyc::KEYC_KP_MINUS as u64, c"-"),
    DefaultKey::new(keyc::KEYC_KP_SEVEN as u64, c"7"),
    DefaultKey::new(keyc::KEYC_KP_EIGHT as u64, c"8"),
    DefaultKey::new(keyc::KEYC_KP_NINE as u64, c"9"),
    DefaultKey::new(keyc::KEYC_KP_PLUS as u64, c"+"),
    DefaultKey::new(keyc::KEYC_KP_FOUR as u64, c"4"),
    DefaultKey::new(keyc::KEYC_KP_FIVE as u64, c"5"),
    DefaultKey::new(keyc::KEYC_KP_SIX as u64, c"6"),
    DefaultKey::new(keyc::KEYC_KP_ONE as u64, c"1"),
    DefaultKey::new(keyc::KEYC_KP_TWO as u64, c"2"),
    DefaultKey::new(keyc::KEYC_KP_THREE as u64, c"3"),
    DefaultKey::new(keyc::KEYC_KP_ENTER as u64, c"\n"),
    DefaultKey::new(keyc::KEYC_KP_ZERO as u64, c"0"),
    DefaultKey::new(keyc::KEYC_KP_PERIOD as u64, c"."),
    // Keys with an embedded modifier.
    DefaultKey::new(keyc::KEYC_F1 as u64 | KEYC_BUILD_MODIFIERS, c"\x1b[1;_P"),
    DefaultKey::new(keyc::KEYC_F2 as u64 | KEYC_BUILD_MODIFIERS, c"\x1b[1;_Q"),
    DefaultKey::new(keyc::KEYC_F3 as u64 | KEYC_BUILD_MODIFIERS, c"\x1b[1;_R"),
    DefaultKey::new(keyc::KEYC_F4 as u64 | KEYC_BUILD_MODIFIERS, c"\x1b[1;_S"),
    DefaultKey::new(keyc::KEYC_F5 as u64 | KEYC_BUILD_MODIFIERS, c"\x1b[15;_~"),
    DefaultKey::new(keyc::KEYC_F6 as u64 | KEYC_BUILD_MODIFIERS, c"\x1b[17;_~"),
    DefaultKey::new(keyc::KEYC_F7 as u64 | KEYC_BUILD_MODIFIERS, c"\x1b[18;_~"),
    DefaultKey::new(keyc::KEYC_F8 as u64 | KEYC_BUILD_MODIFIERS, c"\x1b[19;_~"),
    DefaultKey::new(keyc::KEYC_F9 as u64 | KEYC_BUILD_MODIFIERS, c"\x1b[20;_~"),
    DefaultKey::new(keyc::KEYC_F10 as u64 | KEYC_BUILD_MODIFIERS, c"\x1b[21;_~"),
    DefaultKey::new(keyc::KEYC_F11 as u64 | KEYC_BUILD_MODIFIERS, c"\x1b[23;_~"),
    DefaultKey::new(keyc::KEYC_F12 as u64 | KEYC_BUILD_MODIFIERS, c"\x1b[24;_~"),
    DefaultKey::new(keyc::KEYC_UP as u64 | KEYC_BUILD_MODIFIERS, c"\x1b[1;_A"),
    DefaultKey::new(keyc::KEYC_DOWN as u64 | KEYC_BUILD_MODIFIERS, c"\x1b[1;_B"),
    DefaultKey::new(keyc::KEYC_RIGHT as u64 | KEYC_BUILD_MODIFIERS, c"\x1b[1;_C"),
    DefaultKey::new(keyc::KEYC_LEFT as u64 | KEYC_BUILD_MODIFIERS, c"\x1b[1;_D"),
    DefaultKey::new(keyc::KEYC_HOME as u64 | KEYC_BUILD_MODIFIERS, c"\x1b[1;_H"),
    DefaultKey::new(keyc::KEYC_END as u64 | KEYC_BUILD_MODIFIERS, c"\x1b[1;_F"),
    DefaultKey::new(keyc::KEYC_PPAGE as u64 | KEYC_BUILD_MODIFIERS, c"\x1b[5;_~"),
    DefaultKey::new(keyc::KEYC_NPAGE as u64 | KEYC_BUILD_MODIFIERS, c"\x1b[6;_~"),
    DefaultKey::new(keyc::KEYC_IC as u64 | KEYC_BUILD_MODIFIERS, c"\x1b[2;_~"),
    DefaultKey::new(keyc::KEYC_DC as u64 | KEYC_BUILD_MODIFIERS, c"\x1b[3;_~"),
];

static INPUT_KEY_MODIFIERS: [key_code; 9] = [
    0,
    0,
    KEYC_SHIFT,
    KEYC_META | KEYC_IMPLIED_META,
    KEYC_SHIFT | KEYC_META | KEYC_IMPLIED_META,
    KEYC_CTRL,
    KEYC_SHIFT | KEYC_CTRL,
    KEYC_META | KEYC_IMPLIED_META | KEYC_CTRL,
    KEYC_SHIFT | KEYC_META | KEYC_IMPLIED_META | KEYC_CTRL,
];

/// The key table: the bytes that a key sends, by key code (the order of the codes). The keys that
/// have `KEYC_BUILD_MODIFIERS` are there once for each modifier.
fn input_key_table() -> &'static BTreeMap<key_code, Vec<u8>> {
    static TABLE: OnceLock<BTreeMap<key_code, Vec<u8>>> = OnceLock::new();
    TABLE.get_or_init(|| {
        let mut table = BTreeMap::new();
        for ike in &INPUT_KEY_DEFAULTS {
            if !ike.key & KEYC_BUILD_MODIFIERS != 0 {
                table.entry(ike.key).or_insert_with(|| ike.data.to_vec());
                continue;
            }

            for (j, modifiers) in INPUT_KEY_MODIFIERS.iter().copied().enumerate().skip(2) {
                let mut data = ike.data.to_vec();
                if let Some(at) = data.iter().position(|&b| b == b'_') {
                    data[at] = b'0' + j as u8;
                }
                table
                    .entry((ike.key & !KEYC_BUILD_MODIFIERS) | modifiers)
                    .or_insert(data);
            }
        }
        table
    })
}

/// Look for key in the table.
pub fn input_key_get(key: key_code) -> Option<&'static [u8]> {
    input_key_table().get(&key).map(Vec::as_slice)
}

/// Add the bytes of a coordinate of the UTF-8 mouse protocol.
fn input_key_split2(c: u32, dst: &mut Vec<u8>) {
    if c > 0x7f {
        dst.push((c >> 6) as u8 | 0xc0);
        dst.push((c as u8 & 0x3f) | 0x80);
    } else {
        dst.push(c as u8);
    }
}

/// Build the key table.
pub fn input_key_build() {
    for (&key, data) in input_key_table() {
        log_debug!(
            "{}:{} : 0x{:x} ({}) is {}",
            file!(),
            line!(),
            key,
            _b(&key_string_lookup_key(key, 1)),
            _b(data)
        );
    }
}

/// What a key sends to a program, and whether the key can be sent. C writes the bytes that come
/// before it finds that the key cannot be sent (the escape of a meta key), so a key that cannot be
/// sent can have bytes.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct KeyBytes {
    pub bytes: Vec<u8>,
    pub sent: bool,
}

/// The options that decide the bytes of a key.
pub struct KeyOptions {
    /// The key that `backspace` sends.
    pub backspace: key_code,
    /// `extended-keys-format`: 1 is the `~` form, any other value the `u` form.
    pub extended_keys_format: i64,
}

/// The options that decide the bytes of a key, from the global options.
fn input_key_options() -> KeyOptions {
    KeyOptions {
        backspace: options_global_number("backspace") as key_code,
        extended_keys_format: options_global_number("extended-keys-format"),
    }
}

/// The mode of the screen that a pane shows. None if the pane is gone.
fn input_key_pane_mode(id: PaneId) -> Option<mode_flag> {
    with_state(|st| st.panes.with_any(id, |p| with_pane_screen(p, |s| s.mode))).flatten()
}

/// Translate a key code into an output key sequence for a pane. The result is 0, or -1 if the key
/// cannot be sent or the pane is gone.
pub fn input_key_pane(id: PaneId, key: key_code, m: Option<&mouse_event>) -> i32 {
    if log_get_level() != 0 {
        log_debug!(
            "writing key 0x{:x} ({}) to %{}",
            key,
            _b(&key_string_lookup_key(key, 1)),
            id.0
        );
    }

    if KEYC_IS_MOUSE(key) {
        if let Some(m) = m
            && m.wp != -1
            && m.wp as u32 == id.0
        {
            input_key_mouse(id, m);
        }
        return 0;
    }
    input_key_id(id, key)
}

/// Translate a key code into an output key sequence and write it to a pane. The result is 0, or -1
/// if the key cannot be sent or the pane is gone.
pub fn input_key_id(id: PaneId, key: key_code) -> i32 {
    let Some(mode) = input_key_pane_mode(id) else {
        return -1;
    };
    let out = input_key_bytes(mode, key, &input_key_options());
    if !out.bytes.is_empty() {
        log_debug!("input_key_write input_key: {}", _b(&out.bytes));
        window_pane_write_id(id, &out.bytes);
    }
    if out.sent { 0 } else { -1 }
}

/// Translate a key code into an output key sequence and write it to a buffer event (adapter for
/// the code that holds a screen and a buffer event). The result is 0, or -1 if the key cannot be
/// sent.
///
/// # Safety
/// `s` is a valid screen and `bev` a valid buffer event.
#[expect(unsafe_code)]
pub unsafe fn input_key(s: *mut screen, bev: *mut bufferevent, key: key_code) -> i32 {
    // SAFETY: the caller gives a valid screen.
    let mode = unsafe { (*s).mode };
    let out = input_key_bytes(mode, key, &input_key_options());
    if !out.bytes.is_empty() {
        log_debug!("input_key_write input_key: {}", _b(&out.bytes));
        // SAFETY: the caller gives a valid buffer event; the bytes are valid for their length.
        unsafe { bufferevent_write(bev, out.bytes.as_ptr().cast(), out.bytes.len()) };
    }
    if out.sent { 0 } else { -1 }
}

/// Add the extended form of a key (modifyOtherKeys or CSI u). False if the key cannot be sent in
/// it.
fn input_key_extended(out: &mut Vec<u8>, mut key: key_code, format: i64) -> bool {
    use std::io::Write;

    const KEYC_SHIFT_OR_META: u64 = KEYC_SHIFT | KEYC_META;
    const KEYC_SHIFT_OR_CTRL: u64 = KEYC_SHIFT | KEYC_CTRL;
    const KEYC_META_OR_CTRL: u64 = KEYC_META | KEYC_CTRL;
    const KEYC_SHIFT_OR_META_OR_CTRL: u64 = KEYC_SHIFT | KEYC_META | KEYC_CTRL;

    let modifier = match key & KEYC_MASK_MODIFIERS {
        KEYC_SHIFT => b'2',
        KEYC_META => b'3',
        KEYC_SHIFT_OR_META => b'4',
        KEYC_CTRL => b'5',
        KEYC_SHIFT_OR_CTRL => b'6',
        KEYC_META_OR_CTRL => b'7',
        KEYC_SHIFT_OR_META_OR_CTRL => b'8',
        _ => return false,
    };

    if KEYC_IS_UNICODE(key) {
        let ud = utf8_to_data((key & KEYC_MASK_KEY) as u32);
        let Some(wc) = utf8_towc(&ud) else {
            return false;
        };
        key = wc as u64;
    } else {
        key &= KEYC_MASK_KEY;
    }

    // A write to a vector does not fail.
    _ = if format == 1 {
        write!(out, "\x1b[27;{};{}~", modifier as char, key)
    } else {
        write!(out, "\x1b[{};{}u", key, modifier as char)
    };
    true
}

/// The byte that Ctrl turns a key into in the standard mode, for the keys that are not turned into
/// C0 control codes. C looks the key up in a string of the keys and takes the byte at the same
/// place in a string of the bytes; it compares the low eight bits of the key, and the end of the
/// string matches the key 0 (the byte of that place is NUL).
fn input_key_standard_map(c: u8) -> Option<u8> {
    const MAP: [(u8, u8); 22] = [
        (b'1', b'1'),
        (b'!', b'1'),
        (b'9', b'9'),
        (b'(', b'9'),
        (b'0', b'0'),
        (b')', b'0'),
        (b'=', b'='),
        (b'+', b'+'),
        (b';', b';'),
        (b':', b';'),
        (b'\'', b'\''),
        (b'"', b'\''),
        (b',', b','),
        (b'<', b','),
        (b'.', b'.'),
        (b'>', b'.'),
        (b'/', 0x1f),
        (b'-', 0x1f),
        (b'8', 0x7f),
        (b'?', 0x7f),
        (b' ', 0),
        (b'2', 0),
    ];
    if c == 0 {
        return Some(0);
    }
    MAP.iter().find(|&&(from, _)| from == c).map(|&(_, to)| to)
}

/// Outputs the key in the "standard" mode. This is by far the most
/// complicated output mode, with a lot of remapping in order to
/// emulate quirks of terminals that today can be only found in museums.
/// False if the key cannot be sent (the escape of a meta key is added first).
fn input_key_vt10x(out: &mut Vec<u8>, mut key: key_code) -> bool {
    log_debug!("input_key_vt10x: key in {}", key);

    if key & KEYC_META != 0 {
        out.push(b'\x1b');
    }

    /*
     * There's no way to report modifiers for unicode keys in standard mode
     * so lose the modifiers.
     */
    if KEYC_IS_UNICODE(key) {
        let ud = utf8_to_data(key as u32);
        out.extend_from_slice(&ud.data[..ud.size as usize]);
        return true;
    }

    /*
     * Prevent TAB, CR and LF from being swallowed by the C0 remapping
     * logic.
     */
    let onlykey: key_code = key & KEYC_MASK_KEY;
    if onlykey == b'\r' as u64 || onlykey == b'\n' as u64 || onlykey == b'\t' as u64 {
        key &= !KEYC_CTRL;
    }

    /*
     * Convert keys with Ctrl modifier into corresponding C0 control codes,
     * with the exception of *some* keys, which are remapped into printable
     * ASCII characters.
     *
     * There is no special handling for Shift modifier, which is pretty
     * much redundant anyway, as no terminal will send <base key>|SHIFT,
     * but only <shifted key>|SHIFT.
     */
    if key & KEYC_CTRL != 0 {
        key = if let Some(to) = input_key_standard_map(onlykey as u8) {
            to as u64
        } else if (b'3' as u64..=b'7' as u64).contains(&onlykey) {
            onlykey - b'\x18' as u64
        } else if (b'@' as u64..=b'~' as u64).contains(&onlykey) {
            onlykey & 0x1f
        } else {
            return false;
        };
    }

    log_debug!("input_key_vt10x: key out {}", key);

    out.push((key & 0x7f) as u8);
    true
}

/// Pick keys that are reported as vt10x keys in modifyOtherKeys=1 mode. False if the key is not
/// one of them.
fn input_key_mode1(out: &mut Vec<u8>, key: key_code) -> bool {
    log_debug!("{}: key in {}", "input_key_mode1", key);

    // A regular or shifted key + Meta.
    if (key & (KEYC_CTRL | KEYC_META)) == KEYC_META {
        return input_key_vt10x(out, key);
    }

    // As per https://invisible-island.net/xterm/modified-keys-us-pc105.html.
    let onlykey = key & KEYC_MASK_KEY;
    if key & KEYC_CTRL != 0
        && (onlykey == ' ' as u64
            || onlykey == '/' as u64
            || onlykey == '@' as u64
            || onlykey == '^' as u64
            || (b'2' as u64..=b'8' as u64).contains(&onlykey)
            || (b'@' as u64..=b'~' as u64).contains(&onlykey))
    {
        return input_key_vt10x(out, key);
    }

    false
}

/// The bytes that a key sends to a program that runs on a screen with the mode `mode`. A mouse
/// key, a key that stands for no bytes and a paste key where the program has not asked for bracketed
/// paste give no bytes, and are sent.
pub fn input_key_bytes(mode: mode_flag, key: key_code, options: &KeyOptions) -> KeyBytes {
    let mut bytes = Vec::new();
    let sent = input_key_encode(&mut bytes, mode, key, options);
    KeyBytes { bytes, sent }
}

/// Add the bytes of a key to `out`. False if the key cannot be sent.
fn input_key_encode(
    out: &mut Vec<u8>,
    mode: mode_flag,
    mut key: key_code,
    options: &KeyOptions,
) -> bool {
    // Mouse keys need a pane.
    if KEYC_IS_MOUSE(key) {
        return true;
    }

    // Literal keys go as themselves (can't be more than eight bits).
    if key & KEYC_LITERAL != 0 {
        out.push(key as u8);
        return true;
    }

    // Is this backspace?
    if (key & KEYC_MASK_KEY) == keyc::KEYC_BSPACE as u64 {
        let newkey = options.backspace;
        log_debug!("input_key: key 0x{:x} is backspace -> 0x{:x}", key, newkey);
        if (key & KEYC_MASK_MODIFIERS) == 0 {
            // 255 stands for no byte, as it does in C.
            let mut byte = 255;
            if (newkey & KEYC_MASK_MODIFIERS) == 0 {
                byte = newkey as u8;
            } else if (newkey & KEYC_MASK_MODIFIERS) == KEYC_CTRL {
                let newkey = newkey & KEYC_MASK_KEY;
                if newkey == b'?' as u64 {
                    byte = 0x7f;
                } else if (b'@' as u64..=b'_' as u64).contains(&newkey) {
                    byte = (newkey - 0x40) as u8;
                } else if (b'a' as u64..=b'z' as u64).contains(&newkey) {
                    byte = (newkey - 0x60) as u8;
                }
            }
            if byte != 255 {
                out.push(byte);
            }
            return true;
        }
        key = newkey | (key & (KEYC_MASK_FLAGS | KEYC_MASK_MODIFIERS));
    }

    // Is this backtab?
    if (key & KEYC_MASK_KEY) == keyc::KEYC_BTAB as u64 {
        if mode.intersects(mode_flag::MODE_KEYS_EXTENDED_2) {
            // When in xterm extended mode, remap into S-Tab.
            key = '\x09' as u64 | (key & !KEYC_MASK_KEY) | KEYC_SHIFT;
        } else {
            // Otherwise clear modifiers.
            key &= !KEYC_MASK_MODIFIERS;
        }
    }

    // A trivial case, that is a 7-bit key, excluding C0 control characters
    // that can't be entered from the keyboard, and no modifiers; or a UTF-8
    // key and no modifiers.
    if (key & !KEYC_MASK_KEY) == 0 {
        if key == c0::C0_HT as u64
            || key == c0::C0_CR as u64
            || key == c0::C0_ESC as u64
            || (0x20..=0x7f).contains(&key)
        {
            out.push(key as u8);
            return true;
        }
        if KEYC_IS_UNICODE(key) {
            let ud = utf8_to_data(key as u32);
            out.extend_from_slice(&ud.data[..ud.size as usize]);
            return true;
        }
    }

    // Look up the standard VT10x keys in the tree. If not in application
    // keypad or cursor mode, remove the respective flags from the key.
    if !mode.intersects(mode_flag::MODE_KKEYPAD) {
        key &= !KEYC_KEYPAD;
    }
    if !mode.intersects(mode_flag::MODE_KCURSOR) {
        key &= !KEYC_CURSOR;
    }
    let mut ike = input_key_get(key);
    if ike.is_none() && (key & KEYC_META != 0) && (!key & KEYC_IMPLIED_META != 0) {
        ike = input_key_get(key & !KEYC_META);
    }
    if ike.is_none() && (key & KEYC_CURSOR != 0) {
        ike = input_key_get(key & !KEYC_CURSOR);
    }
    if ike.is_none() && (key & KEYC_KEYPAD != 0) {
        ike = input_key_get(key & !KEYC_KEYPAD);
    }
    if let Some(data) = ike {
        log_debug!("input_key: found key 0x{}: \"{}\"", key, _b(data));
        if KEYC_IS_PASTE(key) && !mode.intersects(mode_flag::MODE_BRACKETPASTE) {
            return true;
        }
        if (key & KEYC_META != 0) && (!key & KEYC_IMPLIED_META != 0) {
            out.push(b'\x1b');
        }
        out.extend_from_slice(data);
        return true;
    }

    // Ignore internal function key codes.
    if KEYC_IS_USER(key) || KEYC_IS_SPECIAL(key) || KEYC_IS_MOUSE(key) {
        log_debug!("input_key: ignoring key 0x{}", key);
        return true;
    }

    // No builtin key sequence; construct an extended key sequence
    // depending on the client mode.
    //
    // If something invalid reaches here, an invalid output may be
    // produced. For example Ctrl-Shift-2 is invalid (as there's
    // no way to enter it). The correct form is Ctrl-Shift-@, at
    // least in US English keyboard layout.
    match mode & EXTENDED_KEY_MODES {
        mode_flag::MODE_KEYS_EXTENDED_2 =>
        /*
         * The simplest mode to handle - *all* modified keys are
         * reported in the extended form.
         */
        {
            input_key_extended(out, key, options.extended_keys_format)
        }
        mode_flag::MODE_KEYS_EXTENDED => {
            /*
             * Some keys are still reported in standard mode, to maintain
             * compatibility with applications unaware of extended keys.
             */
            input_key_mode1(out, key) || input_key_extended(out, key, options.extended_keys_format)
        }
        _ =>
        /* The standard mode. */
        {
            input_key_vt10x(out, key)
        }
    }
}

/// Get the mouse event string for a screen with the mode `mode`: the bytes, or none if the event
/// is discarded in this mode.
pub fn input_key_get_mouse(mode: mode_flag, m: &mouse_event, x: u32, y: u32) -> Option<Vec<u8>> {
    use std::io::Write;

    // If this pane is not in button or all mode, discard motion events.
    if MOUSE_DRAG(m.b) && !mode.intersects(MOTION_MOUSE_MODES) {
        return None;
    }
    if !mode.intersects(ALL_MOUSE_MODES) {
        return None;
    }

    // If this event is a release event and not in all mode, discard it.
    // In SGR mode we can tell absolutely because a release is normally
    // shown by the last character. Without SGR, we check if the last
    // buttons was also a release.
    if m.sgr_type != b' ' as u32 {
        if MOUSE_DRAG(m.sgr_b)
            && MOUSE_RELEASE(m.sgr_b)
            && !mode.intersects(mode_flag::MODE_MOUSE_ALL)
        {
            return None;
        }
    } else if MOUSE_DRAG(m.b)
        && MOUSE_RELEASE(m.b)
        && MOUSE_RELEASE(m.lb)
        && !mode.intersects(mode_flag::MODE_MOUSE_ALL)
    {
        return None;
    }

    // Use the SGR (1006) extension only if the application requested it
    // and the underlying terminal also sent the event in this format (this
    // is because an old style mouse release event cannot be converted into
    // the new SGR format, since the released button is unknown). Otherwise
    // pretend that tmux doesn't speak this extension, and fall back to the
    // UTF-8 (1005) extension if the application requested, or to the
    // legacy format.
    let mut buf = Vec::with_capacity(40);
    if m.sgr_type != ' ' as u32 && mode.intersects(mode_flag::MODE_MOUSE_SGR) {
        // A write to a vector does not fail.
        _ = write!(
            buf,
            "\x1b[<{};{};{}{}",
            m.sgr_b,
            x.wrapping_add(1),
            y.wrapping_add(1),
            m.sgr_type as u8 as char,
        );
    } else if mode.intersects(mode_flag::MODE_MOUSE_UTF8) {
        if m.b > (MOUSE_PARAM_UTF8_MAX - MOUSE_PARAM_BTN_OFF)
            || x > (MOUSE_PARAM_UTF8_MAX - MOUSE_PARAM_POS_OFF)
            || y > (MOUSE_PARAM_UTF8_MAX - MOUSE_PARAM_POS_OFF)
        {
            return None;
        }
        buf.extend_from_slice(b"\x1b[M");
        input_key_split2(m.b + MOUSE_PARAM_BTN_OFF, &mut buf);
        input_key_split2(x + MOUSE_PARAM_POS_OFF, &mut buf);
        input_key_split2(y + MOUSE_PARAM_POS_OFF, &mut buf);
    } else {
        if m.b.wrapping_add(MOUSE_PARAM_BTN_OFF) > MOUSE_PARAM_MAX {
            return None;
        }

        buf.extend_from_slice(b"\x1b[M");
        buf.push(m.b.wrapping_add(MOUSE_PARAM_BTN_OFF) as u8);

        // The incoming x and y may be out of the range which can be
        // supported by the "normal" mouse protocol. Clamp the
        // coordinates to the supported range.
        for pos in [x, y] {
            let pos = pos.wrapping_add(MOUSE_PARAM_POS_OFF);
            buf.push(if pos > MOUSE_PARAM_MAX {
                MOUSE_PARAM_MAX as u8
            } else {
                pos as u8
            });
        }
    }

    Some(buf)
}

/// Translate mouse and output.
pub fn input_key_mouse(id: PaneId, m: &mouse_event) {
    // Ignore events if no mouse mode or the pane is not visible.
    let Some(mode) = input_key_pane_mode(id) else {
        return;
    };
    if m.ignore != 0 || !mode.intersects(ALL_MOUSE_MODES) {
        return;
    }
    let Some((x, y)) = mouse_at(id, m, false) else {
        return;
    };
    if !window_pane_is_visible_id(id) {
        return;
    }
    let Some(buf) = input_key_get_mouse(mode, m, x, y) else {
        return;
    };
    log_debug!("writing mouse {1:0$} to %{2}", buf.len(), _b(&buf), id.0);
    window_pane_write_id(id, &buf);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn default_keys_have_names() {
        for ike in &INPUT_KEY_DEFAULTS {
            let key = ike.key;
            assert_eq!(
                key & !(KEYC_MASK_KEY | KEYC_MASK_MODIFIERS | KEYC_MASK_FLAGS),
                0
            );
            let base = key & KEYC_MASK_KEY;
            assert!(base < 0x80 || KEYC_IS_SPECIAL(base), "key {key:#x}");
            let s = String::from_utf8_lossy(&key_string_lookup_key(base, 0)).into_owned();
            assert!(!s.starts_with("Invalid#"), "key {key:#x} is {s}");
        }
    }

    #[test]
    fn key_table_has_the_modifier_forms() {
        // The keys with an embedded modifier are in the table once for each modifier, the others
        // once.
        let built = INPUT_KEY_DEFAULTS
            .iter()
            .filter(|ike| ike.key & KEYC_BUILD_MODIFIERS != 0)
            .count();
        assert_eq!(built, 22);
        assert_eq!(
            input_key_table().len(),
            INPUT_KEY_DEFAULTS.len() - built + built * 7
        );
        // The code order is the order of the walk.
        assert!(input_key_table().keys().is_sorted());

        let f1 = keyc::KEYC_F1 as u64;
        let f5 = keyc::KEYC_F5 as u64;
        let up = keyc::KEYC_UP as u64;
        assert_eq!(input_key_get(f1), Some(&b"\x1bOP"[..]));
        assert_eq!(input_key_get(f1 | KEYC_BUILD_MODIFIERS), None);
        assert_eq!(input_key_get(f5 | KEYC_SHIFT), Some(&b"\x1b[15;2~"[..]));
        assert_eq!(
            input_key_get(f5 | KEYC_META | KEYC_IMPLIED_META),
            Some(&b"\x1b[15;3~"[..])
        );
        assert_eq!(input_key_get(up | KEYC_CTRL), Some(&b"\x1b[1;5A"[..]));
        assert_eq!(
            input_key_get(up | KEYC_SHIFT | KEYC_META | KEYC_IMPLIED_META | KEYC_CTRL),
            Some(&b"\x1b[1;8A"[..])
        );
        assert_eq!(input_key_get(up | KEYC_CURSOR), Some(&b"\x1bOA"[..]));
        assert_eq!(input_key_get(up), Some(&b"\x1b[A"[..]));
        assert_eq!(
            input_key_get(keyc::KEYC_KP_ZERO as u64 | KEYC_KEYPAD),
            Some(&b"\x1bOp"[..])
        );
        assert_eq!(input_key_get(b'a' as u64), None);
    }

    fn mouse(b: u32, sgr_type: u8, sgr_b: u32) -> mouse_event {
        mouse_event {
            b,
            sgr_type: sgr_type as u32,
            sgr_b,
            ..Default::default()
        }
    }

    #[test]
    fn mouse_string_per_protocol() {
        let standard = mode_flag::MODE_MOUSE_STANDARD;
        let legacy = mouse(0, b' ', 0);
        // No mouse mode, no event.
        assert_eq!(input_key_get_mouse(mode_flag::empty(), &legacy, 1, 2), None);
        // The legacy form, with the coordinates clamped.
        assert_eq!(
            input_key_get_mouse(standard, &legacy, 1, 2),
            Some(b"\x1b[M\x20\x22\x23".to_vec())
        );
        assert_eq!(
            input_key_get_mouse(standard, &legacy, 300, 2),
            Some(b"\x1b[M\x20\xff\x23".to_vec())
        );
        assert_eq!(
            input_key_get_mouse(standard, &mouse(224, b' ', 0), 1, 2),
            None
        );
        // A drag is for the modes with motion only.
        assert_eq!(
            input_key_get_mouse(standard, &mouse(32, b' ', 0), 1, 2),
            None
        );
        assert_eq!(
            input_key_get_mouse(mode_flag::MODE_MOUSE_BUTTON, &mouse(32, b' ', 0), 1, 2),
            Some(b"\x1b[M\x40\x22\x23".to_vec())
        );
        // The release of a drag is for the all mode only.
        let release = mouse_event {
            lb: 3,
            ..mouse(35, b' ', 0)
        };
        assert_eq!(
            input_key_get_mouse(mode_flag::MODE_MOUSE_BUTTON, &release, 1, 2),
            None
        );
        assert!(input_key_get_mouse(mode_flag::MODE_MOUSE_ALL, &release, 1, 2).is_some());
        // The SGR form, only when the application and the terminal use it.
        let sgr = standard | mode_flag::MODE_MOUSE_SGR;
        assert_eq!(
            input_key_get_mouse(sgr, &mouse(0, b'M', 0), 0, 0),
            Some(b"\x1b[<0;1;1M".to_vec())
        );
        assert_eq!(
            input_key_get_mouse(sgr, &mouse(3, b'm', 3), 9, 19),
            Some(b"\x1b[<3;10;20m".to_vec())
        );
        assert_eq!(
            input_key_get_mouse(standard, &mouse(0, b'M', 0), 1, 2),
            Some(b"\x1b[M\x20\x22\x23".to_vec())
        );
        // The UTF-8 form.
        let utf8 = standard | mode_flag::MODE_MOUSE_UTF8;
        assert_eq!(
            input_key_get_mouse(utf8, &mouse(0, b' ', 0), 100, 2),
            Some(b"\x1b[M\x20\xc2\x85\x23".to_vec())
        );
        assert_eq!(input_key_get_mouse(utf8, &legacy, 0x7ff - 0x20, 2), None);
    }

    #[test]
    fn ignored_internal_keys() {
        // Keys that stand for no byte sequence are dropped by input_key.
        for key in [
            KEYC_USER,
            KEYC_USER + 5,
            KEYC_NONE,
            KEYC_UNKNOWN,
            keyc::KEYC_FOCUS_IN as u64,
            keyc::KEYC_ANY as u64,
            keyc::KEYC_MOUSE as u64,
            keyc::KEYC_DRAGGING as u64,
            KEYC_MOUSEDOWN1_PANE,
            KEYC_WHEELUP_PANE | KEYC_CTRL,
        ] {
            assert!(KEYC_IS_USER(key) || KEYC_IS_SPECIAL(key) || KEYC_IS_MOUSE(key));
        }
        for key in [b'a' as u64, 0x7f, 0xe9, 0x10ffff, b'a' as u64 | KEYC_CTRL] {
            assert!(!(KEYC_IS_USER(key) || KEYC_IS_SPECIAL(key) || KEYC_IS_MOUSE(key)));
        }
    }

    /// The bytes of a key, and whether it is sent, with `backspace` sending DEL.
    fn bytes_with(
        mode: mode_flag,
        key: key_code,
        backspace: key_code,
        format: i64,
    ) -> (Vec<u8>, bool) {
        let options = KeyOptions {
            backspace,
            extended_keys_format: format,
        };
        let out = input_key_bytes(mode, key, &options);
        (out.bytes, out.sent)
    }

    fn bytes(mode: mode_flag, key: key_code) -> (Vec<u8>, bool) {
        bytes_with(mode, key, 0x7f, 0)
    }

    #[test]
    fn plain_literal_and_internal_keys() {
        let none = mode_flag::empty();
        assert_eq!(bytes(none, b'a' as u64), (b"a".to_vec(), true));
        assert_eq!(bytes(none, b'\r' as u64), (b"\r".to_vec(), true));
        // A key of a character that is not ASCII is the packed character (`utf8_char`).
        let mut ud = utf8_data::new([], 0, 0, 0);
        utf8_open(&mut ud, 0xc3);
        utf8_append(&mut ud, 0xa9);
        let (_, uc) = utf8_from_data(&ud);
        assert_eq!(bytes(none, uc as u64), (b"\xc3\xa9".to_vec(), true));
        assert_eq!(bytes(none, KEYC_LITERAL | 0x41), (b"A".to_vec(), true));
        // Keys that stand for no bytes are sent as nothing.
        assert_eq!(bytes(none, KEYC_MOUSEDOWN1_PANE), (Vec::new(), true));
        assert_eq!(bytes(none, keyc::KEYC_ANY as u64), (Vec::new(), true));
        assert_eq!(bytes(none, KEYC_USER + 3), (Vec::new(), true));
    }

    #[test]
    fn backspace_follows_the_option() {
        let none = mode_flag::empty();
        let bspace = keyc::KEYC_BSPACE as u64;
        assert_eq!(bytes(none, bspace), (vec![0x7f], true));
        assert_eq!(
            bytes_with(none, bspace, b'h' as u64 | KEYC_CTRL, 0),
            (vec![8], true)
        );
        assert_eq!(
            bytes_with(none, bspace, b'?' as u64 | KEYC_CTRL, 0),
            (vec![0x7f], true)
        );
        assert_eq!(
            bytes_with(none, bspace, b'@' as u64 | KEYC_CTRL, 0),
            (vec![0], true)
        );
        // The byte 255 stands for no byte, as in C: the key sends nothing.
        assert_eq!(bytes_with(none, bspace, 255, 0), (Vec::new(), true));
        // A key with a modifier is the key of the option with that modifier.
        assert_eq!(
            bytes_with(none, bspace | KEYC_CTRL, b'b' as u64, 0),
            (vec![2], true)
        );
    }

    #[test]
    fn table_keys_with_the_modes() {
        let none = mode_flag::empty();
        let up = keyc::KEYC_UP as u64;
        assert_eq!(bytes(none, up), (b"\x1b[A".to_vec(), true));
        // The cursor flag is dropped unless the screen is in cursor mode.
        assert_eq!(bytes(none, up | KEYC_CURSOR), (b"\x1b[A".to_vec(), true));
        assert_eq!(
            bytes(mode_flag::MODE_KCURSOR, up | KEYC_CURSOR),
            (b"\x1bOA".to_vec(), true)
        );
        assert_eq!(
            bytes(none, keyc::KEYC_F1 as u64),
            (b"\x1bOP".to_vec(), true)
        );
        // Meta that the table has no entry for is an escape and the key.
        assert_eq!(bytes(none, up | KEYC_META), (b"\x1b\x1b[A".to_vec(), true));
        assert_eq!(bytes(none, up | KEYC_CTRL), (b"\x1b[1;5A".to_vec(), true));
        // The paste keys are for bracketed paste only.
        let start = keyc::KEYC_PASTE_START as u64;
        assert_eq!(bytes(none, start), (Vec::new(), true));
        assert_eq!(
            bytes(mode_flag::MODE_BRACKETPASTE, start),
            (b"\x1b[200~".to_vec(), true)
        );
        // Back tab: the modifiers go, or it is shift and tab in the extended mode.
        let btab = keyc::KEYC_BTAB as u64;
        assert_eq!(bytes(none, btab), (b"\x1b[Z".to_vec(), true));
        assert_eq!(
            bytes(mode_flag::MODE_KEYS_EXTENDED_2, btab),
            (b"\x1b[9;2u".to_vec(), true)
        );
    }

    #[test]
    fn standard_mode_ctrl_and_meta() {
        let none = mode_flag::empty();
        let ctrl = |c: u8| bytes(none, c as u64 | KEYC_CTRL);
        assert_eq!(ctrl(b'a'), (vec![1], true));
        assert_eq!(ctrl(b'['), (vec![0x1b], true));
        // The keys that are in the map of the mode.
        assert_eq!(ctrl(b'2'), (vec![0], true));
        assert_eq!(ctrl(b' '), (vec![0], true));
        assert_eq!(ctrl(b'/'), (vec![0x1f], true));
        assert_eq!(ctrl(b'-'), (vec![0x1f], true));
        assert_eq!(ctrl(b'?'), (vec![0x7f], true));
        assert_eq!(ctrl(b'8'), (vec![0x7f], true));
        assert_eq!(ctrl(b'1'), (b"1".to_vec(), true));
        assert_eq!(ctrl(b'!'), (b"1".to_vec(), true));
        // 3 to 7 are the codes 0x1b to 0x1f.
        assert_eq!(ctrl(b'3'), (vec![0x1b], true));
        assert_eq!(ctrl(b'7'), (vec![0x1f], true));
        // The key 0 is in the map too (C finds the end of the string).
        assert_eq!(bytes(none, KEYC_CTRL), (vec![0], true));
        // Tab, return and line feed keep their bytes.
        assert_eq!(ctrl(b'\r'), (vec![13], true));
        // Meta adds an escape.
        assert_eq!(
            bytes(none, b'a' as u64 | KEYC_META),
            (b"\x1ba".to_vec(), true)
        );
        assert_eq!(
            bytes(none, b'a' as u64 | KEYC_META | KEYC_CTRL),
            (vec![0x1b, 1], true)
        );
        // A key with no form is not sent, but its escape has gone.
        assert_eq!(
            bytes(none, 0x7f | KEYC_META | KEYC_CTRL),
            (vec![0x1b], false)
        );
        assert_eq!(bytes(none, 0x7f | KEYC_CTRL), (Vec::new(), false));
    }

    #[test]
    fn extended_modes() {
        let ext2 = mode_flag::MODE_KEYS_EXTENDED_2;
        let ext1 = mode_flag::MODE_KEYS_EXTENDED;
        let ctrl_a = b'a' as u64 | KEYC_CTRL;
        // Extended 2: every modified key is in the extended form (the `u` form, or `~`).
        assert_eq!(bytes(ext2, ctrl_a), (b"\x1b[97;5u".to_vec(), true));
        assert_eq!(
            bytes_with(ext2, ctrl_a, 0x7f, 1),
            (b"\x1b[27;5;97~".to_vec(), true)
        );
        assert_eq!(
            bytes(ext2, b'a' as u64 | KEYC_SHIFT | KEYC_META | KEYC_CTRL),
            (b"\x1b[97;8u".to_vec(), true)
        );
        // Extended 1: some keys stay in the standard form.
        assert_eq!(bytes(ext1, ctrl_a), (vec![1], true));
        assert_eq!(
            bytes(ext1, b'a' as u64 | KEYC_META),
            (b"\x1ba".to_vec(), true)
        );
        assert_eq!(
            bytes(ext1, b'1' as u64 | KEYC_CTRL),
            (b"\x1b[49;5u".to_vec(), true)
        );
    }
}
