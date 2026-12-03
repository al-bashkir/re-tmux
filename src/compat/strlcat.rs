use crate::libc;

/// The `strlcat()` function appends the NUL-terminated string src to the end of dst.
/// It will append at most size - strlen(dst) - 1 bytes, NUL-terminating the result; a dst with
/// no NUL in its first size bytes is left alone. It returns strlen(dst) + strlen(src), so a
/// return of size or more means the result was cut.
pub unsafe fn strlcat(dst: *mut u8, src: *const u8, size: usize) -> usize {
    unsafe { strlcat_bytes(dst, src, libc::strlen(src), size) }
}

#[expect(clippy::disallowed_methods)]
pub unsafe fn strlcat_(dst: *mut u8, src: &str, size: usize) -> usize {
    unsafe { strlcat_bytes(dst, src.as_ptr(), src.len(), size) }
}

unsafe fn strlcat_bytes(dst: *mut u8, src: *const u8, src_strlen: usize, size: usize) -> usize {
    unsafe {
        let dst_strlen = libc::strnlen(dst, size);
        if dst_strlen == size {
            return size + src_strlen;
        }
        let n = src_strlen.min(size - dst_strlen - 1);
        core::ptr::copy_nonoverlapping(src, dst.add(dst_strlen), n);
        *dst.add(dst_strlen + n) = b'\0';

        dst_strlen + src_strlen
    }
}

#[cfg(test)]
mod tests {
    use super::{strlcat, strlcat_};

    /// Appending cuts the result to size - 1 bytes, writes nothing past size, and
    /// returns the length it tried to make (strlen(dst) + strlen(src)).
    #[test]
    fn truncates_inside_the_buffer() {
        let mut buf = *b"ab\0xxxxx";
        let n = unsafe { strlcat(buf.as_mut_ptr(), c"cdefgh".as_ptr().cast(), 5) };
        assert_eq!(n, 8);
        assert_eq!(&buf, b"abcd\0xxx");

        let mut buf = *b"ab\0xxxxx";
        let n = unsafe { strlcat_(buf.as_mut_ptr(), "cdefgh", 5) };
        assert_eq!(n, 8);
        assert_eq!(&buf, b"abcd\0xxx");
    }

    /// A dst with no NUL inside size is left alone (nothing written at dst[size]).
    #[test]
    fn leaves_a_full_buffer_alone() {
        let mut buf = *b"abcdxxxx";
        let n = unsafe { strlcat(buf.as_mut_ptr(), c"ef".as_ptr().cast(), 4) };
        assert_eq!(n, 6);
        assert_eq!(&buf, b"abcdxxxx");

        let n = unsafe { strlcat_(buf.as_mut_ptr(), "ef", 4) };
        assert_eq!(n, 6);
        assert_eq!(&buf, b"abcdxxxx");
    }

    #[test]
    fn appends_when_there_is_room() {
        let mut buf = *b"ab\0xxxxx";
        let n = unsafe { strlcat(buf.as_mut_ptr(), c"cd".as_ptr().cast(), 8) };
        assert_eq!(n, 4);
        assert_eq!(&buf, b"abcd\0xxx");
    }
}
