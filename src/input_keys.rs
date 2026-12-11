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
use std::collections::BTreeMap;
use std::sync::OnceLock;

use crate::options_::options_get_number_;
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

/// Translate a key code into an output key sequence for a pane.
pub unsafe fn input_key_pane(wp: *mut window_pane, key: key_code, m: *mut mouse_event) -> i32 {
    unsafe {
        if log_get_level() != 0 {
            log_debug!(
                "writing key 0x{:x} ({}) to %{}",
                key,
                _b(&key_string_lookup_key(key, 1)),
                (*wp).id
            );
        }

        if KEYC_IS_MOUSE(key) {
            if !m.is_null() && (*m).wp != -1 && (*m).wp as u32 == (*wp).id {
                input_key_mouse(wp, m);
            }
            return 0;
        }
        input_key((*wp).screen, (*wp).event, key)
    }
}

pub unsafe fn input_key_write(
    from: *const u8,
    bev: *mut bufferevent,
    data: *const u8,
    size: usize,
) {
    unsafe {
        log_debug!("input_key_write {0}: {2:1$}", _s(from), size, _s(data));
        bufferevent_write(bev, data.cast(), size);
    }
}

pub unsafe fn input_key_extended(bev: *mut bufferevent, mut key: key_code) -> i32 {
    let __func__ = c!("input_key_extended");
    unsafe {
        let sizeof_tmp = 64;
        let mut tmp = MaybeUninit::<[u8; 64]>::uninit();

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
            _ => return -1,
        };

        if KEYC_IS_UNICODE(key) {
            let ud = utf8_to_data((key & KEYC_MASK_KEY) as u32);
            if let Some(wc) = utf8_towc(&ud) {
                key = wc as u64;
            } else {
                return -1;
            }
        } else {
            key &= KEYC_MASK_KEY;
        }

        if options_get_number_(GLOBAL_OPTIONS, "extended-keys-format") == 1 {
            _ = xsnprintf_!(
                tmp.as_mut_ptr().cast(),
                sizeof_tmp,
                "\x1b[27;{};{}~",
                modifier as char,
                key,
            );
        } else {
            _ = xsnprintf_!(
                tmp.as_mut_ptr().cast(),
                sizeof_tmp,
                "\x1b[{};{}u",
                key,
                modifier as char,
            );
        }

        input_key_write(
            __func__,
            bev,
            tmp.as_ptr().cast(),
            strlen(tmp.as_ptr().cast()),
        );
        0
    }
}

#[expect(
    clippy::manual_c_str_literals,
    reason = "false positive if c string contains NUL"
)]
static STANDARD_MAP: [SyncCharPtr; 2] = [
    SyncCharPtr::from_ptr(c!("1!9(0)=+;:'\",<.>/-8? 2")),
    SyncCharPtr::from_ptr(b"119900=+;;'',,..\x1f\x1f\x7f\x7f\0\0\0".as_ptr().cast()),
];

/// Outputs the key in the "standard" mode. This is by far the most
/// complicated output mode, with a lot of remapping in order to
/// emulate quirks of terminals that today can be only found in museums.
pub unsafe fn input_key_vt10x(bev: *mut bufferevent, mut key: key_code) -> i32 {
    let __func__ = c!("input_key_vt10x");
    unsafe {
        let mut ud: utf8_data = zeroed(); // TODO use uninit

        log_debug!("{}: key in {}", _s(__func__), key);

        if key & KEYC_META != 0 {
            input_key_write(__func__, bev, c!("\x1b"), 1);
        }

        /*
         * There's no way to report modifiers for unicode keys in standard mode
         * so lose the modifiers.
         */
        if KEYC_IS_UNICODE(key) {
            ud = utf8_to_data(key as u32);
            input_key_write(__func__, bev, ud.data.as_ptr().cast(), ud.size as usize);
            return 0;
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
            let p = libc::strchr(STANDARD_MAP[0].as_ptr(), onlykey as i32);
            key = if !p.is_null() {
                *STANDARD_MAP[1]
                    .as_ptr()
                    .add(p.addr() - STANDARD_MAP[0].as_ptr().addr()) as u64
            } else if onlykey >= b'3' as u64 && onlykey <= b'7' as u64 {
                onlykey - b'\x18' as u64
            } else if onlykey >= b'@' as u64 && onlykey <= b'~' as u64 {
                onlykey & 0x1f
            } else {
                return -1;
            };
        }

        log_debug!("{}: key out {}", _s(__func__), key);

        ud.data[0] = (key & 0x7f) as u8;
        input_key_write(__func__, bev, ud.data.as_ptr().cast(), 1);

        0
    }
}

/// Pick keys that are reported as vt10x keys in modifyOtherKeys=1 mode.
pub unsafe fn input_key_mode1(bev: *mut bufferevent, key: key_code) -> i32 {
    unsafe {
        log_debug!("{}: key in {}", "input_key_mode1", key);

        // A regular or shifted key + Meta.
        if (key & (KEYC_CTRL | KEYC_META)) == KEYC_META {
            return input_key_vt10x(bev, key);
        }

        // As per https://invisible-island.net/xterm/modified-keys-us-pc105.html.
        let onlykey = key & KEYC_MASK_KEY;
        if key & KEYC_CTRL != 0
            && (onlykey == ' ' as u64
                || onlykey == '/' as u64
                || onlykey == '@' as u64
                || onlykey == '^' as u64
                || (onlykey >= '2' as u64 && onlykey <= '8' as u64)
                || (onlykey >= '@' as u64 && onlykey <= '~' as u64))
        {
            return input_key_vt10x(bev, key);
        }
    }

    -1
}

