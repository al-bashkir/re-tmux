// Copyright (c) 1989, 1993
// The Regents of the University of California.  All rights reserved.
//
// Redistribution and use in source and binary forms, with or without
// modification, are permitted provided that the following conditions
// are met:
// 1. Redistributions of source code must retain the above copyright
//    notice, this list of conditions and the following disclaimer.
// 2. Redistributions in binary form must reproduce the above copyright
//    notice, this list of conditions and the following disclaimer in the
//    documentation and/or other materials provided with the distribution.
// 3. Neither the name of the University nor the names of its contributors
//    may be used to endorse or promote products derived from this software
//    without specific prior written permission.
//
// THIS SOFTWARE IS PROVIDED BY THE REGENTS AND CONTRIBUTORS ``AS IS'' AND
// ANY EXPRESS OR IMPLIED WARRANTIES, INCLUDING, BUT NOT LIMITED TO, THE
// IMPLIED WARRANTIES OF MERCHANTABILITY AND FITNESS FOR A PARTICULAR PURPOSE
// ARE DISCLAIMED.  IN NO EVENT SHALL THE REGENTS OR CONTRIBUTORS BE LIABLE
// FOR ANY DIRECT, INDIRECT, INCIDENTAL, SPECIAL, EXEMPLARY, OR CONSEQUENTIAL
// DAMAGES (INCLUDING, BUT NOT LIMITED TO, PROCUREMENT OF SUBSTITUTE GOODS
// OR SERVICES; LOSS OF USE, DATA, OR PROFITS; OR BUSINESS INTERRUPTION)
// HOWEVER CAUSED AND ON ANY THEORY OF LIABILITY, WHETHER IN CONTRACT, STRICT
// LIABILITY, OR TORT (INCLUDING NEGLIGENCE OR OTHERWISE) ARISING IN ANY WAY
// OUT OF THE USE OF THIS SOFTWARE, EVEN IF ADVISED OF THE POSSIBILITY OF
// SUCH DAMAGE.
#![forbid(unsafe_code)]

use core::ffi::c_int;

// documentation from vis(3bsd)
bitflags::bitflags! {
    #[repr(transparent)]
    #[derive(Copy, Clone, Eq, PartialEq)]
    pub(crate) struct vis_flags: i32 {
        /// Use a three digit octal sequence. The form is '\ddd' where each 'd' represents an octal
        /// digit. Without it, control characters are written as '\^C' and 8-bit ones as 'M-C'.
        const VIS_OCTAL   = 0x0001;

        /// Use C-style backslash sequences to represent standard non-printable characters.
        /// The following sequences are used to represent the indicated characters:
        /// \a - BEL (007)
        /// \b - BS  (010)
        /// \t - HT  (011)
        /// \n - NL  (012)
        /// \v - VT  (013)
        /// \f - NP  (014)
        /// \r - CR  (015)
        /// \s - SP  (040)
        /// \0 - NUL (000)
        const VIS_CSTYLE  = 0x0002;

        /// encode tab
        const VIS_TAB     = 0x0008;

        /// do not encode backspace, bell and carriage return
        const VIS_SAFE    = 0x0020;

        /// encode newline
        const VIS_NL      = 0x0010;

        /// inhibit the doubling of backslashes and the backslash before the default format
        /// (that is, control characters are represented by ‘^C’ and meta characters as ‘M-C’).
        /// with this flag set, the encoding is ambiguous and non-invertible.
        const VIS_NOSLASH = 0x0040;

        /// encode double quote
        const VIS_DQ      = 0x0200;
    }
}

/// Append to `dst` the string that represents the character `c`. If `c` needs no encoding, it is
/// copied unaltered.
pub fn vis__(dst: &mut Vec<u8>, c: c_int, flag: vis_flags, nextc: c_int) {
    let (buf, len) = encode(c as u8, flag, nextc as u8);
    dst.extend_from_slice(&buf[..len]);
}

