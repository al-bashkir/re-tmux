#![allow(clippy::disallowed_types)]

// reexport everything in libc from this module, then override things we want to change the interface for
pub use ::libc::*;

pub type wchar_t = core::ffi::c_int;

unsafe extern "C" {
    /// The environment of the process. Every access needs `unsafe`, because C code and `setenv`
    /// change it, and the pointer array can move.
    pub static mut environ: *mut *mut u8;
}

/// Free memory that `malloc`, `calloc`, `realloc` or `strdup` gave (`free`).
///
/// # Safety
///
/// `p` must be null, or a pointer from the C allocator that is not freed yet. The caller must not
/// use the memory after this call.
pub unsafe fn free_<T>(p: *mut T) {
    // SAFETY: the caller guarantees that `p` is null or a live C allocation.
    unsafe { ::libc::free(p as *mut c_void) }
}

/// A C stdio stream (`FILE`). The drop closes it (`fclose`; an error of it is not seen).
pub struct StdioFile(std::ptr::NonNull<FILE>);

impl StdioFile {
    /// Open a file (`fopen`). The error is the errno.
    pub fn open(path: &std::ffi::CStr, mode: &std::ffi::CStr) -> Result<StdioFile, i32> {
        // SAFETY: both strings are NUL-terminated and live for the call.
        let f = unsafe { ::libc::fopen(path.as_ptr(), mode.as_ptr()) };
        std::ptr::NonNull::new(f)
            .map(StdioFile)
            .ok_or_else(get_errno)
    }

    /// Write bytes (`fwrite`). The result is the number of bytes that were written, less than
    /// `data.len()` if the write failed.
    pub fn write(&mut self, data: &[u8]) -> usize {
        // SAFETY: the stream is open, and `data` is valid for its length.
        unsafe { ::libc::fwrite(data.as_ptr().cast(), 1, data.len(), self.0.as_ptr()) }
    }

    /// Read bytes (`fread`). The result is the number of bytes that were read, less than
    /// `buf.len()` at the end of the file or at an error (see `error`).
    pub fn read(&mut self, buf: &mut [u8]) -> usize {
        // SAFETY: the stream is open, and `buf` is valid for its length.
        unsafe { ::libc::fread(buf.as_mut_ptr().cast(), 1, buf.len(), self.0.as_ptr()) }
    }

    /// Did a read or a write of the stream fail (`ferror`)?
    pub fn error(&self) -> bool {
        // SAFETY: the stream is open.
        unsafe { ::libc::ferror(self.0.as_ptr()) != 0 }
    }
}

impl Drop for StdioFile {
    fn drop(&mut self) {
        // SAFETY: the stream is open, and nothing uses it after this.
        unsafe { ::libc::fclose(self.0.as_ptr()) };
    }
}

/// Match a shell pattern against a name (`fnmatch`).
///
/// # Safety
///
/// `pattern` and `name` must point to NUL-terminated strings that live for the whole call.
pub unsafe fn fnmatch(pattern: *const u8, name: *const u8, flags: c_int) -> c_int {
    // SAFETY: the caller guarantees that both are NUL-terminated strings that live for the call.
    unsafe { ::libc::fnmatch(pattern.cast(), name.cast(), flags) }
}

/// Does the shell pattern match the name (`fnmatch`)? An error of `fnmatch` is no match.
pub fn fnmatch_c(pattern: &std::ffi::CStr, name: &std::ffi::CStr, flags: c_int) -> bool {
    // SAFETY: both are NUL-terminated strings that live for the whole call.
    unsafe { ::libc::fnmatch(pattern.as_ptr(), name.as_ptr(), flags) == 0 }
}

/// Get the host name (`gethostname`).
///
/// # Safety
///
/// `name` must be valid for a write of `len` bytes.
pub unsafe fn gethostname(name: *mut u8, len: size_t) -> c_int {
    // SAFETY: the caller guarantees that `name` is valid for `len` bytes.
    unsafe { ::libc::gethostname(name.cast(), len) }
}

/// Copy one value of type `T` (`memcpy` of `size_of::<T>()` bytes). The result is `dest`.
///
/// # Safety
///
/// `src` must be valid for a read and `dest` for a write of one `T`, and the two ranges must not
/// overlap. The caller must make sure that a bitwise copy of the value is correct for `T`.
pub unsafe fn memcpy__<T>(dest: *mut T, src: *const T) -> *mut T {
    // SAFETY: the caller guarantees that both pointers are valid for `size_of::<T>()` bytes and
    // that the ranges do not overlap.
    unsafe { ::libc::memcpy(dest as *mut c_void, src as *const c_void, size_of::<T>()).cast() }
}

/// Set or read the locale of the process (`setlocale`).
///
/// # Safety
///
/// `locale` must be null or point to a NUL-terminated string that lives for the call. No other
/// thread may use the locale at the same time. The result is null or points to a string that is
/// valid only until the next `setlocale` call.
pub unsafe fn setlocale(category: i32, locale: *const u8) -> *mut u8 {
    // SAFETY: the caller guarantees that `locale` is null or a NUL-terminated string and that no
    // other thread uses the locale.
    unsafe { ::libc::setlocale(category, locale.cast()).cast() }
}

/// Copy a C string to new memory (`strdup`). The caller frees the result with [`free_`].
///
/// # Safety
///
/// `cs` must point to a NUL-terminated string that lives for the call.
pub unsafe fn strdup(cs: *const u8) -> *mut u8 {
    // SAFETY: the caller guarantees that `cs` is a NUL-terminated string.
    unsafe { ::libc::strdup(cs.cast()).cast() }
}

/// The length of a C string (`strlen`).
///
/// # Safety
///
/// `cs` must point to a NUL-terminated string.
pub unsafe fn strlen(cs: *const u8) -> usize {
    // SAFETY: the caller guarantees that `cs` is a NUL-terminated string.
    unsafe { ::libc::strlen(cs.cast()) }
}

/// The length of a C string, at most `maxlen` (`strnlen`).
///
/// # Safety
///
/// `cs` must be valid for a read up to its NUL byte or up to `maxlen` bytes, the first of the two.
pub unsafe fn strnlen(cs: *const u8, maxlen: usize) -> usize {
    // SAFETY: the caller guarantees that `cs` is readable up to its NUL or `maxlen` bytes.
    unsafe { ::libc::strnlen(cs.cast(), maxlen) }
}

/// Find the last byte `c` in a C string (`strrchr`). The result is null or points into `cs`.
///
/// # Safety
///
/// `cs` must point to a NUL-terminated string. The result is valid only as long as `cs` is.
pub unsafe fn strrchr(cs: *const u8, c: c_int) -> *mut u8 {
    // SAFETY: the caller guarantees that `cs` is a NUL-terminated string.
    unsafe { ::libc::strrchr(cs.cast(), c).cast() }
}

