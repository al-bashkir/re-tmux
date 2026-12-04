use core::mem::MaybeUninit;

// https://www.rfc-editor.org/rfc/rfc4648

pub unsafe fn b64_ntop(src: *const u8, srclength: usize, target: *mut u8, targsize: usize) -> i32 {
    let src = unsafe { std::slice::from_raw_parts(src, srclength) };
    let dst = unsafe { std::slice::from_raw_parts_mut(target.cast::<MaybeUninit<u8>>(), targsize) };

    match ntop(src, dst) {
        Ok(out) => out.len() as i32,
        Err(()) => -1,
    }
}

/// skips all whitespace anywhere.
/// converts characters, four at a time, starting at (or after)
/// src from base - 64 numbers into three 8 bit bytes in the target area.
/// it returns the number of data bytes stored at the target, or -1 on error.
pub unsafe fn b64_pton(src: *const u8, target: *mut u8, targsize: usize) -> i32 {
    let srclength: usize = unsafe { crate::libc::strlen(src) };
    let src = unsafe { std::slice::from_raw_parts(src.cast::<u8>(), srclength) };
    let dst = unsafe { std::slice::from_raw_parts_mut(target.cast::<MaybeUninit<u8>>(), targsize) };

    match pton(src, dst) {
        Ok(out) => out.len() as i32,
        Err(()) => -1,
    }
}

/// minimum ascii value used in encoded format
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

/// decode
fn pton<'out>(src: &'_ [u8], dst: &'out mut [MaybeUninit<u8>]) -> Result<&'out mut [u8], ()> {
    let mut i = 0;
    let mut it = src.iter().copied().filter(|b| !b.is_ascii_whitespace());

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
        let (ch1, ch2, ch3) = (
            it.next().ok_or(())?,
            it.next().ok_or(())?,
            it.next().ok_or(())?,
        );
        let a = val(ch)?;
        let b = val(ch1)?;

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
                return Err(());
            }
            1
        } else {
            let c = val(ch2)?;
            bytes[1] = b << 4 | c >> 2;
            if ch3 == b'=' {
                if c & 0x3 != 0 || it.next().is_some() {
                    return Err(());
                }
                2
            } else {
                bytes[2] = c << 6 | val(ch3)?;
                3
            }
        };

        if i + n > dst.len() {
            return Err(());
        }
        for &byte in &bytes[..n] {
            dst[i] = MaybeUninit::new(byte);
            i += 1;
        }
    }

    // Like the C version, the NUL is only a convenience.
    if i < dst.len() {
        dst[i] = MaybeUninit::new(0);
    }
    Ok(unsafe { std::slice::from_raw_parts_mut(dst.as_mut_ptr().cast::<u8>(), i) })
}

/// encode
fn ntop<'out>(src: &'_ [u8], dst: &'out mut [MaybeUninit<u8>]) -> Result<&'out mut [u8], ()> {
    if dst.len() < src.len().div_ceil(3) * 4 + 1 {
        return Err(());
    }

    let mut i = 0;
    let (chunks, chunk) = src.as_chunks::<3>();

    macro_rules! enc {
        ($e:expr) => {
            MaybeUninit::new(ALPHABET[($e & 0b00111111) as usize])
        }
    }

    for chunk in chunks {
        dst[i] = enc!(chunk[0] >> 2);
        dst[i + 1] = enc!(chunk[0] << 4 | chunk[1] >> 4);
        dst[i + 2] = enc!(chunk[1] << 2 | chunk[2] >> 6);
        dst[i + 3] = enc!(chunk[2]);
        i += 4;
    }

    match chunk.len() {
        0 => (),
        1 => {
            dst[i] = enc!(chunk[0] >> 2);
            dst[i + 1] = enc!(chunk[0] << 4);
            dst[i + 2] = MaybeUninit::new(b'=');
            dst[i + 3] = MaybeUninit::new(b'=');
            i += 4;
        }
        2 => {
            dst[i] = enc!(chunk[0] >> 2);
            dst[i + 1] = enc!(chunk[0] << 4 | chunk[1] >> 4);
            dst[i + 2] = enc!(chunk[1] << 2);
            dst[i + 3] = MaybeUninit::new(b'=');
            i += 4;
        }
        _ => unreachable!(),
    }

    dst[i] = MaybeUninit::new(b'\0');
    Ok(unsafe { std::slice::from_raw_parts_mut(dst.as_mut_ptr().cast::<u8>(), i) })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_b64_pton_valid() {
        let input = crate::c!("TWFu");
        let mut output = [0u8; 4];
        let expected = [b'M', b'a', b'n', 0];

        unsafe {
            let result = b64_pton(input, output.as_mut_ptr(), output.len());
            assert_eq!(&output, &expected);
            assert_eq!(result, 3);
        }
    }

    /// The return value is the length of the text, without the NUL.
    #[test]
    fn test_b64_ntop_length() {
        let mut output = [0xffu8; 16];

        unsafe {
            let result = b64_ntop(crate::c!("innerdata"), 9, output.as_mut_ptr(), output.len());
            assert_eq!(result, 12);
            assert_eq!(&output[..13], b"aW5uZXJkYXRh\0");
        }
    }

    #[test]
    fn test_b64_pton_invalid() {
        let input = crate::c!("****");
        let mut output = [0u8; 3];

        unsafe {
            let result = b64_pton(input, output.as_mut_ptr(), output.len());
            assert_eq!(result, -1);
        }
    }

    /// Digits are part of the alphabet, and the target needs no room for a NUL.
    #[test]
    fn test_b64_pton_digits_exact_target() {
        let mut output = [0u8; 9];

        unsafe {
            let result = b64_pton(crate::c!("b3V0ZXJkYXRh"), output.as_mut_ptr(), output.len());
            assert_eq!(result, 9);
            assert_eq!(&output, b"outerdata");
        }
    }

    #[test]
    fn test_b64_pton_padding() {
        let mut output = [0u8; 2];

        unsafe {
            let result = b64_pton(crate::c!("TWE="), output.as_mut_ptr(), output.len());
            assert_eq!(result, 2);
            assert_eq!(&output, b"Ma");
            let result = b64_pton(crate::c!("TQ=="), output.as_mut_ptr(), output.len());
            assert_eq!(result, 1);
            assert_eq!(output[0], b'M');
        }
    }

    #[test]
    fn test_b64_pton_bad_input() {
        let mut output = [0u8; 8];

        unsafe {
            // Missing padding, data after the padding, a target that is too small.
            for input in [
                crate::c!("TWE"),
                crate::c!("TQ==TQ=="),
                crate::c!("TQ=A"),
                crate::c!("TWFuTWFu"),
            ] {
                let size = if input == crate::c!("TWFuTWFu") {
                    5
                } else {
                    output.len()
                };
                assert_eq!(b64_pton(input, output.as_mut_ptr(), size), -1);
            }
        }
    }
}
