// Copyright (c) 2023 Nicholas Marriott <nicholas.marriott@gmail.com>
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
use core::ffi::c_void;

use libc::memcmp;

use crate::{utf8_data, utf8_state, utf8_towc, wchar_t};

pub unsafe fn utf8_has_zwj(ud: *const utf8_data) -> bool {
    unsafe {
        if (*ud).size < 3 {
            return false;
        }

        memcmp(
            &raw const (*ud).data[((*ud).size - 3) as usize] as *const c_void,
            b"\xe2\x80\x8d\x00" as *const u8 as *const c_void,
            3,
        ) == 0
    }
}

pub unsafe fn utf8_is_zwj(ud: *const utf8_data) -> bool {
    unsafe {
        if (*ud).size != 3 {
            return false;
        }
        memcmp(
            &raw const (*ud).data as *const u8 as *const c_void,
            b"\xe2\x80\x8d\x00" as *const u8 as *const c_void,
            3,
        ) == 0
    }
}

pub unsafe fn utf8_is_vs(ud: *const utf8_data) -> bool {
    unsafe {
        if (*ud).size != 3 {
            return false;
        }
        memcmp(
            &raw const (*ud).data as *const u8 as *const c_void,
            b"\xef\xb8\x8f\x00" as *const u8 as *const c_void,
            3,
        ) == 0
    }
}

/// Is this Hangul filler U+3164?
pub unsafe fn utf8_is_hangul_filler(ud: *const utf8_data) -> bool {
    // SAFETY: the caller passes a valid utf8_data.
    unsafe { (*ud).initialized_slice() == "\u{3164}".as_bytes() }
}

/// Should the character `add` combine with the character `with`?
fn should_combine(with: wchar_t, add: wchar_t) -> bool {
    // Regional indicators.
    if matches!(with, 0x1F1E6..=0x1F1FF) && matches!(add, 0x1F1E6..=0x1F1FF) {
        return true;
    }

    // Emoji skin tone modifiers.
    matches!(add, 0x1F44B..=0x1F450
        | 0x1F466..=0x1F469
        | 0x1F46E
        | 0x1F470..=0x1F478
        | 0x1F47C
        | 0x1F481..=0x1F483
        | 0x1F485..=0x1F487
        | 0x1F4AA
        | 0x1F575
        | 0x1F57A
        | 0x1F590
        | 0x1F595
        | 0x1F596
        | 0x1F645..=0x1F647
        | 0x1F64B..=0x1F64F
        | 0x1F6B4..=0x1F6B6
        | 0x1F926
        | 0x1F937..=0x1F939
        | 0x1F93D
        | 0x1F93E
        | 0x1F9B5
        | 0x1F9B6
        | 0x1F9B8
        | 0x1F9B9
        | 0x1F9CD..=0x1F9CF
        | 0x1F9D1..=0x1F9DF)
        && matches!(with, 0x1F3FB..=0x1F3FF)
}

/// Count the regional indicator characters (U+1F1E6 to U+1F1FF) in UTF-8 bytes.
fn utf8_regional_count(data: &[u8]) -> usize {
    data.windows(4)
        .filter(|w| w[0] == 0xf0 && w[1] == 0x9f && w[2] == 0x87 && (0xa6..=0xbf).contains(&w[3]))
        .count()
}

/// Should these two characters combine?
pub unsafe fn utf8_should_combine(with: *const utf8_data, add: *const utf8_data) -> bool {
    let (mut w, mut a): (wchar_t, wchar_t) = (0, 0);
    // SAFETY: the caller passes valid utf8_data; w and a are valid for writes.
    unsafe {
        if utf8_towc(with, &raw mut w) != utf8_state::UTF8_DONE {
            return false;
        }
        if utf8_towc(add, &raw mut a) != utf8_state::UTF8_DONE {
            return false;
        }
        should_combine_data(
            w,
            a,
            (*with).initialized_slice(),
            (*add).initialized_slice(),
        )
    }
}

/// Should the character `add` (of the bytes `add_data`) combine with `with` (of the bytes
/// `with_data`, which may be more than one character)? Only a single regional indicator combines
/// with another one: not more than two in a cell.
fn should_combine_data(with: wchar_t, add: wchar_t, with_data: &[u8], add_data: &[u8]) -> bool {
    if matches!(with, 0x1F1E6..=0x1F1FF)
        && matches!(add, 0x1F1E6..=0x1F1FF)
        && (utf8_regional_count(with_data) != 1 || utf8_regional_count(add_data) != 1)
    {
        return false;
    }
    should_combine(with, add)
}