/// Parse an unsigned number (`strtoul`). For tests that compare a parser with glibc.
///
/// # Safety
///
/// `s` must point to a NUL-terminated string, and `endp` must be valid for a write of one pointer.
#[cfg(all(test, feature = "sixel"))]
pub unsafe fn strtoul(s: *const u8, endp: *mut *mut u8, base: i32) -> u64 {
    // SAFETY: the caller guarantees that `s` is a NUL-terminated string and `endp` is writable.
    unsafe { ::libc::strtoul(s.cast(), endp.cast(), base) }
}

/// strtoul in base 10 of `src` followed by a NUL: the value and the index where the number
/// ends. For tests that compare a parser with glibc.
#[cfg(all(test, feature = "sixel"))]
pub(crate) fn strtoul_decimal(src: &[u8]) -> (u64, usize) {
    let mut c = src.to_vec();
    c.push(0);
    let mut end: *mut u8 = std::ptr::null_mut();
    // SAFETY: c is a NUL-terminated buffer and end is valid for a write.
    let value = unsafe { strtoul(c.as_ptr(), &raw mut end, 10) };
    // SAFETY: strtoul sets end inside c.
    let end = unsafe { end.cast_const().offset_from(c.as_ptr()) };
    (value, end as usize)
}

pub fn time(t: *mut time_t) -> time_t {
    assert!(t.is_null());

    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_secs() as time_t
}

/// Read the time zone from the `TZ` variable and the system files (`tzset`).
///
/// # Safety
///
/// No other thread may change the environment or use the time zone state at the same time.
pub unsafe fn tzset() {
    unsafe extern "C" {
        fn tzset();
    }
    // SAFETY: the function has no argument. The caller guarantees that no other thread changes
    // the environment or the time zone state during the call.
    unsafe { tzset() }
}

/// Remove a file (`unlink`).
///
/// # Safety
///
/// `c` must point to a NUL-terminated string that lives for the call.
pub unsafe fn unlink(c: *const u8) -> i32 {
    // SAFETY: the caller guarantees that `c` is a NUL-terminated string.
    unsafe { ::libc::unlink(c.cast()) }
}

#[cfg(target_os = "linux")]
macro_rules! errno {
    () => {
        *::libc::__errno_location()
    };
}
#[cfg(target_os = "macos")]
macro_rules! errno {
    () => {
        *::libc::__error()
    };
}
pub(crate) use errno;

/// The `errno` of this thread.
#[cfg(target_os = "linux")]
pub fn get_errno() -> i32 {
    // SAFETY: __errno_location always gives the valid errno of this thread.
    unsafe { *::libc::__errno_location() }
}
#[cfg(target_os = "macos")]
pub fn get_errno() -> i32 {
    // SAFETY: __error always gives the valid errno of this thread.
    unsafe { *::libc::__error() }
}

/// `printf` with a newline. Like C stdio it ignores write errors, where
/// `println!` panics (a nested client whose pty is gone gets EIO).
macro_rules! c_println {
    ($($arg:tt)*) => {{
        use ::std::io::Write as _;
        _ = writeln!(::std::io::stdout(), $($arg)*);
    }};
}
pub(crate) use c_println;

/// `fprintf(stderr, ...)` with a newline; ignores write errors as C does.
macro_rules! c_eprintln {
    ($($arg:tt)*) => {{
        use ::std::io::Write as _;
        _ = writeln!(::std::io::stderr(), $($arg)*);
    }};
}
pub(crate) use c_eprintln;

unsafe extern "C" {
    #[link_name = "wcwidth"]
    fn c_wcwidth(c: wchar_t) -> i32;
    #[link_name = "mbrtowc"]
    fn c_mbrtowc(pwc: *mut wchar_t, s: *const u8, n: usize, ps: *mut MbState) -> usize;
    #[link_name = "wcrtomb"]
    fn c_wcrtomb(s: *mut u8, wc: wchar_t, ps: *mut MbState) -> usize;
}

#[cfg(feature = "utf8proc")]
unsafe extern "C" {
    fn utf8proc_wcwidth(_: wchar_t) -> i32;
    fn utf8proc_mbtowc(_: *mut wchar_t, _: *const u8, _: usize) -> i32;
    fn utf8proc_wctomb(_: *mut u8, _: wchar_t) -> i32;
}

/// A multibyte conversion state, all zero: the initial state. It is bigger than `mbstate_t` of
/// glibc (8 bytes) and of macOS (128 bytes).
#[repr(C, align(16))]
struct MbState([u8; 128]);

impl MbState {
    const fn new() -> Self {
        Self([0; 128])
    }
}

/// The longest multibyte character of any locale (`MB_LEN_MAX` of glibc is 16).
const MB_LEN_MAX: usize = 32;

/// Result of reading one character with [`mbrtowc`].
#[derive(Copy, Clone, Debug, Eq, PartialEq)]
pub enum MbChar {
    /// A character.
    Char(wchar_t),
    /// A NUL character.
    Nul,
    /// Not a character, or only the start of one. Holds the `errno` after the call.
    Invalid(i32),
}

/// Read the first character of `s` in the locale of `LC_CTYPE`, from a fresh state (as
/// `mbtowc` after a reset). A character that is cut by the end of `s` is `Invalid`, as for
/// `mbtowc`: `mbrtowc` says "incomplete" for it and `errno` is not set.
pub fn mbrtowc(s: &[u8]) -> MbChar {
    let mut wc: wchar_t = 0;
    #[cfg(feature = "utf8proc")]
    // SAFETY: wc is valid for a write and s is valid for s.len() bytes.
    let value = unsafe { utf8proc_mbtowc(&raw mut wc, s.as_ptr(), s.len()) };
    #[cfg(not(feature = "utf8proc"))]
    let value = {
        let mut state = MbState::new();
        // SAFETY: wc is valid for a write, s is valid for s.len() bytes and state is a zeroed
        // buffer that is big enough for an mbstate_t.
        let n = unsafe { c_mbrtowc(&raw mut wc, s.as_ptr(), s.len(), &raw mut state) };
        // (size_t)-1 is an invalid sequence and (size_t)-2 an incomplete one: both are -1.
        if n >= usize::MAX - 1 { -1 } else { n as i32 }
    };
    match value {
        -1 => MbChar::Invalid(get_errno()),
        0 => MbChar::Nul,
        _ => MbChar::Char(wc),
    }
}

/// Write the bytes of the character `wc` in the locale of `LC_CTYPE`, from a fresh state, to
/// the start of `out`. Gives the number of bytes, or the `errno` if `wc` is not a character.
/// A character that does not fit in `out` is an `EILSEQ` error (nothing is written).
pub fn wcrtomb(wc: wchar_t, out: &mut [u8]) -> Result<usize, i32> {
    let mut buf = [0u8; MB_LEN_MAX];
    #[cfg(feature = "utf8proc")]
    // SAFETY: buf is valid for the bytes of one character.
    let n = unsafe { utf8proc_wctomb(buf.as_mut_ptr(), wc) };
    #[cfg(not(feature = "utf8proc"))]
    let n = {
        let mut state = MbState::new();
        // SAFETY: buf is as long as the longest character and state is a zeroed buffer that is
        // big enough for an mbstate_t.
        let n = unsafe { c_wcrtomb(buf.as_mut_ptr(), wc, &raw mut state) };
        if n == usize::MAX { -1 } else { n as i32 }
    };
    if n < 0 {
        return Err(get_errno());
    }
    let n = n as usize;
    match (buf.get(..n), out.get_mut(..n)) {
        (Some(from), Some(to)) => {
            to.copy_from_slice(from);
            Ok(n)
        }
        _ => Err(::libc::EILSEQ),
    }
}

