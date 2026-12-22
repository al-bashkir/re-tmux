// Copyright (c) 2007 Nicholas Marriott <nichu8ott@gmail.com>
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
#![forbid(unsafe_code)]

use crate::libc::{sscanf_hex, sscanf_user};
use crate::*;

#[repr(C)]
#[derive(Copy, Clone)]
struct key_string_table_entry {
    string: &'static str,
    key: key_code,
}

impl key_string_table_entry {
    const fn new(string: &'static str, key: key_code) -> Self {
        Self { string, key }
    }
}

// A table entry for a mouse key: the key is built from the type, the button
// and the location (KEYC_MAKE_MOUSE_KEY), not named by a constant.
macro_rules! KEYC_MOUSE_ENTRY {
    ($string:expr, $t:ident, $b:expr, $l:ident) => {
        key_string_table_entry {
            string: $string,
            key: KEYC_MAKE_MOUSE_KEY(key_code_type::$t, $b, key_code_mouse_location::$l),
        }
    };
}

// The entries of one mouse key type without a button number (the wheel).
macro_rules! KEYC_MOUSE_STRING {
    ($t:ident, $s:literal) => {
        [
            KEYC_MOUSE_ENTRY!(concat!($s, "Pane"), $t, 0, KEYC_MOUSE_LOCATION_PANE),
            KEYC_MOUSE_ENTRY!(concat!($s, "Status"), $t, 0, KEYC_MOUSE_LOCATION_STATUS),
            KEYC_MOUSE_ENTRY!(
                concat!($s, "StatusLeft"),
                $t,
                0,
                KEYC_MOUSE_LOCATION_STATUS_LEFT
            ),
            KEYC_MOUSE_ENTRY!(
                concat!($s, "StatusRight"),
                $t,
                0,
                KEYC_MOUSE_LOCATION_STATUS_RIGHT
            ),
            KEYC_MOUSE_ENTRY!(
                concat!($s, "StatusDefault"),
                $t,
                0,
                KEYC_MOUSE_LOCATION_STATUS_DEFAULT
            ),
            KEYC_MOUSE_ENTRY!(
                concat!($s, "SideStatusBorder"),
                $t,
                0,
                KEYC_MOUSE_LOCATION_SIDE_STATUS_BORDER
            ),
            KEYC_MOUSE_ENTRY!(
                concat!($s, "ScrollbarUp"),
                $t,
                0,
                KEYC_MOUSE_LOCATION_SCROLLBAR_UP
            ),
            KEYC_MOUSE_ENTRY!(
                concat!($s, "ScrollbarSlider"),
                $t,
                0,
                KEYC_MOUSE_LOCATION_SCROLLBAR_SLIDER
            ),
            KEYC_MOUSE_ENTRY!(
                concat!($s, "ScrollbarDown"),
                $t,
                0,
                KEYC_MOUSE_LOCATION_SCROLLBAR_DOWN
            ),
            KEYC_MOUSE_ENTRY!(concat!($s, "Empty"), $t, 0, KEYC_MOUSE_LOCATION_EMPTY),
            KEYC_MOUSE_ENTRY!(concat!($s, "Border"), $t, 0, KEYC_MOUSE_LOCATION_BORDER),
            KEYC_MOUSE_ENTRY!(concat!($s, "Control0"), $t, 0, KEYC_MOUSE_LOCATION_CONTROL0),
            KEYC_MOUSE_ENTRY!(concat!($s, "Control1"), $t, 0, KEYC_MOUSE_LOCATION_CONTROL1),
            KEYC_MOUSE_ENTRY!(concat!($s, "Control2"), $t, 0, KEYC_MOUSE_LOCATION_CONTROL2),
            KEYC_MOUSE_ENTRY!(concat!($s, "Control3"), $t, 0, KEYC_MOUSE_LOCATION_CONTROL3),
            KEYC_MOUSE_ENTRY!(concat!($s, "Control4"), $t, 0, KEYC_MOUSE_LOCATION_CONTROL4),
            KEYC_MOUSE_ENTRY!(concat!($s, "Control5"), $t, 0, KEYC_MOUSE_LOCATION_CONTROL5),
            KEYC_MOUSE_ENTRY!(concat!($s, "Control6"), $t, 0, KEYC_MOUSE_LOCATION_CONTROL6),
            KEYC_MOUSE_ENTRY!(concat!($s, "Control7"), $t, 0, KEYC_MOUSE_LOCATION_CONTROL7),
            KEYC_MOUSE_ENTRY!(concat!($s, "Control8"), $t, 0, KEYC_MOUSE_LOCATION_CONTROL8),
            KEYC_MOUSE_ENTRY!(concat!($s, "Control9"), $t, 0, KEYC_MOUSE_LOCATION_CONTROL9),
        ]
    };
}

macro_rules! concat_array {
    ($out:ident, $out_i: ident, $in:expr) => {
        let tmp = $in;
        let mut tmp_i = 0usize;
        while tmp_i < tmp.len() {
            $out[$out_i] = tmp[tmp_i];
            $out_i += 1;
            tmp_i += 1;
        }
    };
}

// The entries of one mouse key type with a button number.
macro_rules! KEYC_MOUSE_STRING_I {
    ($t:ident, $s:literal, $i:literal) => {
        [
            KEYC_MOUSE_ENTRY!(concat!($s, $i, "Pane"), $t, $i, KEYC_MOUSE_LOCATION_PANE),
            KEYC_MOUSE_ENTRY!(
                concat!($s, $i, "Status"),
                $t,
                $i,
                KEYC_MOUSE_LOCATION_STATUS
            ),
            KEYC_MOUSE_ENTRY!(
                concat!($s, $i, "StatusLeft"),
                $t,
                $i,
                KEYC_MOUSE_LOCATION_STATUS_LEFT
            ),
            KEYC_MOUSE_ENTRY!(
                concat!($s, $i, "StatusRight"),
                $t,
                $i,
                KEYC_MOUSE_LOCATION_STATUS_RIGHT
            ),
            KEYC_MOUSE_ENTRY!(
                concat!($s, $i, "StatusDefault"),
                $t,
                $i,
                KEYC_MOUSE_LOCATION_STATUS_DEFAULT
            ),
            KEYC_MOUSE_ENTRY!(
                concat!($s, $i, "SideStatusBorder"),
                $t,
                $i,
                KEYC_MOUSE_LOCATION_SIDE_STATUS_BORDER
            ),
            KEYC_MOUSE_ENTRY!(
                concat!($s, $i, "ScrollbarUp"),
                $t,
                $i,
                KEYC_MOUSE_LOCATION_SCROLLBAR_UP
            ),
            KEYC_MOUSE_ENTRY!(
                concat!($s, $i, "ScrollbarSlider"),
                $t,
                $i,
                KEYC_MOUSE_LOCATION_SCROLLBAR_SLIDER
            ),
            KEYC_MOUSE_ENTRY!(
                concat!($s, $i, "ScrollbarDown"),
                $t,
                $i,
                KEYC_MOUSE_LOCATION_SCROLLBAR_DOWN
            ),
            KEYC_MOUSE_ENTRY!(concat!($s, $i, "Empty"), $t, $i, KEYC_MOUSE_LOCATION_EMPTY),
            KEYC_MOUSE_ENTRY!(
                concat!($s, $i, "Border"),
                $t,
                $i,
                KEYC_MOUSE_LOCATION_BORDER
            ),
            KEYC_MOUSE_ENTRY!(
                concat!($s, $i, "Control0"),
                $t,
                $i,
                KEYC_MOUSE_LOCATION_CONTROL0
            ),
            KEYC_MOUSE_ENTRY!(
                concat!($s, $i, "Control1"),
                $t,
                $i,
                KEYC_MOUSE_LOCATION_CONTROL1
            ),
            KEYC_MOUSE_ENTRY!(
                concat!($s, $i, "Control2"),
                $t,
                $i,
                KEYC_MOUSE_LOCATION_CONTROL2
            ),
            KEYC_MOUSE_ENTRY!(
                concat!($s, $i, "Control3"),
                $t,
                $i,
                KEYC_MOUSE_LOCATION_CONTROL3
            ),
            KEYC_MOUSE_ENTRY!(
                concat!($s, $i, "Control4"),
                $t,
                $i,
                KEYC_MOUSE_LOCATION_CONTROL4
            ),
            KEYC_MOUSE_ENTRY!(
                concat!($s, $i, "Control5"),
                $t,
                $i,
                KEYC_MOUSE_LOCATION_CONTROL5
            ),
            KEYC_MOUSE_ENTRY!(
                concat!($s, $i, "Control6"),
                $t,
                $i,
                KEYC_MOUSE_LOCATION_CONTROL6
            ),
            KEYC_MOUSE_ENTRY!(
                concat!($s, $i, "Control7"),
                $t,
                $i,
                KEYC_MOUSE_LOCATION_CONTROL7
            ),
            KEYC_MOUSE_ENTRY!(
                concat!($s, $i, "Control8"),
                $t,
                $i,
                KEYC_MOUSE_LOCATION_CONTROL8
            ),
            KEYC_MOUSE_ENTRY!(
                concat!($s, $i, "Control9"),
                $t,
                $i,
                KEYC_MOUSE_LOCATION_CONTROL9
            ),
        ]
    };
}

