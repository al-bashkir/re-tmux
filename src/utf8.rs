// Copyright (c) 2008 Nicholas Marriott <nicholas.marriott@gmail.com>
//
// Permission u8, copy, modify, and distribute this software for any
// purpose with or without fee is hereby granted, provided that the above
// copyright notice and this permission notice appear in all copies.
//
// THE SOFTWARE IS PROVIDED "AS IS" AND THE AUTHOR DISCLAIMS ALL WARRANTIES
// WITH REGARD TO THIS SOFTWARE INCLUDING ALL IMPLIED WARRANTIES OF
// MERCHANTABILITY AND FITNESS. IN NO EVENT SHALL THE AUTHOR BE LIABLE FOR
// ANY SPECIAL, DIRECT, INDIRECT, OR CONSEQUENTIAL DAMAGES OR ANY DAMAGES
// WHATSOEVER RESULTING FROM LOSS OF MIND, USE, DATA OR PROFITS, WHETHER
// IN AN ACTION OF CONTRACT, NEGLIGENCE OR OTHER TORTIOUS ACTION, ARISING
// OUT OF OR IN CONNECTION WITH THE USE OR PERFORMANCE OF THIS SOFTWARE.
#![forbid(unsafe_code)]

use std::{
    cell::{Cell, RefCell},
    collections::BTreeMap,
    ops::RangeInclusive,
};

use crate::compat::vis__;
use crate::*;

// A single UTF-8 character.
pub(crate) type utf8_char = c_uint;

// An expanded UTF-8 character. UTF8_SIZE must be big enough to hold combining
// characters as well. It can't be more than 32 bytes without changes to how
// characters are stored.
pub(crate) const UTF8_SIZE: usize = 32;

#[repr(C)]
#[derive(Copy, Clone)]
pub(crate) struct utf8_data {
    pub(crate) data: [u8; UTF8_SIZE], /* TODO if we make this private we can only expose the initialized part */

    pub(crate) have: u8,
    pub(crate) size: u8, /* TODO check the codebase for things checking if size == 0, which is the sentinal value */
    /// 0xff if invalid
    pub(crate) width: u8,
}

/// All zero: no character (size 0 is the end mark of a `utf8_data` array).
impl Default for utf8_data {
    fn default() -> Self {
        Self {
            data: [0; UTF8_SIZE],
            have: 0,
            size: 0,
            width: 0,
        }
    }
}

impl utf8_data {
    pub(crate) const fn new<const N: usize>(data: [u8; N], have: u8, size: u8, width: u8) -> Self {
        if N >= UTF8_SIZE {
            panic!("invalid size");
        }

        let mut padded_data = [0u8; UTF8_SIZE];
        let mut i = 0usize;
        while i < N {
            padded_data[i] = data[i];
            i += 1;
        }

        Self {
            data: padded_data,
            have,
            size,
            width,
        }
    }

    pub(crate) fn initialized_slice(&self) -> &[u8] {
        &self.data[..self.size as usize]
    }
}

#[repr(i32)]
#[derive(Copy, Clone, Eq, PartialEq)]
pub(crate) enum utf8_state {
    UTF8_MORE,
    UTF8_DONE,
    UTF8_ERROR,
}

/// Codepoints that are two cells wide unless the codepoint-widths option says otherwise.
static UTF8_DEFAULT_WIDE: [wchar_t; 132] = [
    0x0270A, 0x0270B, 0x1F385, 0x1F3C2, 0x1F3C3, 0x1F3C4, 0x1F3C7, 0x1F3CA, 0x1F3FB, 0x1F3FC,
    0x1F3FD, 0x1F3FE, 0x1F3FF, 0x1F442, 0x1F443, 0x1F446, 0x1F447, 0x1F448, 0x1F449, 0x1F44A,
    0x1F44B, 0x1F44C, 0x1F44D, 0x1F44E, 0x1F44F, 0x1F450, 0x1F466, 0x1F467, 0x1F468, 0x1F469,
    0x1F46A, 0x1F46B, 0x1F46C, 0x1F46D, 0x1F46E, 0x1F46F, 0x1F470, 0x1F471, 0x1F472, 0x1F473,
    0x1F474, 0x1F475, 0x1F476, 0x1F477, 0x1F478, 0x1F47C, 0x1F481, 0x1F482, 0x1F483, 0x1F485,
    0x1F486, 0x1F487, 0x1F48F, 0x1F491, 0x1F4AA, 0x1F57A, 0x1F595, 0x1F596, 0x1F645, 0x1F646,
    0x1F647, 0x1F64B, 0x1F64C, 0x1F64D, 0x1F64E, 0x1F64F, 0x1F6A3, 0x1F6B4, 0x1F6B5, 0x1F6B6,
    0x1F6C0, 0x1F6CC, 0x1F90C, 0x1F90F, 0x1F918, 0x1F919, 0x1F91A, 0x1F91B, 0x1F91C, 0x1F91D,
    0x1F91E, 0x1F91F, 0x1F926, 0x1F930, 0x1F931, 0x1F932, 0x1F933, 0x1F934, 0x1F935, 0x1F936,
    0x1F937, 0x1F938, 0x1F939, 0x1F93C, 0x1F93D, 0x1F93E, 0x1F977, 0x1F9B5, 0x1F9B6, 0x1F9B8,
    0x1F9B9, 0x1F9BB, 0x1F9CD, 0x1F9CE, 0x1F9CF, 0x1F9D1, 0x1F9D2, 0x1F9D3, 0x1F9D4, 0x1F9D5,
    0x1F9D6, 0x1F9D7, 0x1F9D8, 0x1F9D9, 0x1F9DA, 0x1F9DB, 0x1F9DC, 0x1F9DD, 0x1FAC3, 0x1FAC4,
    0x1FAC5, 0x1FAF0, 0x1FAF1, 0x1FAF2, 0x1FAF3, 0x1FAF4, 0x1FAF5, 0x1FAF6, 0x1FAF7, 0x1FAF8,
    0x1FAF9, 0x1FAFA,
];

/// The most characters that the intern table holds: the index has 24 bits.
const UTF8_ITEM_LIMIT: usize = 0xffffff + 1;

/// The tables of this thread. A character of more than 3 bytes does not fit in a `utf8_char`:
/// it is kept here and its index is in the `utf8_char`. Do not call other code while the store
/// is borrowed.
struct Utf8Store {
    /// The bytes of each item. The index of an item is its position, and an item is never removed.
    items: Vec<Box<[u8]>>,
    /// The index of each item, by its bytes.
    by_data: BTreeMap<Box<[u8]>, u32>,
    /// Width of single codepoints, from the default list and the codepoint-widths option.
    widths: BTreeMap<wchar_t, u32>,
}

/// How `Utf8Store::put` found the index.
enum Utf8Put {
    Found(u32),
    Added(u32),
    /// The table is full.
    Full,
}

