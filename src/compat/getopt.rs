// Copyright (c) 1987, 1993, 1994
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

// The option reader of BSD getopt, over owned arguments. It has the rules of the BSD reader that
// tmux uses: the options end at the first word that is not an option (no permutation), at "--"
// (which is used up) and at a "-" that no option takes; a long option is the unknown option "-".
// The "+" of GNU and POSIXLY_CORRECT do not exist, and the option list does not start with ":".

/// One option that the reader found.
#[derive(Debug, PartialEq)]
pub enum Opt {
    /// An option without an argument.
    Flag(u8),
    /// An option and its argument (the rest of its word, or the next word).
    Arg(u8, Vec<u8>),
    /// A letter that is not in the list of options (also ':').
    Unknown(u8),
    /// An option that takes an argument, at the end of the words.
    Missing(u8),
}

impl Opt {
    /// The text that BSD getopt writes for an error, with the name of the program in front of it
    /// and its end of line (`None` for an option).
    pub fn error_text(&self, progname: &[u8]) -> Option<Vec<u8>> {
        let (text, letter): (&[u8], u8) = match *self {
            Opt::Unknown(c) => (b": unknown option -- ", c),
            Opt::Missing(c) => (b": option requires an argument -- ", c),
            Opt::Flag(_) | Opt::Arg(..) => return None,
        };
        Some([progname, text, &[letter, b'\n']].concat())
    }
}

/// The state of a scan of the words of a command line.
pub struct GetOpt {
    words: Vec<Vec<u8>>,
    /// The list of options: a letter, and ':' after it if the option takes an argument.
    ostr: &'static [u8],
    /// The index of the word that is read, or of the first word that is not used up.
    optind: usize,
    /// The index in that word of the next letter of a cluster, or `None` at the start of a word.
    place: Option<usize>,
}

impl GetOpt {
    /// A scan of `words`, the first of which is the name of the program and is not read.
    pub fn new(words: Vec<Vec<u8>>, ostr: &'static [u8]) -> Self {
        GetOpt {
            words,
            ostr,
            optind: 1,
            place: None,
        }
    }

    /// The index of the first word that is not used up (`optind` of BSD getopt).
    pub fn optind(&self) -> usize {
        self.optind
    }
}

impl Iterator for GetOpt {
    type Item = Opt;

