// Copyright (c) 2007 Nicholas Marriott <nicholas.marriott@gmail.com>
// Copyright (c) 2014 Tiago Cunha <tcunha@users.sourceforge.net>
//
// Permission to use, copy, modify, and distribute this software for any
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
use crate::libc::starts_with_nocase;
use crate::options_::*;
use crate::*;

// #define STYLE_ATTR_MASK (~0)

pub const STYLE_DEFAULT: style = style {
    gc: grid_cell::new(
        utf8_data::new(*b" ", 0, 1, 1),
        grid_attr::empty(),
        grid_flag::empty(),
        8,
        8,
        0,
        0,
    ),
    ignore: 0,
    dim: 0,

    fill: 8,
    align: style_align::STYLE_ALIGN_DEFAULT,
    list: style_list::STYLE_LIST_OFF,

    range_type: style_range_type::STYLE_RANGE_NONE,
    range_argument: 0,
    range_string: [0; 16], // ""

    width: STYLE_WIDTH_DEFAULT,
    width_percentage: 0,
    pad: STYLE_PAD_DEFAULT,

    default_type: style_default_type::STYLE_DEFAULT_BASE,

    link: 0,
};

/// The default style in a place that has an address: `style_add` gives out a pointer to it for a
/// style that cannot be found. The callers only read it.
static STYLE_DEFAULT_ITEM: style = STYLE_DEFAULT;

/// The set of hyperlinks that holds the URIs for `link=` in styles, so a style only needs to store
/// a small number and not the URI.
static STYLE_HYPERLINKS: atomic::AtomicPtr<hyperlinks> = atomic::AtomicPtr::new(null_mut());

/// Set the string of a user range: the bytes of `s` up to its first NUL, but at most 15, and a
/// NUL (as `strlcpy` into the 16 bytes of the style). The bytes after the NUL do not change.
pub fn style_set_range_string(sy: &mut style, s: &[u8]) {
    let s = until_nul(s);
    let n = s.len().min(sy.range_string.len() - 1);
    if let (Some(to), Some(from)) = (sy.range_string.get_mut(..n), s.get(..n)) {
        to.copy_from_slice(from);
    }
    if let Some(end) = sy.range_string.get_mut(n) {
        *end = b'\0';
    }
}

/// Add a URI to the set of the hyperlinks of the styles (the set is created at the first one)
/// and give the number of the link. (adapter for hyperlinks_)
fn style_hyperlink_put(uri: &CStr) -> u32 {
    // SAFETY: the set is made here, lives until the end of the process and only code that runs
    // in the one thread of the server uses it. uri is a C string, and so is its copy.
    unsafe {
        let mut hl = STYLE_HYPERLINKS.load(atomic::Ordering::Relaxed);
        if hl.is_null() {
            hl = hyperlinks_init();
            STYLE_HYPERLINKS.store(hl, atomic::Ordering::Relaxed);
        }
        hyperlinks_put(hl, uri.as_ptr().cast(), uri.as_ptr().cast())
    }
}

/// A number from 0 to `max` in the bytes of a word, as `strtonum` reads it.
fn style_number(s: &[u8], max: u32) -> Result<u32, ()> {
    let s = std::str::from_utf8(s).map_err(|_| ())?;
    strtonum_(s, 0u32, max).map_err(|_| ())
}

/// A colour in the bytes of a word. -1 if it is not one.
fn style_colour(s: &[u8]) -> i32 {
    colour_fromstring(&String::from_utf8_lossy(s))
}

/// Parse a style into `sy`: words that are separated by spaces, commas or newlines, each one
/// changes the style, with `base` as the cell that `default` and the colour `default` mean. The
/// text ends at its first NUL. If a word is not right, `sy` is as it was before and the result is
/// an error.
pub fn style_parse(sy: &mut style, base: &grid_cell, input: &[u8]) -> Result<(), ()> {
    let input = until_nul(input);
    if input.is_empty() {
        return Ok(());
    }

    let saved = *sy;
    log_debug!("{}: {}", "style_parse", _b(input));
    let result = style_parse_words(sy, base, input);
    if result.is_err() {
        *sy = saved;
    }
    result
}

/// Does the C string in `buf` from the byte `offset` start with `prefix`, with the case of the
/// letters ignored by the rules of the locale (`strncasecmp`)?
fn style_prefix(buf: &[u8], offset: usize, prefix: &CStr) -> bool {
    buf.get(offset..)
        .and_then(|rest| CStr::from_bytes_until_nul(rest).ok())
        .is_some_and(|rest| starts_with_nocase(rest, prefix))
}