macro_rules! KEYC_MOUSE_STRING11 {
    ($out:ident, $out_i: ident, $t:ident, $s:literal) => {
        concat_array!($out, $out_i, KEYC_MOUSE_STRING_I!($t, $s, 1));
        concat_array!($out, $out_i, KEYC_MOUSE_STRING_I!($t, $s, 2));
        concat_array!($out, $out_i, KEYC_MOUSE_STRING_I!($t, $s, 3));
        // yes, there's no 4 or 5
        concat_array!($out, $out_i, KEYC_MOUSE_STRING_I!($t, $s, 6));
        concat_array!($out, $out_i, KEYC_MOUSE_STRING_I!($t, $s, 7));
        concat_array!($out, $out_i, KEYC_MOUSE_STRING_I!($t, $s, 8));
        concat_array!($out, $out_i, KEYC_MOUSE_STRING_I!($t, $s, 9));
        concat_array!($out, $out_i, KEYC_MOUSE_STRING_I!($t, $s, 10));
        concat_array!($out, $out_i, KEYC_MOUSE_STRING_I!($t, $s, 11));
        KEYC_SIDE_STRING!($out, $out_i, $t, $s, 1, 1);
        KEYC_SIDE_STRING!($out, $out_i, $t, $s, 2, 2);
        KEYC_SIDE_STRING!($out, $out_i, $t, $s, 3, 3);
        KEYC_SIDE_STRING!($out, $out_i, $t, $s, 6, 6);
        KEYC_SIDE_STRING!($out, $out_i, $t, $s, 7, 7);
        KEYC_SIDE_STRING!($out, $out_i, $t, $s, 8, 8);
        KEYC_SIDE_STRING!($out, $out_i, $t, $s, 9, 9);
        KEYC_SIDE_STRING!($out, $out_i, $t, $s, 10, 10);
        KEYC_SIDE_STRING!($out, $out_i, $t, $s, 11, 11);
    };
}

// The side status line entries of one mouse key type: `$i` is the number in the name ("" for
// none) and `$b` the button.
macro_rules! KEYC_SIDE_STRING {
    ($out:ident, $out_i:ident, $t:ident, $s:literal, $i:literal, $b:literal) => {
        concat_array!(
            $out,
            $out_i,
            [
                KEYC_MOUSE_ENTRY!(
                    concat!($s, $i, "SideStatus"),
                    $t,
                    $b,
                    KEYC_MOUSE_LOCATION_SIDE_STATUS
                ),
                KEYC_MOUSE_ENTRY!(
                    concat!($s, $i, "SideStatusLeft"),
                    $t,
                    $b,
                    KEYC_MOUSE_LOCATION_SIDE_STATUS_LEFT
                ),
                KEYC_MOUSE_ENTRY!(
                    concat!($s, $i, "SideStatusRight"),
                    $t,
                    $b,
                    KEYC_MOUSE_LOCATION_SIDE_STATUS_RIGHT
                ),
                KEYC_MOUSE_ENTRY!(
                    concat!($s, $i, "SideStatusDefault"),
                    $t,
                    $b,
                    KEYC_MOUSE_LOCATION_SIDE_STATUS_DEFAULT
                ),
                KEYC_MOUSE_ENTRY!(
                    concat!($s, $i, "SideStatusControl0"),
                    $t,
                    $b,
                    KEYC_MOUSE_LOCATION_SIDE_STATUS_CONTROL0
                ),
                KEYC_MOUSE_ENTRY!(
                    concat!($s, $i, "SideStatusControl1"),
                    $t,
                    $b,
                    KEYC_MOUSE_LOCATION_SIDE_STATUS_CONTROL1
                ),
                KEYC_MOUSE_ENTRY!(
                    concat!($s, $i, "SideStatusControl2"),
                    $t,
                    $b,
                    KEYC_MOUSE_LOCATION_SIDE_STATUS_CONTROL2
                ),
                KEYC_MOUSE_ENTRY!(
                    concat!($s, $i, "SideStatusControl3"),
                    $t,
                    $b,
                    KEYC_MOUSE_LOCATION_SIDE_STATUS_CONTROL3
                ),
                KEYC_MOUSE_ENTRY!(
                    concat!($s, $i, "SideStatusControl4"),
                    $t,
                    $b,
                    KEYC_MOUSE_LOCATION_SIDE_STATUS_CONTROL4
                ),
                KEYC_MOUSE_ENTRY!(
                    concat!($s, $i, "SideStatusControl5"),
                    $t,
                    $b,
                    KEYC_MOUSE_LOCATION_SIDE_STATUS_CONTROL5
                ),
                KEYC_MOUSE_ENTRY!(
                    concat!($s, $i, "SideStatusControl6"),
                    $t,
                    $b,
                    KEYC_MOUSE_LOCATION_SIDE_STATUS_CONTROL6
                ),
                KEYC_MOUSE_ENTRY!(
                    concat!($s, $i, "SideStatusControl7"),
                    $t,
                    $b,
                    KEYC_MOUSE_LOCATION_SIDE_STATUS_CONTROL7
                ),
                KEYC_MOUSE_ENTRY!(
                    concat!($s, $i, "SideStatusControl8"),
                    $t,
                    $b,
                    KEYC_MOUSE_LOCATION_SIDE_STATUS_CONTROL8
                ),
                KEYC_MOUSE_ENTRY!(
                    concat!($s, $i, "SideStatusControl9"),
                    $t,
                    $b,
                    KEYC_MOUSE_LOCATION_SIDE_STATUS_CONTROL9
                ),
            ]
        );
    };
}

