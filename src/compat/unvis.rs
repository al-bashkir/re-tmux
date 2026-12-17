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

/// Where the decoder is in an escape (the `astate` of `unvis(3)`).
#[derive(Clone, Copy, Default, PartialEq, Eq)]
enum State {
    /// Not in an escape.
    #[default]
    Ground,
    /// After a backslash.
    Backslash,
    /// After `\M`.
    Meta,
    /// After `\M-`: the next byte is the low seven bits.
    MetaDash,
    /// After `\^` or `\M^`: the next byte is a control character.
    Control,
    /// After a backslash and one octal digit.
    Octal1,
    /// After a backslash and two octal digits.
    Octal2,
}

/// What a byte did to the decoder (the result codes of `unvis(3)`).
enum Step {
    /// The escape goes on (`0`).
    More,
    /// The byte is decoded (`UNVIS_VALID`).
    Valid(u8),
    /// The byte is decoded and the input byte was not used: feed it again (`UNVIS_VALIDPUSH`).
    ValidPush(u8),
    /// The escape is complete and makes no byte (`UNVIS_NOCHAR`: `\` before a newline or `$`).
    NoChar,
    /// The escape is not valid (`UNVIS_SYNBAD`).
    Bad,
}

/// The decoder of `unvis(3)`. `acc` is the byte that the escape has built so far.
#[derive(Default)]
struct Decoder {
    state: State,
    acc: u8,
}

impl Decoder {
    fn feed(&mut self, c: u8) -> Step {
        match self.state {
            State::Ground => {
                self.acc = 0;
                if c == b'\\' {
                    self.state = State::Backslash;
                    return Step::More;
                }
                self.acc = c;
                Step::Valid(c)
            }
            State::Backslash => {
                let simple = match c {
                    b'\\' => Some(c),
                    b'n' => Some(b'\n'),
                    b'r' => Some(b'\r'),
                    b'b' => Some(8),
                    b'a' => Some(7),
                    b'v' => Some(11),
                    b't' => Some(b'\t'),
                    b'f' => Some(12),
                    b's' => Some(b' '),
                    b'E' => Some(0x1b),
                    _ => None,
                };
                if let Some(b) = simple {
                    self.acc = b;
                    self.state = State::Ground;
                    return Step::Valid(b);
                }
                match c {
                    b'0'..=b'7' => {
                        self.acc = c - b'0';
                        self.state = State::Octal1;
                        return Step::More;
                    }
                    b'M' => {
                        self.acc = 0o200;
                        self.state = State::Meta;
                        return Step::More;
                    }
                    b'^' => {
                        self.state = State::Control;
                        return Step::More;
                    }
                    b'\n' | b'$' => {
                        self.state = State::Ground;
                        return Step::NoChar;
                    }
                    _ => (),
                }
                self.state = State::Ground;
                Step::Bad
            }
            State::Meta => {
                if c == b'-' {
                    self.state = State::MetaDash;
                } else if c == b'^' {
                    self.state = State::Control;
                } else {
                    self.state = State::Ground;
                    return Step::Bad;
                }
                Step::More
            }
            State::MetaDash => {
                self.state = State::Ground;
                self.acc |= c;
                Step::Valid(self.acc)
            }
            State::Control => {
                if c == b'?' {
                    self.acc |= 0o177;
                } else {
                    self.acc |= c & 0o37;
                }
                self.state = State::Ground;
                Step::Valid(self.acc)
            }
            State::Octal1 => {
                if matches!(c, b'0'..=b'7') {
                    self.acc = self.acc.wrapping_shl(3).wrapping_add(c - b'0');
                    self.state = State::Octal2;
                    return Step::More;
                }
                self.state = State::Ground;
                Step::ValidPush(self.acc)
            }
            State::Octal2 => {
                self.state = State::Ground;
                if matches!(c, b'0'..=b'7') {
                    self.acc = self.acc.wrapping_shl(3).wrapping_add(c - b'0');
                    return Step::Valid(self.acc);
                }
                Step::ValidPush(self.acc)
            }
        }
    }

    /// The end of the input (`UNVIS_END`): an octal escape that is not full gives its byte.
    fn finish(&mut self) -> Option<u8> {
        if matches!(self.state, State::Octal1 | State::Octal2) {
            self.state = State::Ground;
            return Some(self.acc);
        }
        None
    }
}

