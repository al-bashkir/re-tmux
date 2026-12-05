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
// OUT OF OR IN CONNECTION WITH THE USE OR PERFORMANCE OF THIS SOFTWARE.
use core::ffi::c_int;

use xmalloc::xrealloc_;

use crate::libc::{memcpy, regcomp, regex_t, regexec, regfree, regmatch_t, strlen};
use crate::*;

unsafe fn regsub_copy(
    buf: *mut *mut u8,
    len: *mut isize,
    text: *const u8,
    start: usize,
    end: usize,
) {
    let add: usize = end - start;
    unsafe {
        *buf = xrealloc_(*buf, (*len) as usize + add + 1).as_ptr();
        memcpy((*buf).add(*len as usize) as _, text.add(start) as _, add);
        (*len) += add as isize;
    }
}

pub unsafe fn regsub_expand(
    buf: *mut *mut u8,
    len: *mut isize,
    with: *const u8,
    text: *const u8,
    m: *mut regmatch_t,
    n: c_uint,
) {
    unsafe {
        let mut cp = with;
        while *cp != b'\0' {
            if *cp == b'\\' && *cp.add(1) != b'\0' {
                cp = cp.add(1);
                if *cp >= b'0' as _ && *cp <= b'9' as _ {
                    let i = (*cp - b'0') as u32;
                    if i < n && (*m.add(i as _)).rm_so != (*m.add(i as _)).rm_eo {
                        regsub_copy(
                            buf,
                            len,
                            text,
                            (*m.add(i as _)).rm_so as usize,
                            (*m.add(i as _)).rm_eo as usize,
                        );
                        // Skip the digit as well (the for loop of C does it).
                        cp = cp.add(1);
                        continue;
                    }
                }
            }
            *buf = xrealloc_(*buf, (*len) as usize + 2).as_ptr();
            *(*buf).add((*len) as usize) = *cp;
            (*len) += 1;

            cp = cp.add(1);
        }
    }
}

pub unsafe fn regsub(
    pattern: *const u8,
    with: *const u8,
    text: *const u8,
    flags: c_int,
) -> *mut u8 {
    unsafe {
        let mut r: regex_t = zeroed();
        let mut m: [regmatch_t; 10] = zeroed(); // TODO can use uninit
        let mut len: isize = 0;
        let mut empty = 0;
        let mut buf = null_mut();

        if *text == b'\0' {
            return xstrdup(c!("")).cast().as_ptr();
        }
        if *pattern == b'\0' {
            return xstrdup(text).as_ptr();
        }
        if regcomp(&raw mut r, pattern, flags) != 0 {
            return null_mut();
        }

        let mut start: isize = 0;
        let mut last: isize = 0;
        let end: isize = strlen(text) as _;

        while start <= end {
            if regexec(
                &raw mut r,
                text.add(start as _) as _,
                m.len(),
                m.as_mut_ptr(),
                0,
            ) != 0
            {
                regsub_copy(
                    &raw mut buf,
                    &raw mut len,
                    text,
                    start as usize,
                    end as usize,
                );
                break;
            }

            // Append any text not part of this match (from the end of the
            // last match).
            regsub_copy(
                &raw mut buf,
                &raw mut len,
                text,
                last as usize,
                (m[0].rm_so as isize + start) as usize,
            );

            // For anchored patterns, replace the first match only.
            if *pattern == b'^' {
                regsub_expand(
                    &raw mut buf,
                    &raw mut len,
                    with,
                    text.offset(start),
                    m.as_mut_ptr(),
                    m.len() as u32,
                );
                last = start + m[0].rm_eo as isize;
                regsub_copy(
                    &raw mut buf,
                    &raw mut len,
                    text,
                    last as usize,
                    end as usize,
                );
                break;
            }

            // If the last match was empty and this one isn't (it is either
            // later or has matched text), expand this match. If it is
            // empty, move on one character and try again from there.
            if empty != 0 || start + m[0].rm_so as isize != last || m[0].rm_so != m[0].rm_eo {
                regsub_expand(
                    &raw mut buf,
                    &raw mut len,
                    with,
                    text.offset(start),
                    m.as_mut_ptr(),
                    m.len() as u32,
                );

                last = start + m[0].rm_eo as isize;
                start += m[0].rm_eo as isize;
                empty = 0;
            } else {
                last = start + m[0].rm_eo as isize;
                start += (m[0].rm_eo + 1) as isize;
                empty = 1;
            }
        }
        *buf.offset(len) = b'\0' as _;

        regfree(&raw mut r);
        buf
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const EXT: c_int = REG_EXTENDED;

    fn sub(pattern: &str, with: &str, text: &str, flags: c_int) -> Option<String> {
        let (pattern, with, text) = (
            CString::new(pattern).unwrap(),
            CString::new(with).unwrap(),
            CString::new(text).unwrap(),
        );
        // SAFETY: the three are C strings.
        let result = unsafe {
            regsub(
                pattern.as_ptr().cast(),
                with.as_ptr().cast(),
                text.as_ptr().cast(),
                flags,
            )
        };
        if result.is_null() {
            return None;
        }
        // SAFETY: the result is a C string that the caller frees.
        unsafe {
            let s = CStr::from_ptr(result.cast()).to_string_lossy().into_owned();
            free_(result);
            Some(s)
        }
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
}
