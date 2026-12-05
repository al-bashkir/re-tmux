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
use crate::libc::{snprintf, strchr, strcspn, strncasecmp, strspn};
use crate::options_::*;
use crate::*;

// #define STYLE_ATTR_MASK (~0)

pub static mut STYLE_DEFAULT: style = style {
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

/// The set of hyperlinks that holds the URIs for `link=` in styles, so a style only needs to store
/// a small number and not the URI.
static STYLE_HYPERLINKS: atomic::AtomicPtr<hyperlinks> = atomic::AtomicPtr::new(null_mut());

pub unsafe fn style_set_range_string(sy: *mut style, s: *const u8) {
    unsafe {
        strlcpy(&raw mut (*sy).range_string as _, s, 16); // TODO use better sizeof
    }
}

pub unsafe fn style_parse(sy: *mut style, base: *const grid_cell, mut in_: *const u8) -> i32 {
    unsafe {
        let delimiters = c!(" ,\n");

        type tmp_type = [u8; 256];
        let mut tmp_bak: tmp_type = [0; 256];
        let tmp = tmp_bak.as_mut_ptr();

        let mut found: *mut u8;
        let mut end: usize;

        if *in_ == b'\0' {
            return 0;
        }

        let mut saved = MaybeUninit::<style>::uninit();
        style_copy(saved.as_mut_ptr(), sy);
        let saved = saved.assume_init();

        'error: {
            log_debug!("{}: {}", "style_parse", _s(in_));
            loop {
                while *in_ != b'\0' && !strchr(delimiters, *in_ as _).is_null() {
                    in_ = in_.add(1);
                }
                if *in_ == b'\0' {
                    break;
                }

                end = strcspn(in_, delimiters);
                if end > size_of::<tmp_type>() - 1 {
                    break 'error;
                }
                memcpy_(tmp, in_, end);
                *tmp.add(end) = b'\0' as _;

                log_debug!("{}: {}", "style_parse", _s(tmp));
                if strcaseeq_(tmp, "default") {
                    (*sy).gc.fg = (*base).fg;
                    (*sy).gc.bg = (*base).bg;
                    (*sy).gc.us = (*base).us;
                    (*sy).gc.attr = (*base).attr;
                    (*sy).gc.flags = (*base).flags;
                    (*sy).link = 0;
                } else if strcaseeq_(tmp, "ignore") {
                    (*sy).ignore = 1;
                } else if strcaseeq_(tmp, "noignore") {
                    (*sy).ignore = 0;
                } else if strcaseeq_(tmp, "push-default") {
                    (*sy).default_type = style_default_type::STYLE_DEFAULT_PUSH;
                } else if strcaseeq_(tmp, "pop-default") {
                    (*sy).default_type = style_default_type::STYLE_DEFAULT_POP;
                } else if strcaseeq_(tmp, "set-default") {
                    (*sy).default_type = style_default_type::STYLE_DEFAULT_SET;
                } else if strcaseeq_(tmp, "nolist") {
                    (*sy).list = style_list::STYLE_LIST_OFF;
                } else if strncasecmp(tmp, c!("list="), 5) == 0 {
                    if strcaseeq_(tmp.add(5), "on") {
                        (*sy).list = style_list::STYLE_LIST_ON;
                    } else if strcaseeq_(tmp.add(5), "focus") {
                        (*sy).list = style_list::STYLE_LIST_FOCUS;
                    } else if strcaseeq_(tmp.add(5), "left-marker") {
                        (*sy).list = style_list::STYLE_LIST_LEFT_MARKER;
                    } else if strcaseeq_(tmp.add(5), "right-marker") {
                        (*sy).list = style_list::STYLE_LIST_RIGHT_MARKER;
                    } else {
                        break 'error;
                    }
                } else if strcaseeq_(tmp, "norange") {
                    (*sy).range_type = STYLE_DEFAULT.range_type;
                    (*sy).range_argument = STYLE_DEFAULT.range_type as u32;
                    strlcpy(
                        &raw mut (*sy).range_string as *mut u8,
                        &raw const STYLE_DEFAULT.range_string as *const u8,
                        16,
                    );
                } else if end > 6 && strncasecmp(tmp, c!("range="), 6) == 0 {
                    found = strchr(tmp.add(6), b'|' as i32);
                    if !found.is_null() {
                        *found = b'\0' as _;
                        found = found.add(1);
                        if *found == b'\0' {
                            break 'error;
                        }
                    }
                    if strcaseeq_(tmp.add(6), "left") {
                        if !found.is_null() {
                            break 'error;
                        }
                        (*sy).range_type = style_range_type::STYLE_RANGE_LEFT;
                        (*sy).range_argument = 0;
                        style_set_range_string(sy, c!(""));
                    } else if strcaseeq_(tmp.add(6), "right") {
                        if !found.is_null() {
                            break 'error;
                        }
                        (*sy).range_type = style_range_type::STYLE_RANGE_RIGHT;
                        (*sy).range_argument = 0;
                        style_set_range_string(sy, c!(""));
                    } else if strcaseeq_(tmp.add(6), "control") {
                        if found.is_null() {
                            break 'error;
                        }
                        let Ok(n) = strtonum(found, 0, 9) else {
                            break 'error;
                        };
                        (*sy).range_type = style_range_type::STYLE_RANGE_CONTROL;
                        (*sy).range_argument = n;
                        style_set_range_string(sy, c!(""));
                    } else if strcaseeq_(tmp.add(6), "pane") {
                        if found.is_null() {
                            break 'error;
                        }
                        if *found != b'%' || *found.add(1) == b'\0' {
                            break 'error;
                        }
                        let Ok(n) = strtonum(found.add(1), 0, u32::MAX) else {
                            break 'error;
                        };
                        (*sy).range_type = style_range_type::STYLE_RANGE_PANE;
                        (*sy).range_argument = n;
                        style_set_range_string(sy, c!(""));
                    } else if strcaseeq_(tmp.add(6), "window") {
                        if found.is_null() {
                            break 'error;
                        }
                        let Ok(n) = strtonum(found, 0, u32::MAX) else {
                            break 'error;
                        };
                        (*sy).range_type = style_range_type::STYLE_RANGE_WINDOW;
                        (*sy).range_argument = n;
                        style_set_range_string(sy, c!(""));
                    } else if strcaseeq_(tmp.add(6), "session") {
                        if found.is_null() {
                            break 'error;
                        }
                        if *found != b'$' || *found.add(1) == b'\0' {
                            break 'error;
                        }
                        let Ok(n) = strtonum(found.add(1), 0, u32::MAX) else {
                            break 'error;
                        };
                        (*sy).range_type = style_range_type::STYLE_RANGE_SESSION;
                        (*sy).range_argument = n;
                        style_set_range_string(sy, c!(""));
                    } else if strcaseeq_(tmp.add(6), "user") {
                        if found.is_null() {
                            break 'error;
                        }
                        (*sy).range_type = style_range_type::STYLE_RANGE_USER;
                        (*sy).range_argument = 0;
                        style_set_range_string(sy, found);
                    }
                } else if strcaseeq_(tmp, "noalign") {
                    (*sy).align = STYLE_DEFAULT.align;
                } else if end > 6 && strncasecmp(tmp, c!("align="), 6) == 0 {
                    if strcaseeq_(tmp.add(6), "left") {
                        (*sy).align = style_align::STYLE_ALIGN_LEFT;
                    } else if strcaseeq_(tmp.add(6), "centre") {
                        (*sy).align = style_align::STYLE_ALIGN_CENTRE;
                    } else if strcaseeq_(tmp.add(6), "right") {
                        (*sy).align = style_align::STYLE_ALIGN_RIGHT;
                    } else if strcaseeq_(tmp.add(6), "absolute-centre") {
                        (*sy).align = style_align::STYLE_ALIGN_ABSOLUTE_CENTRE;
                    } else {
                        break 'error;
                    }
                } else if end > 5 && strncasecmp(tmp, c!("fill="), 5) == 0 {
                    let value = colour_fromstring(&cstr_to_str(tmp.add(5)));
                    if value == -1 {
                        break 'error;
                    }
                    (*sy).fill = value;
                } else if end > 4 && strncasecmp(tmp, c!("dim="), 4) == 0 {
                    if *tmp.add(end - 1) == b'%' {
                        *tmp.add(end - 1) = b'\0';
                    }
                    let Ok(n) = strtonum(tmp.add(4), 0u32, 100) else {
                        break 'error;
                    };
                    (*sy).dim = n as i32;
                } else if end > 3 && strncasecmp(tmp.add(1), c!("g="), 2) == 0 {
                    let value = colour_fromstring(&cstr_to_str(tmp.add(3)));
                    if value == -1 {
                        break 'error;
                    }
                    if *in_ == b'f' || *in_ == b'F' {
                        if value != 8 {
                            (*sy).gc.fg = value;
                        } else {
                            (*sy).gc.fg = (*base).fg;
                        }
                    } else if *in_ == b'b' || *in_ == b'B' {
                        if value != 8 {
                            (*sy).gc.bg = value;
                        } else {
                            (*sy).gc.bg = (*base).bg;
                        }
                    } else {
                        break 'error;
                    }
                } else if end > 3 && strncasecmp(tmp, c!("us="), 3) == 0 {
                    let value = colour_fromstring(&cstr_to_str(tmp.add(3)));
                    if value == -1 {
                        break 'error;
                    }
                    if value != 8 {
                        (*sy).gc.us = value;
                    } else {
                        (*sy).gc.us = (*base).us;
                    }
                } else if strcaseeq_(tmp, "none") {
                    (*sy).gc.attr = grid_attr::empty();
                } else if end > 2 && strncasecmp(tmp, c!("no"), 2) == 0 {
                    if strcmp(tmp.add(2), c!("link")) == 0 {
                        (*sy).link = 0;
                    } else if strcmp(tmp.add(2), c!("attr")) == 0 {
                        (*sy).gc.attr |= grid_attr::GRID_ATTR_NOATTR;
                    } else {
                        let Ok(value) = attributes_fromstring(&cstr_to_str(tmp.add(2))) else {
                            break 'error;
                        };
                        (*sy).gc.attr &= !value;
                    }
                } else if end > 6 && strncasecmp(tmp, c!("width="), 6) == 0 {
                    if end > 7 && *tmp.add(end - 1) == b'%' {
                        *tmp.add(end - 1) = b'\0';
                        let Ok(n) = strtonum(tmp.add(6), 0u32, 100) else {
                            break 'error;
                        };
                        (*sy).width = n as i32;
                        (*sy).width_percentage = 1;
                    } else {
                        let Ok(n) = strtonum(tmp.add(6), 0, u32::MAX) else {
                            break 'error;
                        };
                        (*sy).width = n as i32;
                        (*sy).width_percentage = 0;
                    }
                } else if end > 4 && strncasecmp(tmp, c!("pad="), 4) == 0 {
                    let Ok(n) = strtonum(tmp.add(4), 0, u32::MAX) else {
                        break 'error;
                    };
                    (*sy).pad = n as i32;
                } else if strncasecmp(tmp, c!("link="), 5) == 0 {
                    if *tmp.add(5) == b'\0' {
                        (*sy).link = 0;
                    } else {
                        let mut hl = STYLE_HYPERLINKS.load(atomic::Ordering::Relaxed);
                        if hl.is_null() {
                            hl = hyperlinks_init();
                            STYLE_HYPERLINKS.store(hl, atomic::Ordering::Relaxed);
                        }
                        (*sy).link = hyperlinks_put(hl, tmp.add(5), tmp.add(5));
                    }
                } else {
                    let Ok(value) = attributes_fromstring(&cstr_to_str(tmp)) else {
                        break 'error;
                    };
                    (*sy).gc.attr |= value;
                }

                in_ = in_.add(end + strspn(in_.add(end), delimiters));
                if *in_ == b'\0' {
                    break;
                }
            }

            return 0;
        }

        // error:
        style_copy(sy, &raw const saved);
        -1
    }
}

