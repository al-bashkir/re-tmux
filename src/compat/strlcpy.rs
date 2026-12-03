/// The `strlcpy()` function copies up to size - 1 characters from the NUL-terminated string src to dst,
/// NUL-terminating the result (nothing is written when size is 0). It returns strlen(src), so a
/// return of size or more means the copy was cut.
pub unsafe fn strlcpy(dst: *mut u8, src: *const u8, siz: usize) -> usize {
    unsafe {
        let srclen = crate::libc::strlen(src);
        if siz != 0 {
            let len = srclen.min(siz - 1);
            core::ptr::copy_nonoverlapping(src, dst, len);
            *dst.add(len) = b'\0';
        }
        srclen
    }
}

#[cfg(test)]
mod tests {
    use super::strlcpy;

    /// A source as long as the buffer or longer is cut to size - 1 bytes, nothing is
    /// written past size, and the return is the length of the source (truncation check).
    #[test]
    fn truncates_inside_the_buffer() {
        let mut buf = [b'x'; 8];
        let n = unsafe { strlcpy(buf.as_mut_ptr(), c"0123456789".as_ptr().cast(), 4) };
        assert_eq!(n, 10);
        assert_eq!(&buf, b"012\0xxxx");

        let n = unsafe { strlcpy(buf.as_mut_ptr(), c"abcd".as_ptr().cast(), 4) };
        assert_eq!(n, 4);
        assert_eq!(&buf, b"abc\0xxxx");
    }

    #[test]
    fn copies_a_short_source_and_writes_nothing_for_size_zero() {
        let mut buf = [b'x'; 8];
        let n = unsafe { strlcpy(buf.as_mut_ptr(), c"ab".as_ptr().cast(), 8) };
        assert_eq!(n, 2);
        assert_eq!(&buf, b"ab\0xxxxx");

        let n = unsafe { strlcpy(buf.as_mut_ptr(), c"zz".as_ptr().cast(), 0) };
        assert_eq!(n, 2);
        assert_eq!(&buf, b"ab\0xxxxx");
    }
}