/// The encoding of one byte: up to four bytes and their count.
fn encode(c: u8, flag: vis_flags, nextc: u8) -> ([u8; 4], usize) {
    let has = |f: vis_flags| flag.intersects(f);
    let cstyle = |ch: u8| ([b'\\', ch, 0, 0], 2);

    match c {
        b'\\' if !has(vis_flags::VIS_NOSLASH) => return cstyle(b'\\'),
        b'"' if has(vis_flags::VIS_DQ) => return cstyle(b'"'),
        b'\t' if !has(vis_flags::VIS_TAB) => return ([c, 0, 0, 0], 1),
        b'\n' if !has(vis_flags::VIS_NL) => return ([c, 0, 0, 0], 1),
        7 | 8 | 13 if has(vis_flags::VIS_SAFE) => return ([c, 0, 0, 0], 1),
        32..127 => return ([c, 0, 0, 0], 1),
        _ => (),
    }

    if has(vis_flags::VIS_CSTYLE) {
        match c {
            b'\0' if !matches!(nextc, b'0'..=b'7') => return cstyle(b'0'),
            7 => return cstyle(b'a'),
            8 => return cstyle(b'b'),
            b'\t' => return cstyle(b't'),
            b'\n' => return cstyle(b'n'),
            11 => return cstyle(b'v'),
            12 => return cstyle(b'f'),
            13 => return cstyle(b'r'),
            _ => (),
        }
    }

    if has(vis_flags::VIS_OCTAL) {
        return ([b'\\', b'0' + c / 64, b'0' + (c / 8) % 8, b'0' + c % 8], 4);
    }

    // The default form: \^C for control characters, \M-C or \M-^C for 8-bit ones.
    let mut out = [0u8; 4];
    let mut n = 0;
    let mut put = |b: u8| {
        out[n] = b;
        n += 1;
    };
    if !has(vis_flags::VIS_NOSLASH) {
        put(b'\\');
    }
    if c & 0x80 != 0 {
        put(b'M');
    }
    match c & 0x7f {
        0x7f => {
            put(b'^');
            put(b'?');
        }
        d if d < 32 => {
            put(b'^');
            put(d + b'@');
        }
        d => {
            put(b'-');
            put(d);
        }
    }
    (out, n)
}

/// Encode `src` (up to its first NUL) into `dst` as `vis` does, and end it with a NUL.
/// As OpenBSD `strnvis`: it writes at most `dst.len() - 1` bytes, and it does not write a part
/// of an encoded character. Returns the number of bytes written, without the NUL.
pub fn strnvis(dst: &mut [u8], src: &[u8], flag: vis_flags) -> usize {
    let Some(end) = dst.len().checked_sub(1) else {
        return 0;
    };
    let mut n = 0;
    for (i, &c) in src.iter().enumerate().take_while(|&(_, &c)| c != 0) {
        let (buf, len) = encode(c, flag, src.get(i + 1).copied().unwrap_or(0));
        if n + len > end {
            break;
        }
        dst[n..n + len].copy_from_slice(&buf[..len]);
        n += len;
    }
    dst[n] = 0;
    n
}

#[cfg(test)]
mod test {
    use super::*;

    fn enc(c: u8, flag: vis_flags) -> String {
        let mut v = Vec::new();
        vis__(&mut v, c as i32, flag, 0);
        String::from_utf8(v).unwrap()
    }

    #[test]
    fn default_form_and_safe() {
        let safe = vis_flags::VIS_SAFE | vis_flags::VIS_NOSLASH;
        assert_eq!(enc(0x1b, safe), "^[");
        assert_eq!(enc(0x7f, safe), "^?");
        assert_eq!(enc(0x00, safe), "^@");
        assert_eq!(enc(0x0b, safe), "^K");
        assert_eq!(enc(0x80, safe), "M^@");
        assert_eq!(enc(0xe4, safe), "M-d");
        assert_eq!(enc(b'\\', safe), "\\");
        // Bell, backspace, carriage return, tab and newline are safe.
        for c in [7, 8, 9, 10, 13] {
            assert_eq!(enc(c, safe), (c as char).to_string());
        }
        // Without VIS_NOSLASH the encoding has a backslash.
        assert_eq!(enc(0x1b, vis_flags::VIS_SAFE), "\\^[");
        assert_eq!(enc(b'\\', vis_flags::VIS_SAFE), "\\\\");
        assert_eq!(enc(0x07, vis_flags::empty()), "\\^G");
    }

    #[test]
    fn strnvis_limit() {
        let f =
            vis_flags::VIS_OCTAL | vis_flags::VIS_CSTYLE | vis_flags::VIS_TAB | vis_flags::VIS_NL;
        let run = |dlen: usize, src: &[u8]| {
            let mut dst = vec![0xaa; dlen + 1];
            let n = strnvis(&mut dst[..dlen], src, f);
            // The byte after the buffer is not written.
            assert_eq!(dst[dlen], 0xaa);
            let end = dst.iter().position(|&b| b == 0).unwrap();
            assert_eq!(n, end);
            dst.truncate(end);
            dst
        };
        // It writes at most dlen - 1 bytes and a NUL.
        assert_eq!(run(128, &[b'a'; 200]), vec![b'a'; 127]);
        assert_eq!(run(4, b"abcdef"), b"abc");
        assert_eq!(run(6, b"ab"), b"ab");
        // It stops at the first NUL of the input.
        assert_eq!(run(8, b"ab\0cd"), b"ab");
        // It does not write a part of an encoded character: "\033" has 4 bytes.
        assert_eq!(run(5, b"a\x1bb"), b"a");
        assert_eq!(run(6, b"a\x1bb"), b"a\\033");
        assert_eq!(run(7, b"a\x1bb"), b"a\\033b");
        let long = [0x1b; 60];
        assert_eq!(run(128, &long), b"\\033".repeat(31));
        // No room: nothing written.
        assert_eq!(strnvis(&mut [], b"abc", f), 0);
        assert_eq!(run(1, b"abc"), b"");
    }