fn style_parse_words(sy: &mut style, base: &grid_cell, mut input: &[u8]) -> Result<(), ()> {
    const DELIMITERS: &[u8] = b" ,\n";

    // The word as a C string, for the compares of the locale.
    let mut tmp = [0u8; 256];
    loop {
        while let [c, rest @ ..] = input
            && DELIMITERS.contains(c)
        {
            input = rest;
        }
        if input.is_empty() {
            break;
        }

        let end = input
            .iter()
            .position(|c| DELIMITERS.contains(c))
            .unwrap_or(input.len());
        // The word must fit in the 256 bytes of its buffer, with a NUL.
        if end > 255 {
            return Err(());
        }
        let (word, rest) = input.split_at(end);
        if let Some(to) = tmp.get_mut(..end) {
            to.copy_from_slice(word);
        }
        if let Some(nul) = tmp.get_mut(end) {
            *nul = b'\0';
        }
        log_debug!("{}: {}", "style_parse", _b(word));

        // The word without its first `n` bytes (it is longer than `n` where this is used).
        let after = |n: usize| word.get(n..).unwrap_or_default();
        let is = |name: &str| word.eq_ignore_ascii_case(name.as_bytes());

        if is("default") {
            sy.gc.fg = base.fg;
            sy.gc.bg = base.bg;
            sy.gc.us = base.us;
            sy.gc.attr = base.attr;
            sy.gc.flags = base.flags;
            sy.link = 0;
        } else if is("ignore") {
            sy.ignore = 1;
        } else if is("noignore") {
            sy.ignore = 0;
        } else if is("push-default") {
            sy.default_type = style_default_type::STYLE_DEFAULT_PUSH;
        } else if is("pop-default") {
            sy.default_type = style_default_type::STYLE_DEFAULT_POP;
        } else if is("set-default") {
            sy.default_type = style_default_type::STYLE_DEFAULT_SET;
        } else if is("nolist") {
            sy.list = style_list::STYLE_LIST_OFF;
        } else if style_prefix(&tmp, 0, c"list=") {
            let value = after(5);
            sy.list = if value.eq_ignore_ascii_case(b"on") {
                style_list::STYLE_LIST_ON
            } else if value.eq_ignore_ascii_case(b"focus") {
                style_list::STYLE_LIST_FOCUS
            } else if value.eq_ignore_ascii_case(b"left-marker") {
                style_list::STYLE_LIST_LEFT_MARKER
            } else if value.eq_ignore_ascii_case(b"right-marker") {
                style_list::STYLE_LIST_RIGHT_MARKER
            } else {
                return Err(());
            };
        } else if is("norange") {
            sy.range_type = STYLE_DEFAULT.range_type;
            sy.range_argument = STYLE_DEFAULT.range_type as u32;
            style_set_range_string(sy, &STYLE_DEFAULT.range_string);
        } else if end > 6 && style_prefix(&tmp, 0, c"range=") {
            // The type, and after a | its argument (it must not be empty).
            let (kind, argument) = match after(6).iter().position(|&b| b == b'|') {
                Some(bar) => {
                    let argument = after(6 + bar + 1);
                    if argument.is_empty() {
                        return Err(());
                    }
                    (after(6).get(..bar).unwrap_or_default(), Some(argument))
                }
                None => (after(6), None),
            };
            if kind.eq_ignore_ascii_case(b"left") {
                if argument.is_some() {
                    return Err(());
                }
                sy.range_type = style_range_type::STYLE_RANGE_LEFT;
                sy.range_argument = 0;
                style_set_range_string(sy, b"");
            } else if kind.eq_ignore_ascii_case(b"right") {
                if argument.is_some() {
                    return Err(());
                }
                sy.range_type = style_range_type::STYLE_RANGE_RIGHT;
                sy.range_argument = 0;
                style_set_range_string(sy, b"");
            } else if kind.eq_ignore_ascii_case(b"control") {
                let Some(argument) = argument else {
                    return Err(());
                };
                sy.range_argument = style_number(argument, 9)?;
                sy.range_type = style_range_type::STYLE_RANGE_CONTROL;
                style_set_range_string(sy, b"");
            } else if kind.eq_ignore_ascii_case(b"pane") {
                let Some(argument) = argument else {
                    return Err(());
                };
                let Some(number) = argument.strip_prefix(b"%").filter(|n| !n.is_empty()) else {
                    return Err(());
                };
                sy.range_argument = style_number(number, u32::MAX)?;
                sy.range_type = style_range_type::STYLE_RANGE_PANE;
                style_set_range_string(sy, b"");
            } else if kind.eq_ignore_ascii_case(b"window") {
                let Some(argument) = argument else {
                    return Err(());
                };
                sy.range_argument = style_number(argument, u32::MAX)?;
                sy.range_type = style_range_type::STYLE_RANGE_WINDOW;
                style_set_range_string(sy, b"");
            } else if kind.eq_ignore_ascii_case(b"session") {
                let Some(argument) = argument else {
                    return Err(());
                };
                let Some(number) = argument.strip_prefix(b"$").filter(|n| !n.is_empty()) else {
                    return Err(());
                };
                sy.range_argument = style_number(number, u32::MAX)?;
                sy.range_type = style_range_type::STYLE_RANGE_SESSION;
                style_set_range_string(sy, b"");
            } else if kind.eq_ignore_ascii_case(b"user") {
                let Some(argument) = argument else {
                    return Err(());
                };
                sy.range_type = style_range_type::STYLE_RANGE_USER;
                sy.range_argument = 0;
                style_set_range_string(sy, argument);
            }
        } else if is("noalign") {
            sy.align = STYLE_DEFAULT.align;
        } else if end > 6 && style_prefix(&tmp, 0, c"align=") {
            let value = after(6);
            sy.align = if value.eq_ignore_ascii_case(b"left") {
                style_align::STYLE_ALIGN_LEFT
            } else if value.eq_ignore_ascii_case(b"centre") {
                style_align::STYLE_ALIGN_CENTRE
            } else if value.eq_ignore_ascii_case(b"right") {
                style_align::STYLE_ALIGN_RIGHT
            } else if value.eq_ignore_ascii_case(b"absolute-centre") {
                style_align::STYLE_ALIGN_ABSOLUTE_CENTRE
            } else {
                return Err(());
            };
        } else if end > 5 && style_prefix(&tmp, 0, c"fill=") {
            let value = style_colour(after(5));
            if value == -1 {
                return Err(());
            }
            sy.fill = value;
        } else if end > 4 && style_prefix(&tmp, 0, c"dim=") {
            let number = after(4);
            let number = number.strip_suffix(b"%").unwrap_or(number);
            sy.dim = style_number(number, 100)? as i32;
        } else if end > 3 && style_prefix(&tmp, 1, c"g=") {
            let value = style_colour(after(3));
            if value == -1 {
                return Err(());
            }
            if matches!(word.first(), Some(b'f' | b'F')) {
                sy.gc.fg = if value != 8 { value } else { base.fg };
            } else if matches!(word.first(), Some(b'b' | b'B')) {
                sy.gc.bg = if value != 8 { value } else { base.bg };
            } else {
                return Err(());
            }
        } else if end > 3 && style_prefix(&tmp, 0, c"us=") {
            let value = style_colour(after(3));
            if value == -1 {
                return Err(());
            }
            sy.gc.us = if value != 8 { value } else { base.us };
        } else if is("none") {
            sy.gc.attr = grid_attr::empty();
        } else if end > 2 && style_prefix(&tmp, 0, c"no") {
            if after(2) == b"link" {
                sy.link = 0;
            } else if after(2) == b"attr" {
                sy.gc.attr |= grid_attr::GRID_ATTR_NOATTR;
            } else {
                let Ok(value) = attributes_fromstring(&String::from_utf8_lossy(after(2))) else {
                    return Err(());
                };
                sy.gc.attr &= !value;
            }
        } else if end > 6 && style_prefix(&tmp, 0, c"width=") {
            if end > 7 && word.ends_with(b"%") {
                let number = after(6);
                sy.width = style_number(number.strip_suffix(b"%").unwrap_or(number), 100)? as i32;
                sy.width_percentage = 1;
            } else {
                sy.width = style_number(after(6), u32::MAX)? as i32;
                sy.width_percentage = 0;
            }
        } else if end > 4 && style_prefix(&tmp, 0, c"pad=") {
            sy.pad = style_number(after(4), u32::MAX)? as i32;
        } else if style_prefix(&tmp, 0, c"link=") {
            match tmp
                .get(5..)
                .and_then(|uri| CStr::from_bytes_until_nul(uri).ok())
            {
                Some(uri) if !uri.is_empty() => sy.link = style_hyperlink_put(uri),
                _ => sy.link = 0,
            }
        } else {
            let Ok(value) = attributes_fromstring(&String::from_utf8_lossy(word)) else {
                return Err(());
            };
            sy.gc.attr |= value;
        }

        input = rest;
    }

    Ok(())
}

