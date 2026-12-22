// Copyright (c) 2019 Nicholas Marriott <nicholas.marriott@gmail.com>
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
#![forbid(unsafe_code)]

use core::ffi::c_int;

use crate::libc::Regex;
use crate::*;

/// The text of a match that is not empty, or nothing.
fn regsub_group(text: &[u8], m: regmatch_t) -> &[u8] {
    let (Ok(start), Ok(end)) = (usize::try_from(m.rm_so), usize::try_from(m.rm_eo)) else {
        return &[];
    };
    text.get(start..end).unwrap_or_default()
}

/// Add the replacement to `buf`: `\0` to `\9` are the match and its groups, `text` is the text
/// that the positions in `m` are for. A backslash before another byte is dropped. A digit of a
/// group that is empty or is not there stays.
fn regsub_expand(buf: &mut Vec<u8>, with: &[u8], text: &[u8], m: &[regmatch_t]) {
    let mut i = 0;
    while let Some(&c) = with.get(i) {
        if c == b'\\'
            && let Some(&d) = with.get(i + 1)
        {
            i += 1;
            if d.is_ascii_digit()
                && let Some(group) = m.get(usize::from(d - b'0'))
                && group.rm_so != group.rm_eo
            {
                buf.extend_from_slice(regsub_group(text, *group));
                i += 1;
                continue;
            }
        }
        buf.push(with[i]);
        i += 1;
    }
}

/// Replace the matches of the expression in the text. The three end at their first NUL. The result
/// is None if the expression does not compile.
pub fn regsub(pattern: &[u8], with: &[u8], text: &[u8], flags: c_int) -> Option<Vec<u8>> {
    let (pattern, with, text) = (until_nul(pattern), until_nul(with), until_nul(text));

    if text.is_empty() {
        return Some(Vec::new());
    }
    if pattern.is_empty() {
        return Some(text.to_vec());
    }
    let re = Regex::new(&CString::new(pattern).ok()?, flags)?;

    // The text as a C string, because the search goes on from the middle of it.
    let mut c_text = text.to_vec();
    c_text.push(b'\0');

    let mut buf = Vec::new();
    // A match of `^` at a later position is none, so a first match that is empty is expanded.
    let mut empty = pattern.first() == Some(&b'^');
    let (mut start, mut last, end) = (0, 0, text.len());

    while start <= end {
        // Only the start of the text may match ^.
        let eflags = if start == 0 { 0 } else { REG_NOTBOL };
        let Some(m) = re.exec_flags(&c_text[start..], eflags) else {
            buf.extend_from_slice(text.get(last..end).unwrap_or_default());
            break;
        };
        // The positions are in the text from `start` on, and they are not negative for the match.
        let so = usize::try_from(m[0].rm_so).unwrap_or_default();
        let eo = usize::try_from(m[0].rm_eo).unwrap_or_default();

        // Append any text not part of this match (from the end of the last match).
        buf.extend_from_slice(text.get(last..start + so).unwrap_or_default());

        // If the last match was empty and this one isn't (it is either later or has matched
        // text), expand this match. If it is empty, move on one character and try again from there.
        if empty || start + so != last || so != eo {
            regsub_expand(&mut buf, with, &text[start..], &m);
            last = start + eo;
            start += eo;
            empty = false;
        } else {
            last = start + eo;
            start += eo + 1;
            empty = true;
        }
    }
    Some(buf)
}

#[cfg(test)]
mod tests {
    use super::*;

    const EXT: c_int = REG_EXTENDED;

    fn sub(pattern: &str, with: &str, text: &str, flags: c_int) -> Option<String> {
        regsub(pattern.as_bytes(), with.as_bytes(), text.as_bytes(), flags)
            .map(|result| String::from_utf8_lossy(&result).into_owned())
    }

    #[test]
    fn replace_every_match() {
        assert_eq!(sub("b", "X", "abcb", EXT).as_deref(), Some("aXcX"));
        assert_eq!(sub("a|c", "-", "abcabc", EXT).as_deref(), Some("-b--b-"));
        assert_eq!(sub("b+", "[\\0]", "abbc", EXT).as_deref(), Some("a[bb]c"));
        assert_eq!(sub("B", "X", "abc", EXT).as_deref(), Some("abc"));
        assert_eq!(
            sub("B", "X", "abc", EXT | REG_ICASE).as_deref(),
            Some("aXc")
        );
    }

