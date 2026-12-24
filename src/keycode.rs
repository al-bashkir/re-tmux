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

//! The layout of a `key_code` (the key part of tmux.h). All the bit
//! positions are in this file.
//!
//! ```text
//! bits 48..=55  flags       KEYC_LITERAL ... KEYC_SENT      (KEYC_MASK_FLAGS)
//! bits 40..=47  modifiers   KEYC_META, KEYC_CTRL, KEYC_SHIFT (KEYC_MASK_MODIFIERS)
//! bits 32..=39  type        key_code_type                   (KEYC_MASK_TYPE)
//! bits  0..=31  key         depends on the type
//! ```
//!
//! `KEYC_MASK_KEY` is the type and the key together (bits 0 to 39): this
//! identifies a key without modifiers and flags.
//!
//! - `KEYC_TYPE_UNICODE`: the key is the code point (ASCII is Unicode).
//! - `KEYC_TYPE_USER`: the key is the number of the user key.
//! - `KEYC_TYPE_FUNCTION`: the key is a variant of `keyc`.
//! - The mouse types: bits 0..=7 are the location (`key_code_mouse_location`)
//!   and bits 8..=15 are the button.
#![forbid(unsafe_code)]

use crate::*;

// Key modifier bits.
pub const KEYC_META: key_code = 0x00100000000000;
pub const KEYC_CTRL: key_code = 0x00200000000000;
pub const KEYC_SHIFT: key_code = 0x00400000000000;

// Key flag bits.
pub const KEYC_LITERAL: key_code = 0x01000000000000;
pub const KEYC_KEYPAD: key_code = 0x02000000000000;
pub const KEYC_CURSOR: key_code = 0x04000000000000;
pub const KEYC_IMPLIED_META: key_code = 0x08000000000000;
pub const KEYC_BUILD_MODIFIERS: key_code = 0x10000000000000;
pub const KEYC_VI: key_code = 0x20000000000000;
pub const KEYC_SENT: key_code = 0x40000000000000;
/// The key is text of a bracketed paste.
pub const KEYC_PASTE: key_code = 0x80000000000000;

// Masks for key bits.
pub const KEYC_MASK_TYPE: key_code = 0x0000ff00000000;
pub const KEYC_MASK_MODIFIERS: key_code = 0x00ff0000000000;
pub const KEYC_MASK_FLAGS: key_code = 0xff000000000000;
pub const KEYC_MASK_KEY: key_code = 0x0000ffffffffff;

/// Available user keys.
pub const KEYC_NUSER: key_code = 1000;

/// Bit shift of the type.
pub const KEYC_TYPE_SHIFT: u32 = 32;

/// Bit shifts for mouse keys.
pub const KEYC_MOUSE_LOCATION_SHIFT: u32 = 0;
pub const KEYC_MOUSE_BUTTON_SHIFT: u32 = 8;

/// Multiple click timeout.
pub const KEYC_CLICK_TIMEOUT: i32 = 300;

#[repr(u64)]
#[derive(Copy, Clone, Eq, PartialEq)]
pub enum key_code_type {
    KEYC_TYPE_UNICODE,
    KEYC_TYPE_USER,
    KEYC_TYPE_FUNCTION,
    KEYC_TYPE_MOUSEMOVE,
    KEYC_TYPE_MOUSEDOWN,
    KEYC_TYPE_MOUSEUP,
    KEYC_TYPE_MOUSEDRAG,
    KEYC_TYPE_MOUSEDRAGEND,
    KEYC_TYPE_WHEELDOWN,
    KEYC_TYPE_WHEELUP,
    KEYC_TYPE_SECONDCLICK,
    KEYC_TYPE_DOUBLECLICK,
    KEYC_TYPE_TRIPLECLICK,
    KEYC_TYPE_NOTYPE, // end
}