/// The width of a character in cells: -1 if it cannot be printed (`wcwidth`).
pub fn wcwidth(wc: wchar_t) -> i32 {
    // SAFETY: the function only reads its argument.
    unsafe { c_wcwidth(wc) }
}

/// The width of a character in cells, from utf8proc.
#[cfg(feature = "utf8proc")]
pub fn utf8proc_width(wc: wchar_t) -> i32 {
    // SAFETY: the function only reads its argument.
    unsafe { utf8proc_wcwidth(wc) }
}

/// The formats of [`sscanf_rgb`]: three numbers, as for `sscanf` of glibc. The text after the
/// third number is not read.
#[derive(Copy, Clone, Debug)]
pub enum ScanRgb {
    /// `rgb:%02x/%02x/%02x`
    RgbHex2,
    /// `#%02x%02x%02x`
    HashHex2,
    /// `rgb:%04x/%04x/%04x`
    RgbHex4,
    /// `#%04x%04x%04x`
    HashHex4,
    /// `%d,%d,%d`: a number that is too big for `int` keeps its low 32 bits, as in C.
    Decimal,
}

/// Read three numbers from the start of `s` with `sscanf`. None unless all three match.
pub fn sscanf_rgb(s: &std::ffi::CStr, format: ScanRgb) -> Option<[u32; 3]> {
    let format: &std::ffi::CStr = match format {
        ScanRgb::RgbHex2 => c"rgb:%02x/%02x/%02x",
        ScanRgb::HashHex2 => c"#%02x%02x%02x",
        ScanRgb::RgbHex4 => c"rgb:%04x/%04x/%04x",
        ScanRgb::HashHex4 => c"#%04x%04x%04x",
        ScanRgb::Decimal => c"%d,%d,%d",
    };
    let mut v = [0u32; 3];
    let [a, b, c] = &mut v;
    let (a, b, c) = (
        std::ptr::from_mut(a),
        std::ptr::from_mut(b),
        std::ptr::from_mut(c),
    );
    // SAFETY: s and format are NUL-terminated. Each format has three conversions of one int
    // or unsigned int, and a, b and c are valid for a write of 4 bytes.
    let n = unsafe { ::libc::sscanf(s.as_ptr(), format.as_ptr(), a, b, c) };
    (n == 3).then_some(v)
}

/// Read `cmyk:%lf/%lf/%lf/%lf` from the start of `s` with `sscanf`. None unless all four
/// numbers match.
pub fn sscanf_cmyk(s: &std::ffi::CStr) -> Option<[f64; 4]> {
    let mut v = [0f64; 4];
    let [a, b, c, d] = &mut v;
    let (a, b, c, d) = (
        std::ptr::from_mut(a),
        std::ptr::from_mut(b),
        std::ptr::from_mut(c),
        std::ptr::from_mut(d),
    );
    // SAFETY: s and the format are NUL-terminated. The format has four %lf conversions and
    // a, b, c and d are valid for a write of a double.
    let n = unsafe { ::libc::sscanf(s.as_ptr(), c"cmyk:%lf/%lf/%lf/%lf".as_ptr(), a, b, c, d) };
    (n == 4).then_some(v)
}

/// Read `cmy:%lf/%lf/%lf` from the start of `s` with `sscanf`. None unless all three numbers
/// match.
pub fn sscanf_cmy(s: &std::ffi::CStr) -> Option<[f64; 3]> {
    let mut v = [0f64; 3];
    let [a, b, c] = &mut v;
    let (a, b, c) = (
        std::ptr::from_mut(a),
        std::ptr::from_mut(b),
        std::ptr::from_mut(c),
    );
    // SAFETY: s and the format are NUL-terminated. The format has three %lf conversions and
    // a, b and c are valid for a write of a double.
    let n = unsafe { ::libc::sscanf(s.as_ptr(), c"cmy:%lf/%lf/%lf".as_ptr(), a, b, c) };
    (n == 3).then_some(v)
}

/// Read `%x` from the start of `s` with `sscanf`: white space, a sign and a 0x prefix are
/// allowed, and a number over 32 bits keeps its low 32 bits. None if there is no number.
pub fn sscanf_hex(s: &std::ffi::CStr) -> Option<u32> {
    let mut v = 0u32;
    // SAFETY: s and the format are NUL-terminated. The format has one %x conversion and
    // &mut v is valid for a write of an unsigned int.
    let n = unsafe { ::libc::sscanf(s.as_ptr(), c"%x".as_ptr(), &raw mut v) };
    (n == 1).then_some(v)
}

/// Read `User%u` from the start of `s` with `sscanf`: white space and a sign are allowed
/// before the number. None if there is no number.
pub fn sscanf_user(s: &std::ffi::CStr) -> Option<u32> {
    let mut v = 0u32;
    // SAFETY: s and the format are NUL-terminated. The format has one %u conversion and
    // &mut v is valid for a write of an unsigned int.
    let n = unsafe { ::libc::sscanf(s.as_ptr(), c"User%u".as_ptr(), &raw mut v) };
    (n == 1).then_some(v)
}

/// Read `pause-after=%u` from the start of `s` with `sscanf`: white space and a sign are allowed
/// before the number, and text after it is ignored. None if there is no number.
pub fn sscanf_pause_after(s: &std::ffi::CStr) -> Option<u32> {
    let mut v = 0u32;
    // SAFETY: s and the format are NUL-terminated. The format has one %u conversion and
    // &mut v is valid for a write of an unsigned int.
    let n = unsafe { ::libc::sscanf(s.as_ptr(), c"pause-after=%u".as_ptr(), &raw mut v) };
    (n == 1).then_some(v)
}

/// Read `%ux%u` from the start of `s` with `sscanf`: white space and a sign are allowed before
/// each number, and a number over 32 bits is cut as `sscanf` does. None unless both numbers match.
pub fn sscanf_size(s: &std::ffi::CStr) -> Option<[u32; 2]> {
    let mut v = [0u32; 2];
    let [a, b] = &mut v;
    let (a, b) = (std::ptr::from_mut(a), std::ptr::from_mut(b));
    // SAFETY: s and the format are NUL-terminated. The format has two %u conversions, and a and
    // b are valid for a write of an unsigned int.
    let n = unsafe { ::libc::sscanf(s.as_ptr(), c"%ux%u".as_ptr(), a, b) };
    (n == 2).then_some(v)
}