    /// The next option, or `None` at the end of the options.
    fn next(&mut self) -> Option<Opt> {
        let place = match self.place {
            Some(place) => place,
            None => {
                let word = self.words.get(self.optind)?;
                if word.first() != Some(&b'-') {
                    return None;
                }
                // The letter after the first "-".
                if word.len() > 1 {
                    if word[1] == b'-' {
                        if word.len() > 2 {
                            // A long option is the unknown option "-", as in getopt_long.
                            self.place = Some(2);
                            return Some(Opt::Unknown(b'-'));
                        }
                        // "--" is used up, and it ends the options.
                        self.optind += 1;
                        return None;
                    }
                    1
                } else {
                    0
                }
            }
        };
        let word = self.words.get(self.optind)?;
        let letter = *word.get(place)?;
        let rest = place + 1;
        let more = rest < word.len();
        self.place = more.then_some(rest);

        let found = if letter == b':' {
            None
        } else {
            self.ostr.iter().position(|&b| b == letter)
        };
        let Some(found) = found else {
            if letter == b'-' {
                return None;
            }
            if !more {
                self.optind += 1;
            }
            return Some(Opt::Unknown(letter));
        };
        if self.ostr.get(found + 1) != Some(&b':') {
            if !more {
                self.optind += 1;
            }
            return Some(Opt::Flag(letter));
        }
        let value = if more {
            word[rest..].to_vec()
        } else {
            self.optind += 1;
            let Some(next) = self.words.get(self.optind) else {
                return Some(Opt::Missing(letter));
            };
            next.clone()
        };
        self.place = None;
        self.optind += 1;
        Some(Opt::Arg(letter, value))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// What one call of the reader gives. The number is the index of the first word that the
    /// reader has not used up (`optind`) after the call.
    #[derive(Debug, PartialEq)]
    enum Step {
        Flag(u8, i32),
        Arg(u8, Vec<u8>, i32),
        Unknown(u8),
        Missing(u8),
        End(i32),
    }

    fn flag(c: u8, optind: i32) -> Step {
        Step::Flag(c, optind)
    }

    fn arg(c: u8, value: &[u8], optind: i32) -> Step {
        Step::Arg(c, value.to_vec(), optind)
    }

    /// The options of tmux.
    const TMUX: &[u8] = b"2c:CDdf:hlL:NqS:T:uUvV";

    /// Read the words after the program name until the end or the first error, as `tmux_main`
    /// does (it stops at an error).
    fn scan(words: &[&[u8]], ostr: &'static [u8]) -> Vec<Step> {
        let owned: Vec<Vec<u8>> = std::iter::once(&b"tmux"[..])
            .chain(words.iter().copied())
            .map(<[u8]>::to_vec)
            .collect();
        let mut reader = GetOpt::new(owned, ostr);
        let mut steps = Vec::new();
        loop {
            let step = match reader.next() {
                None => Step::End(i32::try_from(reader.optind()).unwrap()),
                Some(Opt::Unknown(c)) => Step::Unknown(c),
                Some(Opt::Missing(c)) => Step::Missing(c),
                Some(Opt::Flag(c)) => Step::Flag(c, i32::try_from(reader.optind()).unwrap()),
                Some(Opt::Arg(c, value)) => {
                    Step::Arg(c, value, i32::try_from(reader.optind()).unwrap())
                }
            };
            let stop = matches!(step, Step::End(_) | Step::Unknown(_) | Step::Missing(_));
            steps.push(step);
            if stop {
                break;
            }
        }
        steps
    }

    fn check(words: &[&[u8]], want: Vec<Step>) {
        assert_eq!(scan(words, TMUX), want, "{words:?}");
    }

    #[test]
    fn option_rules() {
        // No words, and a first word that is not an option (also an empty one).
        check(&[], vec![Step::End(1)]);
        check(&[b"list-sessions"], vec![Step::End(1)]);
        check(&[b""], vec![Step::End(1)]);
        // Options are read in order, each word at a time or each letter of a cluster.
        check(
            &[b"-l", b"-u"],
            vec![flag(b'l', 2), flag(b'u', 3), Step::End(3)],
        );
        check(&[b"-lu"], vec![flag(b'l', 1), flag(b'u', 2), Step::End(2)]);
        check(
            &[b"-lu", b"-N"],
            vec![flag(b'l', 1), flag(b'u', 2), flag(b'N', 3), Step::End(3)],
        );
        // The letters d and U are in the list: the reader gives them, and tmux does nothing with
        // them.
        check(&[b"-d"], vec![flag(b'd', 2), Step::End(2)]);
        check(&[b"-U"], vec![flag(b'U', 2), Step::End(2)]);
        // The argument is in the same word, or in the next word.
        check(&[b"-Lfoo"], vec![arg(b'L', b"foo", 2), Step::End(2)]);
        check(&[b"-L", b"foo"], vec![arg(b'L', b"foo", 3), Step::End(3)]);
        check(
            &[b"-lLfoo"],
            vec![flag(b'l', 1), arg(b'L', b"foo", 2), Step::End(2)],
        );
        check(
            &[b"-lL", b"foo"],
            vec![flag(b'l', 1), arg(b'L', b"foo", 3), Step::End(3)],
        );
        check(
            &[b"-L", b"a", b"-L", b"b"],
            vec![arg(b'L', b"a", 3), arg(b'L', b"b", 5), Step::End(5)],
        );
        // The next word is the argument also when it looks like an option, or when it is empty.
        check(&[b"-L", b"-V"], vec![arg(b'L', b"-V", 3), Step::End(3)]);
        check(&[b"-L", b"--"], vec![arg(b'L', b"--", 3), Step::End(3)]);
        check(&[b"-L", b""], vec![arg(b'L', b"", 3), Step::End(3)]);
        // The rest of the word is the argument also when it holds more option letters.
        check(&[b"-cl"], vec![arg(b'c', b"l", 2), Step::End(2)]);
        // The bytes of an argument are kept.
        check(
            &[b"-L\xe9\x80"],
            vec![arg(b'L', b"\xe9\x80", 2), Step::End(2)],
        );
        // The first word that is not an option ends the options: no word after it is read, also
        // when it starts with "-" (there is no permutation, and no "+" or POSIXLY_CORRECT).
        check(&[b"-l", b"new", b"-V"], vec![flag(b'l', 2), Step::End(2)]);
        check(&[b"list-sessions", b"-V"], vec![Step::End(1)]);
        check(
            &[b"-L", b"x", b"list-sessions", b"-V"],
            vec![arg(b'L', b"x", 3), Step::End(3)],
        );
        // "--" ends the options and is not left in the rest.
        check(&[b"--"], vec![Step::End(2)]);
        check(&[b"--", b"-V"], vec![Step::End(2)]);
        check(&[b"-l", b"--", b"-V"], vec![flag(b'l', 2), Step::End(3)]);
        check(
            &[b"-L", b"x", b"--", b"new"],
            vec![arg(b'L', b"x", 3), Step::End(4)],
        );
        // A lone "-" is a word that is not an option.
        check(&[b"-"], vec![Step::End(1)]);
        check(&[b"-l", b"-", b"-V"], vec![flag(b'l', 2), Step::End(2)]);
        // A "-" inside a cluster ends the options at that word: the letters before it are read.
        check(&[b"-l-"], vec![flag(b'l', 1), Step::End(1)]);
        check(&[b"-l-u"], vec![flag(b'l', 1), Step::End(1)]);
        // A missing argument.
        check(&[b"-L"], vec![Step::Missing(b'L')]);
        check(&[b"-lL"], vec![flag(b'l', 1), Step::Missing(b'L')]);
        check(&[b"-l", b"-c"], vec![flag(b'l', 2), Step::Missing(b'c')]);
        check(&[b"-S"], vec![Step::Missing(b'S')]);
        // An unknown option, also after known ones, and a letter of the list that is ':'.
        check(&[b"-Z"], vec![Step::Unknown(b'Z')]);
        check(&[b"-lZ"], vec![flag(b'l', 1), Step::Unknown(b'Z')]);
        check(&[b"-l", b"-Z"], vec![flag(b'l', 2), Step::Unknown(b'Z')]);
        check(&[b"-ZV"], vec![Step::Unknown(b'Z')]);
        check(&[b"-:"], vec![Step::Unknown(b':')]);
        check(&[b"-?"], vec![Step::Unknown(b'?')]);
        check(&[b"-\xe9"], vec![Step::Unknown(0xe9)]);
        // A long option is the unknown option "-".
        check(&[b"--version"], vec![Step::Unknown(b'-')]);
        check(
            &[b"-l", b"--help"],
            vec![flag(b'l', 2), Step::Unknown(b'-')],
        );
        check(&[b"-V"], vec![flag(b'V', 2), Step::End(2)]);
    }

    #[test]
    fn the_text_of_an_error_has_the_byte_as_it_is() {
        assert_eq!(
            Opt::Unknown(b'Z').error_text(b"retmux").unwrap(),
            b"retmux: unknown option -- Z\n"
        );
        assert_eq!(
            Opt::Unknown(0xe9).error_text(b"retmux").unwrap(),
            b"retmux: unknown option -- \xe9\n"
        );
        assert_eq!(
            Opt::Missing(b'L').error_text(b"retmux").unwrap(),
            b"retmux: option requires an argument -- L\n"
        );
        // The name of the program is the name that is given.
        assert_eq!(
            Opt::Unknown(b'Z').error_text(b"x").unwrap(),
            b"x: unknown option -- Z\n"
        );
        assert_eq!(Opt::Flag(b'l').error_text(b"retmux"), None);
        assert_eq!(Opt::Arg(b'L', b"x".to_vec()).error_text(b"retmux"), None);
    }
}