#[repr(u64)]
#[derive(Copy, Clone, Eq, PartialEq)]
pub enum key_code_mouse_location {
    KEYC_MOUSE_LOCATION_PANE,
    KEYC_MOUSE_LOCATION_STATUS,
    KEYC_MOUSE_LOCATION_STATUS_LEFT,
    KEYC_MOUSE_LOCATION_STATUS_RIGHT,
    KEYC_MOUSE_LOCATION_STATUS_DEFAULT,
    KEYC_MOUSE_LOCATION_SIDE_STATUS_BORDER,
    KEYC_MOUSE_LOCATION_BORDER,
    KEYC_MOUSE_LOCATION_SCROLLBAR_UP,
    KEYC_MOUSE_LOCATION_SCROLLBAR_SLIDER,
    KEYC_MOUSE_LOCATION_SCROLLBAR_DOWN,
    KEYC_MOUSE_LOCATION_EMPTY,
    KEYC_MOUSE_LOCATION_CONTROL0, // keep order
    KEYC_MOUSE_LOCATION_CONTROL1,
    KEYC_MOUSE_LOCATION_CONTROL2,
    KEYC_MOUSE_LOCATION_CONTROL3,
    KEYC_MOUSE_LOCATION_CONTROL4,
    KEYC_MOUSE_LOCATION_CONTROL5,
    KEYC_MOUSE_LOCATION_CONTROL6,
    KEYC_MOUSE_LOCATION_CONTROL7,
    KEYC_MOUSE_LOCATION_CONTROL8,
    KEYC_MOUSE_LOCATION_CONTROL9,
    KEYC_MOUSE_LOCATION_SIDE_STATUS,
    KEYC_MOUSE_LOCATION_SIDE_STATUS_LEFT,
    KEYC_MOUSE_LOCATION_SIDE_STATUS_RIGHT,
    KEYC_MOUSE_LOCATION_SIDE_STATUS_DEFAULT,
    KEYC_MOUSE_LOCATION_SIDE_STATUS_CONTROL0, // keep order
    KEYC_MOUSE_LOCATION_SIDE_STATUS_CONTROL1,
    KEYC_MOUSE_LOCATION_SIDE_STATUS_CONTROL2,
    KEYC_MOUSE_LOCATION_SIDE_STATUS_CONTROL3,
    KEYC_MOUSE_LOCATION_SIDE_STATUS_CONTROL4,
    KEYC_MOUSE_LOCATION_SIDE_STATUS_CONTROL5,
    KEYC_MOUSE_LOCATION_SIDE_STATUS_CONTROL6,
    KEYC_MOUSE_LOCATION_SIDE_STATUS_CONTROL7,
    KEYC_MOUSE_LOCATION_SIDE_STATUS_CONTROL8,
    KEYC_MOUSE_LOCATION_SIDE_STATUS_CONTROL9,
    KEYC_MOUSE_LOCATION_NOWHERE, // end
}

/// The location of control range number n (0 to 9) of the side status line.
pub const fn keyc_mouse_location_side_control(n: u32) -> key_code_mouse_location {
    use key_code_mouse_location::*;
    match n {
        0 => KEYC_MOUSE_LOCATION_SIDE_STATUS_CONTROL0,
        1 => KEYC_MOUSE_LOCATION_SIDE_STATUS_CONTROL1,
        2 => KEYC_MOUSE_LOCATION_SIDE_STATUS_CONTROL2,
        3 => KEYC_MOUSE_LOCATION_SIDE_STATUS_CONTROL3,
        4 => KEYC_MOUSE_LOCATION_SIDE_STATUS_CONTROL4,
        5 => KEYC_MOUSE_LOCATION_SIDE_STATUS_CONTROL5,
        6 => KEYC_MOUSE_LOCATION_SIDE_STATUS_CONTROL6,
        7 => KEYC_MOUSE_LOCATION_SIDE_STATUS_CONTROL7,
        8 => KEYC_MOUSE_LOCATION_SIDE_STATUS_CONTROL8,
        _ => KEYC_MOUSE_LOCATION_SIDE_STATUS_CONTROL9,
    }
}