/// Read `%u,%u` from the start of `s` with `sscanf`, as [`sscanf_size`] does for `%ux%u`.
pub fn sscanf_size_comma(s: &std::ffi::CStr) -> Option<[u32; 2]> {
    let mut v = [0u32; 2];
    let [a, b] = &mut v;
    let (a, b) = (std::ptr::from_mut(a), std::ptr::from_mut(b));
    // SAFETY: s and the format are NUL-terminated. The format has two %u conversions, and a and
    // b are valid for a write of an unsigned int.
    let n = unsafe { ::libc::sscanf(s.as_ptr(), c"%u,%u".as_ptr(), a, b) };
    (n == 2).then_some(v)
}

/// Read `@%u:%ux%u` from the start of `s` with `sscanf`: the window and the size. None unless
/// all three numbers match.
pub fn sscanf_window_size(s: &std::ffi::CStr) -> Option<[u32; 3]> {
    let mut v = [0u32; 3];
    let [a, b, c] = &mut v;
    let (a, b, c) = (
        std::ptr::from_mut(a),
        std::ptr::from_mut(b),
        std::ptr::from_mut(c),
    );
    // SAFETY: s and the format are NUL-terminated. The format has three %u conversions, and a, b
    // and c are valid for a write of an unsigned int.
    let n = unsafe { ::libc::sscanf(s.as_ptr(), c"@%u:%ux%u".as_ptr(), a, b, c) };
    (n == 3).then_some(v)
}

/// Read `@%u:` from the start of `s` with `sscanf`: the number counts when the colon is
/// missing. None if there is no number.
pub fn sscanf_window(s: &std::ffi::CStr) -> Option<u32> {
    let mut v = 0u32;
    // SAFETY: s and the format are NUL-terminated. The format has one %u conversion and
    // &mut v is valid for a write of an unsigned int.
    let n = unsafe { ::libc::sscanf(s.as_ptr(), c"@%u:".as_ptr(), &raw mut v) };
    (n == 1).then_some(v)
}

/// Read `%%%u` (a percent sign and a number) from the start of `s` with `sscanf`: white space and
/// a sign are allowed before the number, and text after it is ignored. None if there is no number.
pub fn sscanf_pane(s: &std::ffi::CStr) -> Option<u32> {
    let mut v = 0u32;
    // SAFETY: s and the format are NUL-terminated. The format has one %u conversion and
    // &mut v is valid for a write of an unsigned int.
    let n = unsafe { ::libc::sscanf(s.as_ptr(), c"%%%u".as_ptr(), &raw mut v) };
    (n == 1).then_some(v)
}

/// The terminal settings of a file descriptor, or None if the call fails (`tcgetattr`).
pub fn tcgetattr_fd(fd: i32) -> Option<::libc::termios> {
    // SAFETY: a `termios` is plain data, and all zero is a valid value of it.
    let mut tio: ::libc::termios = unsafe { std::mem::zeroed() };
    // SAFETY: `&mut tio` is valid for a write of a `termios`.
    (unsafe { ::libc::tcgetattr(fd, &raw mut tio) } == 0).then_some(tio)
}

/// Does `s` start with `prefix`, with the case of the letters ignored by the rules of the
/// locale (`strncasecmp`)?
pub fn starts_with_nocase(s: &std::ffi::CStr, prefix: &std::ffi::CStr) -> bool {
    // SAFETY: both are NUL-terminated, and strncasecmp reads at most the length of the prefix,
    // and stops at a NUL.
    unsafe { ::libc::strncasecmp(s.as_ptr(), prefix.as_ptr(), prefix.to_bytes().len()) == 0 }
}

/// Set one value of type `T` to zero bytes (`memset`). The result is `dest`.
///
/// # Safety
///
/// `dest` must be valid for a write of one `T`, and all zero bytes must be a valid value of `T`.
#[inline]
pub unsafe fn memset0<T>(dest: *mut T) -> *mut T {
    // SAFETY: the caller guarantees that `dest` is valid for `size_of::<T>()` bytes.
    unsafe { libc::memset(dest.cast(), 0, size_of::<T>()).cast() }
}

/// Compile a POSIX regular expression (`regcomp`).
///
/// # Safety
///
/// `preg` must be valid for a write of a `regex_t`, and `pattern` must point to a NUL-terminated
/// string that lives for the call. If the result is 0, the caller must free the `regex_t` with
/// `regfree` and must not use it before it is compiled.
pub unsafe fn regcomp(preg: *mut regex_t, pattern: *const u8, cflags: i32) -> i32 {
    // SAFETY: the caller guarantees that `preg` is writable and `pattern` is a NUL-terminated
    // string.
    unsafe { ::libc::regcomp(preg, pattern.cast(), cflags) }
}

/// Find the paths that match a pattern (`glob`).
///
/// # Safety
///
/// `pattern` must point to a NUL-terminated string that lives for the call. `pglob` must be valid
/// for a write of a `glob_t`. If the call fills `pglob`, the caller must free it with `globfree`.
/// `errfunc` is None or a function that is sound to call with a path and an errno.
pub unsafe fn glob(
    pattern: *const u8,
    flags: i32,
    errfunc: Option<extern "C" fn(epath: *const c_char, errno: c_int) -> c_int>,
    pglob: *mut glob_t,
) -> i32 {
    // SAFETY: the caller guarantees that `pattern` is a NUL-terminated string and `pglob` is
    // writable.
    unsafe { ::libc::glob(pattern.cast(), flags, errfunc, pglob) }
}

/// The paths that match a glob pattern, in the order that `glob` gives them. The pattern ends at
/// its first NUL byte (C reads a string). The error is the result of `glob`.
pub fn glob_paths(pattern: &[u8]) -> Result<Vec<Vec<u8>>, c_int> {
    let pattern = std::ffi::CString::new(crate::until_nul(pattern)).unwrap_or_default();
    let mut g = std::mem::MaybeUninit::<glob_t>::uninit();

    // SAFETY: `pattern` is a NUL-terminated string that lives for the call. `glob` fills `g` when
    // it gives 0, and `globfree` is called on it in every case (as the C code does): the paths
    // are NUL-terminated strings that are valid until then, and `gl_pathc` of them are in
    // `gl_pathv`.
    unsafe {
        let result = glob(pattern.as_ptr().cast(), 0, None, g.as_mut_ptr());
        if result != 0 {
            globfree(g.as_mut_ptr());
            return Err(result);
        }
        let paths = (0..(*g.as_ptr()).gl_pathc)
            .map(|j| {
                std::ffi::CStr::from_ptr((*(*g.as_ptr()).gl_pathv.add(j)).cast())
                    .to_bytes()
                    .to_vec()
            })
            .collect();
        globfree(g.as_mut_ptr());
        Ok(paths)
    }
}

