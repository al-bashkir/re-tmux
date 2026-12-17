#![forbid(unsafe_code)]

// https://www.rfc-editor.org/rfc/rfc4648

use crate::until_nul;

/// The characters of base64, by value.
const ALPHABET: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
const REVERSE: [u8; u8::MAX as usize] = const {
    let mut tmp = [u8::MAX; u8::MAX as usize];

    let mut i: u8 = 0;
    while i < ALPHABET.len() as u8 {
        tmp[ALPHABET[i as usize] as usize] = i;
        i += 1;
    }

    tmp
};

/// Decode base64. Whitespace is skipped anywhere, and the text ends at its first NUL. The groups
/// have four characters, and the last one is padded with `=`. None if the text is not right.
pub fn b64_pton(src: &[u8]) -> Option<Vec<u8>> {
    let mut out = Vec::with_capacity(until_nul(src).len() / 4 * 3);
    let mut it = until_nul(src)
        .iter()
        .copied()
        .filter(|b| !b.is_ascii_whitespace());

    // The value of a character of the alphabet.
    let val = |ch: u8| {
        REVERSE
            .get(ch as usize)
            .copied()
            .filter(|&v| v < 64)
            .ok_or(())
    };

    while let Some(ch) = it.next() {
        // Every group has four characters (the last one is padded with =).
        let (ch1, ch2, ch3) = (it.next()?, it.next()?, it.next()?);
        let a = val(ch).ok()?;
        let b = val(ch1).ok()?;

        //        a                 b                 c                 d
        // X X 0 0 0 0 0 0 | X X 0 0 0 0 0 0 | X X 0 0 0 0 0 0 | X X 0 0 0 0 0 0
        //
        // ( a << 2  ) ( b >> 4 )    (b<<4) (    c >> 2    )     (c<<4)(      d       )
        // 0  0  0  0  0  0  0  0  |  0  0  0  0  0  0  0  0  |  0  0  0  0  0  0  0  0
        //
        let mut bytes = [a << 2 | b >> 4, 0, 0];
        let n = if ch2 == b'=' {
            // Two padding characters: the rest of b must be zero, and it ends the text.
            if ch3 != b'=' || b & 0xf != 0 || it.next().is_some() {
                return None;
            }
            1
        } else {
            let c = val(ch2).ok()?;
            bytes[1] = b << 4 | c >> 2;
            if ch3 == b'=' {
                if c & 0x3 != 0 || it.next().is_some() {
                    return None;
                }
                2
            } else {
                bytes[2] = c << 6 | val(ch3).ok()?;
                3
            }
        };
        out.extend_from_slice(&bytes[..n]);
    }
    Some(out)
}

/// Encode base64, with `=` to pad the last group. The text has no NUL.
pub fn b64_ntop(src: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(src.len().div_ceil(3) * 4);
    let (chunks, chunk) = src.as_chunks::<3>();

    let enc = |e: u8| ALPHABET[usize::from(e & 0b00111111)];

    for chunk in chunks {
        out.extend_from_slice(&[
            enc(chunk[0] >> 2),
            enc(chunk[0] << 4 | chunk[1] >> 4),
            enc(chunk[1] << 2 | chunk[2] >> 6),
            enc(chunk[2]),
        ]);
    }

    match *chunk {
        [] => (),
        [a] => out.extend_from_slice(&[enc(a >> 2), enc(a << 4), b'=', b'=']),
        [a, b] => out.extend_from_slice(&[enc(a >> 2), enc(a << 4 | b >> 4), enc(b << 2), b'=']),
        _ => unreachable!(),
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_b64_pton_valid() {
        assert_eq!(b64_pton(b"TWFu"), Some(b"Man".to_vec()));
    }

    /// The text has no NUL, and its length is the length that was counted before.
    #[test]
    fn test_b64_ntop_length() {
        let result = b64_ntop(b"innerdata");
        assert_eq!(result.len(), 12);
        assert_eq!(result, b"aW5uZXJkYXRh");
    }

    #[test]
    fn test_b64_pton_invalid() {
        assert_eq!(b64_pton(b"****"), None);
    }

    /// Digits are part of the alphabet.
    #[test]
    fn test_b64_pton_digits_exact_target() {
        assert_eq!(b64_pton(b"b3V0ZXJkYXRh"), Some(b"outerdata".to_vec()));
    }

    #[test]
    fn test_b64_pton_padding() {
        assert_eq!(b64_pton(b"TWE="), Some(b"Ma".to_vec()));
        assert_eq!(b64_pton(b"TQ=="), Some(b"M".to_vec()));
    }

    #[test]
    fn test_b64_pton_bad_input() {
        // Missing padding, data after the padding.
        for input in [&b"TWE"[..], b"TQ==TQ==", b"TQ=A"] {
            assert_eq!(b64_pton(input), None, "{input:?}");
        }
    }

    #[test]
    fn whitespace_is_skipped_and_the_text_ends_at_a_nul() {
        assert_eq!(b64_pton(b" TW\nF\tu\r"), Some(b"Man".to_vec()));
        assert_eq!(b64_pton(b"TWFu\0****"), Some(b"Man".to_vec()));
        assert_eq!(b64_pton(b""), Some(Vec::new()));
        assert_eq!(b64_pton(b" \n"), Some(Vec::new()));
    }

    #[test]
    fn data_with_every_length_and_byte_value_comes_back() {
        let data: Vec<u8> = (0..=255u8).chain(0..=255u8).collect();
        for len in 0..data.len() {
            let text = b64_ntop(&data[..len]);
            assert_eq!(text.len(), len.div_ceil(3) * 4);
            assert!(!text.contains(&0));
            assert_eq!(b64_pton(&text).as_deref(), Some(&data[..len]), "{len}");
        }
    }

    // The text comes from the terminal or a program: no text makes the decoder panic.
    #[test]
    fn random_text_does_not_panic() {
        const PIECES: [&[u8]; 12] = [
            b"A", b"Zm", b"9v", b"=", b"==", b" ", b"\n", b"\0", b"+/", b"-", b"\xff", b"TWFu",
        ];
        let mut seed: u64 = 0x1234_5678_9abc_def1;
        let mut next = || {
            seed ^= seed << 13;
            seed ^= seed >> 7;
            seed ^= seed << 17;
            seed
        };
        for _ in 0..20000 {
            let mut text = Vec::new();
            for _ in 0..next() % 10 {
                text.extend_from_slice(PIECES[(next() % PIECES.len() as u64) as usize]);
            }
            _ = b64_pton(&text);
        }
    }
}