impl Utf8Store {
    const fn new() -> Self {
        Self {
            items: Vec::new(),
            by_data: BTreeMap::new(),
            widths: BTreeMap::new(),
        }
    }

    fn put(&mut self, bytes: &[u8]) -> Utf8Put {
        if let Some(&index) = self.by_data.get(bytes) {
            return Utf8Put::Found(index);
        }
        if self.items.len() >= UTF8_ITEM_LIMIT {
            return Utf8Put::Full;
        }
        // The limit is 24 bits: the index fits in a u32.
        let index = self.items.len() as u32;
        let item: Box<[u8]> = bytes.into();
        self.items.push(item.clone());
        self.by_data.insert(item, index);
        Utf8Put::Added(index)
    }
}

thread_local! {
    static UTF8_STORE: RefCell<Utf8Store> = const { RefCell::new(Utf8Store::new()) };
}

/// The most codepoints one entry of the codepoint-widths option may give (C has no limit and
/// would loop up to `WCHAR_MAX` times).
const UTF8_WIDTH_RANGE_LIMIT: wchar_t = 0x110000;

/// Parse the hex digits of `U+hex`: not zero and not above `WCHAR_MAX`.
fn utf8_parse_width_codepoint(hex: &[u8]) -> Option<wchar_t> {
    if hex.is_empty() || !hex.iter().all(u8::is_ascii_hexdigit) {
        return None;
    }
    let n = u64::from_str_radix(std::str::from_utf8(hex).ok()?, 16).ok()?;
    if n == 0 || n > wchar_t::MAX as u64 {
        return None;
    }
    Some(n as wchar_t)
}

/// Parse one entry of the codepoint-widths option: a character, `U+hex` or a range
/// `U+hex-U+hex`, `=`, then 0, 1 or 2.
fn utf8_parse_width_entry(s: &[u8]) -> Option<(RangeInclusive<wchar_t>, u32)> {
    let eq = s.iter().position(|&b| b == b'=')?;
    let (key, value) = (&s[..eq], &s[eq + 1..]);

    let width = std::str::from_utf8(value)
        .ok()?
        .trim_start()
        .parse::<i64>()
        .ok()?;
    let width = u32::try_from(width).ok().filter(|&w| w <= 2)?;

    let range = if let Some(hex) = key.strip_prefix(b"U+") {
        match hex.iter().position(|&b| b == b'-') {
            None => {
                let wc = utf8_parse_width_codepoint(hex)?;
                wc..=wc
            }
            Some(dash) => {
                let start = utf8_parse_width_codepoint(&hex[..dash])?;
                let end = utf8_parse_width_codepoint(hex[dash + 1..].strip_prefix(b"U+")?)?;
                if end < start || end - start >= UTF8_WIDTH_RANGE_LIMIT {
                    return None;
                }
                start..=end
            }
        }
    } else {
        let mut chars = std::str::from_utf8(key).ok()?.chars();
        let c = chars.next()?;
        if chars.next().is_some() {
            return None;
        }
        c as wchar_t..=c as wchar_t
    };
    Some((range, width))
}

/// The unicode-cluster-width option: the cells that the characters of a cluster (an Indic
/// conjunct or a consonant with a vowel sign) share, or no cluster.
#[derive(Copy, Clone, Debug, Eq, PartialEq)]
pub enum unicode_cluster_width {
    UNICODE_CLUSTER_NARROW,
    UNICODE_CLUSTER_WIDE,
    UNICODE_CLUSTER_SEPARATE,
}

impl unicode_cluster_width {
    /// The value of the option, which is the number of the choice.
    pub fn from_option(value: i64) -> Self {
        match value {
            0 => Self::UNICODE_CLUSTER_NARROW,
            1 => Self::UNICODE_CLUSTER_WIDE,
            _ => Self::UNICODE_CLUSTER_SEPARATE,
        }
    }
}

thread_local! {
    static AMBIGUOUS_WIDE: Cell<bool> = const { Cell::new(false) };
    static CLUSTER_WIDTH: Cell<unicode_cluster_width> =
        const { Cell::new(unicode_cluster_width::UNICODE_CLUSTER_SEPARATE) };
}

pub fn utf8_get_cluster_width() -> unicode_cluster_width {
    CLUSTER_WIDTH.get()
}

/// Read the code point at `*offset` of a character and move the offset after it, or none if the
/// bytes there are no code point.
pub fn utf8_next_codepoint(ud: &utf8_data, offset: &mut usize) -> Option<wchar_t> {
    let bytes = ud.initialized_slice().get(*offset..)?;
    let &first = bytes.first()?;
    if first < 0x80 {
        *offset += 1;
        return Some(first as wchar_t);
    }
    let mut one = utf8_data::default();
    if utf8_open(&mut one, first) != utf8_state::UTF8_MORE {
        return None;
    }
    let size = usize::from(one.size);
    one.data
        .get_mut(..size)?
        .copy_from_slice(bytes.get(..size)?);
    one.have = one.size;
    let wc = utf8_towc(&one)?;
    *offset += size;
    Some(wc)
}

/// Are characters with ambiguous East Asian width two cells wide?
pub fn utf8_ambiguous_is_wide() -> bool {
    AMBIGUOUS_WIDE.get()
}

thread_local! {
    /// The widths of the characters seen last, by their first four bytes (no character has four
    /// zero bytes), so that `utf8_append` does not work out a width again.
    static WIDTH_SLOTS: [Cell<(u32, u8)>; 256] = const { [const { Cell::new((0, 0)) }; 256] };
}

/// The key of a character in `WIDTH_SLOTS` and its slot.
fn utf8_width_slot(ud: &utf8_data) -> (u32, usize) {
    let key = u32::from_ne_bytes([ud.data[0], ud.data[1], ud.data[2], ud.data[3]]);
    (key, (key.wrapping_mul(2_654_435_761) >> 24) as usize)
}

/// Is the code point in a table of inclusive ranges in order?
pub fn utf8_in_ranges(wc: wchar_t, table: &[(u32, u32)]) -> bool {
    let wc = wc as u32;
    let i = table.partition_point(|&(_, last)| last < wc);
    table.get(i).is_some_and(|&(first, _)| first <= wc)
}