/// Run a compiled regular expression on a string (`regexec`).
///
/// # Safety
///
/// `preg` must point to a `regex_t` that `regcomp` compiled and that is not freed. `input` must
/// point to a NUL-terminated string. `pmatch` must be valid for a write of `nmatch` values of
/// `regmatch_t`, or `nmatch` must be 0.
pub unsafe fn regexec(
    preg: *const regex_t,
    input: *const u8,
    nmatch: usize,
    pmatch: *mut regmatch_t,
    eflags: i32,
) -> i32 {
    // SAFETY: the caller guarantees that `preg` is compiled, `input` is a NUL-terminated string
    // and `pmatch` has room for `nmatch` values.
    unsafe { ::libc::regexec(preg, input.cast(), nmatch, pmatch, eflags) }
}

/// A compiled POSIX regular expression, freed when it is dropped.
pub struct Regex {
    re: regex_t,
}

/// The number of match positions that `Regex::exec` gives: the whole match and nine groups.
pub const REGEX_MATCHES: usize = 10;

impl Regex {
    /// Compile the pattern. None if it is not a valid expression.
    pub fn new(pattern: &std::ffi::CStr, flags: i32) -> Option<Self> {
        // SAFETY: regex_t is plain data, and regcomp fills it.
        let mut re: regex_t = unsafe { std::mem::zeroed() };
        // SAFETY: re is valid and the pattern is a C string.
        if unsafe { ::libc::regcomp(&mut re, pattern.as_ptr(), flags) } != 0 {
            return None;
        }
        Some(Self { re })
    }

    /// Search the text, which must end with a NUL (the search stops at the first NUL). The
    /// positions of the match and of its groups, or None if there is no match or no NUL. A group
    /// that took no part in the match has the position -1.
    pub fn exec(&self, text: &[u8]) -> Option<[regmatch_t; REGEX_MATCHES]> {
        self.exec_flags(text, 0)
    }

    /// As `exec`, with the flags of `regexec` (for example `REG_NOTBOL`: the start of the text is
    /// not the start of a line).
    pub fn exec_flags(&self, text: &[u8], eflags: i32) -> Option<[regmatch_t; REGEX_MATCHES]> {
        if text.last() != Some(&0) {
            return None;
        }
        let mut m = [regmatch_t {
            rm_so: -1,
            rm_eo: -1,
        }; REGEX_MATCHES];
        // SAFETY: self.re was compiled, the text ends with a NUL, and m has room for the matches.
        let result = unsafe {
            ::libc::regexec(
                &self.re,
                text.as_ptr().cast(),
                REGEX_MATCHES,
                m.as_mut_ptr(),
                eflags,
            )
        };
        (result == 0).then_some(m)
    }
}

impl Drop for Regex {
    fn drop(&mut self) {
        // SAFETY: self.re was compiled and nothing frees it again.
        unsafe { ::libc::regfree(&mut self.re) }
    }
}

/// The name of this host, or none if the system gives none. A name that fills the buffer still ends
/// with a NUL byte.
pub fn host_name() -> Option<Vec<u8>> {
    let mut host = [0u8; crate::compat::HOST_NAME_MAX + 1];
    // SAFETY: the buffer has room for the length that is given, and the call writes at most that
    // many bytes.
    if unsafe { ::libc::gethostname(host.as_mut_ptr().cast(), host.len()) } != 0 {
        return None;
    }
    // The buffer starts as zeros, so a name that fills it still ends with a NUL byte.
    Some(crate::until_nul(&host).to_vec())
}

/// Is the byte punctuation (`ispunct` of the C locale)?
pub fn is_punct(c: u8) -> bool {
    // SAFETY: ispunct takes any value of an unsigned char.
    unsafe { ::libc::ispunct(i32::from(c)) != 0 }
}

/// The login name of a user, or none if the user is not known.
pub fn user_name(uid: uid_t) -> Option<Vec<u8>> {
    // SAFETY: getpwuid gives null or a record that stays valid until the next call of a getpw
    // function; the name in it is a C string, and it is copied before that.
    unsafe {
        let pw = ::libc::getpwuid(uid);
        (!pw.is_null()).then(|| std::ffi::CStr::from_ptr((*pw).pw_name).to_bytes().to_vec())
    }
}

/// The home directory of the user of a name, or of the user of the process if the name is empty.
/// None if the user is not known, has no home directory, or the name has a NUL byte.
pub fn user_home(name: &[u8]) -> Option<Vec<u8>> {
    // SAFETY: the name is a C string that lives through the call. The record that `getpw*` gives
    // is null or valid until the next call of one of them, and the directory is copied before
    // that.
    unsafe {
        let pw = if name.is_empty() {
            ::libc::getpwuid(::libc::getuid())
        } else {
            ::libc::getpwnam(std::ffi::CString::new(name).ok()?.as_ptr())
        };
        let dir = std::ptr::NonNull::new(pw)?.as_ref().pw_dir;
        (!dir.is_null()).then(|| std::ffi::CStr::from_ptr(dir).to_bytes().to_vec())
    }
}

/// The ID and the login name of the user of a name, or none if the user is not known.
pub fn user_by_name(name: &std::ffi::CStr) -> Option<(uid_t, Vec<u8>)> {
    // SAFETY: getpwnam takes a C string and gives null or a record that stays valid until the next
    // call of a getpw function; the name in it is a C string, and it is copied before that.
    unsafe {
        let pw = ::libc::getpwnam(name.as_ptr());
        (!pw.is_null()).then(|| {
            (
                (*pw).pw_uid,
                std::ffi::CStr::from_ptr((*pw).pw_name).to_bytes().to_vec(),
            )
        })
    }
}

/// The ID and the name of the group of a name, or none if the group is not known.
pub fn group_by_name(name: &std::ffi::CStr) -> Option<(gid_t, Vec<u8>)> {
    // SAFETY: getgrnam takes a C string and gives null or a record that stays valid until the next
    // call of a getgr function; the name in it is a C string, and it is copied before that.
    unsafe {
        let gr = ::libc::getgrnam(name.as_ptr());
        (!gr.is_null()).then(|| {
            (
                (*gr).gr_gid,
                std::ffi::CStr::from_ptr((*gr).gr_name).to_bytes().to_vec(),
            )
        })
    }
}

/// The name of the group of an ID, or none if the group is not known.
pub fn group_name(gid: gid_t) -> Option<Vec<u8>> {
    // SAFETY: getgrgid gives null or a record that stays valid until the next call of a getgr
    // function; the name in it is a C string, and it is copied before that.
    unsafe {
        let gr = ::libc::getgrgid(gid);
        (!gr.is_null()).then(|| std::ffi::CStr::from_ptr((*gr).gr_name).to_bytes().to_vec())
    }
}

/// A `tm` with every field zero.
pub fn tm_zeroed() -> tm {
    // SAFETY: tm is plain C data, for which all zero bytes are valid (the zone name is null).
    unsafe { std::mem::zeroed() }
}

/// The local time of a time stamp (`localtime_r`), or none if the time cannot be converted.
pub fn local_time(t: time_t) -> Option<tm> {
    let mut out = tm_zeroed();
    // SAFETY: both pointers are valid for the call, which writes `out` and gives null on failure.
    let done = unsafe { ::libc::localtime_r(&t, &mut out) };
    (!done.is_null()).then_some(out)
}