/// Translate a key code into an output key sequence.
pub unsafe fn input_key(s: *mut screen, bev: *mut bufferevent, mut key: key_code) -> i32 {
    let __func__ = c!("input_key");
    unsafe {
        let mut ud: utf8_data = zeroed();

        // Mouse keys need a pane.
        if KEYC_IS_MOUSE(key) {
            return 0;
        }

        // Literal keys go as themselves (can't be more than eight bits).
        if key & KEYC_LITERAL != 0 {
            ud.data[0] = key as u8;
            input_key_write(__func__, bev, ud.data.as_ptr().cast(), 1);
            return 0;
        }

        // Is this backspace?
        if (key & KEYC_MASK_KEY) == keyc::KEYC_BSPACE as u64 {
            let newkey = options_get_number_(GLOBAL_OPTIONS, "backspace") as key_code;
            log_debug!(
                "{}: key 0x{:x} is backspace -> 0x{:x}",
                _s(__func__),
                key,
                newkey
            );
            if (key & KEYC_MASK_MODIFIERS) == 0 {
                ud.data[0] = 255;
                if (newkey & KEYC_MASK_MODIFIERS) == 0 {
                    ud.data[0] = newkey as u8;
                } else if (newkey & KEYC_MASK_MODIFIERS) == KEYC_CTRL {
                    let newkey = newkey & KEYC_MASK_KEY;
                    if newkey == b'?' as u64 {
                        ud.data[0] = 0x7f;
                    } else if (b'@' as u64..=b'_' as u64).contains(&newkey) {
                        ud.data[0] = (newkey - 0x40) as u8;
                    } else if (b'a' as u64..=b'z' as u64).contains(&newkey) {
                        ud.data[0] = (newkey - 0x60) as u8;
                    }
                }
                if ud.data[0] != 255 {
                    input_key_write(__func__, bev, ud.data.as_ptr().cast(), 1);
                }
                return 0;
            }
            key = newkey | (key & (KEYC_MASK_FLAGS | KEYC_MASK_MODIFIERS));
        }

        // Is this backtab?
        if (key & KEYC_MASK_KEY) == keyc::KEYC_BTAB as u64 {
            if (*s).mode.intersects(mode_flag::MODE_KEYS_EXTENDED_2) {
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
                ud.data[0] = key as u8;
                input_key_write(__func__, bev, ud.data.as_ptr().cast(), 1);
                return 0;
            }
            if KEYC_IS_UNICODE(key) {
                ud = utf8_to_data(key as u32);
                input_key_write(__func__, bev, ud.data.as_ptr().cast(), ud.size as usize);
                return 0;
            }
        }

        // Look up the standard VT10x keys in the tree. If not in application
        // keypad or cursor mode, remove the respective flags from the key.
        if !(*s).mode.intersects(mode_flag::MODE_KKEYPAD) {
            key &= !KEYC_KEYPAD;
        }
        if !(*s).mode.intersects(mode_flag::MODE_KCURSOR) {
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
            log_debug!("{}: found key 0x{}: \"{}\"", _s(__func__), key, _b(data));
            if KEYC_IS_PASTE(key) && !(*s).mode.intersects(mode_flag::MODE_BRACKETPASTE) {
                return 0;
            }
            if (key & KEYC_META != 0) && (!key & KEYC_IMPLIED_META != 0) {
                input_key_write(__func__, bev, c!("\x1b"), 1);
            }
            input_key_write(__func__, bev, data.as_ptr(), data.len());
            return 0;
        }

        // Ignore internal function key codes.
        if KEYC_IS_USER(key) || KEYC_IS_SPECIAL(key) || KEYC_IS_MOUSE(key) {
            log_debug!("{}: ignoring key 0x{}", _s(__func__), key);
            return 0;
        }

        // No builtin key sequence; construct an extended key sequence
        // depending on the client mode.
        //
        // If something invalid reaches here, an invalid output may be
        // produced. For example Ctrl-Shift-2 is invalid (as there's
        // no way to enter it). The correct form is Ctrl-Shift-@, at
        // least in US English keyboard layout.
        match (*s).mode & EXTENDED_KEY_MODES {
            mode_flag::MODE_KEYS_EXTENDED_2 =>
            /*
             * The simplest mode to handle - *all* modified keys are
             * reported in the extended form.
             */
            {
                input_key_extended(bev, key)
            }
            mode_flag::MODE_KEYS_EXTENDED => {
                /*
                 * Some keys are still reported in standard mode, to maintain
                 * compatibility with applications unaware of extended keys.
                 */
                if input_key_mode1(bev, key) == -1 {
                    return input_key_extended(bev, key);
                }
                0
            }
            _ =>
            /* The standard mode. */
            {
                input_key_vt10x(bev, key)
            }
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
pub unsafe fn input_key_mouse(wp: *mut window_pane, m: *mut mouse_event) {
    let __func__ = c!("input_key_mouse");
    unsafe {
        let s = (*wp).screen;
        let mut x = 0;
        let mut y = 0;

        // Ignore events if no mouse mode or the pane is not visible.
        if (*m).ignore != 0 || !(*s).mode.intersects(ALL_MOUSE_MODES) {
            return;
        }
        if cmd_mouse_at(wp, m, &raw mut x, &raw mut y, 0) != 0 {
            return;
        }
        if !window_pane_is_visible(wp) {
            return;
        }
        let Some(buf) = input_key_get_mouse((*s).mode, &*m, x, y) else {
            return;
        };
        log_debug!(
            "writing mouse {1:0$} to %{2}",
            buf.len(),
            _b(&buf),
            (*wp).id
        );
        input_key_write(__func__, (*wp).event, buf.as_ptr(), buf.len());
    }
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
}