/// State for processing of Korean characters.
#[derive(Copy, Clone, Debug, Eq, PartialEq)]
pub enum hanguljamo_state {
    HANGULJAMO_STATE_NOT_HANGULJAMO,
    HANGULJAMO_STATE_CHOSEONG,
    HANGULJAMO_STATE_COMPOSABLE,
    HANGULJAMO_STATE_NOT_COMPOSABLE,
}

/// Class of a Hangul Jamo character: where it goes in a syllable.
#[derive(Copy, Clone, Eq, PartialEq)]
enum hanguljamo_class {
    HANGULJAMO_CLASS_NOT_HANGULJAMO,
    HANGULJAMO_CLASS_CHOSEONG,
    HANGULJAMO_CLASS_JUNGSEONG,
    HANGULJAMO_CLASS_JONGSEONG,
}

/// Class of a character from its three UTF-8 bytes.
fn hanguljamo_get_class(s: [u8; 3]) -> hanguljamo_class {
    use hanguljamo_class::*;

    match s {
        // U+1100 - U+115F (with the old and filler letters), U+A960 - U+A97C.
        [0xE1, 0x84, 0x80..=0xBF] | [0xE1, 0x85, 0x80..=0x9F] | [0xEA, 0xA5, 0xA0..=0xBC] => {
            HANGULJAMO_CLASS_CHOSEONG
        }
        // U+1160 - U+11A7, U+D7B0 - U+D7C6.
        [0xE1, 0x85, 0xA0..=0xBF]
        | [0xE1, 0x86, 0x80..=0xA7]
        | [0xED, 0x9E, 0xB0..=0xBF]
        | [0xED, 0x9F, 0x80..=0x86] => HANGULJAMO_CLASS_JUNGSEONG,
        // U+11A8 - U+11FF, U+D7CB - U+D7FB.
        [0xE1, 0x86, 0xA8..=0xBF] | [0xE1, 0x87, 0x80..=0xBF] | [0xED, 0x9F, 0x8B..=0xBB] => {
            HANGULJAMO_CLASS_JONGSEONG
        }
        _ => HANGULJAMO_CLASS_NOT_HANGULJAMO,
    }
}

/// Class of the last character in `s`, which is `NOT_HANGULJAMO` if there is no such character.
fn hanguljamo_last_class(s: &[u8]) -> hanguljamo_class {
    match s {
        [.., a, b, c] => hanguljamo_get_class([*a, *b, *c]),
        _ => hanguljamo_class::HANGULJAMO_CLASS_NOT_HANGULJAMO,
    }
}

/// Can the character `ud` (the bytes of one UTF-8 character) combine with the end of `p_ud`?
fn hanguljamo_check_bytes(p_ud: &[u8], ud: &[u8]) -> hanguljamo_state {
    use hanguljamo_class::*;
    use hanguljamo_state::*;

    let Ok(ud) = <[u8; 3]>::try_from(ud) else {
        return HANGULJAMO_STATE_NOT_HANGULJAMO;
    };
    match hanguljamo_get_class(ud) {
        HANGULJAMO_CLASS_CHOSEONG => HANGULJAMO_STATE_CHOSEONG,
        HANGULJAMO_CLASS_JUNGSEONG if hanguljamo_last_class(p_ud) == HANGULJAMO_CLASS_CHOSEONG => {
            HANGULJAMO_STATE_COMPOSABLE
        }
        HANGULJAMO_CLASS_JONGSEONG if hanguljamo_last_class(p_ud) == HANGULJAMO_CLASS_JUNGSEONG => {
            HANGULJAMO_STATE_COMPOSABLE
        }
        HANGULJAMO_CLASS_JUNGSEONG | HANGULJAMO_CLASS_JONGSEONG => HANGULJAMO_STATE_NOT_COMPOSABLE,
        HANGULJAMO_CLASS_NOT_HANGULJAMO => HANGULJAMO_STATE_NOT_HANGULJAMO,
    }
}

/// Check if `ud` is a Hangul Jamo character and can combine with the last character of `p_ud`.
pub unsafe fn hanguljamo_check_state(
    p_ud: *const utf8_data,
    ud: *const utf8_data,
) -> hanguljamo_state {
    // SAFETY: both point to valid utf8_data (callers pass a grid cell's data and a character).
    unsafe { hanguljamo_check_bytes((*p_ud).initialized_slice(), (*ud).initialized_slice()) }
}