/// The location of control range number n (0 to 9; C adds n to CONTROL0).
pub const fn keyc_mouse_location_control(n: u32) -> key_code_mouse_location {
    use key_code_mouse_location::*;
    match n {
        0 => KEYC_MOUSE_LOCATION_CONTROL0,
        1 => KEYC_MOUSE_LOCATION_CONTROL1,
        2 => KEYC_MOUSE_LOCATION_CONTROL2,
        3 => KEYC_MOUSE_LOCATION_CONTROL3,
        4 => KEYC_MOUSE_LOCATION_CONTROL4,
        5 => KEYC_MOUSE_LOCATION_CONTROL5,
        6 => KEYC_MOUSE_LOCATION_CONTROL6,
        7 => KEYC_MOUSE_LOCATION_CONTROL7,
        8 => KEYC_MOUSE_LOCATION_CONTROL8,
        _ => KEYC_MOUSE_LOCATION_CONTROL9,
    }
}

/// Put a type in the type bits.
#[expect(non_snake_case)]
#[inline]
pub const fn KEYC_SHIFT_TYPE(t: key_code_type) -> key_code {
    (t as key_code) << KEYC_TYPE_SHIFT
}

/// Build a mouse key from the type, the button and the location.
#[expect(non_snake_case)]
#[inline]
pub const fn KEYC_MAKE_MOUSE_KEY(t: key_code_type, b: u32, l: key_code_mouse_location) -> key_code {
    KEYC_SHIFT_TYPE(t)
        | ((b as key_code) << KEYC_MOUSE_BUTTON_SHIFT)
        | ((l as key_code) << KEYC_MOUSE_LOCATION_SHIFT)
}

// User keys start here.
pub const KEYC_USER: key_code = KEYC_SHIFT_TYPE(key_code_type::KEYC_TYPE_USER);

// No key or unknown key: the first two function keys.
pub const KEYC_NONE: key_code = KEYC_SHIFT_TYPE(key_code_type::KEYC_TYPE_FUNCTION);
pub const KEYC_UNKNOWN: key_code = KEYC_NONE + 1;

/// Function key codes (after `KEYC_NONE` and `KEYC_UNKNOWN`).
#[repr(u64)]
pub enum keyc {
    // Focus events.
    KEYC_FOCUS_IN = KEYC_UNKNOWN + 1,
    KEYC_FOCUS_OUT,

    // "Any" key, used if not found in key table.
    KEYC_ANY,

    // Paste brackets.
    KEYC_PASTE_START,
    KEYC_PASTE_END,

    // Backspace key.
    KEYC_BSPACE,

    // Function keys.
    KEYC_F1,
    KEYC_F2,
    KEYC_F3,
    KEYC_F4,
    KEYC_F5,
    KEYC_F6,
    KEYC_F7,
    KEYC_F8,
    KEYC_F9,
    KEYC_F10,
    KEYC_F11,
    KEYC_F12,
    KEYC_IC,
    KEYC_DC,
    KEYC_HOME,
    KEYC_END,
    KEYC_NPAGE,
    KEYC_PPAGE,
    KEYC_BTAB,

    // Arrow keys.
    KEYC_UP,
    KEYC_DOWN,
    KEYC_LEFT,
    KEYC_RIGHT,

    // Numeric keypad.
    KEYC_KP_SLASH,
    KEYC_KP_STAR,
    KEYC_KP_MINUS,
    KEYC_KP_SEVEN,
    KEYC_KP_EIGHT,
    KEYC_KP_NINE,
    KEYC_KP_PLUS,
    KEYC_KP_FOUR,
    KEYC_KP_FIVE,
    KEYC_KP_SIX,
    KEYC_KP_ONE,
    KEYC_KP_TWO,
    KEYC_KP_THREE,
    KEYC_KP_ENTER,
    KEYC_KP_ZERO,
    KEYC_KP_PERIOD,

    // Theme reporting.
    KEYC_REPORT_DARK_THEME,
    KEYC_REPORT_LIGHT_THEME,

    // Mouse state.
    KEYC_MOUSE,       // unclassified mouse event
    KEYC_DRAGGING,    // dragging in progress
    KEYC_DOUBLECLICK, // double click complete
}