pub unsafe fn style_tostring(sy: *const style) -> *const u8 {
    // Same size as C. xsnprintf is fatal on overflow in C; here the string is cut short.
    type s_type = [i8; 2048];
    static mut S_BUF: MaybeUninit<s_type> = MaybeUninit::<s_type>::uninit();

    unsafe {
        let gc = &raw const (*sy).gc;
        let mut off: i32 = 0;
        let mut comma = c!("");
        let mut tmp = c!("");
        type b_type = [i8; 21];
        let mut b: b_type = [0; 21];

        let s = &raw mut S_BUF as *mut u8;
        *s = b'\0';

        macro_rules! put {
            ($($arg:tt)*) => {{
                let room = size_of::<s_type>() - off as usize;
                xsnprintf_!(s.add(off as usize), room, $($arg)*).unwrap_or_else(|_| {
                    *s.add(size_of::<s_type>() - 1) = b'\0';
                    room - 1
                }) as i32
            }};
        }

        if (*sy).list != style_list::STYLE_LIST_OFF {
            if (*sy).list == style_list::STYLE_LIST_ON {
                tmp = c!("on");
            } else if (*sy).list == style_list::STYLE_LIST_FOCUS {
                tmp = c!("focus");
            } else if (*sy).list == style_list::STYLE_LIST_LEFT_MARKER {
                tmp = c!("left-marker");
            } else if (*sy).list == style_list::STYLE_LIST_RIGHT_MARKER {
                tmp = c!("right-marker");
            }
            off += put!("{}list={}", _s(comma), _s(tmp));
            comma = c!(",");
        }
        if (*sy).range_type != style_range_type::STYLE_RANGE_NONE {
            if (*sy).range_type == style_range_type::STYLE_RANGE_LEFT {
                tmp = c!("left");
            } else if (*sy).range_type == style_range_type::STYLE_RANGE_RIGHT {
                tmp = c!("right");
            } else if (*sy).range_type == style_range_type::STYLE_RANGE_CONTROL {
                snprintf(
                    &raw mut b as _,
                    size_of::<b_type>(),
                    c"control|%u".as_ptr(),
                    (*sy).range_argument,
                );
                tmp = &raw const b as _;
            } else if (*sy).range_type == style_range_type::STYLE_RANGE_PANE {
                snprintf(
                    &raw mut b as _,
                    size_of::<b_type>(),
                    c"pane|%%%u".as_ptr(),
                    (*sy).range_argument,
                );
                tmp = &raw const b as _;
            } else if (*sy).range_type == style_range_type::STYLE_RANGE_WINDOW {
                snprintf(
                    &raw mut b as _,
                    size_of::<b_type>(),
                    c"window|%u".as_ptr(),
                    (*sy).range_argument,
                );
                tmp = &raw const b as _;
            } else if (*sy).range_type == style_range_type::STYLE_RANGE_SESSION {
                snprintf(
                    &raw mut b as _,
                    size_of::<b_type>(),
                    c"session|$%u".as_ptr(),
                    (*sy).range_argument,
                );
                tmp = &raw const b as _;
            } else if (*sy).range_type == style_range_type::STYLE_RANGE_USER {
                snprintf(
                    &raw mut b as _,
                    size_of::<b_type>(),
                    c"user|%s".as_ptr(),
                    &raw const (*sy).range_string as *const u8,
                );
                tmp = &raw const b as _;
            }
            off += put!("{}range={}", _s(comma), _s(tmp));
            comma = c!(",");
        }
        if (*sy).align != style_align::STYLE_ALIGN_DEFAULT {
            if (*sy).align == style_align::STYLE_ALIGN_LEFT {
                tmp = c!("left");
            } else if (*sy).align == style_align::STYLE_ALIGN_CENTRE {
                tmp = c!("centre");
            } else if (*sy).align == style_align::STYLE_ALIGN_RIGHT {
                tmp = c!("right");
            } else if (*sy).align == style_align::STYLE_ALIGN_ABSOLUTE_CENTRE {
                tmp = c!("absolute-centre");
            }
            off += put!("{}align={}", _s(comma), _s(tmp));
            comma = c!(",");
        }
        if (*sy).default_type != style_default_type::STYLE_DEFAULT_BASE {
            if (*sy).default_type == style_default_type::STYLE_DEFAULT_PUSH {
                tmp = c!("push-default");
            } else if (*sy).default_type == style_default_type::STYLE_DEFAULT_POP {
                tmp = c!("pop-default");
            } else if (*sy).default_type == style_default_type::STYLE_DEFAULT_SET {
                tmp = c!("set-default");
            }
            off += put!("{}{}", _s(comma), _s(tmp));
            comma = c!(",");
        }
        if (*sy).fill != 8 {
            off += put!("{}fill={}", _s(comma), colour_tostring((*sy).fill));
            comma = c!(",");
        }
        if (*sy).dim != 0 {
            off += put!("{}dim={}%", _s(comma), (*sy).dim);
            comma = c!(",");
        }
        if (*gc).fg != 8 {
            off += put!("{}fg={}", _s(comma), colour_tostring((*gc).fg));
            comma = c!(",");
        }
        if (*gc).bg != 8 {
            off += put!("{}bg={}", _s(comma), colour_tostring((*gc).bg));
            comma = c!(",");
        }
        if (*gc).us != 8 {
            off += put!("{}us={}", _s(comma), colour_tostring((*gc).us));
            comma = c!(",");
        }
        if !(*gc).attr.is_empty() {
            off += put!("{}{}", _s(comma), attributes_tostring((*gc).attr));
            comma = c!(",");
        }

        if (*sy).width >= 0 {
            if (*sy).width_percentage != 0 {
                off += put!("{}width={}%", _s(comma), (*sy).width);
            } else {
                off += put!("{}width={}", _s(comma), (*sy).width);
            }
            comma = c!(",");
        }
        if (*sy).pad >= 0 {
            off += put!("{}pad={}", _s(comma), (*sy).pad);
            comma = c!(",");
        }
        let uri = style_link(sy);
        if !uri.is_null() {
            put!("{}link={}", _s(comma), _s(uri));
        }

        if *s == b'\0' {
            return c!("default");
        }
        s
    }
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
            sy = &raw mut STYLE_DEFAULT;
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
pub unsafe fn style_parse_colour(sy: *mut style, base: *const grid_cell, s: *const u8) -> i32 {
    unsafe {
        style_set(sy, base);

        if *s == b'\0' {
            (*sy).gc.fg = -1;
            return 0;
        }

        let c = colour_fromstring(&cstr_to_str(s));
        if c == -1 {
            return -1;
        }
        (*sy).gc.fg = if c == 8 { (*base).fg } else { c };
        0
    }
}

pub unsafe fn style_set(sy: *mut style, gc: *const grid_cell) {
    unsafe {
        memcpy__(sy, &raw const STYLE_DEFAULT);
        memcpy__(&raw mut (*sy).gc, gc);
    }
}

pub unsafe fn style_copy(dst: *mut style, src: *const style) {
    unsafe {
        memcpy__(dst, src);
    }
}

pub unsafe fn style_set_scrollbar_style_from_option(sb_style: *mut style, oo: *mut options) {
    unsafe {
        // The default of the option is the base: the style of the user only changes what it sets.
        style_set(sb_style, &raw const GRID_DEFAULT_CELL);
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
        if style_parse(sb_style, &raw const GRID_DEFAULT_CELL, style) != 0 {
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
            if style_parse(sb_style, &raw const GRID_DEFAULT_CELL, expanded) != 0 {
                style_parse(sb_style, &raw const GRID_DEFAULT_CELL, style);
            }
            free_(expanded);
        }
        free_(style);
        if (*sb_style).width < 1 {
            (*sb_style).width = PANE_SCROLLBARS_DEFAULT_WIDTH;
        }
        if (*sb_style).pad < 0 {
            (*sb_style).pad = PANE_SCROLLBARS_DEFAULT_PADDING;
        }
        utf8_set(&mut (*sb_style).gc.data, PANE_SCROLLBARS_CHARACTER);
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

    // style_tostring writes into a static buffer: one test at a time.
    static LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());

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
        // SAFETY: nothing writes the default style while the tests run.
        unsafe { STYLE_DEFAULT }
    }

    /// The text of the base style: attributes end with a comma, as C printed them.
    const BASE: &str = "fg=yellow,bg=blue,us=magenta,bright,";

    fn show(sy: &style) -> String {
        let _lock = LOCK
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        // SAFETY: sy is valid and the result is a NUL terminated string in a static buffer, which
        // the lock protects and which is copied before the lock is dropped.
        unsafe {
            String::from_utf8_lossy(CStr::from_ptr(style_tostring(sy).cast()).to_bytes())
                .into_owned()
        }
    }

    /// Parse the text into the style of the base cell. The result, and the style (which is the
    /// one before the parse if the parse failed).
    fn parse(text: &[u8]) -> (bool, style) {
        let base = base();
        let mut sy = default_style();
        // SAFETY: sy and base are valid.
        unsafe { style_set(&raw mut sy, &raw const base) };
        let text = CString::new(text).unwrap();
        // SAFETY: sy and base are valid and text is a C string.
        let ok = unsafe { style_parse(&raw mut sy, &raw const base, text.as_ptr().cast()) } == 0;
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
            let text = CString::new(text).unwrap();
            // SAFETY: sy and base are valid and text is a C string.
            let result =
                unsafe { style_parse_colour(&raw mut sy, &raw const base, text.as_ptr().cast()) };
            assert_eq!(result, 0, "{text:?}");
            assert_eq!(sy.gc.fg, fg, "{text:?}");
            // The style is the base one with this foreground.
            assert_eq!(sy.gc.bg, 4);
        }
        let mut sy = default_style();
        // SAFETY: sy and base are valid and the text is a C string.
        let result = unsafe { style_parse_colour(&raw mut sy, &raw const base, c!("nothing")) };
        assert_eq!(result, -1);
    }

    #[test]
    fn set_range_string_keeps_15_bytes() {
        let mut sy = default_style();
        // SAFETY: sy is valid and the strings are C strings.
        unsafe {
            style_set_range_string(&raw mut sy, c!("aaaaaaaaaaaaaaaaaaaa"));
            assert_eq!(&sy.range_string, b"aaaaaaaaaaaaaaa\0");
            style_set_range_string(&raw mut sy, c!("bb"));
            // As strlcpy: the NUL ends the string and the bytes after it stay.
            assert_eq!(&sy.range_string, b"bb\0aaaaaaaaaaaa\0");
            style_set_range_string(&raw mut sy, c!(""));
            assert_eq!(&sy.range_string, b"\0b\0aaaaaaaaaaaa\0");
        }
    }
}