/// Write a time with a `strftime` format into a buffer of `max` bytes (the text and its NUL). None
/// if the result is empty or does not fit: `strftime` gives 0 for both. The format ends at its
/// first NUL byte.
pub fn strftime_bytes(format: &[u8], time: &tm, max: usize) -> Option<Vec<u8>> {
    let format = std::ffi::CString::new(crate::until_nul(format)).unwrap_or_default();
    let mut out = vec![0u8; max];
    // SAFETY: `out` has room for `max` bytes, the format is a C string and `time` is valid.
    let n = unsafe { ::libc::strftime(out.as_mut_ptr().cast(), max, format.as_ptr(), time) };
    if n == 0 {
        return None;
    }
    out.truncate(n);
    Some(out)
}

/// The text of a time in the style of `ctime` (without the new line that `ctime` adds), or none
/// if the time cannot be converted.
pub fn ctime_bytes(t: time_t) -> Option<Vec<u8>> {
    // The text of `ctime_r` is at most 26 bytes.
    let mut out = [0u8; 32];
    // SAFETY: the buffer has more than the 26 bytes that `ctime_r` writes.
    let done = unsafe { ::libc::ctime_r(&t, out.as_mut_ptr().cast()) };
    if done.is_null() {
        return None;
    }
    let text = crate::until_nul(&out);
    Some(
        text.split(|&b| b == b'\n')
            .next()
            .unwrap_or_default()
            .to_vec(),
    )
}

/// `strtod` on the bytes of a text (a C string ends at its first NUL byte): the value and the
/// number of bytes that the number takes. The number is 0 when the text starts with no number.
pub fn strtod_prefix(text: &[u8]) -> (f64, usize) {
    let mut c_text = crate::until_nul(text).to_vec();
    c_text.push(0);
    let mut end: *mut ::libc::c_char = std::ptr::null_mut();
    // SAFETY: the text ends with a NUL byte, and `end` is valid for a write.
    let value = unsafe { ::libc::strtod(c_text.as_ptr().cast(), &raw mut end) };
    // SAFETY: strtod sets `end` to a position in the text, or to its start.
    let taken = unsafe { end.cast_const().offset_from(c_text.as_ptr().cast()) };
    (value, usize::try_from(taken).unwrap_or_default())
}

/// `strtol` on the bytes of a text (a C string ends at its first NUL byte): the value and the
/// number of bytes that the number takes. The number is 0 when the text starts with no number.
pub fn strtol_prefix(text: &[u8], base: c_int) -> (i64, usize) {
    let mut c_text = crate::until_nul(text).to_vec();
    c_text.push(0);
    let mut end: *mut ::libc::c_char = std::ptr::null_mut();
    // SAFETY: the text ends with a NUL byte, and `end` is valid for a write.
    let value = unsafe { ::libc::strtol(c_text.as_ptr().cast(), &raw mut end, base) };
    // SAFETY: strtol sets `end` to a position in the text, or to its start.
    let taken = unsafe { end.cast_const().offset_from(c_text.as_ptr().cast()) };
    (value, usize::try_from(taken).unwrap_or_default())
}

/// Does the shell pattern match the text (`fnmatch`)? Both end at their first NUL byte. An error of
/// `fnmatch` is no match.
pub fn fnmatch_bytes(pattern: &[u8], text: &[u8], flags: c_int) -> bool {
    let pattern = std::ffi::CString::new(crate::until_nul(pattern)).unwrap_or_default();
    let text = std::ffi::CString::new(crate::until_nul(text)).unwrap_or_default();
    fnmatch_c(&pattern, &text, flags)
}

/// The directory part of a path, as `dirname` gives it (the path ends at its first NUL byte).
pub fn dirname_bytes(path: &[u8]) -> Vec<u8> {
    // `dirname` can write to its argument, so it gets a copy.
    let mut copy = crate::until_nul(path).to_vec();
    copy.push(0);
    // SAFETY: the copy is a C string that `dirname` may change, and the result points into it
    // or to a constant ".", both of which live until the bytes are copied.
    unsafe { std::ffi::CStr::from_ptr(::libc::dirname(copy.as_mut_ptr().cast())) }
        .to_bytes()
        .to_vec()
}

/// A pointer to a `timeval` that compares by the time it points to.
pub struct timer(*const libc::timeval);
impl timer {
    /// Make a `timer` from a pointer.
    ///
    /// # Safety
    ///
    /// `ptr` must point to a valid `timeval` for as long as the `timer` is compared.
    pub unsafe fn new(ptr: *const libc::timeval) -> Self {
        Self(ptr)
    }
}
impl Eq for timer {}
impl PartialEq for timer {
    fn eq(&self, other: &Self) -> bool {
        // SAFETY: `timer::new` makes the caller keep both pointers valid while they are compared.
        unsafe { (*self.0).tv_sec == (*other.0).tv_sec && (*self.0).tv_usec == (*other.0).tv_usec }
    }
}
impl Ord for timer {
    fn cmp(&self, other: &Self) -> std::cmp::Ordering {
        // SAFETY: `timer::new` makes the caller keep both pointers valid while they are compared.
        unsafe {
            if (*self.0).tv_sec == (*other.0).tv_sec {
                (*self.0).tv_usec.cmp(&(*other.0).tv_usec)
            } else {
                (*self.0).tv_sec.cmp(&(*other.0).tv_sec)
            }
        }
    }
}
impl PartialOrd for timer {
    fn partial_cmp(&self, other: &Self) -> Option<std::cmp::Ordering> {
        Some(self.cmp(other))
    }
}

/// Compare a C string with a Rust string, with the case of ASCII letters ignored.
///
/// # Safety
///
/// `left` must point to a NUL-terminated string that lives for the call.
pub unsafe fn strcasecmp_(left: *const u8, right: &'static str) -> std::cmp::Ordering {
    // SAFETY: the caller guarantees that `left` is NUL-terminated. Every read is at an index
    // whose earlier bytes are all not NUL (the loop returns at the first NUL), so no read goes
    // past the NUL.
    unsafe {
        for (i, r_ch) in right.bytes().enumerate() {
            let l_ch = *left.add(i);

            if l_ch == b'\0' {
                return std::cmp::Ordering::Less;
            }

            match l_ch.to_ascii_lowercase().cmp(&r_ch.to_ascii_lowercase()) {
                std::cmp::Ordering::Equal => continue,
                value => return value,
            }
        }

        if *left.add(right.len()) == b'\0' {
            std::cmp::Ordering::Equal
        } else {
            std::cmp::Ordering::Greater
        }
    }
}

/// Are a C string and a Rust string equal, with the case of ASCII letters ignored?
///
/// # Safety
///
/// `left` must point to a NUL-terminated string that lives for the call.
pub unsafe fn strcaseeq_(left: *const u8, right: &'static str) -> bool {
    // SAFETY: the caller guarantees that `left` is a NUL-terminated string.
    unsafe { matches!(strcasecmp_(left, right), std::cmp::Ordering::Equal) }
}

