#![deny(clippy::undocumented_unsafe_blocks)]

pub unsafe fn strtonum<T>(
    nptr: *const u8,
    minval: T,
    maxval: T,
) -> Result<T, &'static core::ffi::CStr>
where
    T: Into<i64>,
    i64: TryInto<T>,
{
    // SAFETY: the caller gives a C string, so it is valid for `strlen` bytes.
    let buf = unsafe { std::slice::from_raw_parts(nptr, crate::libc::strlen(nptr)) };
    let s = std::str::from_utf8(buf).map_err(|_| c"invalid")?;
    strtonum_(s, minval, maxval)
}

pub fn strtonum_<T>(s: &str, minval: T, maxval: T) -> Result<T, &'static core::ffi::CStr>
where
    T: Into<i64>,
    i64: TryInto<T>,
{
    let minval: i64 = minval.into();
    let maxval: i64 = maxval.into();

    if minval > maxval {
        return Err(c"invalid");
    }

    // strtoll skips only the isspace bytes of the C locale
    let s = s.trim_start_matches([' ', '\t', '\n', '\x0b', '\x0c', '\r']);
    let n = s.parse::<i64>().map_err(|_| c"invalid")?;

    if n < minval {
        return Err(c"too small");
    }

    if n > maxval {
        return Err(c"too large");
    }

    match n.try_into() {
        Ok(value) => Ok(value),
        Err(_) => unreachable!("range check above should prevent this case"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn leading_space_is_c_space_only() {
        assert_eq!(strtonum_(" \t\n\x0b\x0c\r7", 0i32, 10), Ok(7));
        assert!(strtonum_("\u{a0}7", 0i32, 10).is_err());
        assert!(strtonum_("\u{2003}7", 0i32, 10).is_err());
        assert!(strtonum_("\u{85}7", 0i32, 10).is_err());
    }

    #[test]
    fn range_and_text() {
        assert_eq!(strtonum_("+7", 0i32, 10), Ok(7));
        assert!(strtonum_("7x", 0i32, 10).is_err());
        assert!(strtonum_("11", 0i32, 10).is_err());
        assert!(strtonum_("-1", 0i32, 10).is_err());
        assert!(strtonum_("", 0i32, 10).is_err());
    }
}
