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
#![forbid(unsafe_code)]

use crate::{
    UTF8_INDIC_CONSONANTS, UTF8_INDIC_EXTENDS, UTF8_INDIC_SPACING_MARKS, UTF8_SIZE,
    unicode_cluster_width, utf8_data, utf8_get_cluster_width, utf8_in_ranges, utf8_next_codepoint,
    utf8_read, utf8_towc, wchar_t,
};

fn is_indic_consonant(wc: wchar_t) -> bool {
    utf8_in_ranges(wc, UTF8_INDIC_CONSONANTS)
}

/// Is this an Indic extend (`Indic_Conjunct_Break=Extend`)?
fn is_indic_extend(wc: wchar_t) -> bool {
    utf8_in_ranges(wc, UTF8_INDIC_EXTENDS)
}

fn is_indic_spacing_mark(wc: wchar_t) -> bool {
    utf8_in_ranges(wc, UTF8_INDIC_SPACING_MARKS)
}

/// Is this an Indic linker (`Indic_Conjunct_Break=Linker`): the virama of Devanagari, Bengali,
/// Gujarati, Oriya, Telugu or Malayalam?
fn is_indic_linker(wc: wchar_t) -> bool {
    matches!(wc, 0x094D | 0x09CD | 0x0ACD | 0x0B4D | 0x0C4D | 0x0D4D)
}

/// The first code point of the character if it is in U+0900 to U+0D7F.
fn first_indic(ud: &utf8_data) -> Option<wchar_t> {
    match ud.initialized_slice() {
        [0xe0, 0xa4..=0xb5, _, ..] => utf8_next_codepoint(ud, &mut 0),
        _ => None,
    }
}

/// Does the character start with an Indic base character?
fn is_indic_letter(ud: &utf8_data) -> bool {
    first_indic(ud).is_some_and(|wc| {
        !is_indic_linker(wc) && !is_indic_extend(wc) && !is_indic_spacing_mark(wc)
    })
}

/// Is there a consonant and a linker in `last` before the consonant `wc` (UAX #29 rule `GB9c`)?
fn is_indic_conjunct(last: &utf8_data, wc: wchar_t) -> bool {
    let mut offset = 0;
    if !is_indic_consonant(wc)
        || !utf8_next_codepoint(last, &mut offset).is_some_and(is_indic_consonant)
    {
        return false;
    }
    let mut linked = false;
    while offset < last.initialized_slice().len() {
        let Some(wc) = utf8_next_codepoint(last, &mut offset) else {
            return false;
        };
        if is_indic_consonant(wc) {
            if !linked {
                return false;
            }
            linked = false;
        } else if is_indic_linker(wc) {
            linked = true;
        } else if !is_indic_extend(wc) {
            return false;
        }
    }
    linked
}

/// Could this character start an Indic cluster?
pub fn utf8_starts_cluster(ud: &utf8_data) -> bool {
    utf8_get_cluster_width() != unicode_cluster_width::UNICODE_CLUSTER_SEPARATE
        && is_indic_letter(ud)
}

/// Join the next character `ud` to the cell `last`? The first code point of `ud` decides. Gives the
/// width of the joined cell.
pub fn utf8_join(last: &utf8_data, ud: &utf8_data) -> Option<u8> {
    let mode = utf8_get_cluster_width();
    if mode == unicode_cluster_width::UNICODE_CLUSTER_SEPARATE {
        return None;
    }
    let wc = first_indic(ud)?;
    if !is_indic_conjunct(last, wc) && !(is_indic_spacing_mark(wc) && is_indic_letter(last)) {
        return None;
    }
    let wide = mode == unicode_cluster_width::UNICODE_CLUSTER_WIDE;
    Some(if last.width == 1 && wide {
        2
    } else {
        last.width
    })
}