static KEY_STRING_TABLE: [key_string_table_entry; 2369] = const {
    let mut out_i: usize = 0;
    let mut out: [key_string_table_entry; 2369] =
        [key_string_table_entry { string: "", key: 0 }; 2369];

    let function_keys = [
        key_string_table_entry::new("F1", keyc::KEYC_F1 as u64 | KEYC_IMPLIED_META),
        key_string_table_entry::new("F2", keyc::KEYC_F2 as u64 | KEYC_IMPLIED_META),
        key_string_table_entry::new("F3", keyc::KEYC_F3 as u64 | KEYC_IMPLIED_META),
        key_string_table_entry::new("F4", keyc::KEYC_F4 as u64 | KEYC_IMPLIED_META),
        key_string_table_entry::new("F5", keyc::KEYC_F5 as u64 | KEYC_IMPLIED_META),
        key_string_table_entry::new("F6", keyc::KEYC_F6 as u64 | KEYC_IMPLIED_META),
        key_string_table_entry::new("F7", keyc::KEYC_F7 as u64 | KEYC_IMPLIED_META),
        key_string_table_entry::new("F8", keyc::KEYC_F8 as u64 | KEYC_IMPLIED_META),
        key_string_table_entry::new("F9", keyc::KEYC_F9 as u64 | KEYC_IMPLIED_META),
        key_string_table_entry::new("F10", keyc::KEYC_F10 as u64 | KEYC_IMPLIED_META),
        key_string_table_entry::new("F11", keyc::KEYC_F11 as u64 | KEYC_IMPLIED_META),
        key_string_table_entry::new("F12", keyc::KEYC_F12 as u64 | KEYC_IMPLIED_META),
        key_string_table_entry::new("IC", keyc::KEYC_IC as u64 | KEYC_IMPLIED_META),
        key_string_table_entry::new("Insert", keyc::KEYC_IC as u64 | KEYC_IMPLIED_META),
        key_string_table_entry::new("DC", keyc::KEYC_DC as u64 | KEYC_IMPLIED_META),
        key_string_table_entry::new("Delete", keyc::KEYC_DC as u64 | KEYC_IMPLIED_META),
        key_string_table_entry::new("Home", keyc::KEYC_HOME as u64 | KEYC_IMPLIED_META),
        key_string_table_entry::new("End", keyc::KEYC_END as u64 | KEYC_IMPLIED_META),
        key_string_table_entry::new("NPage", keyc::KEYC_NPAGE as u64 | KEYC_IMPLIED_META),
        key_string_table_entry::new("PageDown", keyc::KEYC_NPAGE as u64 | KEYC_IMPLIED_META),
        key_string_table_entry::new("PgDn", keyc::KEYC_NPAGE as u64 | KEYC_IMPLIED_META),
        key_string_table_entry::new("PPage", keyc::KEYC_PPAGE as u64 | KEYC_IMPLIED_META),
        key_string_table_entry::new("PageUp", keyc::KEYC_PPAGE as u64 | KEYC_IMPLIED_META),
        key_string_table_entry::new("PgUp", keyc::KEYC_PPAGE as u64 | KEYC_IMPLIED_META),
        key_string_table_entry::new("BTab", keyc::KEYC_BTAB as u64),
        key_string_table_entry::new("Space", ' ' as key_code),
        key_string_table_entry::new("BSpace", keyc::KEYC_BSPACE as u64),
        // C0 control characters, with the exception of Tab, Enter,
        // and Esc, should never appear as keys. We still render them,
        // so to be able to spot them in logs in case of an abnormality.
        key_string_table_entry::new("[NUL]", c0::C0_NUL as u64),
        key_string_table_entry::new("[SOH]", c0::C0_SOH as u64),
        key_string_table_entry::new("[STX]", c0::C0_STX as u64),
        key_string_table_entry::new("[ETX]", c0::C0_ETX as u64),
        key_string_table_entry::new("[EOT]", c0::C0_EOT as u64),
        key_string_table_entry::new("[ENQ]", c0::C0_ENQ as u64),
        key_string_table_entry::new("[ASC]", c0::C0_ASC as u64),
        key_string_table_entry::new("[BEL]", c0::C0_BEL as u64),
        key_string_table_entry::new("[BS]", c0::C0_BS as u64),
        key_string_table_entry::new("Tab", c0::C0_HT as u64),
        key_string_table_entry::new("[LF]", c0::C0_LF as u64),
        key_string_table_entry::new("[VT]", c0::C0_VT as u64),
        key_string_table_entry::new("[FF]", c0::C0_FF as u64),
        key_string_table_entry::new("Enter", c0::C0_CR as u64),
        key_string_table_entry::new("[SO]", c0::C0_SO as u64),
        key_string_table_entry::new("[SI]", c0::C0_SI as u64),
        key_string_table_entry::new("[DLE]", c0::C0_DLE as u64),
        key_string_table_entry::new("[DC1]", c0::C0_DC1 as u64),
        key_string_table_entry::new("[DC2]", c0::C0_DC2 as u64),
        key_string_table_entry::new("[DC3]", c0::C0_DC3 as u64),
        key_string_table_entry::new("[DC4]", c0::C0_DC4 as u64),
        key_string_table_entry::new("[NAK]", c0::C0_NAK as u64),
        key_string_table_entry::new("[SYN]", c0::C0_SYN as u64),
        key_string_table_entry::new("[ETB]", c0::C0_ETB as u64),
        key_string_table_entry::new("[CAN]", c0::C0_CAN as u64),
        key_string_table_entry::new("[EM]", c0::C0_EM as u64),
        key_string_table_entry::new("[SUB]", c0::C0_SUB as u64),
        key_string_table_entry::new("Escape", c0::C0_ESC as u64),
        key_string_table_entry::new("[FS]", c0::C0_FS as u64),
        key_string_table_entry::new("[GS]", c0::C0_GS as u64),
        key_string_table_entry::new("[RS]", c0::C0_RS as u64),
        key_string_table_entry::new("[US]", c0::C0_US as u64),
        // Arrow keys.
        key_string_table_entry::new("Up", keyc::KEYC_UP as u64 | KEYC_CURSOR | KEYC_IMPLIED_META),
        key_string_table_entry::new(
            "Down",
            keyc::KEYC_DOWN as u64 | KEYC_CURSOR | KEYC_IMPLIED_META,
        ),
        key_string_table_entry::new(
            "Left",
            keyc::KEYC_LEFT as u64 | KEYC_CURSOR | KEYC_IMPLIED_META,
        ),
        key_string_table_entry::new(
            "Right",
            keyc::KEYC_RIGHT as u64 | KEYC_CURSOR | KEYC_IMPLIED_META,
        ),
        // Numeric keypad.
        key_string_table_entry::new("KP/", keyc::KEYC_KP_SLASH as u64 | KEYC_KEYPAD),
        key_string_table_entry::new("KP*", keyc::KEYC_KP_STAR as u64 | KEYC_KEYPAD),
        key_string_table_entry::new("KP-", keyc::KEYC_KP_MINUS as u64 | KEYC_KEYPAD),
        key_string_table_entry::new("KP7", keyc::KEYC_KP_SEVEN as u64 | KEYC_KEYPAD),
        key_string_table_entry::new("KP8", keyc::KEYC_KP_EIGHT as u64 | KEYC_KEYPAD),
        key_string_table_entry::new("KP9", keyc::KEYC_KP_NINE as u64 | KEYC_KEYPAD),
        key_string_table_entry::new("KP+", keyc::KEYC_KP_PLUS as u64 | KEYC_KEYPAD),
        key_string_table_entry::new("KP4", keyc::KEYC_KP_FOUR as u64 | KEYC_KEYPAD),
        key_string_table_entry::new("KP5", keyc::KEYC_KP_FIVE as u64 | KEYC_KEYPAD),
        key_string_table_entry::new("KP6", keyc::KEYC_KP_SIX as u64 | KEYC_KEYPAD),
        key_string_table_entry::new("KP1", keyc::KEYC_KP_ONE as u64 | KEYC_KEYPAD),
        key_string_table_entry::new("KP2", keyc::KEYC_KP_TWO as u64 | KEYC_KEYPAD),
        key_string_table_entry::new("KP3", keyc::KEYC_KP_THREE as u64 | KEYC_KEYPAD),
        key_string_table_entry::new("KPEnter", keyc::KEYC_KP_ENTER as u64 | KEYC_KEYPAD),
        key_string_table_entry::new("KP0", keyc::KEYC_KP_ZERO as u64 | KEYC_KEYPAD),
        key_string_table_entry::new("KP.", keyc::KEYC_KP_PERIOD as u64 | KEYC_KEYPAD),
    ];

    concat_array!(out, out_i, function_keys);

    // Mouse keys.
    let side_moves = [
        KEYC_MOUSE_ENTRY!(
            "MouseMoveSideStatus",
            KEYC_TYPE_MOUSEMOVE,
            0,
            KEYC_MOUSE_LOCATION_SIDE_STATUS
        ),
        KEYC_MOUSE_ENTRY!(
            "MouseMoveSideStatusLeft",
            KEYC_TYPE_MOUSEMOVE,
            0,
            KEYC_MOUSE_LOCATION_SIDE_STATUS_LEFT
        ),
        KEYC_MOUSE_ENTRY!(
            "MouseMoveSideStatusRight",
            KEYC_TYPE_MOUSEMOVE,
            0,
            KEYC_MOUSE_LOCATION_SIDE_STATUS_RIGHT
        ),
        KEYC_MOUSE_ENTRY!(
            "MouseMoveSideStatusDefault",
            KEYC_TYPE_MOUSEMOVE,
            0,
            KEYC_MOUSE_LOCATION_SIDE_STATUS_DEFAULT
        ),
        KEYC_MOUSE_ENTRY!(
            "MouseMoveSideStatusBorder",
            KEYC_TYPE_MOUSEMOVE,
            0,
            KEYC_MOUSE_LOCATION_SIDE_STATUS_BORDER
        ),
        KEYC_MOUSE_ENTRY!(
            "MouseMoveSideStatusControl0",
            KEYC_TYPE_MOUSEMOVE,
            0,
            KEYC_MOUSE_LOCATION_SIDE_STATUS_CONTROL0
        ),
        KEYC_MOUSE_ENTRY!(
            "MouseMoveSideStatusControl1",
            KEYC_TYPE_MOUSEMOVE,
            0,
            KEYC_MOUSE_LOCATION_SIDE_STATUS_CONTROL1
        ),
        KEYC_MOUSE_ENTRY!(
            "MouseMoveSideStatusControl2",
            KEYC_TYPE_MOUSEMOVE,
            0,
            KEYC_MOUSE_LOCATION_SIDE_STATUS_CONTROL2
        ),
        KEYC_MOUSE_ENTRY!(
            "MouseMoveSideStatusControl3",
            KEYC_TYPE_MOUSEMOVE,
            0,
            KEYC_MOUSE_LOCATION_SIDE_STATUS_CONTROL3
        ),
        KEYC_MOUSE_ENTRY!(
            "MouseMoveSideStatusControl4",
            KEYC_TYPE_MOUSEMOVE,
            0,
            KEYC_MOUSE_LOCATION_SIDE_STATUS_CONTROL4
        ),
        KEYC_MOUSE_ENTRY!(
            "MouseMoveSideStatusControl5",
            KEYC_TYPE_MOUSEMOVE,
            0,
            KEYC_MOUSE_LOCATION_SIDE_STATUS_CONTROL5
        ),
        KEYC_MOUSE_ENTRY!(
            "MouseMoveSideStatusControl6",
            KEYC_TYPE_MOUSEMOVE,
            0,
            KEYC_MOUSE_LOCATION_SIDE_STATUS_CONTROL6
        ),
        KEYC_MOUSE_ENTRY!(
            "MouseMoveSideStatusControl7",
            KEYC_TYPE_MOUSEMOVE,
            0,
            KEYC_MOUSE_LOCATION_SIDE_STATUS_CONTROL7
        ),
        KEYC_MOUSE_ENTRY!(
            "MouseMoveSideStatusControl8",
            KEYC_TYPE_MOUSEMOVE,
            0,
            KEYC_MOUSE_LOCATION_SIDE_STATUS_CONTROL8
        ),
        KEYC_MOUSE_ENTRY!(
            "MouseMoveSideStatusControl9",
            KEYC_TYPE_MOUSEMOVE,
            0,
            KEYC_MOUSE_LOCATION_SIDE_STATUS_CONTROL9
        ),
    ];
    concat_array!(out, out_i, side_moves);

    KEYC_MOUSE_STRING11!(out, out_i, KEYC_TYPE_MOUSEDOWN, "MouseDown");
    KEYC_MOUSE_STRING11!(out, out_i, KEYC_TYPE_MOUSEUP, "MouseUp");
    KEYC_MOUSE_STRING11!(out, out_i, KEYC_TYPE_MOUSEDRAG, "MouseDrag");
    KEYC_MOUSE_STRING11!(out, out_i, KEYC_TYPE_MOUSEDRAGEND, "MouseDragEnd");
    concat_array!(out, out_i, KEYC_MOUSE_STRING!(KEYC_TYPE_WHEELUP, "WheelUp"));
    concat_array!(
        out,
        out_i,
        KEYC_MOUSE_STRING!(KEYC_TYPE_WHEELDOWN, "WheelDown")
    );
    KEYC_SIDE_STRING!(out, out_i, KEYC_TYPE_WHEELUP, "WheelUp", "", 0);
    KEYC_SIDE_STRING!(out, out_i, KEYC_TYPE_WHEELDOWN, "WheelDown", "", 0);
    KEYC_MOUSE_STRING11!(out, out_i, KEYC_TYPE_SECONDCLICK, "SecondClick");
    KEYC_MOUSE_STRING11!(out, out_i, KEYC_TYPE_DOUBLECLICK, "DoubleClick");
    KEYC_MOUSE_STRING11!(out, out_i, KEYC_TYPE_TRIPLECLICK, "TripleClick");

    out
};

