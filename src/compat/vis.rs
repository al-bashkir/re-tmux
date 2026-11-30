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

/// copies into dst a string which represents the character c. If c needs no encoding, it is copied in unaltered.
/// The string is null terminated, and a pointer to the end of the string is returned.
pub unsafe fn vis_(dst: *mut u8, c: c_int, flag: vis_flags, nextc: c_int) -> *mut u8 {
    let (buf, len) = encode(c as u8, flag, nextc as u8);
    // SAFETY: the caller gives room for the longest encoding (4 bytes) and the NUL.
    unsafe {
        core::ptr::copy_nonoverlapping(buf.as_ptr(), dst, len);
        *dst.add(len) = b'\0';
        dst.add(len)
    }
}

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

pub unsafe fn strvis(mut dst: *mut u8, mut src: *const u8, flag: vis_flags) -> i32 {
    unsafe {
        let start = dst;

        while *src != 0 {
            dst = vis_(dst, *src as i32, flag, *src.add(1) as i32);
            src = src.add(1);
        }
        *dst = 0;

        dst.offset_from(start) as i32
    }
}

pub unsafe fn strnvis(mut dst: *mut u8, mut src: *const u8, dlen: usize, flag: vis_flags) -> i32 {
    unsafe {
        let mut i = 0;

        while *src != 0 && i < dlen {
            let tmp = vis_(dst, *src as i32, flag, *src.add(1) as i32);
            i += dst.offset_from_unsigned(dst);
            dst = tmp;
            src = src.add(1);
        }
        *dst = 0;

        i as i32
    }
}

pub unsafe fn stravis(outp: *mut *mut u8, src: *const u8, flag: vis_flags) -> i32 {
    unsafe {
        let buf: *mut u8 = libc::calloc(4, crate::libc::strlen(src) + 1).cast();
        if buf.is_null() {
            return -1;
        }
        let len = strvis(buf, src, flag);
        let serrno = crate::errno!();
        *outp = libc::realloc(buf.cast(), len as usize + 1).cast();
        if (*outp).is_null() {
            *outp = buf;
            crate::errno!() = serrno;
        }

        len
    }
}

pub unsafe fn vis(dst: *mut u8, c: c_int, flag: vis_flags, nextc: c_int) -> *mut u8 {
    unsafe { vis_(dst, c, flag, nextc) }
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
        let mut c_dst_arr: [u8; 16] = [0; 16];
        let mut rs_dst_arr: [u8; 16] = [0; 16];

        let c_dst = &raw mut c_dst_arr as *mut u8;
        let rs_dst = &raw mut rs_dst_arr as *mut u8;

        unsafe {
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
                            let rs_out = vis_(rs_dst, ch as i32, flag, nextc);
                            let c_out = vis(c_dst, ch as i32, flag, nextc);

                            assert_eq!(
                                c_dst_arr,
                                rs_dst_arr,
                                "mismatch when encoding vis(_, _, _, {ch}) => {} != {}",
                                crate::_s(c_dst),
                                crate::_s(rs_dst)
                            );

                            assert_eq!(rs_out.offset_from(rs_dst), c_out.offset_from(c_dst));

                            c_dst_arr.fill(0);
                            rs_dst_arr.fill(0);
                        }
                    }
                }
            }
        }
    }
}