#[cfg(test)]
mod tests {
    use super::hanguljamo_state::*;
    use super::*;

    const CHO: &[u8] = "\u{1112}".as_bytes();
    const JUNG: &[u8] = "\u{1161}".as_bytes();
    const JONG: &[u8] = "\u{11AB}".as_bytes();

    #[test]
    fn regional_indicators_combine() {
        assert!(should_combine(0x1F1E6, 0x1F1FF));
        assert!(should_combine(0x1F1FF, 0x1F1E6));
        assert!(!should_combine(0x1F1E5, 0x1F1E6));
        assert!(!should_combine(0x1F1E6, 0x1F200));
        assert!(!should_combine('a' as wchar_t, 0x1F1E6));
    }

    #[test]
    fn regional_indicators_are_counted() {
        assert_eq!(utf8_regional_count("a".as_bytes()), 0);
        assert_eq!(utf8_regional_count("\u{1F1E6}".as_bytes()), 1);
        assert_eq!(utf8_regional_count("\u{1F1FF}\u{1F1E6}".as_bytes()), 2);
        assert_eq!(utf8_regional_count("\u{1F1E5}\u{1F200}x".as_bytes()), 0);
        // Cut in the middle of a character: not counted.
        assert_eq!(utf8_regional_count(&"\u{1F1E6}".as_bytes()[..3]), 0);
        assert_eq!(utf8_regional_count(&[]), 0);
    }

    #[test]
    fn a_pair_of_regional_indicators_does_not_take_a_third() {
        let one = "\u{1F1E6}".as_bytes();
        let pair = "\u{1F1E6}\u{1F1E7}".as_bytes();
        assert!(should_combine_data(0x1F1E6, 0x1F1E7, one, one));
        assert!(!should_combine_data(0x1F1E6, 0x1F1E7, pair, one));
        assert!(!should_combine_data(0x1F1E6, 0x1F1E7, one, pair));
        // Not indicators: the counts do not matter.
        assert!(should_combine_data(
            0x1F3FB,
            0x1F44D,
            "x".as_bytes(),
            "y".as_bytes()
        ));
    }

    #[test]
    fn skin_tone_follows_the_tone_as_with() {
        // As in upstream at this commit: "with" is the tone and "add" the base.
        assert!(should_combine(0x1F3FB, 0x1F44D));
        assert!(should_combine(0x1F3FF, 0x1F9DF));
        assert!(!should_combine(0x1F3FA, 0x1F44D));
        assert!(!should_combine(0x1F400, 0x1F44D));
        assert!(!should_combine(0x1F3FB, 0x1F44A));
        assert!(!should_combine(0x1F44D, 0x1F3FB));
        // U+1F483 takes a tone since upstream 1f2210a3; U+1F484 does not.
        assert!(should_combine(0x1F3FC, 0x1F483));
        assert!(!should_combine(0x1F3FC, 0x1F484));
    }

    #[test]
    fn hangul_filler() {
        let filler = utf8_data::new(*b"\xe3\x85\xa4", 3, 3, 2);
        let jamo = utf8_data::new(*b"\xe3\x85\xa5", 3, 3, 2);
        let a = utf8_data::new(*b"a", 1, 1, 1);
        // SAFETY: all point to valid utf8_data.
        unsafe {
            assert!(utf8_is_hangul_filler(&filler));
            assert!(!utf8_is_hangul_filler(&jamo));
            assert!(!utf8_is_hangul_filler(&a));
        }
    }

    #[test]
    fn choseong_always_starts() {
        for p in [&b""[..], b"a", CHO, JUNG, "\u{200d}".as_bytes()] {
            assert_eq!(hanguljamo_check_bytes(p, CHO), HANGULJAMO_STATE_CHOSEONG);
        }
        // The filler and the extended letters are leading consonants too.
        for ch in ['\u{115F}', '\u{1100}', '\u{A960}', '\u{A97C}', '\u{1113}'] {
            let mut b = [0; 4];
            let ud = ch.encode_utf8(&mut b).as_bytes();
            assert_eq!(
                hanguljamo_check_bytes(b"", ud),
                HANGULJAMO_STATE_CHOSEONG,
                "{ch}"
            );
        }
    }