/// The URI of the hyperlink of a style, none if it has no link.
fn style_link_uri(sy: &style) -> Option<Vec<u8>> {
    // SAFETY: a style holds the number of a link in the set of the styles, which only
    // hyperlinks_get reads; it gives null or a string that lives until the set changes, which
    // is after the copy.
    unsafe { cstr_bytes(style_link(sy)).map(<[u8]>::to_vec) }
}

/// The style as a string, in the form that `style_parse` reads. The string ends at 2047 bytes.
/// A style with no part to show is "default".
pub fn style_tostring(sy: &style) -> Vec<u8> {
    use std::io::Write as _;

    let gc = &sy.gc;
    let mut out: Vec<u8> = Vec::new();

    // Each part is one or more bytes, so a comma goes before every part but the first.
    macro_rules! put {
        ($($arg:tt)*) => {{
            if !out.is_empty() {
                out.push(b',');
            }
            _ = write!(out, $($arg)*);
        }};
    }

    if sy.list != style_list::STYLE_LIST_OFF {
        let tmp = match sy.list {
            style_list::STYLE_LIST_ON => "on",
            style_list::STYLE_LIST_FOCUS => "focus",
            style_list::STYLE_LIST_LEFT_MARKER => "left-marker",
            style_list::STYLE_LIST_RIGHT_MARKER => "right-marker",
            style_list::STYLE_LIST_OFF => "",
        };
        put!("list={tmp}");
    }
    if sy.range_type != style_range_type::STYLE_RANGE_NONE {
        // The text of the range goes through a buffer in C: it shows as one string.
        let tmp: Vec<u8> = match sy.range_type {
            style_range_type::STYLE_RANGE_LEFT => b"left".to_vec(),
            style_range_type::STYLE_RANGE_RIGHT => b"right".to_vec(),
            style_range_type::STYLE_RANGE_CONTROL => {
                format!("control|{}", sy.range_argument).into_bytes()
            }
            style_range_type::STYLE_RANGE_PANE => {
                format!("pane|%{}", sy.range_argument).into_bytes()
            }
            style_range_type::STYLE_RANGE_WINDOW => {
                format!("window|{}", sy.range_argument).into_bytes()
            }
            style_range_type::STYLE_RANGE_SESSION => {
                format!("session|${}", sy.range_argument).into_bytes()
            }
            style_range_type::STYLE_RANGE_USER => [b"user|", until_nul(&sy.range_string)].concat(),
            style_range_type::STYLE_RANGE_NONE => Vec::new(),
        };
        put!("range={}", _b(&tmp));
    }
    if sy.align != style_align::STYLE_ALIGN_DEFAULT {
        let tmp = match sy.align {
            style_align::STYLE_ALIGN_LEFT => "left",
            style_align::STYLE_ALIGN_CENTRE => "centre",
            style_align::STYLE_ALIGN_RIGHT => "right",
            style_align::STYLE_ALIGN_ABSOLUTE_CENTRE => "absolute-centre",
            style_align::STYLE_ALIGN_DEFAULT => "",
        };
        put!("align={tmp}");
    }
    if sy.default_type != style_default_type::STYLE_DEFAULT_BASE {
        let tmp = match sy.default_type {
            style_default_type::STYLE_DEFAULT_PUSH => "push-default",
            style_default_type::STYLE_DEFAULT_POP => "pop-default",
            style_default_type::STYLE_DEFAULT_SET => "set-default",
            style_default_type::STYLE_DEFAULT_BASE => "",
        };
        put!("{tmp}");
    }
    if sy.fill != 8 {
        put!("fill={}", colour_tostring(sy.fill));
    }
    if sy.dim != 0 {
        put!("dim={}%", sy.dim);
    }
    if gc.fg != 8 {
        put!("fg={}", colour_tostring(gc.fg));
    }
    if gc.bg != 8 {
        put!("bg={}", colour_tostring(gc.bg));
    }
    if gc.us != 8 {
        put!("us={}", colour_tostring(gc.us));
    }
    if !gc.attr.is_empty() {
        put!("{}", attributes_tostring(gc.attr));
    }

    if sy.width >= 0 {
        if sy.width_percentage != 0 {
            put!("width={}%", sy.width);
        } else {
            put!("width={}", sy.width);
        }
    }
    if sy.pad >= 0 {
        put!("pad={}", sy.pad);
    }
    if let Some(uri) = style_link_uri(sy) {
        put!("link={}", _b(&uri));
    }

    // C wrote the string into a buffer of 2048 bytes and cut it.
    out.truncate(2047);
    if out.is_empty() {
        return b"default".to_vec();
    }
    out
}