/// Decode the `vis(3)` escapes of `src`, up to its first NUL byte. None if an escape is not
/// valid. The result has the bytes of the decoded text (a NUL byte of an escape stays).
pub fn strunvis(src: &[u8]) -> Option<Vec<u8>> {
    let mut dst = Vec::with_capacity(src.len());
    let mut decoder = Decoder::default();
    for &c in src.iter().take_while(|&&c| c != 0) {
        loop {
            match decoder.feed(c) {
                Step::Valid(b) => {
                    dst.push(b);
                    break;
                }
                Step::ValidPush(b) => dst.push(b),
                Step::More | Step::NoChar => break,
                Step::Bad => return None,
            }
        }
    }
    dst.extend(decoder.finish());
    Some(dst)
}

#[cfg(test)]
mod test {
    use super::*;

    #[test]
    fn escapes() {
        assert_eq!(strunvis(b"").as_deref(), Some(&b""[..]));
        assert_eq!(strunvis(b"plain").as_deref(), Some(&b"plain"[..]));
        assert_eq!(strunvis(b"a\\033b").as_deref(), Some(&b"a\x1bb"[..]));
        assert_eq!(strunvis(b"\\n\\r\\b\\a\\v\\t\\f\\s\\E\\\\").as_deref(), {
            Some(&b"\n\r\x08\x07\x0b\t\x0c \x1b\\"[..])
        });
        // Octal: one, two and three digits; a fourth digit starts a new byte.
        assert_eq!(strunvis(b"\\1x").as_deref(), Some(&b"\x01x"[..]));
        assert_eq!(strunvis(b"\\12x").as_deref(), Some(&b"\x0ax"[..]));
        assert_eq!(strunvis(b"\\1234").as_deref(), Some(&b"S4"[..]));
        // A full octal escape wraps as an unsigned char does.
        assert_eq!(strunvis(b"\\777").as_deref(), Some(&b"\xff"[..]));
        // An octal escape at the end of the text gives its byte.
        assert_eq!(strunvis(b"\\1").as_deref(), Some(&b"\x01"[..]));
        assert_eq!(strunvis(b"\\12").as_deref(), Some(&b"\x0a"[..]));
        assert_eq!(strunvis(b"\\000").as_deref(), Some(&b"\0"[..]));
        // Meta and control forms.
        assert_eq!(strunvis(b"\\M-d").as_deref(), Some(&b"\xe4"[..]));
        assert_eq!(strunvis(b"\\^Z").as_deref(), Some(&b"\x1a"[..]));
        assert_eq!(strunvis(b"\\^?").as_deref(), Some(&b"\x7f"[..]));
        assert_eq!(strunvis(b"\\M^Z").as_deref(), Some(&b"\x9a"[..]));
        assert_eq!(strunvis(b"\\M^?").as_deref(), Some(&b"\xff"[..]));
        // A backslash before a newline or a dollar makes no byte.
        assert_eq!(strunvis(b"a\\\nb\\$c").as_deref(), Some(&b"abc"[..]));
        // The text ends at the first NUL byte.
        assert_eq!(strunvis(b"ab\0\\q").as_deref(), Some(&b"ab"[..]));
        // Escapes that do not decode; one that is not finished gives no byte.
        assert_eq!(strunvis(b"\\q"), None);
        assert_eq!(strunvis(b"\\Mx"), None);
        assert_eq!(strunvis(b"a\\").as_deref(), Some(&b"a"[..]));
        assert_eq!(strunvis(b"\\M").as_deref(), Some(&b""[..]));
        assert_eq!(strunvis(b"\\^").as_deref(), Some(&b""[..]));
    }

    /// Random bytes, with many backslashes and escape letters: decoding never panics, and the
    /// result is never longer than the text.
    fn decode_random_inputs(rounds: usize) {
        const ALPHABET: &[u8] = b"\\\\\\01234567MEnrbavtfs^-?\n$\0a\xff \x1b";
        let mut state = 0x9e37_79b9_7f4a_7c15u64;
        let mut next = move || {
            state = state
                .wrapping_mul(6364136223846793005)
                .wrapping_add(1442695040888963407);
            (state >> 33) as usize
        };
        for _ in 0..rounds {
            let len = next() % 40;
            let input: Vec<u8> = (0..len)
                .map(|_| ALPHABET[next() % ALPHABET.len()])
                .collect();
            if let Some(out) = strunvis(&input) {
                assert!(out.len() <= input.len());
            }
        }
    }

    #[test]
    fn decoding_random_input_does_not_panic() {
        decode_random_inputs(20_000);
    }

    #[test]
    #[ignore = "long: 2000000 random inputs"]
    fn decoding_a_lot_of_random_input_does_not_panic() {
        decode_random_inputs(2_000_000);
    }
}