/// Rebuild the cache of widths from the default list and the entries of the codepoint-widths
/// option, and take the ambiguous-width and unicode-cluster-width options.
pub fn utf8_update_width_cache(
    entries: &[Vec<u8>],
    ambiguous_wide: bool,
    cluster_width: unicode_cluster_width,
) {
    AMBIGUOUS_WIDE.set(ambiguous_wide);
    CLUSTER_WIDTH.set(cluster_width);
    WIDTH_SLOTS.with(|slots| slots.iter().for_each(|slot| slot.set((0, 0))));

    let mut cache = BTreeMap::new();
    for wc in UTF8_DEFAULT_WIDE {
        cache.insert(wc, 2);
    }
    // A regional indicator is one cell wide; two of them combine into a wide flag.
    for wc in 0x1F1E6..=0x1F1FF {
        cache.insert(wc, 1);
    }

    for entry in entries {
        if let Some((range, width)) = utf8_parse_width_entry(entry) {
            for wc in range {
                log_debug!("Unicode width cache: {:08X}={}", wc, width);
                cache.insert(wc, width);
            }
        }
    }

    UTF8_STORE.with(|store| store.borrow_mut().widths = cache);
}

fn utf8_get_size(uc: utf8_char) -> u8 {
    (((uc) >> 24) & 0x1f) as u8
}
fn utf8_get_width(uc: utf8_char) -> u8 {
    // A key that is a byte of 0x80 or more is not a utf8_char (no width), as in C the result wraps.
    ((uc) >> 29).wrapping_sub(1) as u8
}
fn utf8_set_size(size: u8) -> utf8_char {
    (size as utf8_char) << 24
}
fn utf8_set_width(width: u8) -> utf8_char {
    (width as utf8_char + 1) << 29
}

/// Give the index of a character of more than 3 bytes, or add it. `None` if there are no more
/// indexes (or the bytes are more than a character holds).
pub fn utf8_put_item(bytes: &[u8]) -> Option<u32> {
    if bytes.len() > UTF8_SIZE {
        return None;
    }
    let put = UTF8_STORE.with(|store| store.borrow_mut().put(bytes));
    match put {
        Utf8Put::Found(index) => {
            log_debug!(
                "utf8_put_item: found {1:0$} = {2}",
                bytes.len(),
                _b(bytes),
                index
            );
            Some(index)
        }
        Utf8Put::Added(index) => {
            log_debug!(
                "utf8_put_item: added {1:0$} = {2}",
                bytes.len(),
                _b(bytes),
                index
            );
            Some(index)
        }
        Utf8Put::Full => None,
    }
}

/// The `utf8_char` of a character. `UTF8_ERROR` (and a space of its width as the `utf8_char`) if
/// it does not fit.
pub fn utf8_from_data(ud: &utf8_data) -> (utf8_state, utf8_char) {
    if ud.width > 2 {
        fatalx_!("invalid UTF-8 width: {}", ud.width);
    }

    let index = if ud.size > UTF8_SIZE as u8 {
        None
    } else if ud.size <= 3 {
        Some((u32::from(ud.data[2]) << 16) | (u32::from(ud.data[1]) << 8) | u32::from(ud.data[0]))
    } else {
        utf8_put_item(&ud.data[..usize::from(ud.size)])
    };
    if let Some(index) = index {
        let uc = utf8_set_size(ud.size) | utf8_set_width(ud.width) | index;
        log_debug!(
            "utf8_from_data: ({0} {1} {3:2$}) -> {4:08x}",
            ud.width,
            ud.size,
            usize::from(ud.size),
            _b(&ud.data),
            uc,
        );
        return (utf8_state::UTF8_DONE, uc);
    }

    let uc = if ud.width == 0 {
        utf8_set_size(0) | utf8_set_width(0)
    } else if ud.width == 1 {
        utf8_set_size(1) | utf8_set_width(1) | 0x20
    } else {
        utf8_set_size(1) | utf8_set_width(1) | 0x2020
    };
    (utf8_state::UTF8_ERROR, uc)
}

pub fn utf8_to_data(uc: utf8_char) -> utf8_data {
    let mut ud = utf8_data {
        data: [0; UTF8_SIZE],
        size: utf8_get_size(uc),
        have: utf8_get_size(uc),
        width: utf8_get_width(uc),
    };

    if ud.size <= 3 {
        ud.data[2] = (uc >> 16) as u8;
        ud.data[1] = ((uc >> 8) & 0xff) as u8;
        ud.data[0] = (uc & 0xff) as u8;
    } else {
        let index = uc & 0xffffff;
        let size = ud.size as usize;
        // The item is copied inside the borrow: no allocation, and no other code runs.
        let found = UTF8_STORE.with(|store| match store.borrow().items.get(index as usize) {
            Some(item) => {
                ud.data[..size].copy_from_slice(item);
                true
            }
            None => false,
        });
        if !found {
            ud.data[..size].fill(b' ');
        }
    }

    log_debug!(
        "utf8_to_data: {:08x} -> ({} {} {})",
        uc,
        ud.width,
        ud.size,
        String::from_utf8_lossy(ud.initialized_slice())
    );

    ud
}

pub fn utf8_build_one(ch: c_uchar) -> u32 {
    utf8_set_size(1) | utf8_set_width(1) | ch as u32
}

/// The byte of a character of one byte and one column, else none.
pub fn utf8_get_one(uc: utf8_char) -> Option<u8> {
    (utf8_get_size(uc) == 1 && utf8_get_width(uc) == 1).then_some(uc as u8)
}

/// Make `ud` the one byte character `ch` (width 1).
pub fn utf8_set(ud: &mut utf8_data, ch: c_uchar) {
    ud.data = [0; UTF8_SIZE];
    ud.data[0] = ch;
    ud.have = 1;
    ud.size = 1;
    ud.width = 1;
}

/// Copy `from` to `to` and clear the bytes after its size.
pub fn utf8_copy(to: &mut utf8_data, from: &utf8_data) {
    // One store per 16 bytes, with the bytes after the size masked off: a variable length fill is
    // a memset call, which is slow for a few bytes. A size of UTF8_SIZE or more clears nothing.
    let size = from.size as usize;
    let mask = |keep: usize| {
        if keep >= 16 {
            u128::MAX
        } else {
            (1u128 << (keep * 8)) - 1
        }
    };
    let (src, _) = from.data.as_chunks::<16>();
    let (dst, _) = to.data.as_chunks_mut::<16>();
    dst[0] = (u128::from_le_bytes(src[0]) & mask(size)).to_le_bytes();
    dst[1] = (u128::from_le_bytes(src[1]) & mask(size.saturating_sub(16))).to_le_bytes();
    to.have = from.have;
    to.size = from.size;
    to.width = from.width;
}