    #[test]
    fn groups_in_the_replacement() {
        assert_eq!(
            sub("(a)(b)", "\\2\\1", "xaby", EXT).as_deref(),
            Some("xbay")
        );
        // A group that did not take part, and a group that does not exist, give nothing and the
        // digit stays.
        assert_eq!(
            sub("(a)|(b)", "<\\1\\2>", "ab", EXT).as_deref(),
            Some("<a2><1b>")
        );
        assert_eq!(sub("(a)", "\\5", "a", EXT).as_deref(), Some("5"));
    }

    #[test]
    fn backslash_in_the_replacement() {
        // A backslash and a character that is not a digit: the backslash goes.
        assert_eq!(sub("b", "\\x", "abc", EXT).as_deref(), Some("axc"));
        assert_eq!(sub("b", "\\\\", "abc", EXT).as_deref(), Some("a\\c"));
        // A backslash at the end stays.
        assert_eq!(sub("b", "\\", "abc", EXT).as_deref(), Some("a\\c"));
    }

    #[test]
    fn anchored_pattern_replaces_the_first_match_only() {
        assert_eq!(sub("^a", "X", "aaa", EXT).as_deref(), Some("Xaa"));
        assert_eq!(sub("^", "> ", "abc", EXT).as_deref(), Some("> abc"));
        assert_eq!(sub("^z", "X", "abc", EXT).as_deref(), Some("abc"));
        // ^ in a group or after | is at the start of the text only, and the other branches go on.
        assert_eq!(sub("(^a)", "X", "aaa", EXT).as_deref(), Some("Xaa"));
        assert_eq!(sub("^a|c", "X", "aacac", EXT).as_deref(), Some("XaXaX"));
        // As in C, an empty match of a pattern that does not start with ^ is skipped at the start.
        assert_eq!(sub("(^)", ">", "abc", EXT).as_deref(), Some("abc"));
    }

    #[test]
    fn empty_matches_step_on_one_character() {
        assert_eq!(sub("x*", "-", "abc", EXT).as_deref(), Some("a-b-c-"));
        assert_eq!(sub("x*", "-", "axxb", EXT).as_deref(), Some("a-b-"));
        assert_eq!(sub("$", "!", "abc", EXT).as_deref(), Some("abc!"));
    }

    #[test]
    fn edge_inputs() {
        assert_eq!(sub("a", "b", "", EXT).as_deref(), Some(""));
        assert_eq!(sub("", "b", "abc", EXT).as_deref(), Some("abc"));
        assert_eq!(sub("(", "b", "abc", EXT), None);
        assert_eq!(sub("a", "b", "aaa", EXT).as_deref(), Some("bbb"));
    }

    #[test]
    fn the_three_strings_end_at_their_first_nul() {
        assert_eq!(
            regsub(b"b\0c", b"X\0Y", b"abc\0b", EXT),
            Some(b"aXc".to_vec())
        );
    }

    // The pattern, the replacement and the text come from the user: no input makes regsub panic.
    #[test]
    fn random_input_does_not_panic() {
        const PIECES: [&str; 22] = [
            "a", "b", "x", "*", "+", "?", "|", "(", ")", "[", "]", "^", "$", ".", "\\", "{", "1",
            ",", "\\1", "\\0", "\\9", " ",
        ];
        let mut seed: u64 = 0x2545_f491_4f6c_dd1d;
        let mut next = || {
            seed ^= seed << 13;
            seed ^= seed >> 7;
            seed ^= seed << 17;
            seed
        };
        let mut make = |most: u64| {
            let mut s = String::new();
            for _ in 0..next() % most {
                s.push_str(PIECES[(next() % PIECES.len() as u64) as usize]);
            }
            s
        };
        for _ in 0..20000 {
            let (pattern, with, text) = (make(8), make(6), make(10));
            for flags in [EXT, EXT | REG_ICASE] {
                _ = sub(&pattern, &with, &text, flags);
            }
        }
    }
}