// The mouse keys that other code names. All the others are built with
// KEYC_MAKE_MOUSE_KEY from the type, the button and the location.
macro_rules! mouse_key_consts {
    ($($name:ident = ($t:ident, $b:expr, $l:ident);)*) => {
        $(
            pub const $name: key_code = KEYC_MAKE_MOUSE_KEY(
                key_code_type::$t,
                $b,
                key_code_mouse_location::$l,
            );
        )*
    };
}

mouse_key_consts! {
    KEYC_MOUSEMOVE_PANE = (KEYC_TYPE_MOUSEMOVE, 0, KEYC_MOUSE_LOCATION_PANE);
    KEYC_MOUSEMOVE_STATUS = (KEYC_TYPE_MOUSEMOVE, 0, KEYC_MOUSE_LOCATION_STATUS);
    KEYC_MOUSEMOVE_STATUS_LEFT = (KEYC_TYPE_MOUSEMOVE, 0, KEYC_MOUSE_LOCATION_STATUS_LEFT);
    KEYC_MOUSEMOVE_STATUS_RIGHT = (KEYC_TYPE_MOUSEMOVE, 0, KEYC_MOUSE_LOCATION_STATUS_RIGHT);
    KEYC_MOUSEMOVE_BORDER = (KEYC_TYPE_MOUSEMOVE, 0, KEYC_MOUSE_LOCATION_BORDER);
    KEYC_MOUSEDOWN1_PANE = (KEYC_TYPE_MOUSEDOWN, 1, KEYC_MOUSE_LOCATION_PANE);
    KEYC_MOUSEDOWN3_PANE = (KEYC_TYPE_MOUSEDOWN, 3, KEYC_MOUSE_LOCATION_PANE);
    KEYC_DOUBLECLICK1_PANE = (KEYC_TYPE_DOUBLECLICK, 1, KEYC_MOUSE_LOCATION_PANE);
    KEYC_WHEELUP_PANE = (KEYC_TYPE_WHEELUP, 0, KEYC_MOUSE_LOCATION_PANE);
    KEYC_WHEELDOWN_PANE = (KEYC_TYPE_WHEELDOWN, 0, KEYC_MOUSE_LOCATION_PANE);
}

/// Is this a Unicode key?
#[expect(non_snake_case)]
#[inline]
pub const fn KEYC_IS_UNICODE(key: key_code) -> bool {
    (key & KEYC_MASK_TYPE) == KEYC_SHIFT_TYPE(key_code_type::KEYC_TYPE_UNICODE)
        && (key & KEYC_MASK_KEY) > 0x7f
}

/// Is this a user key?
#[expect(non_snake_case)]
#[inline]
pub const fn KEYC_IS_USER(key: key_code) -> bool {
    (key & KEYC_MASK_TYPE) == KEYC_SHIFT_TYPE(key_code_type::KEYC_TYPE_USER)
}

/// Is this a function key?
#[expect(non_snake_case)]
#[inline]
pub const fn KEYC_IS_SPECIAL(key: key_code) -> bool {
    (key & KEYC_MASK_TYPE) == KEYC_SHIFT_TYPE(key_code_type::KEYC_TYPE_FUNCTION)
}

/// Is this a mouse key?
#[expect(non_snake_case)]
#[inline]
pub const fn KEYC_IS_MOUSE(key: key_code) -> bool {
    (key & KEYC_MASK_KEY) == keyc::KEYC_MOUSE as key_code
        || ((key & KEYC_MASK_TYPE) >= KEYC_SHIFT_TYPE(key_code_type::KEYC_TYPE_MOUSEMOVE)
            && (key & KEYC_MASK_TYPE) <= KEYC_SHIFT_TYPE(key_code_type::KEYC_TYPE_TRIPLECLICK))
}

/// Is this a paste key?
#[expect(non_snake_case)]
#[inline]
pub const fn KEYC_IS_PASTE(key: key_code) -> bool {
    (key & KEYC_MASK_TYPE) == KEYC_SHIFT_TYPE(key_code_type::KEYC_TYPE_FUNCTION)
        && ((key & KEYC_MASK_KEY) == keyc::KEYC_PASTE_START as key_code
            || (key & KEYC_MASK_KEY) == keyc::KEYC_PASTE_END as key_code)
}