/// The text of an errno (`strerror`).
///
/// # Safety
///
/// No other thread may call `strerror` while the result is used, because the text can live in a
/// buffer that the next call changes. The result must not live longer than that.
pub unsafe fn strerror<'a>(n: c_int) -> std::borrow::Cow<'a, str> {
    // SAFETY: `strerror` gives a valid NUL-terminated string. The caller guarantees that it stays
    // valid for the life of the result.
    unsafe { crate::cstr_to_str(::libc::strerror(n).cast()) }
}

/// The text of an errno, as `strerror` gives it (the text of `std::io::Error` has the number of
/// the error after it).
pub fn strerror_text(n: c_int) -> String {
    let text = std::io::Error::from_raw_os_error(n).to_string();
    match text.strip_suffix(&format!(" (os error {n})")) {
        Some(text) => text.to_owned(),
        None => text,
    }
}

/// The name of the terminal of a file descriptor (`ttyname`). The result is null on failure.
///
/// # Safety
///
/// The result points to a static buffer that the next `ttyname` call changes. The caller must
/// copy the name at once and must not call `ttyname` from another thread at the same time.
pub unsafe fn ttyname(fd: i32) -> *mut u8 {
    // SAFETY: `ttyname` takes no pointer. The caller guarantees the use rules of its static
    // buffer.
    unsafe { ::libc::ttyname(fd).cast() }
}

/// The last part of a path, as POSIX `basename` gives it: slashes at the end do not count, "/" and
/// "//" give "/", an empty path gives ".", and "." and ".." are names. (`Path::file_name` skips
/// "." and has no name for "/", "" and "..".)
pub(crate) fn basename_bytes(path: &[u8]) -> &[u8] {
    if path.is_empty() {
        return b".";
    }
    let Some(end) = path.iter().rposition(|&b| b != b'/') else {
        return b"/";
    };
    let path = &path[..=end];
    let start = path.iter().rposition(|&b| b == b'/').map_or(0, |i| i + 1);
    &path[start..]
}

#[cfg(test)]
mod basename_tests {
    use super::basename_bytes;

    #[test]
    fn bytes_that_are_not_utf8_stay() {
        assert_eq!(basename_bytes(b"/usr/\xffbad/"), b"\xffbad");
    }

    #[test]
    fn last_part_of_a_path() {
        assert_eq!(basename_bytes(b"/usr/bin/vim"), b"vim");
        assert_eq!(basename_bytes(b"vim"), b"vim");
        assert_eq!(basename_bytes(b"a/b"), b"b");
        assert_eq!(basename_bytes(b"/usr"), b"usr");
    }

    #[test]
    fn slashes_at_the_end_do_not_count() {
        assert_eq!(basename_bytes(b"/usr/bin/"), b"bin");
        assert_eq!(basename_bytes(b"a//b//"), b"b");
    }

    #[test]
    fn only_slashes_and_nothing() {
        assert_eq!(basename_bytes(b"/"), b"/");
        assert_eq!(basename_bytes(b"//"), b"/");
        assert_eq!(basename_bytes(b""), b".");
    }

    #[test]
    fn dot_and_dot_dot_are_names() {
        assert_eq!(basename_bytes(b"/usr/bin/."), b".");
        assert_eq!(basename_bytes(b"/usr/.."), b"..");
        assert_eq!(basename_bytes(b".."), b"..");
        assert_eq!(basename_bytes(b"."), b".");
    }
}

#[cfg(test)]
mod errno_tests {
    use super::*;

    #[test]
    fn the_text_of_an_errno_is_the_one_of_strerror() {
        for n in [
            ::libc::ENOENT,
            ::libc::EACCES,
            ::libc::EISDIR,
            ::libc::EIO,
            9999,
        ] {
            // SAFETY: strerror gives a string that is valid until the next call.
            let text = unsafe { strerror(n) };
            assert_eq!(strerror_text(n), text);
        }
        assert_eq!(strerror_text(::libc::ENOENT), "No such file or directory");
    }
}

/// Set the locale of the tests to UTF-8, which the multibyte functions need.
#[cfg(test)]
pub fn set_utf8_locale() {
    // SAFETY: both locale names are NUL-terminated.
    unsafe {
        if setlocale(LC_CTYPE, crate::c!("C.UTF-8")).is_null() {
            setlocale(LC_CTYPE, crate::c!("en_US.UTF-8"));
        }
    }
}

#[cfg(test)]
mod multibyte_tests {
    use super::*;

    fn utf8_locale() {
        // SAFETY: both locale names are NUL-terminated.
        unsafe {
            if setlocale(LC_CTYPE, crate::c!("C.UTF-8")).is_null() {
                setlocale(LC_CTYPE, crate::c!("en_US.UTF-8"));
            }
        }
    }

    #[test]
    fn mbrtowc_reads_the_first_character() {
        utf8_locale();
        assert_eq!(mbrtowc(b"a"), MbChar::Char('a' as wchar_t));
        assert_eq!(mbrtowc("\u{e9}".as_bytes()), MbChar::Char(0xe9));
        assert_eq!(mbrtowc("\u{4e2d}x".as_bytes()), MbChar::Char(0x4e2d));
        assert_eq!(mbrtowc("\u{1f600}".as_bytes()), MbChar::Char(0x1f600));
        // As mbtowc did: a value above U+10FFFF with a valid 4 byte form is a character.
        assert_eq!(mbrtowc(b"\xf4\x90\x80\x80"), MbChar::Char(0x110000));
        assert_eq!(mbrtowc(b"\0a"), MbChar::Nul);
    }

    #[test]
    fn mbrtowc_rejects_bad_bytes() {
        utf8_locale();
        let bad = |s: &[u8]| matches!(mbrtowc(s), MbChar::Invalid(_));
        // Cut in the middle of a character (mbrtowc says "incomplete"), also with no bytes.
        assert!(bad(b"\xe4\xb8"));
        assert!(bad(b"\xf0\x9f\x98"));
        assert!(bad(b""));
        // Stray continuation byte, overlong form, surrogate, byte that never starts one.
        assert!(bad(b"\x80"));
        assert!(bad(b"\xc0\x80"));
        assert!(bad(b"\xed\xa0\x80"));
        assert!(bad(b"\xff"));
        // A failed read does not change the next one (no state is kept).
        assert_eq!(mbrtowc("\u{4e2d}".as_bytes()), MbChar::Char(0x4e2d));
        assert_eq!(mbrtowc(b"a"), MbChar::Char('a' as wchar_t));
    }

    #[test]
    fn mbrtowc_gives_errno_of_an_invalid_sequence() {
        utf8_locale();
        assert_eq!(mbrtowc(b"\xff"), MbChar::Invalid(::libc::EILSEQ));
    }