/// Find key string in table. The string ends at the first NUL, as a C string.
pub fn key_string_search_table(string: &[u8]) -> key_code {
    let string = until_nul(string);
    for key_string in &KEY_STRING_TABLE {
        if string.eq_ignore_ascii_case(key_string.string.as_bytes()) {
            return key_string.key;
        }
    }

    // The string has no NUL, so CString::new does not fail.
    if let Ok(text) = std::ffi::CString::new(string)
        && let Some(user) = sscanf_user(&text)
        && user <= KEYC_NUSER as u32
    {
        return KEYC_USER + user as u64;
    }

    KEYC_UNKNOWN
}

/// Find modifiers (`C-`, `M-` and `S-`, in any case) and cut them off the start of `string`.
/// None if a letter before a `-` is not a modifier.
pub fn key_string_get_modifiers(string: &mut &[u8]) -> Option<key_code> {
    let mut modifiers: key_code = 0;

    while let [c, b'-', rest @ ..] = *string
        && *c != b'\0'
    {
        match c {
            b'C' | b'c' => modifiers |= KEYC_CTRL,
            b'M' | b'm' => modifiers |= KEYC_META,
            b'S' | b's' => modifiers |= KEYC_SHIFT,
            _ => return None,
        }
        *string = rest;
    }

    Some(modifiers)
}