#[cfg(test)]
mod tests {
    use super::{key_code_mouse_location as loc, key_code_type as ty, *};

    const TYPES: [ty; 13] = [
        ty::KEYC_TYPE_UNICODE,
        ty::KEYC_TYPE_USER,
        ty::KEYC_TYPE_FUNCTION,
        ty::KEYC_TYPE_MOUSEMOVE,
        ty::KEYC_TYPE_MOUSEDOWN,
        ty::KEYC_TYPE_MOUSEUP,
        ty::KEYC_TYPE_MOUSEDRAG,
        ty::KEYC_TYPE_MOUSEDRAGEND,
        ty::KEYC_TYPE_WHEELDOWN,
        ty::KEYC_TYPE_WHEELUP,
        ty::KEYC_TYPE_SECONDCLICK,
        ty::KEYC_TYPE_DOUBLECLICK,
        ty::KEYC_TYPE_TRIPLECLICK,
    ];

    const LOCATIONS: [loc; 35] = [
        loc::KEYC_MOUSE_LOCATION_SIDE_STATUS_BORDER,
        loc::KEYC_MOUSE_LOCATION_SIDE_STATUS,
        loc::KEYC_MOUSE_LOCATION_SIDE_STATUS_LEFT,
        loc::KEYC_MOUSE_LOCATION_SIDE_STATUS_RIGHT,
        loc::KEYC_MOUSE_LOCATION_SIDE_STATUS_DEFAULT,
        loc::KEYC_MOUSE_LOCATION_SIDE_STATUS_CONTROL0,
        loc::KEYC_MOUSE_LOCATION_SIDE_STATUS_CONTROL1,
        loc::KEYC_MOUSE_LOCATION_SIDE_STATUS_CONTROL2,
        loc::KEYC_MOUSE_LOCATION_SIDE_STATUS_CONTROL3,
        loc::KEYC_MOUSE_LOCATION_SIDE_STATUS_CONTROL4,
        loc::KEYC_MOUSE_LOCATION_SIDE_STATUS_CONTROL5,
        loc::KEYC_MOUSE_LOCATION_SIDE_STATUS_CONTROL6,
        loc::KEYC_MOUSE_LOCATION_SIDE_STATUS_CONTROL7,
        loc::KEYC_MOUSE_LOCATION_SIDE_STATUS_CONTROL8,
        loc::KEYC_MOUSE_LOCATION_SIDE_STATUS_CONTROL9,
        loc::KEYC_MOUSE_LOCATION_PANE,
        loc::KEYC_MOUSE_LOCATION_STATUS,
        loc::KEYC_MOUSE_LOCATION_STATUS_LEFT,
        loc::KEYC_MOUSE_LOCATION_STATUS_RIGHT,
        loc::KEYC_MOUSE_LOCATION_STATUS_DEFAULT,
        loc::KEYC_MOUSE_LOCATION_BORDER,
        loc::KEYC_MOUSE_LOCATION_SCROLLBAR_UP,
        loc::KEYC_MOUSE_LOCATION_SCROLLBAR_SLIDER,
        loc::KEYC_MOUSE_LOCATION_SCROLLBAR_DOWN,
        loc::KEYC_MOUSE_LOCATION_EMPTY,
        loc::KEYC_MOUSE_LOCATION_CONTROL0,
        loc::KEYC_MOUSE_LOCATION_CONTROL1,
        loc::KEYC_MOUSE_LOCATION_CONTROL2,
        loc::KEYC_MOUSE_LOCATION_CONTROL3,
        loc::KEYC_MOUSE_LOCATION_CONTROL4,
        loc::KEYC_MOUSE_LOCATION_CONTROL5,
        loc::KEYC_MOUSE_LOCATION_CONTROL6,
        loc::KEYC_MOUSE_LOCATION_CONTROL7,
        loc::KEYC_MOUSE_LOCATION_CONTROL8,
        loc::KEYC_MOUSE_LOCATION_CONTROL9,
    ];