/// The width in cells of the character in `ud`, or `None` if it is not a character or has no
/// valid width.
pub fn utf8_width(ud: &utf8_data) -> Option<i32> {
    let wc = utf8_towc(ud)?;
    if let Some(width) = UTF8_STORE.with(|store| store.borrow().widths.get(&wc).copied()) {
        log_debug!("cached width for {:08X} is {}", wc, width);
        return Some(width as i32);
    }
    #[cfg(feature = "utf8proc")]
    let width = {
        let width = crate::libc::utf8proc_width(wc);
        log_debug!("utf8proc_wcwidth({:05X}) returned {}", wc, width);
        width
    };
    #[cfg(not(feature = "utf8proc"))]
    let width = {
        let width = crate::libc::wcwidth(wc);
        log_debug!("wcwidth({:05X}) returned {}", wc, width);
        if width < 0 {
            // A control character of C1 has no width, any other character that wcwidth does not
            // know is one cell.
            i32::from(!(0x80..=0x9f).contains(&wc))
        } else {
            width
        }
    };
    // An entry of codepoint-widths comes first (it is in the cache above).
    let width =
        if width == 1 && utf8_ambiguous_is_wide() && utf8_in_ranges(wc, UTF8_AMBIGUOUS_RANGES) {
            2
        } else {
            width
        };
    (0..=0xff).contains(&width).then_some(width)
}

/// The code point of the character in `ud`, or `None` if its bytes are not one character.
pub fn utf8_towc(ud: &utf8_data) -> Option<wchar_t> {
    // The size is a u8 but the data is UTF8_SIZE bytes: C would read past the end.
    let bytes = &ud.data[..usize::from(ud.size).min(UTF8_SIZE)];
    match mbrtowc(bytes) {
        MbChar::Invalid(errno) => {
            log_debug!(
                "UTF-8 {}, mbtowc() {}",
                String::from_utf8_lossy(bytes),
                errno
            );
            None
        }
        MbChar::Nul => None,
        MbChar::Char(wc) => {
            log_debug!(
                "UTF-8 {1:0$} is U+{2:06X}",
                bytes.len(),
                _b(bytes),
                wc as u32
            );
            Some(wc)
        }
    }
}

/// Check for a Unicode whitespace character.
pub fn utf8_has_whitespace(ud: &utf8_data) -> bool {
    let data = ud.initialized_slice();
    let mut offset = 0usize;

    while offset < data.len() {
        let ch = data[offset];
        let (wc, size): (wchar_t, usize) = if ch < 0x80 {
            (ch as wchar_t, 1)
        } else {
            let size = match ch {
                0xc2..=0xdf => 2,
                0xe0..=0xef => 3,
                0xf0..=0xf4 => 4,
                _ => return false,
            };
            if size > data.len() - offset {
                return false;
            }

            let mut tmp = utf8_data::default();
            tmp.data[..size].copy_from_slice(&data[offset..offset + size]);
            tmp.size = size as u8;
            tmp.have = size as u8;
            let Some(wc) = utf8_towc(&tmp) else {
                return false;
            };
            (wc, size)
        };
        offset += size;

        if matches!(
            wc,
            0x0009..=0x000d
                | 0x0020
                | 0x0085
                | 0x00a0
                | 0x1680
                | 0x2000..=0x200a
                | 0x2028
                | 0x2029
                | 0x202f
                | 0x205f
                | 0x3000
        ) {
            return true;
        }
    }
    false
}

pub fn utf8_fromwc(wc: wchar_t, ud: &mut utf8_data) -> utf8_state {
    // Not a Unicode scalar value (wctomb of glibc takes some of these).
    if char::from_u32(wc as u32).is_none() {
        return utf8_state::UTF8_ERROR;
    }
    let size = match wcrtomb(wc, &mut ud.data) {
        Err(errno) => {
            log_debug!("UTF-8 {}, wctomb() {}", wc, errno);
            return utf8_state::UTF8_ERROR;
        }
        Ok(0) => return utf8_state::UTF8_ERROR,
        Ok(size) => size,
    };
    ud.have = size as u8;
    ud.size = size as u8;
    match utf8_width(ud) {
        Some(width) => {
            ud.width = width as u8;
            utf8_state::UTF8_DONE
        }
        None => utf8_state::UTF8_ERROR,
    }
}

/// Start a character with its first byte. `UTF8_ERROR` if the byte cannot start one: then `ud`
/// is cleared and has no size.
pub fn utf8_open(ud: &mut utf8_data, ch: c_uchar) -> utf8_state {
    *ud = utf8_data::default();

    ud.size = match ch {
        0xc2..=0xdf => 2,
        0xe0..=0xef => 3,
        0xf0..=0xf4 => 4,
        _ => return utf8_state::UTF8_ERROR,
    };

    utf8_append(&mut *ud, ch);

    utf8_state::UTF8_MORE
}

/// Add the next byte of a character that `utf8_open` started.
pub fn utf8_append(ud: &mut utf8_data, ch: c_uchar) -> utf8_state {
    if ud.have >= ud.size {
        fatalx("UTF-8 character overflow");
    }
    if ud.size > UTF8_SIZE as u8 {
        fatalx("UTF-8 character size too large");
    }

    if ud.have != 0 && (ch & 0xc0) != 0x80 {
        ud.width = 0xff;
    }

    // have is below size, and size is at most UTF8_SIZE: the checks above stop the process.
    ud.data[ud.have as usize] = ch;
    ud.have += 1;
    if ud.have != ud.size {
        return utf8_state::UTF8_MORE;
    }

    if ud.width == 0xff {
        return utf8_state::UTF8_ERROR;
    }
    let (key, n) = utf8_width_slot(ud);
    let (seen, width) = WIDTH_SLOTS.with(|slots| slots[n].get());
    if seen == key {
        ud.width = width;
    } else {
        let Some(width) = utf8_width(ud) else {
            return utf8_state::UTF8_ERROR;
        };
        ud.width = width as u8;
        WIDTH_SLOTS.with(|slots| slots[n].set((key, ud.width)));
    }
    utf8_state::UTF8_DONE
}

/// Add the bytes to `dst` with the bytes that are not printable encoded (as `vis`). A complete,
/// valid UTF-8 character is kept as it is.
pub fn utf8_strvis(dst: &mut Vec<u8>, src: &[u8], flag: vis_flags) {
    let mut ud = utf8_data::default();
    let mut i = 0;
    while i < src.len() {
        let (next, used) = utf8_decode(&src[i..], &mut ud);
        if next == Utf8Next::Char {
            dst.extend(ud.initialized_slice());
            i += used;
            continue;
        }

        // Not a complete, valid UTF-8 character: encode the byte.
        let c = src[i];
        let following = src.get(i + 1).copied();
        match following {
            Some(n) if flag.intersects(vis_flags::VIS_DQ) && c == b'$' => {
                if n.is_ascii_alphabetic() || n == b'_' || n == b'{' {
                    dst.push(b'\\');
                }
                dst.push(b'$');
            }
            _ => vis__(dst, c as i32, flag, following.unwrap_or(b'\0') as i32),
        }
        i += 1;
    }
}

/// The bytes with the bytes that are not printable encoded (see `utf8_strvis`).
pub fn utf8_stravis(src: &[u8], flag: vis_flags) -> Vec<u8> {
    let mut buf: Vec<u8> = Vec::with_capacity(4 * (src.len() + 1));
    utf8_strvis(&mut buf, src, flag);
    buf.shrink_to_fit();
    buf
}