// TODO

/// Lookup a string and convert to a key value. The string ends at the first NUL, as a C string.
pub fn key_string_lookup_string(string: &[u8]) -> key_code {
    let mut string = until_nul(string);
    let mut modifiers: key_code = 0;

    // Is this no key or any key?
    if string.eq_ignore_ascii_case(b"None") {
        return KEYC_NONE;
    }
    if string.eq_ignore_ascii_case(b"Any") {
        return keyc::KEYC_ANY as key_code;
    }

    // Is this a hexadecimal value?
    if let Some(digits) = string.strip_prefix(b"0x") {
        // The digits have no NUL, so CString::new does not fail.
        let Ok(digits) = std::ffi::CString::new(digits) else {
            return KEYC_UNKNOWN;
        };
        let Some(u) = sscanf_hex(&digits) else {
            return KEYC_UNKNOWN;
        };
        if u < 32 {
            return u as u64;
        }
        let mut ud = utf8_data::default();
        if utf8_fromwc(u as i32, &mut ud) != utf8_state::UTF8_DONE {
            return KEYC_UNKNOWN;
        }
        let (state, uc) = utf8_from_data(&ud);
        if state != utf8_state::UTF8_DONE {
            return KEYC_UNKNOWN;
        }
        return uc as u64;
    }

    // Check for short Ctrl key.
    if let [b'^', rest @ ..] = string
        && let [c, tail @ ..] = rest
    {
        if tail.is_empty() {
            return c.to_ascii_lowercase() as u64 | KEYC_CTRL;
        }
        modifiers |= KEYC_CTRL;
        string = rest;
    }

    // Check for modifiers.
    let Some(found) = key_string_get_modifiers(&mut string) else {
        return KEYC_UNKNOWN;
    };
    modifiers |= found;
    let Some((&first, rest)) = string.split_first() else {
        return KEYC_UNKNOWN;
    };

    // Is this a standard ASCII key?
    let mut key: key_code;
    if rest.is_empty() && first <= 127 {
        key = first as u64;
        if key < 32 {
            return KEYC_UNKNOWN;
        }
    } else {
        // Try as a UTF-8 key.
        let mut ud = utf8_data::default();
        let mut more: utf8_state = utf8_open(&mut ud, first);
        if more == utf8_state::UTF8_MORE {
            if string.len() != ud.size as usize {
                return KEYC_UNKNOWN;
            }
            for &b in rest {
                more = utf8_append(&mut ud, b);
            }
            if more != utf8_state::UTF8_DONE {
                return KEYC_UNKNOWN;
            }
            let (state, uc) = utf8_from_data(&ud);
            if state != utf8_state::UTF8_DONE {
                return KEYC_UNKNOWN;
            }
            return uc as u64 | modifiers;
        }

        // Otherwise look the key up in the table.
        key = key_string_search_table(string);
        if key == KEYC_UNKNOWN {
            return KEYC_UNKNOWN;
        }
        if !modifiers & KEYC_META != 0 {
            key &= !KEYC_IMPLIED_META;
        }
    }

    key | modifiers
}

/// The name of a special key (not a character, not in the table), if it is one.
fn key_string_special_name(key: key_code) -> Option<&'static str> {
    let names = [
        (KEYC_NONE, "None"),
        (KEYC_UNKNOWN, "Unknown"),
        (keyc::KEYC_ANY as u64, "Any"),
        (keyc::KEYC_FOCUS_IN as u64, "FocusIn"),
        (keyc::KEYC_FOCUS_OUT as u64, "FocusOut"),
        (keyc::KEYC_PASTE_START as u64, "PasteStart"),
        (keyc::KEYC_PASTE_END as u64, "PasteEnd"),
        (keyc::KEYC_REPORT_DARK_THEME as u64, "ReportDarkTheme"),
        (keyc::KEYC_REPORT_LIGHT_THEME as u64, "ReportLightTheme"),
        (keyc::KEYC_MOUSE as u64, "Mouse"),
        (keyc::KEYC_DRAGGING as u64, "Dragging"),
        (KEYC_MOUSEMOVE_PANE, "MouseMovePane"),
        (KEYC_MOUSEMOVE_STATUS, "MouseMoveStatus"),
        (KEYC_MOUSEMOVE_STATUS_LEFT, "MouseMoveStatusLeft"),
        (KEYC_MOUSEMOVE_STATUS_RIGHT, "MouseMoveStatusRight"),
        (KEYC_MOUSEMOVE_BORDER, "MouseMoveBorder"),
    ];
    names.iter().find(|(k, _)| *k == key).map(|(_, name)| *name)
}