    const BUTTONS: [u32; 10] = [0, 1, 2, 3, 6, 7, 8, 9, 10, 11];

    // Read the fields back with plain shifts, not with the code under test.
    fn type_of(key: key_code) -> u64 {
        (key >> 32) & 0xff
    }
    fn button_of(key: key_code) -> u64 {
        (key >> 8) & 0xff
    }
    fn location_of(key: key_code) -> u64 {
        key & 0xff
    }

    #[test]
    fn masks_do_not_overlap_and_cover_the_key() {
        let masks = [KEYC_MASK_KEY, KEYC_MASK_MODIFIERS, KEYC_MASK_FLAGS];
        for (i, a) in masks.iter().enumerate() {
            for b in &masks[i + 1..] {
                assert_eq!(a & b, 0);
            }
        }
        assert_eq!(
            KEYC_MASK_KEY | KEYC_MASK_MODIFIERS | KEYC_MASK_FLAGS,
            0x00ff_ffff_ffff_ffff
        );
        assert_eq!(KEYC_MASK_TYPE & KEYC_MASK_MODIFIERS, 0);
        assert_eq!(KEYC_MASK_TYPE & KEYC_MASK_KEY, KEYC_MASK_TYPE);
        for m in [KEYC_META, KEYC_CTRL, KEYC_SHIFT] {
            assert_eq!(m & KEYC_MASK_MODIFIERS, m);
        }
        for f in [
            KEYC_LITERAL,
            KEYC_KEYPAD,
            KEYC_CURSOR,
            KEYC_IMPLIED_META,
            KEYC_BUILD_MODIFIERS,
            KEYC_VI,
            KEYC_SENT,
            KEYC_PASTE,
        ] {
            assert_eq!(f & KEYC_MASK_FLAGS, f);
        }
    }

    #[test]
    fn mouse_keys_built_by_bitshift_read_back() {
        for t in &TYPES[3..] {
            for b in BUTTONS {
                for l in LOCATIONS {
                    let key = KEYC_MAKE_MOUSE_KEY(*t, b, l);
                    assert_eq!(key, ((*t as u64) << 32) | ((b as u64) << 8) | l as u64);
                    assert_eq!(type_of(key), *t as u64);
                    assert_eq!(button_of(key), b as u64);
                    assert_eq!(location_of(key), l as u64);
                    assert_eq!(key & !KEYC_MASK_KEY, 0);
                    assert!(KEYC_IS_MOUSE(key));
                    assert!(!KEYC_IS_UNICODE(key) && !KEYC_IS_USER(key));
                    assert!(!KEYC_IS_SPECIAL(key) && !KEYC_IS_PASTE(key));
                    // Modifiers and flags do not change the kind of key.
                    let key = key | KEYC_META | KEYC_CTRL | KEYC_SHIFT | KEYC_SENT;
                    assert!(KEYC_IS_MOUSE(key));
                    assert_eq!(key & KEYC_MASK_KEY, KEYC_MAKE_MOUSE_KEY(*t, b, l));
                }
            }
        }
    }

    #[test]
    fn mouse_keys_are_all_different() {
        let mut keys = Vec::new();
        for t in &TYPES[3..] {
            for b in BUTTONS {
                for l in LOCATIONS {
                    keys.push(KEYC_MAKE_MOUSE_KEY(*t, b, l));
                }
            }
        }
        let n = keys.len();
        keys.sort_unstable();
        keys.dedup();
        assert_eq!(keys.len(), n);
        assert_eq!(n, 10 * 10 * 35);
    }

    #[test]
    fn named_mouse_move_keys() {
        for (key, l) in [
            (KEYC_MOUSEMOVE_PANE, loc::KEYC_MOUSE_LOCATION_PANE),
            (KEYC_MOUSEMOVE_STATUS, loc::KEYC_MOUSE_LOCATION_STATUS),
            (
                KEYC_MOUSEMOVE_STATUS_LEFT,
                loc::KEYC_MOUSE_LOCATION_STATUS_LEFT,
            ),
            (
                KEYC_MOUSEMOVE_STATUS_RIGHT,
                loc::KEYC_MOUSE_LOCATION_STATUS_RIGHT,
            ),
            (KEYC_MOUSEMOVE_BORDER, loc::KEYC_MOUSE_LOCATION_BORDER),
        ] {
            assert_eq!(key, (3u64 << 32) | l as u64);
            assert!(KEYC_IS_MOUSE(key));
        }
    }