/// Get the hyperlink URI for a style, or null if it has none.
pub unsafe fn style_link(sy: *const style) -> *const u8 {
    unsafe {
        let hl = STYLE_HYPERLINKS.load(atomic::Ordering::Relaxed);
        if (*sy).link == 0 || hl.is_null() {
            return null();
        }
        let mut uri: *const u8 = null();
        if !hyperlinks_get(hl, (*sy).link, &raw mut uri, null_mut(), null_mut()) {
            return null();
        }
        uri
    }
}

pub unsafe fn style_add(
    gc: *mut grid_cell,
    oo: *mut options,
    name: *const u8,
    mut ft: *mut format_tree,
) -> *mut style {
    unsafe {
        let mut ft0: *mut format_tree = null_mut();

        if ft.is_null() {
            ft0 = format_create(null_mut(), null_mut(), 0, format_flags::FORMAT_NOJOBS);
            ft = ft0;
        }

        let mut sy = options_string_to_style(oo, &cstr_to_str(name), ft);
        if sy.is_null() {
            // The callers only read the style.
            sy = (&raw const STYLE_DEFAULT_ITEM).cast_mut();
        }
        if (*sy).gc.fg != 8 {
            (*gc).fg = (*sy).gc.fg;
        }
        if (*sy).gc.bg != 8 {
            (*gc).bg = (*sy).gc.bg;
        }
        if (*sy).gc.us != 8 {
            (*gc).us = (*sy).gc.us;
        }
        (*gc).attr |= (*sy).gc.attr;

        if !ft0.is_null() {
            format_free(ft0);
        }
        sy
    }
}