    #[test]
    fn wcrtomb_writes_the_bytes() {
        utf8_locale();
        let mut out = [0xaau8; 8];
        assert_eq!(wcrtomb('a' as wchar_t, &mut out), Ok(1));
        assert_eq!(out[..2], [b'a', 0xaa]);
        assert_eq!(wcrtomb(0x4e2d, &mut out), Ok(3));
        assert_eq!(out[..4], [0xe4, 0xb8, 0xad, 0xaa]);
        assert_eq!(wcrtomb(0x1f600, &mut out), Ok(4));
        assert_eq!(out[..4], "\u{1f600}".as_bytes()[..]);
        // As wctomb did: NUL is one byte, above U+10FFFF has 4 bytes, a surrogate is an error.
        assert_eq!(wcrtomb(0, &mut out), Ok(1));
        assert_eq!(wcrtomb(0x110000, &mut out), Ok(4));
        assert_eq!(wcrtomb(0xd800, &mut out), Err(::libc::EILSEQ));
        assert_eq!(wcrtomb(-1, &mut out), Err(::libc::EILSEQ));
    }

    #[test]
    fn wcrtomb_does_not_write_past_a_short_buffer() {
        utf8_locale();
        let mut out = [0xaau8; 2];
        assert_eq!(wcrtomb(0x4e2d, &mut out), Err(::libc::EILSEQ));
        assert_eq!(out, [0xaa; 2]);
    }

    #[test]
    fn wcwidth_of_common_characters() {
        utf8_locale();
        assert_eq!(wcwidth('a' as wchar_t), 1);
        assert_eq!(wcwidth(0x4e2d), 2);
        assert_eq!(wcwidth(0x0301), 0);
        assert_eq!(wcwidth(0x9f), -1);
    }

    #[test]
    fn sscanf_size_needs_two_numbers() {
        let scan = |s: &std::ffi::CStr| sscanf_size(s);
        assert_eq!(scan(c"80x24"), Some([80, 24]));
        assert_eq!(scan(c" 7x 8"), Some([7, 8]));
        assert_eq!(scan(c"5x"), None);
        assert_eq!(scan(c"5ax6"), None);
        assert_eq!(scan(c"x6"), None);
        assert_eq!(scan(c"5 x6"), None);
        assert_eq!(scan(c""), None);
        // A number over 32 bits keeps its low 32 bits, and a negative number wraps.
        assert_eq!(scan(c"-1x2"), Some([u32::MAX, 2]));
        assert_eq!(scan(c"4294967296x2"), Some([0, 2]));
    }

    #[test]
    fn sscanf_pause_after_needs_the_name_and_a_number() {
        let scan = |s: &std::ffi::CStr| sscanf_pause_after(s);
        assert_eq!(scan(c"pause-after=5"), Some(5));
        assert_eq!(scan(c"pause-after= 7x"), Some(7));
        assert_eq!(scan(c"pause-after=-1"), Some(u32::MAX));
        assert_eq!(scan(c"pause-after="), None);
        assert_eq!(scan(c"pause-after=a"), None);
        assert_eq!(scan(c"pause-after"), None);
        assert_eq!(scan(c"Pause-after=5"), None);
    }
}

#[cfg(test)]
mod text_wrapper_tests {
    use super::*;

    #[test]
    fn dirname_is_the_one_of_the_system() {
        for (path, dir) in [
            (&b"/usr/lib"[..], &b"/usr"[..]),
            (b"/usr/", b"/"),
            (b"usr", b"."),
            (b"/", b"/"),
            (b"", b"."),
            (b"a//b", b"a"),
            (b"/a", b"/"),
            (b"a/b/", b"a"),
            (b"/x\xffy/z", b"/x\xffy"),
        ] {
            assert_eq!(dirname_bytes(path), dir, "dirname of {path:?}");
        }
        // The path ends at its first NUL byte.
        assert_eq!(dirname_bytes(b"a/b\0c/d"), b"a");
    }

    #[test]
    fn strtol_takes_the_longest_number() {
        assert_eq!(strtol_prefix(b"41", 16), (0x41, 2));
        assert_eq!(strtol_prefix(b"0x41", 16), (0x41, 4));
        assert_eq!(strtol_prefix(b" +4f", 16), (0x4f, 4));
        assert_eq!(strtol_prefix(b"-1", 16), (-1, 2));
        assert_eq!(strtol_prefix(b"41zz", 16), (0x41, 2));
        assert_eq!(strtol_prefix(b"zz", 16), (0, 0));
        assert_eq!(strtol_prefix(b"", 16), (0, 0));
        assert_eq!(strtol_prefix(b"7\x00 8", 10), (7, 1));
    }

    #[test]
    fn strtod_takes_the_longest_number() {
        assert_eq!(strtod_prefix(b"1.5x"), (1.5, 3));
        assert_eq!(strtod_prefix(b"x"), (0.0, 0));
        assert_eq!(strtod_prefix(b""), (0.0, 0));
        assert_eq!(strtod_prefix(b" 2"), (2.0, 2));
        assert_eq!(strtod_prefix(b"1e3"), (1000.0, 3));
        assert_eq!(strtod_prefix(b"-4."), (-4.0, 3));
        assert_eq!(strtod_prefix(b"7\0 8"), (7.0, 1));
        let (inf, taken) = strtod_prefix(b"inf");
        assert!(inf.is_infinite() && taken == 3);
    }

    #[test]
    fn strftime_gives_none_for_an_empty_or_a_long_result() {
        let mut t = tm_zeroed();
        t.tm_year = 100;
        t.tm_mday = 1;
        assert_eq!(strftime_bytes(b"%Y", &t, 5).as_deref(), Some(&b"2000"[..]));
        assert_eq!(strftime_bytes(b"%Y", &t, 4), None);
        assert_eq!(strftime_bytes(b"", &t, 5), None);
        assert_eq!(
            strftime_bytes(b"a%Y\0%m", &t, 8).as_deref(),
            Some(&b"a2000"[..])
        );
    }

    #[test]
    fn local_time_and_ctime_agree_on_the_year() {
        let t = local_time(0).expect("the epoch converts");
        assert!(t.tm_year == 69 || t.tm_year == 70);
        let text = ctime_bytes(0).expect("the epoch converts");
        assert_eq!(text.len(), 24);
        assert!(!text.contains(&b'\n'));
    }

    #[test]
    fn fnmatch_stops_at_a_nul_byte() {
        assert!(fnmatch_bytes(b"a*", b"abc", 0));
        assert!(!fnmatch_bytes(b"A*", b"abc", 0));
        assert!(fnmatch_bytes(b"A*", b"abc", FNM_CASEFOLD));
        assert!(fnmatch_bytes(b"a*\0x", b"abc\0y", 0));
    }

    #[test]
    fn the_host_and_the_user_are_known() {
        assert!(host_name().is_some_and(|name| !name.is_empty()));
        // SAFETY: getuid has no precondition.
        let uid = unsafe { getuid() };
        assert!(user_name(uid).is_some_and(|name| !name.is_empty()));
    }
}