    #[test]
    fn unicode_keys() {
        for cp in [0u64, 0x1f, b'a' as u64, 0x7f, 0x80, 0xe9, 0x10ffff] {
            assert_eq!(type_of(cp), 0);
            assert_eq!(KEYC_IS_UNICODE(cp), cp > 0x7f);
            assert_eq!(KEYC_IS_UNICODE(cp | KEYC_CTRL | KEYC_VI), cp > 0x7f);
            assert!(!KEYC_IS_MOUSE(cp) && !KEYC_IS_SPECIAL(cp) && !KEYC_IS_USER(cp));
        }
    }

    #[test]
    fn user_keys() {
        for n in [0, 1, 255, 256, KEYC_NUSER - 1, KEYC_NUSER] {
            let key = KEYC_USER + n;
            assert_eq!(type_of(key), 1);
            assert_eq!(key & 0xffff_ffff, n);
            assert!(KEYC_IS_USER(key) && KEYC_IS_USER(key | KEYC_META));
            assert!(!KEYC_IS_UNICODE(key) && !KEYC_IS_MOUSE(key) && !KEYC_IS_SPECIAL(key));
        }
    }

    #[test]
    fn function_keys() {
        use keyc::*;
        let all = [
            KEYC_FOCUS_IN as u64,
            KEYC_FOCUS_OUT as u64,
            KEYC_ANY as u64,
            KEYC_PASTE_START as u64,
            KEYC_PASTE_END as u64,
            KEYC_BSPACE as u64,
            KEYC_F1 as u64,
            KEYC_F12 as u64,
            KEYC_IC as u64,
            KEYC_BTAB as u64,
            KEYC_UP as u64,
            KEYC_RIGHT as u64,
            KEYC_KP_SLASH as u64,
            KEYC_KP_PERIOD as u64,
            KEYC_REPORT_DARK_THEME as u64,
            KEYC_REPORT_LIGHT_THEME as u64,
            KEYC_MOUSE as u64,
            KEYC_DRAGGING as u64,
            KEYC_DOUBLECLICK as u64,
            KEYC_NONE,
            KEYC_UNKNOWN,
        ];
        for key in all {
            assert_eq!(type_of(key), 2);
            assert!(KEYC_IS_SPECIAL(key));
            assert!(!KEYC_IS_UNICODE(key) && !KEYC_IS_USER(key));
            assert_eq!(key & !KEYC_MASK_KEY, 0);
        }
        // The mouse state keys are function keys, but KEYC_MOUSE counts as a
        // mouse key (it asks for a mouse event to be looked at).
        assert!(KEYC_IS_MOUSE(KEYC_MOUSE as u64));
        assert!(!KEYC_IS_MOUSE(KEYC_DRAGGING as u64));
        assert!(!KEYC_IS_MOUSE(KEYC_DOUBLECLICK as u64));
        assert!(!KEYC_IS_MOUSE(KEYC_BSPACE as u64));
        assert!(!KEYC_IS_MOUSE(KEYC_NONE) && !KEYC_IS_MOUSE(KEYC_UNKNOWN));
        // Only the two paste keys are paste keys.
        assert!(KEYC_IS_PASTE(KEYC_PASTE_START as u64));
        assert!(KEYC_IS_PASTE(KEYC_PASTE_END as u64 | KEYC_IMPLIED_META));
        assert!(!KEYC_IS_PASTE(KEYC_PASTE_END as u64 + 1));
        assert!(!KEYC_IS_PASTE(KEYC_PASTE_START as u64 - 1));
        assert!(!KEYC_IS_PASTE(KEYC_UNKNOWN));
    }
}