/// The characters of the bytes. A byte that is not part of a complete, valid character is a
/// one byte character of its own.
pub fn utf8_from_bytes(mut s: &[u8]) -> Vec<utf8_data> {
    let mut out = Vec::new();
    while let Some(&first) = s.first() {
        let mut ud = utf8_data::default();
        let (next, used) = utf8_decode(s, &mut ud);
        if next == Utf8Next::Byte {
            utf8_set(&mut ud, first);
        }
        out.push(ud);
        s = &s[used..];
    }
    out
}
// this can handle the empty vec case
// but perhaps an explicit check may speed up this common case
/// The bytes of the characters, as `utf8_tocstr` gives them. A character that a pane printed can
/// be one that is not valid UTF-8 (U+110000), so the result is bytes, not a `String`.
pub fn utf8_to_bytes(src: &[utf8_data]) -> Vec<u8> {
    let mut dst: Vec<u8> = Vec::new();

    for src in src {
        if src.size == 0 {
            // TODO evaluate if this is actually needed
            // before refactoring size == 0 is used as a sentinal value
            // after refactoring we keep length information with the slice
            // but some code may still set size to 0 in some place to truncate
            // or for other reasons
            break;
        }
        dst.extend(src.initialized_slice());
    }

    dst
}

/// What `utf8_decode` found at the start of some bytes.
#[derive(Copy, Clone, Eq, PartialEq)]
enum Utf8Next {
    /// A complete, valid character: it is in the `utf8_data`.
    Char,
    /// The first byte is not part of a complete, valid character. It stands alone.
    Byte,
}

/// Decode the character at the start of `s` (which is not empty) into `ud`. Gives what it found and
/// the number of bytes that it took.
fn utf8_decode(s: &[u8], ud: &mut utf8_data) -> (Utf8Next, usize) {
    if let Some(&first) = s.first()
        && utf8_open(ud, first) == utf8_state::UTF8_MORE
    {
        let mut more = utf8_state::UTF8_MORE;
        let mut used = 0;
        loop {
            used += 1;
            match s.get(used) {
                Some(&byte) if more == utf8_state::UTF8_MORE => more = utf8_append(ud, byte),
                _ => break,
            }
        }
        if more == utf8_state::UTF8_DONE {
            return (Utf8Next::Char, used);
        }
    }
    (Utf8Next::Byte, 1)
}

/// Are the bytes valid UTF-8 characters and printable ASCII (no C0 or DEL)?
pub fn utf8_isvalid(mut s: &[u8]) -> bool {
    let mut ud = utf8_data::default();
    while let Some(&first) = s.first() {
        let (next, used) = utf8_decode(s, &mut ud);
        if next == Utf8Next::Byte && !matches!(first, b'\t' | b'\n' | 0x20..=0x7e) {
            return false;
        }
        s = &s[used..];
    }
    true
}

/// The bytes with each character that is not printable ASCII changed to underscores, as many as
/// its width. A byte that is not part of a character is one underscore.
pub fn utf8_sanitize(mut s: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(s.len());
    let mut ud = utf8_data::default();
    while let Some(&first) = s.first() {
        let (next, used) = utf8_decode(s, &mut ud);
        match next {
            Utf8Next::Char => out.resize(out.len() + usize::from(ud.width), b'_'),
            Utf8Next::Byte => out.push(if first > 0x1f && first < 0x7f {
                first
            } else {
                b'_'
            }),
        }
        s = &s[used..];
    }
    out
}

/// The character at the start of `s` and the number of bytes that it takes, or none if no
/// complete, valid character of more than one byte starts there.
pub fn utf8_read(s: &[u8]) -> Option<(utf8_data, usize)> {
    let mut ud = utf8_data::default();
    if s.is_empty() {
        return None;
    }
    let (next, used) = utf8_decode(s, &mut ud);
    (next == Utf8Next::Char).then_some((ud, used))
}

/// The width of the bytes in cells.
pub fn utf8_cstrwidth(mut s: &[u8]) -> u32 {
    let mut ud = utf8_data::default();
    let mut width: u32 = 0;
    while let Some(&first) = s.first() {
        let (next, mut used) = utf8_decode(s, &mut ud);
        match next {
            Utf8Next::Char => {
                used += utf8_join_cluster(&mut ud, s.get(used..).unwrap_or_default());
                width += u32::from(ud.width);
            }
            Utf8Next::Byte => {
                if first > 0x1f && first != 0x7f {
                    width += 1;
                }
            }
        }
        s = &s[used..];
    }
    width
}

/// The bytes with spaces after them up to `width` cells.
pub fn utf8_padcstr(s: &[u8], width: u32) -> Vec<u8> {
    let n = utf8_cstrwidth(s);
    let mut out = s.to_vec();
    if n < width {
        out.resize(s.len() + (width - n) as usize, b' ');
    }
    out
}

/// The bytes with spaces before them up to `width` cells.
pub fn utf8_rpadcstr(s: &[u8], width: u32) -> Vec<u8> {
    let n = utf8_cstrwidth(s);
    if n >= width {
        return s.to_vec();
    }
    let pad = (width - n) as usize;
    let mut out = Vec::with_capacity(pad + s.len());
    out.resize(pad, b' ');
    out.extend_from_slice(s);
    out
}