/// How many of the items share the first cell, and the width of that cell. No item of no size is
/// taken.
pub fn utf8_cellwidth(items: &[utf8_data]) -> (usize, u32) {
    let Some(&first) = items.first().filter(|ud| ud.size != 0) else {
        return (0, 0);
    };
    let mut cell = first;
    if items.len() == 1 || !utf8_starts_cluster(&cell) {
        return (1, u32::from(cell.width));
    }
    let mut width = cell.width;
    let mut used = 1;
    while let Some(next) = items.get(used).filter(|ud| ud.size != 0) {
        let (start, size) = (usize::from(cell.size), usize::from(next.size));
        if start + size > UTF8_SIZE {
            break;
        }
        match utf8_join(&cell, next) {
            Some(joined) => width = joined,
            None if next.width != 0 || utf8_is_vs(next) => break,
            None => (),
        }
        cell.data[start..start + size].copy_from_slice(next.initialized_slice());
        cell.size += next.size;
        cell.have = cell.size;
        cell.width = width;
        used += 1;
    }
    (used, u32::from(width))
}

/// Add to `ud` the characters at the start of `s` that share its cell. Gives the bytes of `s` that
/// are used: they are more than the bytes added if a character of no width does not fit.
pub fn utf8_join_cluster(ud: &mut utf8_data, s: &[u8]) -> usize {
    if !utf8_starts_cluster(ud) {
        return 0;
    }
    let mut used = 0;
    let mut at = 0;
    while let Some((next, len)) = utf8_read(s.get(at..).unwrap_or_default()) {
        at += len;
        let joined = utf8_join(ud, &next);
        let width = match joined {
            Some(width) => width,
            None if next.width != 0 || utf8_is_vs(&next) => break,
            None => ud.width,
        };
        let (start, size) = (usize::from(ud.size), usize::from(next.size));
        if start + size > UTF8_SIZE {
            if joined.is_some() {
                break;
            }
            used = at;
            continue;
        }
        ud.data[start..start + size].copy_from_slice(next.initialized_slice());
        ud.size += next.size;
        ud.have = ud.size;
        ud.width = width;
        used = at;
    }
    used
}

/// Does the character end with a zero width joiner (U+200D)?
pub fn utf8_has_zwj(ud: &utf8_data) -> bool {
    ud.initialized_slice().ends_with("\u{200d}".as_bytes())
}

/// Is the character a zero width joiner (U+200D)?
pub fn utf8_is_zwj(ud: &utf8_data) -> bool {
    ud.initialized_slice() == "\u{200d}".as_bytes()
}

/// Is the character a variation selector 16 (U+FE0F)?
pub fn utf8_is_vs(ud: &utf8_data) -> bool {
    ud.initialized_slice() == "\u{fe0f}".as_bytes()
}

/// Is this Hangul filler U+3164?
pub fn utf8_is_hangul_filler(ud: &utf8_data) -> bool {
    ud.initialized_slice() == "\u{3164}".as_bytes()
}

/// Should the character `add` combine with the character `with`?
fn should_combine(with: wchar_t, add: wchar_t) -> bool {
    // Regional indicators.
    if matches!(with, 0x1F1E6..=0x1F1FF) && matches!(add, 0x1F1E6..=0x1F1FF) {
        return true;
    }

    // Emoji modifier bases, with a skin tone modifier.
    matches!(add, 0x261D
        | 0x26F9
        | 0x270A..=0x270D
        | 0x1F385
        | 0x1F3C2..=0x1F3C4
        | 0x1F3C7
        | 0x1F3CA..=0x1F3CC
        | 0x1F442..=0x1F443
        | 0x1F446..=0x1F450
        | 0x1F466..=0x1F478
        | 0x1F47C
        | 0x1F481..=0x1F483
        | 0x1F485..=0x1F487
        | 0x1F48F
        | 0x1F491
        | 0x1F4AA
        | 0x1F574..=0x1F575
        | 0x1F57A
        | 0x1F590
        | 0x1F595..=0x1F596
        | 0x1F645..=0x1F647
        | 0x1F64B..=0x1F64F
        | 0x1F6A3
        | 0x1F6B4..=0x1F6B6
        | 0x1F6C0
        | 0x1F6CC
        | 0x1F90C
        | 0x1F90F
        | 0x1F918..=0x1F91F
        | 0x1F926
        | 0x1F930..=0x1F939
        | 0x1F93C..=0x1F93E
        | 0x1F977
        | 0x1F9B5..=0x1F9B6
        | 0x1F9B8..=0x1F9B9
        | 0x1F9BB
        | 0x1F9CD..=0x1F9CF
        | 0x1F9D1..=0x1F9DD
        | 0x1FAC3..=0x1FAC5
        | 0x1FAF0..=0x1FAFA)
        && matches!(with, 0x1F3FB..=0x1F3FF)
}