pub unsafe fn style_apply(
    gc: *mut grid_cell,
    oo: *mut options,
    name: *const u8,
    ft: *mut format_tree,
) {
    unsafe {
        memcpy__(gc, &raw const GRID_DEFAULT_CELL);
        style_add(gc, oo, name, ft);
    }
}

/// Parse a single colour into a style.
pub fn style_parse_colour(sy: &mut style, base: &grid_cell, s: &[u8]) -> Result<(), ()> {
    style_set(sy, base);

    let s = until_nul(s);
    if s.is_empty() {
        sy.gc.fg = -1;
        return Ok(());
    }

    let c = style_colour(s);
    if c == -1 {
        return Err(());
    }
    sy.gc.fg = if c == 8 { base.fg } else { c };
    Ok(())
}

/// Set a style to the default one, with the cell `gc`.
pub fn style_set(sy: &mut style, gc: &grid_cell) {
    *sy = STYLE_DEFAULT;
    sy.gc = *gc;
}

pub fn style_copy(dst: &mut style, src: &style) {
    *dst = *src;
}

pub unsafe fn style_set_scrollbar_style_from_option(sb_style: *mut style, oo: *mut options) {
    unsafe {
        // The default of the option is the base: the style of the user only changes what it sets.
        // SAFETY: the caller gives a valid style that nothing else uses now.
        let sb = &mut *sb_style;
        style_set(sb, &GRID_DEFAULT_CELL);
        let o = options_get(&mut *oo, "pane-scrollbars-style");
        if o.is_null() {
            fatalx("missing pane-scrollbars-style");
        }
        let oe = options_table_entry(o);
        let style = format_single(
            null_mut(),
            (*oe).default_str.unwrap_or_default(),
            null_mut(),
            null_mut(),
            null_mut(),
            null_mut(),
        );
        if style_parse(
            sb,
            &GRID_DEFAULT_CELL,
            cstr_bytes(style).unwrap_or_default(),
        )
        .is_err()
        {
            fatalx("bad pane-scrollbars-style default");
        }

        let s = options_get_string(oo, "pane-scrollbars-style");
        if !s.is_null() {
            let expanded = format_single(
                null_mut(),
                &cstr_to_str(s),
                null_mut(),
                null_mut(),
                null_mut(),
                null_mut(),
            );
            if style_parse(
                sb,
                &GRID_DEFAULT_CELL,
                cstr_bytes(expanded).unwrap_or_default(),
            )
            .is_err()
            {
                _ = style_parse(
                    sb,
                    &GRID_DEFAULT_CELL,
                    cstr_bytes(style).unwrap_or_default(),
                );
            }
            free_(expanded);
        }
        free_(style);
        if sb.width < 1 {
            sb.width = PANE_SCROLLBARS_DEFAULT_WIDTH;
        }
        if sb.pad < 0 {
            sb.pad = PANE_SCROLLBARS_DEFAULT_PADDING;
        }
        utf8_set(&mut sb.gc.data, PANE_SCROLLBARS_CHARACTER);
    }
}

/// Initialize style ranges.
pub unsafe fn style_ranges_init(srs: *mut style_ranges) {
    unsafe {
        tailq_init(srs);
    }
}

/// Free style ranges.
pub unsafe fn style_ranges_free(srs: *mut style_ranges) {
    unsafe {
        for sr in tailq_foreach(srs).map(NonNull::as_ptr) {
            tailq_remove(srs, sr);
            free_(sr);
        }
    }
}