    #[test]
    fn octal_and_cstyle() {
        let f = vis_flags::VIS_OCTAL | vis_flags::VIS_CSTYLE | vis_flags::VIS_TAB;
        assert_eq!(enc(0x1b, f), "\\033");
        assert_eq!(enc(0x07, f), "\\a");
        assert_eq!(enc(b'\t', f), "\\t");
        assert_eq!(enc(b'\n', f), "\n");
        assert_eq!(enc(0, f), "\\0");
        assert_eq!(enc(0xe4, f), "\\344");
        let mut v = Vec::new();
        vis__(&mut v, 0, f, b'1' as i32);
        assert_eq!(v, b"\\000");
    }

    #[test]
    fn test_vis() {
        let mut c_dst: Vec<u8> = Vec::new();
        let mut rs_dst: Vec<u8> = Vec::new();

        for f1 in [
            vis_flags::VIS_OCTAL,
            vis_flags::VIS_CSTYLE,
            vis_flags::VIS_OCTAL | vis_flags::VIS_CSTYLE,
        ] {
            for f2 in [
                vis_flags::VIS_TAB | vis_flags::VIS_NL,
                vis_flags::VIS_TAB,
                vis_flags::VIS_NL,
                vis_flags::VIS_DQ,
                vis_flags::VIS_NOSLASH,
            ] {
                for ch in 0..=u8::MAX {
                    for nextc in [b'\0' as i32, b'0' as i32] {
                        let flag = f1 | f2;
                        vis__(&mut rs_dst, ch as i32, flag, nextc);
                        vis__(&mut c_dst, ch as i32, flag, nextc);

                        assert_eq!(
                            c_dst,
                            rs_dst,
                            "mismatch when encoding vis(_, _, _, {ch}) => {} != {}",
                            String::from_utf8_lossy(&c_dst),
                            String::from_utf8_lossy(&rs_dst)
                        );

                        assert_eq!(rs_dst.len(), c_dst.len());

                        c_dst.clear();
                        rs_dst.clear();
                    }
                }
            }
        }
    }

    /// Random text, flags and buffer sizes: `strnvis` never panics, writes at most `dst.len() - 1`
    /// bytes and a NUL, and its bytes are the encoding of the text up to its first NUL byte.
    fn encode_random_inputs(rounds: usize) {
        const FLAGS: [vis_flags; 7] = [
            vis_flags::VIS_OCTAL,
            vis_flags::VIS_CSTYLE,
            vis_flags::VIS_TAB,
            vis_flags::VIS_SAFE,
            vis_flags::VIS_NL,
            vis_flags::VIS_NOSLASH,
            vis_flags::VIS_DQ,
        ];
        let mut state = 0x2545_f491_4f6c_dd1du64;
        let mut next = move || {
            state = state
                .wrapping_mul(6364136223846793005)
                .wrapping_add(1442695040888963407);
            (state >> 33) as usize
        };
        for _ in 0..rounds {
            let mut flag = vis_flags::empty();
            for f in FLAGS {
                if next() % 2 == 0 {
                    flag |= f;
                }
            }
            let src: Vec<u8> = (0..next() % 40).map(|_| (next() % 256) as u8).collect();
            let mut dst = vec![0xaa; next() % 60];
            let n = strnvis(&mut dst, &src, flag);
            if dst.is_empty() {
                assert_eq!(n, 0);
                continue;
            }
            assert!(n < dst.len());
            assert_eq!(dst[n], 0);
            let mut want = Vec::new();
            for (i, &c) in src.iter().enumerate().take_while(|&(_, &c)| c != 0) {
                vis__(
                    &mut want,
                    c as i32,
                    flag,
                    src.get(i + 1).copied().unwrap_or(0) as i32,
                );
            }
            assert!(want.starts_with(&dst[..n]));
        }
    }

    #[test]
    fn encoding_random_input_does_not_panic() {
        encode_random_inputs(20_000);
    }

    #[test]
    #[ignore = "long: 2000000 random inputs"]
    fn encoding_a_lot_of_random_input_does_not_panic() {
        encode_random_inputs(2_000_000);
    }
}