/// Is the character `ud` one of the characters of the bytes? A byte that is not part of a
/// character is a character of its own.
pub fn utf8_cstrhas(mut s: &[u8], ud: &utf8_data) -> bool {
    let want = ud.data.get(..usize::from(ud.size));
    let mut tmp = utf8_data::default();
    while let Some(&first) = s.first() {
        let (next, used) = utf8_decode(s, &mut tmp);
        let found = match next {
            Utf8Next::Char => want == Some(tmp.initialized_slice()),
            Utf8Next::Byte => want == Some(&[first][..]),
        };
        if found {
            return true;
        }
        s = &s[used..];
    }
    false
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A pane can print U+110000 (f4 90 80 80): tmux keeps it, so the bytes of a line are not
    /// always valid UTF-8. The array ends at the first character with size 0.
    #[test]
    fn to_bytes_keeps_a_character_that_is_not_valid_utf8() {
        let a = utf8_data::new(*b"a", 1, 1, 1);
        let big = utf8_data::new([0xf4, 0x90, 0x80, 0x80], 4, 4, 1);
        assert!(std::str::from_utf8(&big.data[..4]).is_err());
        assert_eq!(utf8_to_bytes(&[a, big, a]), b"a\xf4\x90\x80\x80a");
        assert_eq!(utf8_to_bytes(&[a, utf8_data::default(), a]), b"a");
        assert_eq!(utf8_to_bytes(&[]), b"");
    }

    /// `utf8_strvis` keeps complete UTF-8 characters and encodes the rest.
    #[test]
    fn strvis_keeps_utf8_characters() {
        let flag = vis_flags::VIS_OCTAL | vis_flags::VIS_CSTYLE;
        crate::libc::set_utf8_locale();
        for (src, want) in [
            ("a\u{e9}b", "a\u{e9}b"),
            ("x\u{4e2d}\u{6587}y", "x\u{4e2d}\u{6587}y"),
            ("\u{1f600}!", "\u{1f600}!"),
            ("a\x1bb", "a\\033b"),
            ("\u{4e2d}\x1b", "\u{4e2d}\\033"),
        ] {
            let mut v = Vec::new();
            utf8_strvis(&mut v, src.as_bytes(), flag);
            assert_eq!(v, want.as_bytes(), "{want:?}");
            assert_eq!(utf8_stravis(src.as_bytes(), flag), want.as_bytes());
        }
    }

    #[test]
    fn strvis_encodes_bad_bytes_and_dollar() {
        utf8_locale();
        let vis = |src: &[u8], flag| {
            let mut v = Vec::new();
            utf8_strvis(&mut v, src, flag);
            v
        };
        let flag = vis_flags::VIS_OCTAL | vis_flags::VIS_CSTYLE;
        // A byte that is no character is encoded, and the bytes after it are read again.
        assert_eq!(vis(b"a\xffb", flag), b"a\\377b");
        assert_eq!(vis(b"\xc3(", flag), b"\\303(");
        assert_eq!(vis(b"\xe4\xb8", flag), b"\\344\\270");
        assert_eq!(vis(b"\0", flag), b"\\0");
        // Octal digit after a NUL: the form has three digits.
        assert_eq!(vis(b"\x001", flag), b"\\0001");
        assert_eq!(vis(b"", flag), b"");
        // A dollar before a name or a brace gets a backslash with VIS_DQ, and not at the end.
        let dq = flag | vis_flags::VIS_DQ;
        assert_eq!(vis(b"$a $_ ${ $1 $", dq), b"\\$a \\$_ \\${ $1 $");
        assert_eq!(vis(b"$a", flag), b"$a");
        assert_eq!(vis(b"say \"hi\"", dq), b"say \\\"hi\\\"");
    }

    /// `utf8_has_whitespace` finds the `White_Space` characters and nothing else.
    #[test]
    fn has_whitespace_finds_unicode_whitespace() {
        crate::libc::set_utf8_locale();
        let ud = |bytes: &[u8]| {
            let mut ud = utf8_data::default();
            ud.data[..bytes.len()].copy_from_slice(bytes);
            ud.size = bytes.len() as u8;
            ud.have = bytes.len() as u8;
            ud
        };
        for (s, want) in [
            ("a", false),
            (" ", true),
            ("\t", true),
            ("\u{a0}", true),
            ("\u{85}", true),
            ("\u{3000}", true),
            ("\u{2029}", true),
            ("\u{200b}", false),
            ("\u{e9}", false),
            ("x\u{a0}", true),
            ("\u{1f600}", false),
        ] {
            assert_eq!(utf8_has_whitespace(&ud(s.as_bytes())), want, "{s:?}");
        }
        // A lead byte with a missing tail and a stray continuation byte are not whitespace.
        assert!(!utf8_has_whitespace(&ud(&[0xe3, 0x80])));
        assert!(!utf8_has_whitespace(&ud(&[0x80])));
        assert!(!utf8_has_whitespace(&ud(&[])));
    }

    #[test]
    fn width_entry_character_and_number() {
        assert_eq!(
            utf8_parse_width_entry("α=2".as_bytes()),
            Some((0x3b1..=0x3b1, 2))
        );
        assert_eq!(utf8_parse_width_entry(b"U+3b1=1"), Some((0x3b1..=0x3b1, 1)));
        assert_eq!(
            utf8_parse_width_entry(b"U+1F600=0"),
            Some((0x1f600..=0x1f600, 0))
        );
        assert_eq!(utf8_parse_width_entry(b"a=2"), Some((0x61..=0x61, 2)));
        assert_eq!(
            utf8_parse_width_entry(b"U+7FFFFFFF=1"),
            Some((i32::MAX..=i32::MAX, 1))
        );
    }

    #[test]
    fn width_entry_range() {
        assert_eq!(
            utf8_parse_width_entry(b"U+3b1-U+3b5=2"),
            Some((0x3b1..=0x3b5, 2))
        );
        assert_eq!(
            utf8_parse_width_entry(b"U+3b1-U+3b1=2"),
            Some((0x3b1..=0x3b1, 2))
        );
        for bad in [
            &b"U+3b5-U+3b1=2"[..],
            b"U+3b1-3b5=2",
            b"U+3b1-=2",
            b"U+-U+3b5=2",
            b"U+3b1-U+0=2",
            b"U+3b1-U+3b5-U+3b6=2",
            b"U+1-U+7FFFFFFF=2",
            b"a-b=2",
        ] {
            assert_eq!(
                utf8_parse_width_entry(bad),
                None,
                "{:?}",
                String::from_utf8_lossy(bad)
            );
        }
    }

    #[test]
    fn width_entry_rejects_bad_input() {
        for bad in [
            &b""[..],
            b"=2",
            b"a",
            b"a=",
            b"a=3",
            b"a=-1",
            b"a=x",
            b"a=1x",
            b"ab=1",
            b"U+=1",
            b"U+0=1",
            b"U+=",
            b"U++1=1",
            b"U+1G=1",
            b"U+80000000=1",
            b"U+FFFFFFFFFFFFFFFFF=1",
            b"\xff=1",
        ] {
            assert_eq!(
                utf8_parse_width_entry(bad),
                None,
                "{:?}",
                String::from_utf8_lossy(bad)
            );
        }
    }

    #[test]
    fn width_entry_splits_at_first_equals() {
        assert_eq!(utf8_parse_width_entry(b"==1"), None);
        assert_eq!(utf8_parse_width_entry(b"U+3d=2"), Some((0x3d..=0x3d, 2)));
    }

    #[test]
    fn set_makes_a_one_byte_character() {
        let mut ud = utf8_data::new(*b"\xe4\xb8\xad", 3, 3, 2);
        utf8_set(&mut ud, b'x');
        assert_eq!(ud.initialized_slice(), b"x");
        assert_eq!((ud.have, ud.size, ud.width), (1, 1, 1));
        // The old bytes are gone.
        assert!(ud.data[1..].iter().all(|&b| b == 0));
    }

    #[test]
    fn copy_clears_the_bytes_after_the_size() {
        let from = utf8_data::new(*b"\xe4\xb8\xad", 3, 3, 2);
        let mut to = utf8_data::new(*b"abcdefgh", 8, 8, 1);
        utf8_copy(&mut to, &from);
        assert_eq!(to.initialized_slice(), from.initialized_slice());
        assert_eq!((to.have, to.size, to.width), (3, 3, 2));
        assert!(to.data[3..].iter().all(|&b| b == 0));
        // A size of 32 or more has nothing to clear.
        let full = utf8_data {
            data: [b'z'; UTF8_SIZE],
            size: UTF8_SIZE as u8,
            ..Default::default()
        };
        utf8_copy(&mut to, &full);
        assert_eq!(to.data, [b'z'; UTF8_SIZE]);
    }

    #[test]
    fn default_is_the_empty_character() {
        let ud = utf8_data::default();
        assert_eq!((ud.have, ud.size, ud.width), (0, 0, 0));
        assert_eq!(ud.data, [0; UTF8_SIZE]);
    }

    /// The cache takes the default wide list, then the entries of the option in order (the last
    /// entry for a codepoint wins), and a new call replaces the whole cache.
    #[test]
    fn width_cache_follows_the_entries() {
        let width = |wc: wchar_t| UTF8_STORE.with(|store| store.borrow().widths.get(&wc).copied());
        utf8_update_width_cache(
            &[
                b"U+3b1=2".to_vec(),
                b"U+3b1-U+3b2=1".to_vec(),
                b"bad".to_vec(),
            ],
            false,
            unicode_cluster_width::UNICODE_CLUSTER_SEPARATE,
        );
        assert_eq!(width(0x3b1), Some(1));
        assert_eq!(width(0x3b2), Some(1));
        assert_eq!(width(0x3b3), None);
        assert_eq!(width(0x1F1E6), Some(1));
        assert_eq!(width(0x1F385), Some(2));
        utf8_update_width_cache(&[], false, unicode_cluster_width::UNICODE_CLUSTER_SEPARATE);
        assert_eq!(width(0x3b1), None);
        assert_eq!(width(0x1F1FF), Some(1));
    }

    /// A width that was worked out once is not kept past a change of the options.
    #[test]
    fn a_new_option_replaces_the_width_of_a_seen_character() {
        utf8_locale();
        let width = || utf8_read("\u{3b1}".as_bytes()).map(|(ud, _)| ud.width);
        let update = |wide| {
            utf8_update_width_cache(&[], wide, unicode_cluster_width::UNICODE_CLUSTER_SEPARATE);
        };
        update(false);
        assert_eq!(width(), Some(1));
        assert_eq!(width(), Some(1));
        update(true);
        assert_eq!(width(), Some(2));
        update(false);
        assert_eq!(width(), Some(1));
    }

    /// The tables are in order without overlaps, and the lookup agrees with a linear search for
    /// every code point.
    #[test]
    fn range_lookup_agrees_with_a_linear_search() {
        for table in [
            UTF8_AMBIGUOUS_RANGES,
            UTF8_INDIC_CONSONANTS,
            UTF8_INDIC_EXTENDS,
            UTF8_INDIC_SPACING_MARKS,
        ] {
            assert!(table.iter().all(|&(first, last)| first <= last));
            assert!(table.windows(2).all(|w| w[0].1 < w[1].0));
            for wc in 0..=0x10FFFF_u32 {
                let linear = table
                    .iter()
                    .any(|&(first, last)| (first..=last).contains(&wc));
                assert_eq!(utf8_in_ranges(wc as wchar_t, table), linear, "{wc:X}");
            }
        }
    }

    fn utf8_locale() {
        crate::libc::set_utf8_locale();
    }

    #[test]
    fn open_and_append_build_a_character() {
        utf8_locale();
        let mut ud = utf8_data::default();
        // Two bytes: more, then done with the width of the character.
        assert!(utf8_open(&mut ud, 0xc3) == utf8_state::UTF8_MORE);
        assert!(utf8_append(&mut ud, 0xa9) == utf8_state::UTF8_DONE);
        assert_eq!(
            (ud.initialized_slice(), ud.have, ud.width),
            (&b"\xc3\xa9"[..], 2, 1)
        );
        // Four bytes of a wide character.
        assert!(utf8_open(&mut ud, 0xf0) == utf8_state::UTF8_MORE);
        assert!(utf8_append(&mut ud, 0x9f) == utf8_state::UTF8_MORE);
        assert!(utf8_append(&mut ud, 0x98) == utf8_state::UTF8_MORE);
        assert!(utf8_append(&mut ud, 0x80) == utf8_state::UTF8_DONE);
        assert_eq!((ud.size, ud.width), (4, 2));
    }

    #[test]
    fn open_refuses_a_byte_that_starts_no_character() {
        for ch in [b'a', 0x80, 0xc0, 0xc1, 0xf5, 0xff] {
            let mut ud = utf8_data::new(*b"xyz", 3, 3, 1);
            assert!(utf8_open(&mut ud, ch) == utf8_state::UTF8_ERROR);
            assert_eq!((ud.have, ud.size, ud.width), (0, 0, 0));
            assert_eq!(ud.data, [0; UTF8_SIZE]);
        }
    }

    #[test]
    fn append_of_a_bad_continuation_byte_is_an_error() {
        utf8_locale();
        let mut ud = utf8_data::default();
        assert!(utf8_open(&mut ud, 0xe4) == utf8_state::UTF8_MORE);
        assert!(utf8_append(&mut ud, b'a') == utf8_state::UTF8_MORE);
        assert!(utf8_append(&mut ud, 0xad) == utf8_state::UTF8_ERROR);
        assert_eq!(ud.have, 3);
        assert_eq!(ud.width, 0xff);
    }

    #[test]
    fn put_item_gives_one_index_for_the_same_bytes() {
        let a = utf8_put_item(b"abcd").unwrap();
        let b = utf8_put_item(b"abcde").unwrap();
        assert_ne!(a, b);
        assert_eq!(utf8_put_item(b"abcd"), Some(a));
        assert_eq!(utf8_put_item(b"abcde"), Some(b));
        // Too long for a character.
        assert_eq!(utf8_put_item(&[b'x'; UTF8_SIZE + 1]), None);
    }

    #[test]
    fn from_data_and_to_data_round_trip() {
        // Up to 3 bytes: the bytes are in the utf8_char itself.
        let small = utf8_data::new(*b"\xe4\xb8\xad", 3, 3, 2);
        let (state, uc) = utf8_from_data(&small);
        assert!(state == utf8_state::UTF8_DONE);
        assert_eq!(uc, utf8_set_size(3) | utf8_set_width(2) | 0xad_b8_e4);
        let back = utf8_to_data(uc);
        assert_eq!(
            (back.initialized_slice(), back.have, back.width),
            (small.initialized_slice(), 3, 2)
        );
        // More than 3 bytes: the index of the item is in it.
        let big = utf8_data::new(*b"e\xcc\x81xy", 5, 5, 1);
        let (state, uc) = utf8_from_data(&big);
        assert!(state == utf8_state::UTF8_DONE);
        assert_eq!(utf8_get_size(uc), 5);
        let back = utf8_to_data(uc);
        assert_eq!(
            (back.initialized_slice(), back.have, back.width),
            (big.initialized_slice(), 5, 1)
        );
        // The same bytes give the same utf8_char.
        assert_eq!(utf8_from_data(&big).1, uc);
    }

    #[test]
    fn from_data_of_a_too_long_character_is_a_space() {
        let mut ud = utf8_data {
            size: UTF8_SIZE as u8 + 1,
            ..Default::default()
        };
        for (width, want) in [(0, 0), (1, 0x20), (2, 0x2020)] {
            ud.width = width;
            let (state, uc) = utf8_from_data(&ud);
            let tail = if width == 0 {
                utf8_set_size(0) | utf8_set_width(0)
            } else {
                utf8_set_size(1) | utf8_set_width(1) | want
            };
            assert!(state == utf8_state::UTF8_ERROR);
            assert_eq!(uc, tail);
        }
    }

    #[test]
    fn to_data_of_an_unknown_index_is_spaces() {
        let uc = utf8_set_size(4) | utf8_set_width(1) | 0xfffff0;
        let ud = utf8_to_data(uc);
        assert_eq!((ud.initialized_slice(), ud.width), (&b"    "[..], 1));
    }

    #[test]
    fn isvalid_takes_utf8_and_printable_ascii() {
        utf8_locale();
        for ok in [
            "",
            "abc",
            "a b~",
            "\t\n",
            "\u{e9}",
            "\u{4e2d}x",
            "\u{1f600}",
        ] {
            assert!(utf8_isvalid(ok.as_bytes()), "{ok:?}");
        }
        for bad in [
            &b"a\x01"[..],
            b"a\x7f",
            b"\r",
            b"\xff",
            b"\x80",
            b"\xc3",
            b"\xe4\xb8",
            b"a\xc3(",
            b"\xed\xa0\x80",
        ] {
            assert!(!utf8_isvalid(bad), "{bad:?}");
        }
    }

    #[test]
    fn sanitize_changes_each_character_to_its_width_in_underscores() {
        utf8_locale();
        for (s, want) in [
            (&b"abc d"[..], &b"abc d"[..]),
            ("a\u{e9}b".as_bytes(), b"a_b"),
            ("\u{4e2d}".as_bytes(), b"__"),
            ("x\u{301}y".as_bytes(), b"xy"),
            (b"a\x1bb", b"a_b"),
            (b"a\tb\x7f", b"a_b_"),
            (b"\xff", b"_"),
            (b"a\xc3", b"a_"),
            (b"\xe4\xb8x", b"__x"),
            (b"", b""),
        ] {
            assert_eq!(utf8_sanitize(s), want, "{s:?}");
        }
    }

    #[test]
    fn cstrwidth_counts_cells() {
        utf8_locale();
        for (s, want) in [
            (&b""[..], 0),
            (b"abc", 3),
            ("\u{4e2d}a".as_bytes(), 3),
            ("a\u{e9}".as_bytes(), 2),
            ("\u{301}".as_bytes(), 0),
            // A C0 byte and DEL have no width; a byte that is no character is one cell.
            (b"\x01a\x7f", 1),
            (b"\xffa", 2),
            (b"\xe4\xb8", 2),
        ] {
            assert_eq!(utf8_cstrwidth(s), want, "{s:?}");
        }
    }

    #[test]
    fn padding_adds_spaces_up_to_the_width() {
        utf8_locale();
        assert_eq!(utf8_padcstr(b"ab", 5), b"ab   ");
        assert_eq!(utf8_rpadcstr(b"ab", 5), b"   ab");
        assert_eq!(
            utf8_padcstr("\u{4e2d}".as_bytes(), 4),
            "\u{4e2d}  ".as_bytes()
        );
        assert_eq!(
            utf8_rpadcstr("\u{4e2d}".as_bytes(), 4),
            "  \u{4e2d}".as_bytes()
        );
        // Wide enough already: the same bytes.
        assert_eq!(utf8_padcstr(b"abc", 3), b"abc");
        assert_eq!(utf8_rpadcstr(b"abc", 2), b"abc");
        assert_eq!(utf8_padcstr(b"", 2), b"  ");
    }

    #[test]
    fn cstrhas_looks_for_a_character() {
        utf8_locale();
        let ud = |bytes: &[u8]| {
            let mut ud = utf8_data::default();
            ud.data[..bytes.len()].copy_from_slice(bytes);
            ud.size = bytes.len() as u8;
            ud.have = ud.size;
            ud
        };
        let s = "a\u{4e2d}b\u{ff}".as_bytes();
        assert!(utf8_cstrhas(s, &ud("\u{4e2d}".as_bytes())));
        assert!(utf8_cstrhas(s, &ud(b"b")));
        assert!(!utf8_cstrhas(s, &ud(b"z")));
        // Part of a character is not the character.
        assert!(!utf8_cstrhas(s, &ud(&"\u{4e2d}".as_bytes()[..2])));
        // A byte that is no character is a character of its own.
        assert!(utf8_cstrhas(b"a\xffb", &ud(b"\xff")));
        // No character is no match.
        assert!(!utf8_cstrhas(s, &ud(b"")));
        assert!(!utf8_cstrhas(b"", &ud(b"a")));
    }

    #[test]
    fn from_bytes_splits_characters() {
        utf8_locale();
        let chars = utf8_from_bytes("a\u{4e2d}\u{e9}".as_bytes());
        let seen: Vec<(&[u8], u8)> = chars
            .iter()
            .map(|c| (c.initialized_slice(), c.width))
            .collect();
        assert_eq!(
            seen,
            [
                (&b"a"[..], 1),
                ("\u{4e2d}".as_bytes(), 2),
                ("\u{e9}".as_bytes(), 1)
            ]
        );
        assert!(utf8_from_bytes(b"").is_empty());
    }

    #[test]
    fn from_bytes_makes_a_character_of_a_bad_byte() {
        utf8_locale();
        // A stray continuation byte, a byte that is no lead byte, and a character that is cut:
        // each byte is a character of width 1 and nothing is skipped.
        for bytes in [&b"\x80"[..], b"\xff", b"\xc3", b"\xe4\xb8", b"\xc3("] {
            let chars = utf8_from_bytes(bytes);
            let back: Vec<u8> = chars
                .iter()
                .flat_map(|c| c.initialized_slice().to_vec())
                .collect();
            assert_eq!(back, bytes, "{bytes:?}");
            assert!(
                chars
                    .iter()
                    .all(|c| c.size == 1 && c.width == 1 && c.have == 1)
            );
        }
        assert_eq!(utf8_from_bytes(b"\xc3(").len(), 2);
    }
}