    #[test]
    fn vowel_follows_a_choseong() {
        assert_eq!(
            hanguljamo_check_bytes(CHO, JUNG),
            HANGULJAMO_STATE_COMPOSABLE
        );
        // Only the last character counts: here after a "ha" (U+1112 U+1161).
        assert_eq!(
            hanguljamo_check_bytes("\u{1112}\u{1161}".as_bytes(), JUNG),
            HANGULJAMO_STATE_NOT_COMPOSABLE
        );
        for p in [&b""[..], b"a", b"ab", b"abc", JONG, "\u{1112}x".as_bytes()] {
            assert_eq!(
                hanguljamo_check_bytes(p, JUNG),
                HANGULJAMO_STATE_NOT_COMPOSABLE
            );
        }
    }

    #[test]
    fn final_consonant_follows_a_vowel() {
        assert_eq!(
            hanguljamo_check_bytes(JUNG, JONG),
            HANGULJAMO_STATE_COMPOSABLE
        );
        assert_eq!(
            hanguljamo_check_bytes("\u{1112}\u{1161}".as_bytes(), JONG),
            HANGULJAMO_STATE_COMPOSABLE
        );
        for p in [&b""[..], b"a", CHO, JONG] {
            assert_eq!(
                hanguljamo_check_bytes(p, JONG),
                HANGULJAMO_STATE_NOT_COMPOSABLE
            );
        }
    }

    #[test]
    fn range_edges() {
        let class = |c: char| {
            let mut b = [0; 4];
            hanguljamo_check_bytes(b"", c.encode_utf8(&mut b).as_bytes())
        };
        // U+10FF and U+1200 are not Hangul Jamo, U+1100 and U+11FF are.
        assert_eq!(class('\u{10FF}'), HANGULJAMO_STATE_NOT_HANGULJAMO);
        assert_eq!(class('\u{1200}'), HANGULJAMO_STATE_NOT_HANGULJAMO);
        assert_eq!(class('\u{11FF}'), HANGULJAMO_STATE_NOT_COMPOSABLE);
        // U+D7B0 - U+D7C6 and U+D7CB - U+D7FB, with gaps between and after.
        assert_eq!(class('\u{D7AF}'), HANGULJAMO_STATE_NOT_HANGULJAMO);
        assert_eq!(class('\u{D7B0}'), HANGULJAMO_STATE_NOT_COMPOSABLE);
        assert_eq!(class('\u{D7C6}'), HANGULJAMO_STATE_NOT_COMPOSABLE);
        assert_eq!(class('\u{D7C7}'), HANGULJAMO_STATE_NOT_HANGULJAMO);
        assert_eq!(class('\u{D7CB}'), HANGULJAMO_STATE_NOT_COMPOSABLE);
        assert_eq!(class('\u{D7FB}'), HANGULJAMO_STATE_NOT_COMPOSABLE);
        assert_eq!(class('\u{D7FC}'), HANGULJAMO_STATE_NOT_HANGULJAMO);
        // A precomposed syllable and ASCII are not Jamo; nor is a one byte or a 4 byte character.
        assert_eq!(class('\u{D55C}'), HANGULJAMO_STATE_NOT_HANGULJAMO);
        assert_eq!(class('a'), HANGULJAMO_STATE_NOT_HANGULJAMO);
        assert_eq!(class('\u{1F600}'), HANGULJAMO_STATE_NOT_HANGULJAMO);
    }

    #[test]
    fn through_utf8_data() {
        let cho = utf8_data::new(*b"\xe1\x84\x92", 3, 3, 2);
        let jung = utf8_data::new(*b"\xe1\x85\xa1", 3, 3, 0);
        let a = utf8_data::new(*b"a", 1, 1, 1);
        // SAFETY: all point to valid utf8_data.
        unsafe {
            assert_eq!(hanguljamo_check_state(&a, &cho), HANGULJAMO_STATE_CHOSEONG);
            assert_eq!(
                hanguljamo_check_state(&cho, &jung),
                HANGULJAMO_STATE_COMPOSABLE
            );
            assert_eq!(
                hanguljamo_check_state(&a, &jung),
                HANGULJAMO_STATE_NOT_COMPOSABLE
            );
            assert_eq!(
                hanguljamo_check_state(&cho, &a),
                HANGULJAMO_STATE_NOT_HANGULJAMO
            );
        }
    }
}