/// Get range for position from style ranges.
pub unsafe fn style_ranges_get_range(srs: *mut style_ranges, x: u32) -> *mut style_range {
    unsafe {
        if srs.is_null() {
            return null_mut();
        }
        for sr in tailq_foreach(srs).map(NonNull::as_ptr) {
            if x >= (*sr).start && x < (*sr).end {
                return sr;
            }
        }
        null_mut()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The default cell with the colours and the attribute of the tests.
    fn base() -> grid_cell {
        let mut base = GRID_DEFAULT_CELL;
        base.fg = 3;
        base.bg = 4;
        base.us = 5;
        base.attr = grid_attr::GRID_ATTR_BRIGHT;
        base
    }

    fn default_style() -> style {
        STYLE_DEFAULT
    }

    /// The text of the base style: attributes end with a comma, as C printed them.
    const BASE: &str = "fg=yellow,bg=blue,us=magenta,bright,";

    fn show(sy: &style) -> String {
        String::from_utf8_lossy(&style_tostring(sy)).into_owned()
    }

    /// Parse the text into the style of the base cell. The result, and the style (which is the
    /// one before the parse if the parse failed).
    fn parse(text: &[u8]) -> (bool, style) {
        let base = base();
        let mut sy = default_style();
        style_set(&mut sy, &base);
        let ok = style_parse(&mut sy, &base, text).is_ok();
        (ok, sy)
    }

    fn parsed(text: &str) -> Option<String> {
        let (ok, sy) = parse(text.as_bytes());
        ok.then(|| show(&sy))
    }

    #[test]
    fn parse_words_that_change_the_style() {
        let with = |s: &str| format!("{s}{BASE}");
        for (text, shown) in [
            ("push-default", with("push-default,")),
            ("pop-default", with("pop-default,")),
            ("set-default", with("set-default,")),
            ("list=on", with("list=on,")),
            ("LIST=ON", with("list=on,")),
            ("list=focus", with("list=focus,")),
            ("list=left-marker", with("list=left-marker,")),
            ("list=right-marker", with("list=right-marker,")),
            ("range=left", with("range=left,")),
            ("RANGE=LEFT", with("range=left,")),
            ("range=right", with("range=right,")),
            ("range=control|5", with("range=control|5,")),
            ("range=control|9", with("range=control|9,")),
            ("range=pane|%12", with("range=pane|%12,")),
            ("range=pane|%4294967295", with("range=pane|%4294967295,")),
            ("range=window|3", with("range=window|3,")),
            ("range=session|$4", with("range=session|$4,")),
            ("range=user|abc", with("range=user|abc,")),
            // A user range keeps 15 bytes.
            (
                "range=user|aaaaaaaaaaaaaaaaaaaa",
                with("range=user|aaaaaaaaaaaaaaa,"),
            ),
            ("align=left", with("align=left,")),
            ("align=centre", with("align=centre,")),
            ("align=right", with("align=right,")),
            ("align=absolute-centre", with("align=absolute-centre,")),
            ("fill=red", with("fill=red,")),
            ("dim=50", with("dim=50%,")),
            ("dim=50%", with("dim=50%,")),
            ("fg=red", "fg=red,bg=blue,us=magenta,bright,".into()),
            ("FG=colour5", "fg=colour5,bg=blue,us=magenta,bright,".into()),
            ("us=green", "fg=yellow,bg=blue,us=green,bright,".into()),
            (
                "bright,underscore",
                "fg=yellow,bg=blue,us=magenta,bright,underscore,".into(),
            ),
            (
                "noattr",
                "fg=yellow,bg=blue,us=magenta,bright,noattr,".into(),
            ),
            ("none", "fg=yellow,bg=blue,us=magenta".into()),
            ("nobright", "fg=yellow,bg=blue,us=magenta".into()),
            ("width=10", format!("{BASE},width=10")),
            ("width=50%", format!("{BASE},width=50%")),
            ("pad=3", format!("{BASE},pad=3")),
            // Several words, with any run of spaces, commas and newlines between them.
            (
                "fg=red,bg=blue bright\nunderscore",
                "fg=red,bg=blue,us=magenta,bright,underscore,".into(),
            ),
            (
                "  fg=red ,, bg=blue  ",
                "fg=red,bg=blue,us=magenta,bright,".into(),
            ),
        ] {
            assert_eq!(parsed(text), Some(shown), "{text}");
        }
    }

    // These change nothing that the string shows: the colours are the base ones, a number does
    // not fit in the int (it is not shown), or the word does nothing.
    #[test]
    fn parse_words_that_leave_the_text_alone() {
        for text in [
            "",
            " ",
            " ,\n",
            "default",
            "ignore",
            "noignore",
            "nolist",
            "norange",
            "noalign",
            "fill=default",
            "fg=default",
            "bg=default",
            "us=default",
            "noitalics",
            "nolink",
            "link=",
            "width=4294967295",
            "pad=4294967295",
            "range=foo",
            "range=foo|bar",
            "fg=red,default",
            "default,bright",
        ] {
            assert_eq!(parsed(text).as_deref(), Some(BASE), "{text}");
        }
        assert_eq!(
            parsed("default,fg=red").as_deref(),
            Some("fg=red,bg=blue,us=magenta,bright,")
        );
    }

    #[test]
    fn parse_ignore_and_the_reset_words() {
        assert_eq!(parse(b"ignore").1.ignore, 1);
        assert_eq!(parse(b"ignore,noignore").1.ignore, 0);
        // The words that set a value back to its default.
        let (_, sy) = parse(b"list=on,range=left,align=right,fill=red,dim=50,width=5,pad=2");
        assert_eq!(sy.list as i32, style_list::STYLE_LIST_ON as i32);
        let (_, sy) = parse(b"list=on,range=left,align=right,nolist,norange,noalign");
        assert_eq!(show(&sy), BASE);
    }

    // A style that is not right leaves the style as it was, also if the words before it were.
    #[test]
    fn parse_failure_keeps_the_old_style() {
        for text in [
            "list=bad",
            "list=",
            "range=left|x",
            "range=control|10",
            "range=control",
            "range=control|",
            "range=pane|12",
            "range=pane|%",
            "range=pane|%4294967296",
            "range=window|x",
            "range=session|4",
            "range=user",
            "range=left|",
            "range=",
            "align=x",
            "align=",
            "fill=bad",
            "fill=",
            "dim=101",
            "dim=%",
            "dim=",
            "dim=-1",
            "xg=red",
            "fg=bad",
            "fg=",
            "us=bad",
            "NOLINK",
            "width=101%",
            "width=4294967296",
            "width=%",
            "width=",
            "pad=4294967296",
            "pad=",
            "bad",
            "fg=red,bad",
            "fg=red\tbg=blue",
            "fg=1;2",
            "nolinkx",
            "ignore,bad",
        ] {
            let (ok, sy) = parse(text.as_bytes());
            assert!(!ok, "{text}");
            assert_eq!(show(&sy), BASE, "{text}");
            assert_eq!(sy.ignore, 0, "{text}");
        }
        // A word of 256 bytes does not fit in the buffer: it is an error. 255 bytes is a word,
        // and this one is not an attribute.
        for len in [255, 256] {
            let (ok, sy) = parse("a".repeat(len).as_bytes());
            assert!(!ok);
            assert_eq!(show(&sy), BASE);
        }
    }

    // fg= and bg= are found by the 2nd and 3rd byte (g=), so any first byte is accepted by the
    // test, and the first byte must then be f or b.
    #[test]
    fn parse_colour_words_check_the_first_byte_after_the_match() {
        assert_eq!(
            parsed("bg=red").as_deref(),
            Some("fg=yellow,bg=red,us=magenta,bright,")
        );
        assert_eq!(
            parsed("BG=RED").as_deref(),
            Some("fg=yellow,bg=red,us=magenta,bright,")
        );
        assert_eq!(parsed("xg=red"), None);
        assert_eq!(parsed("ag=red"), None);
    }

    // Bytes that are not UTF-8 are not a colour, a name or a number. In a user range they are
    // kept, and the string of the style then shows the range as C showed it.
    #[test]
    fn parse_bytes_that_are_not_utf8() {
        assert!(!parse(b"fill=\xff").0);
        assert!(!parse(b"\xff").0);
        let (ok, sy) = parse(b"fg=red,range=user|\xff,bg=blue");
        assert!(ok);
        assert_eq!(
            show(&sy),
            "range=%s-invalid-utf8,fg=red,bg=blue,us=magenta,bright,"
        );
        assert_eq!(&sy.range_string[..2], b"\xff\0");
        let (ok, sy) = parse("range=user|\u{e9}".as_bytes());
        assert!(ok);
        assert_eq!(show(&sy), format!("range=user|\u{e9},{BASE}"));
    }

    #[test]
    fn parse_a_link() {
        let (ok, sy) = parse(b"link=http://example.com/x");
        assert!(ok);
        assert_ne!(sy.link, 0);
        assert_eq!(show(&sy), format!("{BASE},link=http://example.com/x"));
        let (ok, sy) = parse(b"link=http://example.com/x,nolink");
        assert!(ok);
        assert_eq!(sy.link, 0);
        assert_eq!(show(&sy), BASE);
        let (ok, sy) = parse(b"link=http://example.com/x,default");
        assert!(ok);
        assert_eq!(sy.link, 0);
        // The same URI is the same link.
        let (_, one) = parse(b"link=http://example.com/y");
        let (_, two) = parse(b"link=http://example.com/y");
        assert_eq!(one.link, two.link);
    }

    // A style that is the default shows as "default". Every part shows in this order.
    #[test]
    fn show_the_whole_style() {
        let mut sy = default_style();
        // The default style has a black underline colour: only a style set with the default cell is
        // "default".
        assert_eq!(show(&sy), "us=black");
        sy.gc = GRID_DEFAULT_CELL;
        let (ok, all) = parse(
            b"list=on,range=window|7,align=centre,push-default,fill=colour200,dim=30,fg=red,bg=#010203,us=colour9,underscore,width=12,pad=2",
        );
        assert!(ok);
        assert_eq!(
            show(&all),
            "list=on,range=window|7,align=centre,push-default,fill=colour200,dim=30%,fg=red,bg=#010203,us=colour9,bright,underscore,,width=12,pad=2"
        );
        sy.width = 5;
        sy.width_percentage = 1;
        sy.pad = 0;
        assert_eq!(show(&sy), "width=5%,pad=0");
    }

    #[test]
    fn parse_colour_is_one_colour() {
        let base = base();
        for (text, fg) in [
            ("", -1),
            ("red", 1),
            ("default", 3),
            ("colour5", 5 | COLOUR_FLAG_256),
            ("#ff0000", colour_join_rgb(255, 0, 0)),
        ] {
            let mut sy = default_style();
            assert_eq!(
                style_parse_colour(&mut sy, &base, text.as_bytes()),
                Ok(()),
                "{text:?}"
            );
            assert_eq!(sy.gc.fg, fg, "{text:?}");
            // The style is the base one with this foreground.
            assert_eq!(sy.gc.bg, 4);
        }
        let mut sy = default_style();
        assert_eq!(style_parse_colour(&mut sy, &base, b"nothing"), Err(()));
    }

    #[test]
    fn set_range_string_keeps_15_bytes() {
        let mut sy = default_style();
        style_set_range_string(&mut sy, b"aaaaaaaaaaaaaaaaaaaa");
        assert_eq!(&sy.range_string, b"aaaaaaaaaaaaaaa\0");
        style_set_range_string(&mut sy, b"bb");
        // As strlcpy: the NUL ends the string and the bytes after it stay.
        assert_eq!(&sy.range_string, b"bb\0aaaaaaaaaaaa\0");
        style_set_range_string(&mut sy, b"");
        assert_eq!(&sy.range_string, b"\0b\0aaaaaaaaaaaa\0");
        // The string ends at its first NUL.
        style_set_range_string(&mut sy, b"cc\0dd");
        assert_eq!(&sy.range_string, b"cc\0aaaaaaaaaaaa\0");
    }

    // The text comes from an option or a format: no text makes the parser panic. The parts have no
    // multibyte character and no byte that is not UTF-8: colour_fromstring cuts a name at byte 6
    // and panics inside such a character, and the code before this change did the same.
    #[test]
    fn parse_random_text_does_not_panic() {
        const PARTS: [&[u8]; 28] = [
            b"fg=",
            b"bg=",
            b"us=",
            b"fill=",
            b"dim=",
            b"width=",
            b"pad=",
            b"range=",
            b"align=",
            b"list=",
            b"link=",
            b"no",
            b"default",
            b"red",
            b"colour9",
            b"#1234",
            b"user|",
            b"pane|%",
            b"window|",
            b"left",
            b"%",
            b" ",
            b",",
            b"\n",
            b"|",
            b"9",
            b"99999999999",
            b"\0",
        ];
        let mut seed: u64 = 0x1234_5678_9abc_def1;
        let mut next = || {
            seed ^= seed << 13;
            seed ^= seed >> 7;
            seed ^= seed << 17;
            seed
        };
        let base = base();
        for _ in 0..20000 {
            let mut text = Vec::new();
            for _ in 0..next() % 10 {
                text.extend_from_slice(PARTS[(next() % PARTS.len() as u64) as usize]);
            }
            let mut sy = default_style();
            style_set(&mut sy, &base);
            let before = style_tostring(&sy);
            if style_parse(&mut sy, &base, &text).is_err() {
                // A failed parse leaves the style as it was.
                assert_eq!(style_tostring(&sy), before);
            }
            assert!(style_tostring(&sy).len() <= 2047);
        }
    }
}