/// Count the regional indicator characters (U+1F1E6 to U+1F1FF) in UTF-8 bytes.
fn utf8_regional_count(data: &[u8]) -> usize {
    data.windows(4)
        .filter(|w| w[0] == 0xf0 && w[1] == 0x9f && w[2] == 0x87 && (0xa6..=0xbf).contains(&w[3]))
        .count()
}

/// Should these two characters combine?
pub fn utf8_should_combine(with: &utf8_data, add: &utf8_data) -> bool {
    // Only a regional indicator or a skin tone modifier can match: check the bytes before the
    // conversion.
    if !matches!(with.initialized_slice(), [0xf0, 0x9f, 0x87 | 0x8f, _, ..]) {
        return false;
    }
    let Some(w) = utf8_towc(with) else {
        return false;
    };
    let Some(a) = utf8_towc(add) else {
        return false;
    };
    should_combine_data(w, a, with.initialized_slice(), add.initialized_slice())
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
pub fn hanguljamo_check_state(p_ud: &utf8_data, ud: &utf8_data) -> hanguljamo_state {
    hanguljamo_check_bytes(p_ud.initialized_slice(), ud.initialized_slice())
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
        assert!(should_combine(0x1F3FF, 0x1F9DD));
        assert!(!should_combine(0x1F3FF, 0x1F9DF));
        assert!(!should_combine(0x1F3FA, 0x1F44D));
        assert!(!should_combine(0x1F400, 0x1F44D));
        assert!(!should_combine(0x1F3FB, 0x1F451));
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
        assert!(utf8_is_hangul_filler(&filler));
        assert!(!utf8_is_hangul_filler(&jamo));
        assert!(!utf8_is_hangul_filler(&a));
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

    /// A variation selector ends the cluster in a text and in a prompt, whatever its width is.
    /// Another character of no width joins.
    #[test]
    fn a_variation_selector_does_not_join_a_cluster() {
        crate::libc::set_utf8_locale();
        crate::utf8_update_width_cache(&[], false, unicode_cluster_width::UNICODE_CLUSTER_WIDE);
        let ka = utf8_data::new(*"\u{915}".as_bytes().first_chunk::<3>().unwrap(), 3, 3, 1);
        let nukta = utf8_data::new(*"\u{93c}".as_bytes().first_chunk::<3>().unwrap(), 3, 3, 0);
        for width in [0, 1] {
            let vs = utf8_data::new(*b"\xef\xb8\x8f", 3, 3, width);
            assert_eq!(utf8_cellwidth(&[ka, vs]), (1, 1), "width {width}");
            assert_eq!(utf8_cellwidth(&[ka, nukta, vs]), (2, 1), "width {width}");
        }
        let mut cell = ka;
        assert_eq!(utf8_join_cluster(&mut cell, "\u{fe0f}".as_bytes()), 0);
        let mut cell = ka;
        assert_eq!(
            utf8_join_cluster(&mut cell, "\u{93c}\u{fe0f}".as_bytes()),
            3
        );
        assert_eq!(cell.initialized_slice(), "\u{915}\u{93c}".as_bytes());
    }

    #[test]
    fn zwj_and_variation_selector() {
        let zwj = utf8_data::new(*b"\xe2\x80\x8d", 3, 3, 0);
        let vs = utf8_data::new(*b"\xef\xb8\x8f", 3, 3, 0);
        let a = utf8_data::new(*b"a", 1, 1, 1);
        let a_zwj = utf8_data::new(*b"a\xe2\x80\x8d", 4, 4, 1);
        let empty = utf8_data::new(*b"", 0, 0, 0);
        assert!(utf8_is_zwj(&zwj) && !utf8_is_zwj(&vs) && !utf8_is_zwj(&a_zwj));
        assert!(utf8_is_vs(&vs) && !utf8_is_vs(&zwj) && !utf8_is_vs(&a));
        assert!(utf8_has_zwj(&zwj) && utf8_has_zwj(&a_zwj));
        assert!(!utf8_has_zwj(&a) && !utf8_has_zwj(&vs) && !utf8_has_zwj(&empty));
    }
}