/// Convert a key code into string format, with prefix if necessary. With `with_flags`, the flags
/// of the key follow the name in brackets.
pub fn key_string_lookup_key(mut key: key_code, with_flags: i32) -> Vec<u8> {
    let saved = key;
    let mut out: Vec<u8> = Vec::new();

    'out: {
        // Literal keys are themselves. A NUL byte is an empty name: C wrote it into a buffer
        // that it read as a string.
        if key & KEYC_LITERAL != 0 {
            if key & 0xff != 0 {
                out.push((key & 0xff) as u8);
            }
            break 'out;
        }

        // Fill in the modifiers.
        if key & KEYC_CTRL != 0 {
            out.extend_from_slice(b"C-");
        }
        if key & KEYC_META != 0 {
            out.extend_from_slice(b"M-");
        }
        if key & KEYC_SHIFT != 0 {
            out.extend_from_slice(b"S-");
        }
        key &= KEYC_MASK_KEY;

        // Handle special keys.
        if let Some(name) = key_string_special_name(key) {
            out.extend_from_slice(name.as_bytes());
            break 'out;
        }
        if KEYC_IS_USER(key) {
            out.extend_from_slice(format!("User{}", (key - KEYC_USER) as u32).as_bytes());
            break 'out;
        }

        // Try the key against the string table.
        if let Some(entry) = KEY_STRING_TABLE
            .iter()
            .find(|e| key == e.key & KEYC_MASK_KEY)
        {
            out.extend_from_slice(entry.string.as_bytes());
            break 'out;
        }

        // Is this a Unicode key?
        if KEYC_IS_UNICODE(key) {
            let ud = utf8_to_data(key as u32);
            out.extend_from_slice(until_nul(ud.initialized_slice()));
            break 'out;
        }

        // Invalid keys are errors. The text starts at the start of the buffer: the modifiers
        // above are lost.
        if key > 255 {
            out.clear();
            out.extend_from_slice(format!("Invalid#{saved:x}").as_bytes());
            break 'out;
        }

        // Printable ASCII keys.
        if key > 32 && key <= 126 {
            out.push(key as u8);
        } else if key == 127 {
            out.extend_from_slice(b"C-?");
        } else if key >= 128 {
            out.extend_from_slice(format!("\\{key:o}").as_bytes());
        }
    }

    if with_flags != 0 && (saved & KEYC_MASK_FLAGS) != 0 {
        out.push(b'[');
        for (flag, letter) in [
            (KEYC_LITERAL, b'L'),
            (KEYC_KEYPAD, b'K'),
            (KEYC_CURSOR, b'C'),
            (KEYC_IMPLIED_META, b'I'),
            (KEYC_BUILD_MODIFIERS, b'B'),
            (KEYC_SENT, b'S'),
            (KEYC_PASTE, b'P'),
        ] {
            if saved & flag != 0 {
                out.push(letter);
            }
        }
        out.push(b']');
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    // Names and numbers are written out here with plain numbers, not with
    // the constants of keycode.rs, so these tests check the layout.
    const MOUSE_TYPES: [(&str, u64); 7] = [
        ("MouseDown", 4),
        ("MouseUp", 5),
        ("MouseDrag", 6),
        ("MouseDragEnd", 7),
        ("SecondClick", 10),
        ("DoubleClick", 11),
        ("TripleClick", 12),
    ];
    const WHEEL_TYPES: [(&str, u64); 2] = [("WheelDown", 8), ("WheelUp", 9)];
    const BUTTONS: [u64; 9] = [1, 2, 3, 6, 7, 8, 9, 10, 11];
    const LOCATIONS: [(&str, u64); 35] = [
        ("SideStatus", 21),
        ("SideStatusLeft", 22),
        ("SideStatusRight", 23),
        ("SideStatusDefault", 24),
        ("SideStatusControl0", 25),
        ("SideStatusControl1", 26),
        ("SideStatusControl2", 27),
        ("SideStatusControl3", 28),
        ("SideStatusControl4", 29),
        ("SideStatusControl5", 30),
        ("SideStatusControl6", 31),
        ("SideStatusControl7", 32),
        ("SideStatusControl8", 33),
        ("SideStatusControl9", 34),
        ("Pane", 0),
        ("Status", 1),
        ("StatusLeft", 2),
        ("StatusRight", 3),
        ("StatusDefault", 4),
        ("SideStatusBorder", 5),
        ("Border", 6),
        ("ScrollbarUp", 7),
        ("ScrollbarSlider", 8),
        ("ScrollbarDown", 9),
        ("Empty", 10),
        ("Control0", 11),
        ("Control1", 12),
        ("Control2", 13),
        ("Control3", 14),
        ("Control4", 15),
        ("Control5", 16),
        ("Control6", 17),
        ("Control7", 18),
        ("Control8", 19),
        ("Control9", 20),
    ];

    fn parse(s: &str) -> key_code {
        key_string_lookup_string(s.as_bytes())
    }

    fn name(key: key_code, with_flags: i32) -> String {
        String::from_utf8_lossy(&key_string_lookup_key(key, with_flags)).into_owned()
    }

    #[test]
    fn every_table_entry_round_trips() {
        for e in &KEY_STRING_TABLE {
            let key = parse(e.string);
            assert_eq!(key, e.key & !KEYC_IMPLIED_META, "parse {}", e.string);

            // A key with more than one name is printed with the first one.
            let first = KEY_STRING_TABLE
                .iter()
                .find(|o| o.key & KEYC_MASK_KEY == e.key & KEYC_MASK_KEY)
                .unwrap();
            assert_eq!(name(key, 0), first.string, "name of {}", e.string);
        }
    }

    #[test]
    fn mouse_keys_built_by_bitshift() {
        let mut n = 0;
        for (loc_name, loc) in LOCATIONS {
            for (type_name, t) in MOUSE_TYPES {
                for b in BUTTONS {
                    let key = (t << 32) | (b << 8) | loc;
                    let s = format!("{type_name}{b}{loc_name}");
                    assert_eq!(parse(&s), key, "parse {s}");
                    assert_eq!(name(key, 0), s, "name of {key:#x}");
                    n += 1;
                }
            }
            for (type_name, t) in WHEEL_TYPES {
                let key = (t << 32) | loc;
                let s = format!("{type_name}{loc_name}");
                assert_eq!(parse(&s), key, "parse {s}");
                assert_eq!(name(key, 0), s, "name of {key:#x}");
                n += 1;
            }
        }
        // All of them are in the table and nothing else is a mouse key there.
        assert_eq!(n, 35 * (7 * 9 + 2));
        // And the 15 names of the moves on the side status line.
        assert_eq!(
            KEY_STRING_TABLE
                .iter()
                .filter(|e| KEYC_IS_MOUSE(e.key))
                .count(),
            n + 15
        );

        // Modifiers and flags go on top and do not change the key.
        let key = (4u64 << 32) | (1 << 8);
        assert_eq!(
            parse("C-M-S-MouseDown1Pane"),
            key | KEYC_CTRL | KEYC_META | KEYC_SHIFT
        );
        assert_eq!(
            name(key | KEYC_CTRL | KEYC_META | KEYC_SHIFT, 0),
            "C-M-S-MouseDown1Pane"
        );
        assert_eq!(name(key | KEYC_SENT, 1), "MouseDown1Pane[S]");
    }

    #[test]
    fn mouse_move_and_state_keys_have_names() {
        for (s, loc) in [
            ("MouseMovePane", 0u64),
            ("MouseMoveStatus", 1),
            ("MouseMoveStatusLeft", 2),
            ("MouseMoveStatusRight", 3),
            ("MouseMoveBorder", 6),
        ] {
            assert_eq!(name((3u64 << 32) | loc, 0), s);
        }
        for (key, s) in [
            (KEYC_NONE, "None"),
            (KEYC_UNKNOWN, "Unknown"),
            (keyc::KEYC_ANY as u64, "Any"),
            (keyc::KEYC_FOCUS_IN as u64, "FocusIn"),
            (keyc::KEYC_FOCUS_OUT as u64, "FocusOut"),
            (keyc::KEYC_PASTE_START as u64, "PasteStart"),
            (keyc::KEYC_PASTE_END as u64, "PasteEnd"),
            (keyc::KEYC_REPORT_DARK_THEME as u64, "ReportDarkTheme"),
            (keyc::KEYC_REPORT_LIGHT_THEME as u64, "ReportLightTheme"),
            (keyc::KEYC_MOUSE as u64, "Mouse"),
            (keyc::KEYC_DRAGGING as u64, "Dragging"),
        ] {
            assert_eq!(name(key, 0), s);
        }
        assert_eq!(parse("None"), KEYC_NONE);
        assert_eq!(parse("Any"), keyc::KEYC_ANY as u64);
        // These are not in the table (as in C): they cannot be typed.
        assert_eq!(parse("MouseMovePane"), KEYC_UNKNOWN);
        assert_eq!(parse("DoubleClickPane"), KEYC_UNKNOWN);
    }

    #[test]
    fn user_keys() {
        for n in 0..=1000u64 {
            let s = format!("User{n}");
            assert_eq!(parse(&s), (1u64 << 32) + n, "parse {s}");
            assert_eq!(name((1u64 << 32) + n, 0), s);
        }
        assert_eq!(parse("User1001"), KEYC_UNKNOWN);
        assert_eq!(parse("C-User3"), ((1u64 << 32) + 3) | KEYC_CTRL);
    }

    #[test]
    fn unicode_and_ascii_keys() {
        crate::libc::set_utf8_locale();
        for (s, key) in [("a", 0x61u64), ("~", 0x7e)] {
            assert_eq!(parse(s), key, "parse {s}");
            assert_eq!(name(key, 0), s);
            assert_eq!(parse(&format!("C-{s}")), key | KEYC_CTRL);
            assert_eq!(name(key | KEYC_CTRL, 0), format!("C-{s}"));
        }
        // A Unicode key is a utf8_char: type 0, so it is a Unicode key in the new layout.
        for s in ["\u{e9}", "\u{20ac}", "\u{4e2d}"] {
            let key = parse(s);
            assert!(KEYC_IS_UNICODE(key), "parse {s}: {key:#x}");
            assert_eq!(key & !KEYC_MASK_KEY, 0);
            assert_eq!(name(key, 0), s);
            assert_eq!(parse(&format!("C-{s}")), key | KEYC_CTRL);
            assert_eq!(name(key | KEYC_CTRL, 0), format!("C-{s}"));
        }
        assert_eq!(name(0x7f, 0), "C-?");
        assert_eq!(parse("^a"), 0x61 | KEYC_CTRL);
    }

    // The tests below pin the odd forms of the text that a user can type.
    use key_string_lookup_string as lookup;

    // As a C string, the text ends at the first NUL.
    #[test]
    fn lookup_text_ends_at_a_nul() {
        assert_eq!(lookup(b"a\0b"), 0x61);
        assert_eq!(lookup(b"C-a\0"), 0x61 | KEYC_CTRL);
        assert_eq!(lookup(b"0x41\0zz"), 0x4100_0041);
        assert_eq!(lookup(b"User5\0x"), KEYC_USER + 5);
        assert_eq!(lookup(b"none\0x"), KEYC_NONE);
        assert_eq!(lookup(b"\0a"), KEYC_UNKNOWN);
        assert_eq!(lookup(b"C-\0a"), KEYC_UNKNOWN);
        assert_eq!(lookup(b"^a\0b"), 0x61 | KEYC_CTRL);
    }

    // The text comes from a config file or a command argument: no text makes it panic.
    #[test]
    fn lookup_random_text_does_not_panic() {
        crate::libc::set_utf8_locale();
        const PARTS: [&[u8]; 22] = [
            b"C-",
            b"M-",
            b"S-",
            b"^",
            b"0x",
            b"User",
            b"None",
            b"Any",
            b"F1",
            b"Up",
            b"Mouse",
            b"-",
            b"1",
            b"f",
            b"+",
            b" ",
            b"a",
            b"\0",
            b"\xc3",
            b"\xa9",
            b"\xff",
            b"\xf0\x9f\x98\x80",
        ];
        let mut seed: u64 = 0x9e37_79b9_7f4a_7c15;
        let mut next = || {
            seed ^= seed << 13;
            seed ^= seed >> 7;
            seed ^= seed << 17;
            seed
        };
        for _ in 0..20000 {
            let mut text = Vec::new();
            for _ in 0..next() % 8 {
                text.extend_from_slice(PARTS[(next() % PARTS.len() as u64) as usize]);
            }
            lookup(&text);
        }
    }

    // sscanf reads the number after 0x: it skips white space, takes a sign, a second 0x and
    // more than 32 bits (the low 32 bits stay), and it does not read the text after it.
    #[test]
    fn lookup_hex_forms() {
        crate::libc::set_utf8_locale();
        // A character of one byte is a utf8_char with its size and width in the top byte.
        for s in [
            &b"0x41"[..],
            b"0x 41",
            b"0x\t41",
            b"0x+41",
            b"0x41zz",
            b"0x0x41",
            b"0x100000041",
        ] {
            assert_eq!(lookup(s), 0x4100_0041, "{}", String::from_utf8_lossy(s));
        }
        // Less than 32 is the number itself.
        assert_eq!(lookup(b"0x0"), 0);
        assert_eq!(lookup(b"0x1f"), 0x1f);
        assert_eq!(lookup(b"0x20"), 0x4100_0020);
        assert_eq!(lookup(b"0x7f"), 0x4100_007f);
        assert_eq!(lookup(b"0x80"), 0x2200_80c2);
        assert_eq!(lookup(b"0xe9"), lookup("\u{e9}".as_bytes()));
        assert_eq!(lookup(b"0x1f600"), lookup("\u{1f600}".as_bytes()));
        assert!(KEYC_IS_UNICODE(lookup(b"0x1f600")));
        for s in [
            // Above U+10FFFF, also when wctomb of the C library takes it.
            &b"0x110000"[..],
            &b"0x"[..],
            b"0xzz",
            b"0x-1",
            b"0X41",
            b"0x4294967295",
            b"0xd800",
        ] {
            assert_eq!(lookup(s), KEYC_UNKNOWN, "{}", String::from_utf8_lossy(s));
        }
    }

    #[test]
    fn lookup_user_forms() {
        // "User%u": sscanf skips white space, takes a sign and reads the digits only.
        for (s, n) in [
            (&b"User5"[..], 5),
            (b"User 5", 5),
            (b"User+5", 5),
            (b"User 05", 5),
            (b"User5x", 5),
            (b"User0x5", 0),
            (b"User1000", 1000),
            (b"User4294967297", 1),
        ] {
            assert_eq!(lookup(s), KEYC_USER + n, "{}", String::from_utf8_lossy(s));
        }
        for s in [&b"User"[..], b"user5", b"User-1", b"User1001", b"User 1001"] {
            assert_eq!(lookup(s), KEYC_UNKNOWN, "{}", String::from_utf8_lossy(s));
        }
    }

    #[test]
    fn lookup_short_control_form() {
        crate::libc::set_utf8_locale();
        assert_eq!(lookup(b"^a"), 0x61 | KEYC_CTRL);
        assert_eq!(lookup(b"^A"), 0x61 | KEYC_CTRL);
        assert_eq!(lookup(b"^^"), 0x5e | KEYC_CTRL);
        assert_eq!(lookup(b"^\x01"), 1 | KEYC_CTRL);
        assert_eq!(lookup(b"^\xc3"), 0xc3 | KEYC_CTRL);
        // A lone ^ is the key ^. A longer text is a key with the Ctrl modifier added.
        assert_eq!(lookup(b"^"), 0x5e);
        assert_eq!(lookup(b"^C-a"), 0x61 | KEYC_CTRL);
        assert_eq!(lookup(b"^F1"), lookup(b"C-F1"));
        assert_eq!(lookup("^\u{e9}".as_bytes()), lookup("C-\u{e9}".as_bytes()));
        assert_ne!(lookup(b"^F1"), KEYC_UNKNOWN);
        for s in [&b"^ab"[..], b"^C-", b"^^^"] {
            assert_eq!(lookup(s), KEYC_UNKNOWN, "{}", String::from_utf8_lossy(s));
        }
    }

    #[test]
    fn lookup_modifiers_and_single_keys() {
        crate::libc::set_utf8_locale();
        let all = KEYC_CTRL | KEYC_META | KEYC_SHIFT;
        assert_eq!(lookup(b"c-m-s-a"), 0x61 | all);
        assert_eq!(lookup(b"C-M-S-a"), 0x61 | all);
        assert_eq!(lookup(b"C--"), 0x2d | KEYC_CTRL);
        assert_eq!(lookup(b"-"), 0x2d);
        assert_eq!(lookup(b" "), 0x20);
        assert_eq!(lookup(b"C- "), 0x20 | KEYC_CTRL);
        assert_eq!(lookup(b"\x7f"), 0x7f);
        assert_eq!(lookup(b"none"), KEYC_NONE);
        assert_eq!(lookup(b"ANY"), keyc::KEYC_ANY as u64);
        assert_eq!(lookup(b"enter"), lookup(b"Enter"));
        // The meta modifier keeps the implied meta flag of a table key, no modifier drops it.
        let up = lookup(b"Up");
        assert_eq!(lookup(b"M-Up"), up | KEYC_META | KEYC_IMPLIED_META);
        assert_eq!(lookup(b"S-Up"), up | KEYC_SHIFT);
        // A UTF-8 key must be one whole character.
        assert_eq!(lookup(b"\xc3\xa9"), 0x4200_a9c3);
        assert_eq!(lookup(b"\xc3\xa9"), lookup("\u{e9}".as_bytes()));
        assert_eq!(lookup(b"C-\xc3\xa9"), lookup(b"\xc3\xa9") | KEYC_CTRL);
        for s in [
            &b""[..],
            b"M-",
            b"C-",
            b"C-C-",
            b"C-M-",
            b"X-a",
            b"a-",
            b"-a",
            b"\x01",
            b"C-\x01",
            b"\xff",
            b"\xc3",
            b"\xc3x",
            b"\xc3\xa9x",
            b"\xed\xa0\x80",
            b"\xf8\x88\x80\x80\x80",
        ] {
            assert_eq!(lookup(s), KEYC_UNKNOWN, "{:?}", String::from_utf8_lossy(s));
        }
    }

    // The bytes of the name: a literal key can be a byte that is not UTF-8.
    use key_string_lookup_key as name_bytes;

    // A literal key is its low byte, with no modifier. A NUL byte gives an empty name (C wrote
    // the byte with %c and read the buffer as a string), and the flags go after it.
    #[test]
    fn name_of_literal_keys() {
        assert_eq!(name_bytes(KEYC_LITERAL | 0x78, 0), b"x");
        assert_eq!(name_bytes(KEYC_LITERAL | 0x78, 1), b"x[L]");
        assert_eq!(name_bytes(KEYC_LITERAL | KEYC_CTRL | 0x78, 1), b"x[L]");
        assert_eq!(name_bytes(KEYC_LITERAL, 0), b"");
        assert_eq!(name_bytes(KEYC_LITERAL, 1), b"[L]");
        assert_eq!(name_bytes(KEYC_LITERAL | 0xe9, 0), b"\xe9");
        assert_eq!(name_bytes(KEYC_LITERAL | 0xe9, 1), b"\xe9[L]");
        // Only the low byte counts.
        assert_eq!(name_bytes(KEYC_LITERAL | 0x1ff61, 0), b"a");
    }

    // The flags go in brackets after the name, only if the caller asks for them, in this order.
    #[test]
    fn name_with_flags_and_modifiers() {
        let all = KEYC_KEYPAD | KEYC_CURSOR | KEYC_IMPLIED_META | KEYC_BUILD_MODIFIERS | KEYC_SENT;
        for (flag, name) in [
            (KEYC_KEYPAD, &b"a[K]"[..]),
            (KEYC_CURSOR, b"a[C]"),
            (KEYC_IMPLIED_META, b"a[I]"),
            (KEYC_BUILD_MODIFIERS, b"a[B]"),
            (KEYC_SENT, b"a[S]"),
            (all, b"a[KCIBS]"),
        ] {
            assert_eq!(name_bytes(0x61 | flag, 1), name);
            assert_eq!(name_bytes(0x61 | flag, 0), b"a");
        }
        assert_eq!(name_bytes(KEYC_LITERAL | 0x61 | all, 1), b"a[LKCIBS]");
        assert_eq!(name_bytes(KEYC_NONE | KEYC_KEYPAD, 1), b"None[K]");
        assert_eq!(
            name_bytes(keyc::KEYC_ANY as u64 | KEYC_KEYPAD, 1),
            b"Any[K]"
        );
        assert_eq!(
            name_bytes(KEYC_CTRL | KEYC_NONE | KEYC_SENT, 1),
            b"C-None[S]"
        );
        let mods = KEYC_CTRL | KEYC_META | KEYC_SHIFT;
        assert_eq!(name_bytes(mods | 0x61, 0), b"C-M-S-a");
        assert_eq!(
            name_bytes(KEYC_META | KEYC_IMPLIED_META | 0x61, 1),
            b"M-a[I]"
        );
        assert_eq!(name_bytes(KEYC_SHIFT | KEYC_USER, 0), b"S-User0");
        assert_eq!(
            name_bytes(KEYC_CTRL | keyc::KEYC_DRAGGING as u64, 0),
            b"C-Dragging"
        );
    }

    // A key that has no name is "Invalid#" and its whole value in hex. The text starts at the
    // start of the buffer: the modifiers that were added before are lost.
    #[test]
    fn name_of_keys_without_a_name() {
        assert_eq!(name_bytes(13 << 32 | 5, 0), b"Invalid#d00000005");
        assert_eq!(
            name_bytes(KEYC_CTRL | 13 << 32 | 5, 0),
            b"Invalid#200d00000005"
        );
        assert_eq!(
            name_bytes(KEYC_SENT | 2 << 32 | 0xffff, 1),
            b"Invalid#4000020000ffff[S]"
        );
        assert_eq!(name_bytes(0xff << 32, 0), b"Invalid#ff00000000");
        // Key 127 is C-?, and a Ctrl modifier goes in front of it. Keys from 0 to 32 are in the table.
        assert_eq!(name_bytes(0x7f, 0), b"C-?");
        assert_eq!(name_bytes(KEYC_CTRL | KEYC_KEYPAD | 0x7f, 1), b"C-C-?[K]");
        assert_eq!(name_bytes(0x7e, 0), b"~");
        assert_eq!(name_bytes(0x21, 0), b"!");
        assert_eq!(name_bytes(0, 0), b"[NUL]");
        assert_eq!(name_bytes(1, 0), b"[SOH]");
        assert_eq!(name_bytes(KEYC_CTRL | 1, 0), b"C-[SOH]");
    }

    // A Unicode key is the bytes of its character. A key above 0x7f with no character is empty,
    // or spaces if the character is not in the table.
    #[test]
    fn name_of_unicode_keys() {
        crate::libc::set_utf8_locale();
        assert_eq!(name_bytes(0x80, 0), b"");
        assert_eq!(name_bytes(0xff, 0), b"");
        assert_eq!(name_bytes(0x1234, 0), b"");
        assert_eq!(name_bytes(KEYC_CTRL | KEYC_META | 0x100, 1), b"C-M-");
        assert_eq!(name_bytes(0xfffffff, 0), [b' '; 15]);
        let chars = utf8_from_bytes("\u{1f600}".as_bytes());
        let key = utf8_from_data(&chars[0]).1 as u64;
        assert_eq!(name_bytes(key, 1), "\u{1f600}".as_bytes());
        assert_eq!(name_bytes(key | KEYC_CTRL, 0), "C-\u{1f600}".as_bytes());
    }

    // C wrote the name into a buffer of 64 bytes and cut a longer one. No key has a name that
    // long, so the name here is never cut.
    #[test]
    fn the_longest_names_fit_in_the_c_buffer() {
        let mods = KEYC_CTRL | KEYC_META | KEYC_SHIFT;
        let flags =
            KEYC_KEYPAD | KEYC_CURSOR | KEYC_IMPLIED_META | KEYC_BUILD_MODIFIERS | KEYC_SENT;
        for e in &KEY_STRING_TABLE {
            let name = key_string_lookup_key(e.key | mods | flags, 1);
            assert!(name.len() < 64, "{}", String::from_utf8_lossy(&name));
        }
        // The longest Invalid# name, a Unicode key of the longest size, and a user key.
        assert!(key_string_lookup_key(u64::MAX, 1).len() < 64);
        assert!(key_string_lookup_key(KEYC_USER + u32::MAX as u64, 1).len() < 64);
        assert!(key_string_lookup_key(mods | flags | 0x1500_0000, 1).len() < 64);
    }
}
