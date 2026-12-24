// Copyright (c) 2008 Nicholas Marriott <nicholas.marriott@gmail.com>
// Copyright (c) 2016 Avi Halachmi <avihpit@yahoo.com>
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
#![forbid(unsafe_code)]

use std::borrow::Cow;
use std::rc::Rc;

use crate::options_::options;
use crate::*;

const COLOUR_FLAG_256: i32 = 0x01000000;
const COLOUR_FLAG_RGB: i32 = 0x02000000;
const COLOUR_FLAG_THEME: i32 = 0x04000000;

/// A theme colour slot: its name, the server options that give its colour in the dark and in the
/// light theme, and its colour on a terminal that uses ANSI colours.
struct colour_theme_entry {
    name: &'static str,
    dark_option: &'static str,
    light_option: &'static str,
    terminal_colour: i32,
}

const COLOUR_THEME_TABLE: [colour_theme_entry; COLOUR_THEME_COUNT] = [
    colour_theme_entry {
        name: "themeblack",
        dark_option: "dark-theme-black",
        light_option: "light-theme-black",
        terminal_colour: 0,
    },
    colour_theme_entry {
        name: "themewhite",
        dark_option: "dark-theme-white",
        light_option: "light-theme-white",
        terminal_colour: 7,
    },
    colour_theme_entry {
        name: "themelightgrey",
        dark_option: "dark-theme-light-grey",
        light_option: "light-theme-light-grey",
        terminal_colour: 7,
    },
    colour_theme_entry {
        name: "themedarkgrey",
        dark_option: "dark-theme-dark-grey",
        light_option: "light-theme-dark-grey",
        terminal_colour: 0,
    },
    colour_theme_entry {
        name: "themegreen",
        dark_option: "dark-theme-green",
        light_option: "light-theme-green",
        terminal_colour: 2,
    },
    colour_theme_entry {
        name: "themeyellow",
        dark_option: "dark-theme-yellow",
        light_option: "light-theme-yellow",
        terminal_colour: 3,
    },
    colour_theme_entry {
        name: "themered",
        dark_option: "dark-theme-red",
        light_option: "light-theme-red",
        terminal_colour: 1,
    },
    colour_theme_entry {
        name: "themeblue",
        dark_option: "dark-theme-blue",
        light_option: "light-theme-blue",
        terminal_colour: 4,
    },
    colour_theme_entry {
        name: "themecyan",
        dark_option: "dark-theme-cyan",
        light_option: "light-theme-cyan",
        terminal_colour: 6,
    },
    colour_theme_entry {
        name: "thememagenta",
        dark_option: "dark-theme-magenta",
        light_option: "light-theme-magenta",
        terminal_colour: 5,
    },
];

/// Get the name of the server option that has the colour of a theme colour in a theme.
pub fn colour_theme_option(n: u32, theme: client_theme) -> Option<&'static str> {
    let entry = COLOUR_THEME_TABLE.get(n as usize)?;
    if theme == client_theme::THEME_LIGHT {
        Some(entry.light_option)
    } else {
        Some(entry.dark_option)
    }
}

/// Get the ANSI colour that a theme colour has on a terminal with no theme (8, default, for an
/// index that is not a theme colour).
pub fn colour_theme_terminal_colour(n: u32) -> i32 {
    COLOUR_THEME_TABLE
        .get(n as usize)
        .map_or(8, |entry| entry.terminal_colour)
}

fn colour_dist_sq(r1: i32, g1: i32, b1: i32, r2: i32, g2: i32, b2: i32) -> i32 {
    (r1 - r2) * (r1 - r2) + (g1 - g2) * (g1 - g2) + (b1 - b2) * (b1 - b2)
}

fn colour_to_6cube(v: i32) -> i32 {
    if v < 48 {
        0
    } else if v < 114 {
        1
    } else {
        (v - 35) / 40
    }
}

/// Convert an RGB triplet to the xterm(1) 256 colour palette.
///
/// xterm provides a 6x6x6 colour cube (16 - 231) and 24 greys (232 - 255). We
/// map our RGB colour to the closest in the cube, also work out the closest
/// grey, and use the nearest of the two.
///
/// Note that the xterm has much lower resolution for darker colours (they are
/// not evenly spread out), so our 6 levels are not evenly spread: 0x0, 0x5f
/// (95), 0x87 (135), 0xaf (175), 0xd7 (215) and 0xff (255). Greys are more
/// evenly spread (8, 18, 28 ... 238).
pub fn colour_find_rgb(r: u8, g: u8, b: u8) -> i32 {
    // convert to i32 to better match c's integer promotion rules
    let r = r as i32;
    let g = g as i32;
    let b = b as i32;

    const Q2C: [i32; 6] = [0x00, 0x5f, 0x87, 0xaf, 0xd7, 0xff];

    // Map RGB to 6x6x6 cube.
    let qr = colour_to_6cube(r);
    let qg = colour_to_6cube(g);
    let qb = colour_to_6cube(b);
    let cr = Q2C[qr as usize];
    let cg = Q2C[qg as usize];
    let cb = Q2C[qb as usize];

    // If we have hit the colour exactly, return early.
    if cr == r && cg == g && cb == b {
        return (16 + (36 * qr) + (6 * qg) + qb) | COLOUR_FLAG_256;
    }

    // Work out the closest grey (average of RGB).
    let grey_avg = (r + g + b) / 3;
    let grey_idx = if grey_avg > 238 {
        23
    } else {
        (grey_avg - 3) / 10
    };
    let grey = 8 + (10 * grey_idx);

    // Is grey or 6x6x6 colour closest?
    let d = colour_dist_sq(cr, cg, cb, r, g, b);
    let idx = if colour_dist_sq(grey, grey, grey, r, g, b) < d {
        232 + grey_idx
    } else {
        16 + (36 * qr) + (6 * qg) + qb
    };

    idx | COLOUR_FLAG_256
}

/// Join RGB into a colour.
pub fn colour_join_rgb(r: u8, g: u8, b: u8) -> i32 {
    (((r as i32) << 16) | ((g as i32) << 8) | (b as i32)) | COLOUR_FLAG_RGB
}

/// Split colour into RGB.
#[inline]
pub fn colour_split_rgb(c: i32) -> (u8 /* red */, u8 /* green */, u8 /* blue */) {
    (
        ((c >> 16) & 0xff) as u8,
        ((c >> 8) & 0xff) as u8,
        (c & 0xff) as u8,
    )
}

/// Force colour to RGB if not already.
pub fn colour_force_rgb(c: i32) -> i32 {
    if c & COLOUR_FLAG_RGB != 0 {
        c
    } else if c & COLOUR_FLAG_256 != 0 || (0..=7).contains(&c) {
        colour_256_to_rgb(c)
    } else if (90..=97).contains(&c) {
        colour_256_to_rgb(8 + c - 90)
    } else {
        -1
    }
}

/// Dim colour by a percentage.
pub fn colour_dim(c: i32, dim: u32) -> i32 {
    if dim == 0 || COLOUR_DEFAULT(c) || c & COLOUR_FLAG_THEME != 0 {
        return c;
    }
    if dim >= 100 {
        return colour_join_rgb(0, 0, 0);
    }

    let c = colour_force_rgb(c);
    if c == -1 {
        return -1;
    }
    let (r, g, b) = colour_split_rgb(c);
    let dimmer = |v: u8| (v as u32 * (100 - dim) / 100) as u8;
    colour_join_rgb(dimmer(r), dimmer(g), dimmer(b))
}

/// Convert a colour that is not a theme colour to an SGR escape sequence for a terminal with the
/// colour flags `flags` (`TERM_256COLOURS` and `TERM_RGBCOLOURS`): a colour the terminal does not have
/// is changed to the nearest one it has. None for a colour with no sequence.
fn colour_to_sgr(mut colour: i32, bg: bool, flags: term_flags, colours: i32) -> Option<String> {
    let o: i32 = if bg { 40 } else { 30 };

    if colour == 8 || colour == 9 {
        return Some(format!("\x1b[{}m", o + 9));
    }

    if !flags.intersects(term_flags::TERM_RGBCOLOURS) && colour & COLOUR_FLAG_RGB != 0 {
        let (r, g, b) = colour_split_rgb(colour);
        colour = colour_find_rgb(r, g, b);
    }
    // `colours` is the number of colours of a terminal without 256.
    if colours < 256 && colour & COLOUR_FLAG_256 != 0 {
        colour = colour_256to16(colour);
        if colour & 8 != 0 {
            colour &= 7;
            if colours >= 16 {
                colour += 90;
            }
        }
    } else if colours < 16 && (90..=97).contains(&colour) {
        colour -= 90;
    }

    if colour & COLOUR_FLAG_RGB != 0 {
        let (r, g, b) = colour_split_rgb(colour);
        return Some(format!("\x1b[{};2;{r};{g};{b}m", o + 8));
    }
    if colour & COLOUR_FLAG_256 != 0 {
        return Some(format!("\x1b[{};5;{}m", o + 8, colour & 0xff));
    }
    if (0..=7).contains(&colour) {
        return Some(format!("\x1b[{}m", colour + o));
    }
    if (90..=97).contains(&colour) {
        return Some(format!("\x1b[{}m", colour + o - 30));
    }
    None
}

/// Convert colour to an SGR escape sequence for the terminal of a client (a theme colour is the
/// one that the client has for it). With no client or no open terminal, the terminal has 256 and
/// RGB colours.
pub fn colour_toescape(c: Option<ClientId>, mut colour: i32, bg: bool) -> Option<String> {
    let mut flags = term_flags::TERM_256COLOURS | term_flags::TERM_RGBCOLOURS;

    // The terminal flags and the theme colours of the client, if it is in its table.
    let client = c.and_then(|c| {
        with_client(c, |c| {
            let open = c.tty.flags.intersects(tty_flags::TTY_OPENED) && c.tty.term.is_some();
            let term = open.then(|| {
                let flags = c.tty.term().flags;
                let colours = if flags.intersects(term_flags::TERM_256COLOURS) {
                    256
                } else {
                    c.tty.number(tty_code_code::TTYC_COLORS)
                };
                (flags, colours)
            });
            (term, c.tty.theme_colours)
        })
    });
    let mut colours = 256;
    if let Some((Some(term), _)) = client {
        (flags, colours) = term;
    }

    if colour & COLOUR_FLAG_THEME != 0 {
        let n = (colour & 0xff) as u32;
        colour = match client {
            Some((_, theme)) if (n as usize) < COLOUR_THEME_COUNT => theme[n as usize],
            _ => colour_theme_terminal_colour(n),
        };
    }

    colour_to_sgr(colour, bg, flags, colours)
}

/// Convert colour to a string.
pub fn colour_tostring(c: i32) -> Cow<'static, str> {
    if c == -1 {
        return Cow::Borrowed("none");
    }

    if c & COLOUR_FLAG_THEME != 0 {
        return Cow::Borrowed(
            COLOUR_THEME_TABLE
                .get((c & 0xff) as usize)
                .map_or("invalid", |entry| entry.name),
        );
    }

    if c & COLOUR_FLAG_RGB != 0 {
        let (r, g, b) = colour_split_rgb(c);
        return Cow::Owned(format!("#{r:02x}{g:02x}{b:02x}"));
    }

    if c & COLOUR_FLAG_256 != 0 {
        return Cow::Owned(format!("colour{}", c & 0xff));
    }

    Cow::Borrowed(match c {
        0 => "black",
        1 => "red",
        2 => "green",
        3 => "yellow",
        4 => "blue",
        5 => "magenta",
        6 => "cyan",
        7 => "white",
        8 => "default",
        9 => "terminal",
        90 => "brightblack",
        91 => "brightred",
        92 => "brightgreen",
        93 => "brightyellow",
        94 => "brightblue",
        95 => "brightmagenta",
        96 => "brightcyan",
        97 => "brightwhite",
        _ => "invalid",
    })
}

/// Convert background colour to theme.
pub fn colour_totheme(c: i32) -> client_theme {
    if c == -1 {
        return client_theme::THEME_UNKNOWN;
    }

    if c & COLOUR_FLAG_RGB != 0 {
        let (r, g, b) = colour_split_rgb(c);
        let brightness = r as u32 + g as u32 + b as u32;
        return if brightness > 382 {
            client_theme::THEME_LIGHT
        } else {
            client_theme::THEME_DARK
        };
    }

    if c & COLOUR_FLAG_256 != 0 {
        return colour_totheme(colour_256_to_rgb(c));
    }

    match c {
        0 | 90 => client_theme::THEME_DARK,
        7 | 97 => client_theme::THEME_LIGHT,
        1..=6 => colour_totheme(colour_256_to_rgb(c)),
        91..=96 => colour_totheme(colour_256_to_rgb(8 + c - 90)),
        _ => client_theme::THEME_UNKNOWN,
    }
}

/// Convert colour from string.
pub fn colour_fromstring(s: &str) -> i32 {
    let bytes = s.as_bytes();
    if bytes.first() == Some(&b'#') && bytes.len() == 7 {
        // As C: the six bytes after '#' are all hexadecimal digits (ASCII), so
        // the slices below start and end on characters.
        if !bytes[1..].iter().all(u8::is_ascii_hexdigit) {
            return -1;
        }
        if let (Ok(r), Ok(g), Ok(b)) = (
            u8::from_str_radix(&s[1..3], 16),
            u8::from_str_radix(&s[3..5], 16),
            u8::from_str_radix(&s[5..7], 16),
        ) {
            return colour_join_rgb(r, g, b);
        } else {
            return -1;
        }
    }

    // Compare bytes: the prefix is ASCII when it matches, so s[6..] and s[5..]
    // start on a character.
    if bytes.len() > 6 && bytes[..6].eq_ignore_ascii_case(b"colour") {
        let Ok(n) = strtonum_(&s[6..], 0i32, 255) else {
            return -1;
        };
        return n | COLOUR_FLAG_256;
    }

    if bytes.len() > 5 && bytes[..5].eq_ignore_ascii_case(b"color") {
        let Ok(n) = strtonum_(&s[5..], 0i32, 255) else {
            return -1;
        };
        return n | COLOUR_FLAG_256;
    }

    match s {
        "0" => return 0,
        "1" => return 1,
        "2" => return 2,
        "3" => return 3,
        "4" => return 4,
        "5" => return 5,
        "6" => return 6,
        "7" => return 7,
        "90" => return 90,
        "91" => return 91,
        "92" => return 92,
        "93" => return 93,
        "94" => return 94,
        "95" => return 95,
        "96" => return 96,
        "97" => return 97,
        _ => (),
    }

    for (colour_name, colour_code) in [
        ("default", 8),
        ("terminal", 9),
        ("black", 0),
        ("red", 1),
        ("green", 2),
        ("yellow", 3),
        ("blue", 4),
        ("magenta", 5),
        ("cyan", 6),
        ("white", 7),
        ("brightblack", 90),
        ("brightred", 91),
        ("brightgreen", 92),
        ("brightyellow", 93),
        ("brightblue", 94),
        ("brightmagenta", 95),
        ("brightcyan", 96),
        ("brightwhite", 97),
    ] {
        if s.eq_ignore_ascii_case(colour_name) {
            return colour_code;
        }
    }

    for (i, entry) in COLOUR_THEME_TABLE.iter().enumerate() {
        if s.eq_ignore_ascii_case(entry.name) {
            return i as i32 | COLOUR_FLAG_THEME;
        }
    }

    colour_byname(s)
}

/// Convert 256 colour to RGB colour.
fn colour_256_to_rgb(c: i32) -> i32 {
    const TABLE: [i32; 256] = [
        0x000000, 0x800000, 0x008000, 0x808000, 0x000080, 0x800080, 0x008080, 0xc0c0c0, 0x808080,
        0xff0000, 0x00ff00, 0xffff00, 0x0000ff, 0xff00ff, 0x00ffff, 0xffffff, 0x000000, 0x00005f,
        0x000087, 0x0000af, 0x0000d7, 0x0000ff, 0x005f00, 0x005f5f, 0x005f87, 0x005faf, 0x005fd7,
        0x005fff, 0x008700, 0x00875f, 0x008787, 0x0087af, 0x0087d7, 0x0087ff, 0x00af00, 0x00af5f,
        0x00af87, 0x00afaf, 0x00afd7, 0x00afff, 0x00d700, 0x00d75f, 0x00d787, 0x00d7af, 0x00d7d7,
        0x00d7ff, 0x00ff00, 0x00ff5f, 0x00ff87, 0x00ffaf, 0x00ffd7, 0x00ffff, 0x5f0000, 0x5f005f,
        0x5f0087, 0x5f00af, 0x5f00d7, 0x5f00ff, 0x5f5f00, 0x5f5f5f, 0x5f5f87, 0x5f5faf, 0x5f5fd7,
        0x5f5fff, 0x5f8700, 0x5f875f, 0x5f8787, 0x5f87af, 0x5f87d7, 0x5f87ff, 0x5faf00, 0x5faf5f,
        0x5faf87, 0x5fafaf, 0x5fafd7, 0x5fafff, 0x5fd700, 0x5fd75f, 0x5fd787, 0x5fd7af, 0x5fd7d7,
        0x5fd7ff, 0x5fff00, 0x5fff5f, 0x5fff87, 0x5fffaf, 0x5fffd7, 0x5fffff, 0x870000, 0x87005f,
        0x870087, 0x8700af, 0x8700d7, 0x8700ff, 0x875f00, 0x875f5f, 0x875f87, 0x875faf, 0x875fd7,
        0x875fff, 0x878700, 0x87875f, 0x878787, 0x8787af, 0x8787d7, 0x8787ff, 0x87af00, 0x87af5f,
        0x87af87, 0x87afaf, 0x87afd7, 0x87afff, 0x87d700, 0x87d75f, 0x87d787, 0x87d7af, 0x87d7d7,
        0x87d7ff, 0x87ff00, 0x87ff5f, 0x87ff87, 0x87ffaf, 0x87ffd7, 0x87ffff, 0xaf0000, 0xaf005f,
        0xaf0087, 0xaf00af, 0xaf00d7, 0xaf00ff, 0xaf5f00, 0xaf5f5f, 0xaf5f87, 0xaf5faf, 0xaf5fd7,
        0xaf5fff, 0xaf8700, 0xaf875f, 0xaf8787, 0xaf87af, 0xaf87d7, 0xaf87ff, 0xafaf00, 0xafaf5f,
        0xafaf87, 0xafafaf, 0xafafd7, 0xafafff, 0xafd700, 0xafd75f, 0xafd787, 0xafd7af, 0xafd7d7,
        0xafd7ff, 0xafff00, 0xafff5f, 0xafff87, 0xafffaf, 0xafffd7, 0xafffff, 0xd70000, 0xd7005f,
        0xd70087, 0xd700af, 0xd700d7, 0xd700ff, 0xd75f00, 0xd75f5f, 0xd75f87, 0xd75faf, 0xd75fd7,
        0xd75fff, 0xd78700, 0xd7875f, 0xd78787, 0xd787af, 0xd787d7, 0xd787ff, 0xd7af00, 0xd7af5f,
        0xd7af87, 0xd7afaf, 0xd7afd7, 0xd7afff, 0xd7d700, 0xd7d75f, 0xd7d787, 0xd7d7af, 0xd7d7d7,
        0xd7d7ff, 0xd7ff00, 0xd7ff5f, 0xd7ff87, 0xd7ffaf, 0xd7ffd7, 0xd7ffff, 0xff0000, 0xff005f,
        0xff0087, 0xff00af, 0xff00d7, 0xff00ff, 0xff5f00, 0xff5f5f, 0xff5f87, 0xff5faf, 0xff5fd7,
        0xff5fff, 0xff8700, 0xff875f, 0xff8787, 0xff87af, 0xff87d7, 0xff87ff, 0xffaf00, 0xffaf5f,
        0xffaf87, 0xffafaf, 0xffafd7, 0xffafff, 0xffd700, 0xffd75f, 0xffd787, 0xffd7af, 0xffd7d7,
        0xffd7ff, 0xffff00, 0xffff5f, 0xffff87, 0xffffaf, 0xffffd7, 0xffffff, 0x080808, 0x121212,
        0x1c1c1c, 0x262626, 0x303030, 0x3a3a3a, 0x444444, 0x4e4e4e, 0x585858, 0x626262, 0x6c6c6c,
        0x767676, 0x808080, 0x8a8a8a, 0x949494, 0x9e9e9e, 0xa8a8a8, 0xb2b2b2, 0xbcbcbc, 0xc6c6c6,
        0xd0d0d0, 0xdadada, 0xe4e4e4, 0xeeeeee,
    ];

    TABLE[c as u8 as usize] | COLOUR_FLAG_RGB
}

pub fn colour_256to16(c: i32) -> i32 {
    const TABLE: [u8; 256] = [
        0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15, 0, 4, 4, 4, 12, 12, 2, 6, 4, 4, 12,
        12, 2, 2, 6, 4, 12, 12, 2, 2, 2, 6, 12, 12, 10, 10, 10, 10, 14, 12, 10, 10, 10, 10, 10, 14,
        1, 5, 4, 4, 12, 12, 3, 8, 4, 4, 12, 12, 2, 2, 6, 4, 12, 12, 2, 2, 2, 6, 12, 12, 10, 10, 10,
        10, 14, 12, 10, 10, 10, 10, 10, 14, 1, 1, 5, 4, 12, 12, 1, 1, 5, 4, 12, 12, 3, 3, 8, 4, 12,
        12, 2, 2, 2, 6, 12, 12, 10, 10, 10, 10, 14, 12, 10, 10, 10, 10, 10, 14, 1, 1, 1, 5, 12, 12,
        1, 1, 1, 5, 12, 12, 1, 1, 1, 5, 12, 12, 3, 3, 3, 7, 12, 12, 10, 10, 10, 10, 14, 12, 10, 10,
        10, 10, 10, 14, 9, 9, 9, 9, 13, 12, 9, 9, 9, 9, 13, 12, 9, 9, 9, 9, 13, 12, 9, 9, 9, 9, 13,
        12, 11, 11, 11, 11, 7, 12, 10, 10, 10, 10, 10, 14, 9, 9, 9, 9, 9, 13, 9, 9, 9, 9, 9, 13, 9,
        9, 9, 9, 9, 13, 9, 9, 9, 9, 9, 13, 9, 9, 9, 9, 9, 13, 11, 11, 11, 11, 11, 15, 0, 0, 0, 0,
        0, 0, 8, 8, 8, 8, 8, 8, 7, 7, 7, 7, 7, 7, 15, 15, 15, 15, 15, 15,
    ];
    TABLE[c as u8 as usize] as i32
}

pub fn colour_byname(name: &str) -> i32 {
    const COLOURS: [(&str, i32); 578] = [
        ("AliceBlue", 0xf0f8ff),
        ("AntiqueWhite", 0xfaebd7),
        ("AntiqueWhite1", 0xffefdb),
        ("AntiqueWhite2", 0xeedfcc),
        ("AntiqueWhite3", 0xcdc0b0),
        ("AntiqueWhite4", 0x8b8378),
        ("BlanchedAlmond", 0xffebcd),
        ("BlueViolet", 0x8a2be2),
        ("CadetBlue", 0x5f9ea0),
        ("CadetBlue1", 0x98f5ff),
        ("CadetBlue2", 0x8ee5ee),
        ("CadetBlue3", 0x7ac5cd),
        ("CadetBlue4", 0x53868b),
        ("CornflowerBlue", 0x6495ed),
        ("DarkBlue", 0x00008b),
        ("DarkCyan", 0x008b8b),
        ("DarkGoldenrod", 0xb8860b),
        ("DarkGoldenrod1", 0xffb90f),
        ("DarkGoldenrod2", 0xeead0e),
        ("DarkGoldenrod3", 0xcd950c),
        ("DarkGoldenrod4", 0x8b6508),
        ("DarkGray", 0xa9a9a9),
        ("DarkGreen", 0x006400),
        ("DarkGrey", 0xa9a9a9),
        ("DarkKhaki", 0xbdb76b),
        ("DarkMagenta", 0x8b008b),
        ("DarkOliveGreen", 0x556b2f),
        ("DarkOliveGreen1", 0xcaff70),
        ("DarkOliveGreen2", 0xbcee68),
        ("DarkOliveGreen3", 0xa2cd5a),
        ("DarkOliveGreen4", 0x6e8b3d),
        ("DarkOrange", 0xff8c00),
        ("DarkOrange1", 0xff7f00),
        ("DarkOrange2", 0xee7600),
        ("DarkOrange3", 0xcd6600),
        ("DarkOrange4", 0x8b4500),
        ("DarkOrchid", 0x9932cc),
        ("DarkOrchid1", 0xbf3eff),
        ("DarkOrchid2", 0xb23aee),
        ("DarkOrchid3", 0x9a32cd),
        ("DarkOrchid4", 0x68228b),
        ("DarkRed", 0x8b0000),
        ("DarkSalmon", 0xe9967a),
        ("DarkSeaGreen", 0x8fbc8f),
        ("DarkSeaGreen1", 0xc1ffc1),
        ("DarkSeaGreen2", 0xb4eeb4),
        ("DarkSeaGreen3", 0x9bcd9b),
        ("DarkSeaGreen4", 0x698b69),
        ("DarkSlateBlue", 0x483d8b),
        ("DarkSlateGray", 0x2f4f4f),
        ("DarkSlateGray1", 0x97ffff),
        ("DarkSlateGray2", 0x8deeee),
        ("DarkSlateGray3", 0x79cdcd),
        ("DarkSlateGray4", 0x528b8b),
        ("DarkSlateGrey", 0x2f4f4f),
        ("DarkTurquoise", 0x00ced1),
        ("DarkViolet", 0x9400d3),
        ("DeepPink", 0xff1493),
        ("DeepPink1", 0xff1493),
        ("DeepPink2", 0xee1289),
        ("DeepPink3", 0xcd1076),
        ("DeepPink4", 0x8b0a50),
        ("DeepSkyBlue", 0x00bfff),
        ("DeepSkyBlue1", 0x00bfff),
        ("DeepSkyBlue2", 0x00b2ee),
        ("DeepSkyBlue3", 0x009acd),
        ("DeepSkyBlue4", 0x00688b),
        ("DimGray", 0x696969),
        ("DimGrey", 0x696969),
        ("DodgerBlue", 0x1e90ff),
        ("DodgerBlue1", 0x1e90ff),
        ("DodgerBlue2", 0x1c86ee),
        ("DodgerBlue3", 0x1874cd),
        ("DodgerBlue4", 0x104e8b),
        ("FloralWhite", 0xfffaf0),
        ("ForestGreen", 0x228b22),
        ("GhostWhite", 0xf8f8ff),
        ("GreenYellow", 0xadff2f),
        ("HotPink", 0xff69b4),
        ("HotPink1", 0xff6eb4),
        ("HotPink2", 0xee6aa7),
        ("HotPink3", 0xcd6090),
        ("HotPink4", 0x8b3a62),
        ("IndianRed", 0xcd5c5c),
        ("IndianRed1", 0xff6a6a),
        ("IndianRed2", 0xee6363),
        ("IndianRed3", 0xcd5555),
        ("IndianRed4", 0x8b3a3a),
        ("LavenderBlush", 0xfff0f5),
        ("LavenderBlush1", 0xfff0f5),
        ("LavenderBlush2", 0xeee0e5),
        ("LavenderBlush3", 0xcdc1c5),
        ("LavenderBlush4", 0x8b8386),
        ("LawnGreen", 0x7cfc00),
        ("LemonChiffon", 0xfffacd),
        ("LemonChiffon1", 0xfffacd),
        ("LemonChiffon2", 0xeee9bf),
        ("LemonChiffon3", 0xcdc9a5),
        ("LemonChiffon4", 0x8b8970),
        ("LightBlue", 0xadd8e6),
        ("LightBlue1", 0xbfefff),
        ("LightBlue2", 0xb2dfee),
        ("LightBlue3", 0x9ac0cd),
        ("LightBlue4", 0x68838b),
        ("LightCoral", 0xf08080),
        ("LightCyan", 0xe0ffff),
        ("LightCyan1", 0xe0ffff),
        ("LightCyan2", 0xd1eeee),
        ("LightCyan3", 0xb4cdcd),
        ("LightCyan4", 0x7a8b8b),
        ("LightGoldenrod", 0xeedd82),
        ("LightGoldenrod1", 0xffec8b),
        ("LightGoldenrod2", 0xeedc82),
        ("LightGoldenrod3", 0xcdbe70),
        ("LightGoldenrod4", 0x8b814c),
        ("LightGoldenrodYellow", 0xfafad2),
        ("LightGray", 0xd3d3d3),
        ("LightGreen", 0x90ee90),
        ("LightGrey", 0xd3d3d3),
        ("LightPink", 0xffb6c1),
        ("LightPink1", 0xffaeb9),
        ("LightPink2", 0xeea2ad),
        ("LightPink3", 0xcd8c95),
        ("LightPink4", 0x8b5f65),
        ("LightSalmon", 0xffa07a),
        ("LightSalmon1", 0xffa07a),
        ("LightSalmon2", 0xee9572),
        ("LightSalmon3", 0xcd8162),
        ("LightSalmon4", 0x8b5742),
        ("LightSeaGreen", 0x20b2aa),
        ("LightSkyBlue", 0x87cefa),
        ("LightSkyBlue1", 0xb0e2ff),
        ("LightSkyBlue2", 0xa4d3ee),
        ("LightSkyBlue3", 0x8db6cd),
        ("LightSkyBlue4", 0x607b8b),
        ("LightSlateBlue", 0x8470ff),
        ("LightSlateGray", 0x778899),
        ("LightSlateGrey", 0x778899),
        ("LightSteelBlue", 0xb0c4de),
        ("LightSteelBlue1", 0xcae1ff),
        ("LightSteelBlue2", 0xbcd2ee),
        ("LightSteelBlue3", 0xa2b5cd),
        ("LightSteelBlue4", 0x6e7b8b),
        ("LightYellow", 0xffffe0),
        ("LightYellow1", 0xffffe0),
        ("LightYellow2", 0xeeeed1),
        ("LightYellow3", 0xcdcdb4),
        ("LightYellow4", 0x8b8b7a),
        ("LimeGreen", 0x32cd32),
        ("MediumAquamarine", 0x66cdaa),
        ("MediumBlue", 0x0000cd),
        ("MediumOrchid", 0xba55d3),
        ("MediumOrchid1", 0xe066ff),
        ("MediumOrchid2", 0xd15fee),
        ("MediumOrchid3", 0xb452cd),
        ("MediumOrchid4", 0x7a378b),
        ("MediumPurple", 0x9370db),
        ("MediumPurple1", 0xab82ff),
        ("MediumPurple2", 0x9f79ee),
        ("MediumPurple3", 0x8968cd),
        ("MediumPurple4", 0x5d478b),
        ("MediumSeaGreen", 0x3cb371),
        ("MediumSlateBlue", 0x7b68ee),
        ("MediumSpringGreen", 0x00fa9a),
        ("MediumTurquoise", 0x48d1cc),
        ("MediumVioletRed", 0xc71585),
        ("MidnightBlue", 0x191970),
        ("MintCream", 0xf5fffa),
        ("MistyRose", 0xffe4e1),
        ("MistyRose1", 0xffe4e1),
        ("MistyRose2", 0xeed5d2),
        ("MistyRose3", 0xcdb7b5),
        ("MistyRose4", 0x8b7d7b),
        ("NavajoWhite", 0xffdead),
        ("NavajoWhite1", 0xffdead),
        ("NavajoWhite2", 0xeecfa1),
        ("NavajoWhite3", 0xcdb38b),
        ("NavajoWhite4", 0x8b795e),
        ("NavyBlue", 0x000080),
        ("OldLace", 0xfdf5e6),
        ("OliveDrab", 0x6b8e23),
        ("OliveDrab1", 0xc0ff3e),
        ("OliveDrab2", 0xb3ee3a),
        ("OliveDrab3", 0x9acd32),
        ("OliveDrab4", 0x698b22),
        ("OrangeRed", 0xff4500),
        ("OrangeRed1", 0xff4500),
        ("OrangeRed2", 0xee4000),
        ("OrangeRed3", 0xcd3700),
        ("OrangeRed4", 0x8b2500),
        ("PaleGoldenrod", 0xeee8aa),
        ("PaleGreen", 0x98fb98),
        ("PaleGreen1", 0x9aff9a),
        ("PaleGreen2", 0x90ee90),
        ("PaleGreen3", 0x7ccd7c),
        ("PaleGreen4", 0x548b54),
        ("PaleTurquoise", 0xafeeee),
        ("PaleTurquoise1", 0xbbffff),
        ("PaleTurquoise2", 0xaeeeee),
        ("PaleTurquoise3", 0x96cdcd),
        ("PaleTurquoise4", 0x668b8b),
        ("PaleVioletRed", 0xdb7093),
        ("PaleVioletRed1", 0xff82ab),
        ("PaleVioletRed2", 0xee799f),
        ("PaleVioletRed3", 0xcd6889),
        ("PaleVioletRed4", 0x8b475d),
        ("PapayaWhip", 0xffefd5),
        ("PeachPuff", 0xffdab9),
        ("PeachPuff1", 0xffdab9),
        ("PeachPuff2", 0xeecbad),
        ("PeachPuff3", 0xcdaf95),
        ("PeachPuff4", 0x8b7765),
        ("PowderBlue", 0xb0e0e6),
        ("RebeccaPurple", 0x663399),
        ("RosyBrown", 0xbc8f8f),
        ("RosyBrown1", 0xffc1c1),
        ("RosyBrown2", 0xeeb4b4),
        ("RosyBrown3", 0xcd9b9b),
        ("RosyBrown4", 0x8b6969),
        ("RoyalBlue", 0x4169e1),
        ("RoyalBlue1", 0x4876ff),
        ("RoyalBlue2", 0x436eee),
        ("RoyalBlue3", 0x3a5fcd),
        ("RoyalBlue4", 0x27408b),
        ("SaddleBrown", 0x8b4513),
        ("SandyBrown", 0xf4a460),
        ("SeaGreen", 0x2e8b57),
        ("SeaGreen1", 0x54ff9f),
        ("SeaGreen2", 0x4eee94),
        ("SeaGreen3", 0x43cd80),
        ("SeaGreen4", 0x2e8b57),
        ("SkyBlue", 0x87ceeb),
        ("SkyBlue1", 0x87ceff),
        ("SkyBlue2", 0x7ec0ee),
        ("SkyBlue3", 0x6ca6cd),
        ("SkyBlue4", 0x4a708b),
        ("SlateBlue", 0x6a5acd),
        ("SlateBlue1", 0x836fff),
        ("SlateBlue2", 0x7a67ee),
        ("SlateBlue3", 0x6959cd),
        ("SlateBlue4", 0x473c8b),
        ("SlateGray", 0x708090),
        ("SlateGray1", 0xc6e2ff),
        ("SlateGray2", 0xb9d3ee),
        ("SlateGray3", 0x9fb6cd),
        ("SlateGray4", 0x6c7b8b),
        ("SlateGrey", 0x708090),
        ("SpringGreen", 0x00ff7f),
        ("SpringGreen1", 0x00ff7f),
        ("SpringGreen2", 0x00ee76),
        ("SpringGreen3", 0x00cd66),
        ("SpringGreen4", 0x008b45),
        ("SteelBlue", 0x4682b4),
        ("SteelBlue1", 0x63b8ff),
        ("SteelBlue2", 0x5cacee),
        ("SteelBlue3", 0x4f94cd),
        ("SteelBlue4", 0x36648b),
        ("VioletRed", 0xd02090),
        ("VioletRed1", 0xff3e96),
        ("VioletRed2", 0xee3a8c),
        ("VioletRed3", 0xcd3278),
        ("VioletRed4", 0x8b2252),
        ("WebGray", 0x808080),
        ("WebGreen", 0x008000),
        ("WebGrey", 0x808080),
        ("WebMaroon", 0x800000),
        ("WebPurple", 0x800080),
        ("WhiteSmoke", 0xf5f5f5),
        ("X11Gray", 0xbebebe),
        ("X11Green", 0x00ff00),
        ("X11Grey", 0xbebebe),
        ("X11Maroon", 0xb03060),
        ("X11Purple", 0xa020f0),
        ("YellowGreen", 0x9acd32),
        ("alice blue", 0xf0f8ff),
        ("antique white", 0xfaebd7),
        ("aqua", 0x00ffff),
        ("aquamarine", 0x7fffd4),
        ("aquamarine1", 0x7fffd4),
        ("aquamarine2", 0x76eec6),
        ("aquamarine3", 0x66cdaa),
        ("aquamarine4", 0x458b74),
        ("azure", 0xf0ffff),
        ("azure1", 0xf0ffff),
        ("azure2", 0xe0eeee),
        ("azure3", 0xc1cdcd),
        ("azure4", 0x838b8b),
        ("beige", 0xf5f5dc),
        ("bisque", 0xffe4c4),
        ("bisque1", 0xffe4c4),
        ("bisque2", 0xeed5b7),
        ("bisque3", 0xcdb79e),
        ("bisque4", 0x8b7d6b),
        ("black", 0x000000),
        ("blanched almond", 0xffebcd),
        ("blue violet", 0x8a2be2),
        ("blue", 0x0000ff),
        ("blue1", 0x0000ff),
        ("blue2", 0x0000ee),
        ("blue3", 0x0000cd),
        ("blue4", 0x00008b),
        ("brown", 0xa52a2a),
        ("brown1", 0xff4040),
        ("brown2", 0xee3b3b),
        ("brown3", 0xcd3333),
        ("brown4", 0x8b2323),
        ("burlywood", 0xdeb887),
        ("burlywood1", 0xffd39b),
        ("burlywood2", 0xeec591),
        ("burlywood3", 0xcdaa7d),
        ("burlywood4", 0x8b7355),
        ("cadet blue", 0x5f9ea0),
        ("chartreuse", 0x7fff00),
        ("chartreuse1", 0x7fff00),
        ("chartreuse2", 0x76ee00),
        ("chartreuse3", 0x66cd00),
        ("chartreuse4", 0x458b00),
        ("chocolate", 0xd2691e),
        ("chocolate1", 0xff7f24),
        ("chocolate2", 0xee7621),
        ("chocolate3", 0xcd661d),
        ("chocolate4", 0x8b4513),
        ("coral", 0xff7f50),
        ("coral1", 0xff7256),
        ("coral2", 0xee6a50),
        ("coral3", 0xcd5b45),
        ("coral4", 0x8b3e2f),
        ("cornflower blue", 0x6495ed),
        ("cornsilk", 0xfff8dc),
        ("cornsilk1", 0xfff8dc),
        ("cornsilk2", 0xeee8cd),
        ("cornsilk3", 0xcdc8b1),
        ("cornsilk4", 0x8b8878),
        ("crimson", 0xdc143c),
        ("cyan", 0x00ffff),
        ("cyan1", 0x00ffff),
        ("cyan2", 0x00eeee),
        ("cyan3", 0x00cdcd),
        ("cyan4", 0x008b8b),
        ("dark blue", 0x00008b),
        ("dark cyan", 0x008b8b),
        ("dark goldenrod", 0xb8860b),
        ("dark gray", 0xa9a9a9),
        ("dark green", 0x006400),
        ("dark grey", 0xa9a9a9),
        ("dark khaki", 0xbdb76b),
        ("dark magenta", 0x8b008b),
        ("dark olive green", 0x556b2f),
        ("dark orange", 0xff8c00),
        ("dark orchid", 0x9932cc),
        ("dark red", 0x8b0000),
        ("dark salmon", 0xe9967a),
        ("dark sea green", 0x8fbc8f),
        ("dark slate blue", 0x483d8b),
        ("dark slate gray", 0x2f4f4f),
        ("dark slate grey", 0x2f4f4f),
        ("dark turquoise", 0x00ced1),
        ("dark violet", 0x9400d3),
        ("deep pink", 0xff1493),
        ("deep sky blue", 0x00bfff),
        ("dim gray", 0x696969),
        ("dim grey", 0x696969),
        ("dodger blue", 0x1e90ff),
        ("firebrick", 0xb22222),
        ("firebrick1", 0xff3030),
        ("firebrick2", 0xee2c2c),
        ("firebrick3", 0xcd2626),
        ("firebrick4", 0x8b1a1a),
        ("floral white", 0xfffaf0),
        ("forest green", 0x228b22),
        ("fuchsia", 0xff00ff),
        ("gainsboro", 0xdcdcdc),
        ("ghost white", 0xf8f8ff),
        ("gold", 0xffd700),
        ("gold1", 0xffd700),
        ("gold2", 0xeec900),
        ("gold3", 0xcdad00),
        ("gold4", 0x8b7500),
        ("goldenrod", 0xdaa520),
        ("goldenrod1", 0xffc125),
        ("goldenrod2", 0xeeb422),
        ("goldenrod3", 0xcd9b1d),
        ("goldenrod4", 0x8b6914),
        ("green yellow", 0xadff2f),
        ("green", 0x00ff00),
        ("green1", 0x00ff00),
        ("green2", 0x00ee00),
        ("green3", 0x00cd00),
        ("green4", 0x008b00),
        ("honeydew", 0xf0fff0),
        ("honeydew1", 0xf0fff0),
        ("honeydew2", 0xe0eee0),
        ("honeydew3", 0xc1cdc1),
        ("honeydew4", 0x838b83),
        ("hot pink", 0xff69b4),
        ("indian red", 0xcd5c5c),
        ("indigo", 0x4b0082),
        ("ivory", 0xfffff0),
        ("ivory1", 0xfffff0),
        ("ivory2", 0xeeeee0),
        ("ivory3", 0xcdcdc1),
        ("ivory4", 0x8b8b83),
        ("khaki", 0xf0e68c),
        ("khaki1", 0xfff68f),
        ("khaki2", 0xeee685),
        ("khaki3", 0xcdc673),
        ("khaki4", 0x8b864e),
        ("lavender blush", 0xfff0f5),
        ("lavender", 0xe6e6fa),
        ("lawn green", 0x7cfc00),
        ("lemon chiffon", 0xfffacd),
        ("light blue", 0xadd8e6),
        ("light coral", 0xf08080),
        ("light cyan", 0xe0ffff),
        ("light goldenrod yellow", 0xfafad2),
        ("light goldenrod", 0xeedd82),
        ("light gray", 0xd3d3d3),
        ("light green", 0x90ee90),
        ("light grey", 0xd3d3d3),
        ("light pink", 0xffb6c1),
        ("light salmon", 0xffa07a),
        ("light sea green", 0x20b2aa),
        ("light sky blue", 0x87cefa),
        ("light slate blue", 0x8470ff),
        ("light slate gray", 0x778899),
        ("light slate grey", 0x778899),
        ("light steel blue", 0xb0c4de),
        ("light yellow", 0xffffe0),
        ("lime green", 0x32cd32),
        ("lime", 0x00ff00),
        ("linen", 0xfaf0e6),
        ("magenta", 0xff00ff),
        ("magenta1", 0xff00ff),
        ("magenta2", 0xee00ee),
        ("magenta3", 0xcd00cd),
        ("magenta4", 0x8b008b),
        ("maroon", 0xb03060),
        ("maroon1", 0xff34b3),
        ("maroon2", 0xee30a7),
        ("maroon3", 0xcd2990),
        ("maroon4", 0x8b1c62),
        ("medium aquamarine", 0x66cdaa),
        ("medium blue", 0x0000cd),
        ("medium orchid", 0xba55d3),
        ("medium purple", 0x9370db),
        ("medium sea green", 0x3cb371),
        ("medium slate blue", 0x7b68ee),
        ("medium spring green", 0x00fa9a),
        ("medium turquoise", 0x48d1cc),
        ("medium violet red", 0xc71585),
        ("midnight blue", 0x191970),
        ("mint cream", 0xf5fffa),
        ("misty rose", 0xffe4e1),
        ("moccasin", 0xffe4b5),
        ("navajo white", 0xffdead),
        ("navy blue", 0x000080),
        ("navy", 0x000080),
        ("old lace", 0xfdf5e6),
        ("olive drab", 0x6b8e23),
        ("olive", 0x808000),
        ("orange red", 0xff4500),
        ("orange", 0xffa500),
        ("orange1", 0xffa500),
        ("orange2", 0xee9a00),
        ("orange3", 0xcd8500),
        ("orange4", 0x8b5a00),
        ("orchid", 0xda70d6),
        ("orchid1", 0xff83fa),
        ("orchid2", 0xee7ae9),
        ("orchid3", 0xcd69c9),
        ("orchid4", 0x8b4789),
        ("pale goldenrod", 0xeee8aa),
        ("pale green", 0x98fb98),
        ("pale turquoise", 0xafeeee),
        ("pale violet red", 0xdb7093),
        ("papaya whip", 0xffefd5),
        ("peach puff", 0xffdab9),
        ("peru", 0xcd853f),
        ("pink", 0xffc0cb),
        ("pink1", 0xffb5c5),
        ("pink2", 0xeea9b8),
        ("pink3", 0xcd919e),
        ("pink4", 0x8b636c),
        ("plum", 0xdda0dd),
        ("plum1", 0xffbbff),
        ("plum2", 0xeeaeee),
        ("plum3", 0xcd96cd),
        ("plum4", 0x8b668b),
        ("powder blue", 0xb0e0e6),
        ("purple", 0xa020f0),
        ("purple1", 0x9b30ff),
        ("purple2", 0x912cee),
        ("purple3", 0x7d26cd),
        ("purple4", 0x551a8b),
        ("rebecca purple", 0x663399),
        ("red", 0xff0000),
        ("red1", 0xff0000),
        ("red2", 0xee0000),
        ("red3", 0xcd0000),
        ("red4", 0x8b0000),
        ("rosy brown", 0xbc8f8f),
        ("royal blue", 0x4169e1),
        ("saddle brown", 0x8b4513),
        ("salmon", 0xfa8072),
        ("salmon1", 0xff8c69),
        ("salmon2", 0xee8262),
        ("salmon3", 0xcd7054),
        ("salmon4", 0x8b4c39),
        ("sandy brown", 0xf4a460),
        ("sea green", 0x2e8b57),
        ("seashell", 0xfff5ee),
        ("seashell1", 0xfff5ee),
        ("seashell2", 0xeee5de),
        ("seashell3", 0xcdc5bf),
        ("seashell4", 0x8b8682),
        ("sienna", 0xa0522d),
        ("sienna1", 0xff8247),
        ("sienna2", 0xee7942),
        ("sienna3", 0xcd6839),
        ("sienna4", 0x8b4726),
        ("silver", 0xc0c0c0),
        ("sky blue", 0x87ceeb),
        ("slate blue", 0x6a5acd),
        ("slate gray", 0x708090),
        ("slate grey", 0x708090),
        ("snow", 0xfffafa),
        ("snow1", 0xfffafa),
        ("snow2", 0xeee9e9),
        ("snow3", 0xcdc9c9),
        ("snow4", 0x8b8989),
        ("spring green", 0x00ff7f),
        ("steel blue", 0x4682b4),
        ("tan", 0xd2b48c),
        ("tan1", 0xffa54f),
        ("tan2", 0xee9a49),
        ("tan3", 0xcd853f),
        ("tan4", 0x8b5a2b),
        ("teal", 0x008080),
        ("thistle", 0xd8bfd8),
        ("thistle1", 0xffe1ff),
        ("thistle2", 0xeed2ee),
        ("thistle3", 0xcdb5cd),
        ("thistle4", 0x8b7b8b),
        ("tomato", 0xff6347),
        ("tomato1", 0xff6347),
        ("tomato2", 0xee5c42),
        ("tomato3", 0xcd4f39),
        ("tomato4", 0x8b3626),
        ("turquoise", 0x40e0d0),
        ("turquoise1", 0x00f5ff),
        ("turquoise2", 0x00e5ee),
        ("turquoise3", 0x00c5cd),
        ("turquoise4", 0x00868b),
        ("violet red", 0xd02090),
        ("violet", 0xee82ee),
        ("web gray", 0x808080),
        ("web green", 0x008000),
        ("web grey", 0x808080),
        ("web maroon", 0x800000),
        ("web purple", 0x800080),
        ("wheat", 0xf5deb3),
        ("wheat1", 0xffe7ba),
        ("wheat2", 0xeed8ae),
        ("wheat3", 0xcdba96),
        ("wheat4", 0x8b7e66),
        ("white smoke", 0xf5f5f5),
        ("white", 0xffffff),
        ("x11 gray", 0xbebebe),
        ("x11 green", 0x00ff00),
        ("x11 grey", 0xbebebe),
        ("x11 maroon", 0xb03060),
        ("x11 purple", 0xa020f0),
        ("yellow green", 0x9acd32),
        ("yellow", 0xffff00),
        ("yellow1", 0xffff00),
        ("yellow2", 0xeeee00),
        ("yellow3", 0xcdcd00),
        ("yellow4", 0x8b8b00),
    ];

    // The first four bytes are ASCII if they match, so `name[4..]` is a valid slice.
    if name
        .as_bytes()
        .get(..4)
        .is_some_and(|p| p.eq_ignore_ascii_case(b"grey") || p.eq_ignore_ascii_case(b"gray"))
    {
        if name.len() == 4 {
            return 0xbebebe | COLOUR_FLAG_RGB;
        }

        let Ok(c) = strtonum_(&name[4..], 0, 100) else {
            return -1;
        };
        // f64 like C's double: in f32, 2.55 * 50 rounds up to 128, not 127.
        let c = (2.55f64 * (c as f64)).round() as i32;

        if !(0..=255).contains(&c) {
            return -1;
        }

        let c = c as u8;
        return colour_join_rgb(c, c, c);
    }

    for (color_name, color_hex) in &COLOURS {
        if color_name.eq_ignore_ascii_case(name) {
            return color_hex | COLOUR_FLAG_RGB;
        }
    }

    -1
}

/// Replacement palette. The two tables of colours are shared (a copy of the palette, as the context
/// of a write to a terminal keeps, shares them), and a change of a table makes its own copy first
/// (`Rc::make_mut`).
#[derive(Clone)]
pub(crate) struct colour_palette {
    pub(crate) fg: i32,
    pub(crate) bg: i32,

    pub(crate) palette: Option<Rc<[i32]>>,
    pub(crate) default_palette: Option<Rc<[i32]>>,
}

pub fn colour_palette_init() -> colour_palette {
    colour_palette {
        fg: 8,
        bg: 8,
        palette: None,
        default_palette: None,
    }
}

/// Clear palette.
pub fn colour_palette_clear(p: Option<&mut colour_palette>) {
    if let Some(p) = p {
        p.fg = 8;
        p.bg = 8;
        p.palette.take();
    }
}

/// Free a palette
pub fn colour_palette_free(p: Option<&mut colour_palette>) {
    if let Some(p) = p {
        p.palette.take();
        p.default_palette.take();
    }
}

/// Get a colour from a palette.
pub fn colour_palette_get(p: Option<&colour_palette>, mut c: i32) -> i32 {
    let Some(p) = p else {
        return -1;
    };

    if (90..=97).contains(&c) {
        c = 8 + c - 90;
    } else if c & COLOUR_FLAG_256 != 0 {
        c &= !COLOUR_FLAG_256;
    } else if c >= 8 {
        return -1;
    }

    let c = c as usize;

    if let Some(palette) = p.palette.as_ref()
        && palette[c] != -1
    {
        palette[c]
    } else if let Some(default_palette) = p.default_palette.as_ref()
        && default_palette[c] != -1
    {
        default_palette[c]
    } else {
        -1
    }
}

pub fn colour_palette_set(p: Option<&mut colour_palette>, n: i32, c: i32) -> i32 {
    let Some(p) = p else {
        return 0;
    };
    if !(0..=255).contains(&n) {
        return 0;
    }

    if c == -1 && p.palette.is_none() {
        return 0;
    }

    let palette = p.palette.get_or_insert_with(|| Rc::from(vec![-1; 256]));
    Rc::make_mut(palette)[n as usize] = c;

    1
}

/// Set the default palette of a palette from the option pane-colours of the options: none if the
/// option has no item, else the colours of its items (an item has the number of its colour as its
/// key, and a colour with no item is -1).
pub fn colour_palette_from_option(p: Option<&mut colour_palette>, oo: &options) {
    let Some(p) = p else {
        return;
    };

    let has_items = oo.find_with("pane-colours", |o| {
        if o.array_keys().is_empty() {
            return false;
        }
        let palette = p
            .default_palette
            .get_or_insert_with(|| Rc::from(vec![-1; 256]));
        let palette = Rc::make_mut(palette);
        palette.fill(-1);
        for (n, colour) in palette.iter_mut().enumerate() {
            if let Some(ov) = o.array_item(n as u32) {
                *colour = ov.number() as i32;
            }
        }
        true
    });
    if has_items != Some(true) {
        p.default_palette.take();
    }
}

/// The colour of an X11 colour text: `rgb:ff/ff/ff`, `#ffffff`, `r,g,b`, the 16 bit forms,
/// `cmyk:` or `cmy:` with numbers from 0 to 1, or a colour name with spaces at its ends. -1 if
/// it is none of these. As a C string, the text ends at the first NUL.
pub fn colour_parse_x11(p: &[u8]) -> i32 {
    let p = until_nul(p);
    let len = p.len();
    let Ok(text) = std::ffi::CString::new(p) else {
        // Not reached: p has no NUL.
        return -1;
    };
    let mut shown = p;
    // The scan of a format, when the length of the text is right for it.
    let scan = |format, length_fits: bool| length_fits.then(|| sscanf_rgb(&text, format)).flatten();

    let colour;
    if let Some([r, g, b]) = scan(ScanRgb::RgbHex2, len == 12)
        .or_else(|| scan(ScanRgb::HashHex2, len == 7))
        .or_else(|| scan(ScanRgb::Decimal, true))
    {
        colour = colour_join_rgb(r as u8, g as u8, b as u8);
    } else if let Some([r, g, b]) =
        scan(ScanRgb::RgbHex4, len == 18).or_else(|| scan(ScanRgb::HashHex4, len == 13))
    {
        colour = colour_join_rgb((r >> 8) as u8, (g >> 8) as u8, (b >> 8) as u8);
    } else if let Some([c, m, y, k]) = sscanf_cmyk(&text)
        .or_else(|| sscanf_cmy(&text).map(|[c, m, y]| [c, m, y, 0.0]))
        .filter(|v| v.iter().all(|x| (0.0..=1.0).contains(x)))
    {
        colour = colour_join_rgb(
            ((1f64 - c) * (1f64 - k) * 255f64) as u8,
            ((1f64 - m) * (1f64 - k) * 255f64) as u8,
            ((1f64 - y) * (1f64 - k) * 255f64) as u8,
        );
    } else {
        let mut name = p;
        while let [b' ', rest @ ..] = name {
            name = rest;
        }
        shown = name;
        while let [rest @ .., b' '] = name {
            name = rest;
        }
        colour = colour_byname(&String::from_utf8_lossy(name));
    }
    log_debug!(
        "{}: {} = {}",
        "colour_parseX11",
        _b(shown),
        colour_tostring(colour)
    );
    colour
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sgr_for_each_kind_of_colour() {
        let all = term_flags::TERM_256COLOURS | term_flags::TERM_RGBCOLOURS;
        let sgr = |c: &str, bg: bool, flags| colour_to_sgr(colour_fromstring(c), bg, flags, 256);
        assert_eq!(sgr("red", false, all).as_deref(), Some("\x1b[31m"));
        assert_eq!(sgr("red", true, all).as_deref(), Some("\x1b[41m"));
        assert_eq!(sgr("brightred", false, all).as_deref(), Some("\x1b[91m"));
        assert_eq!(sgr("brightred", true, all).as_deref(), Some("\x1b[101m"));
        assert_eq!(sgr("default", false, all).as_deref(), Some("\x1b[39m"));
        assert_eq!(sgr("terminal", true, all).as_deref(), Some("\x1b[49m"));
        assert_eq!(
            sgr("colour123", false, all).as_deref(),
            Some("\x1b[38;5;123m")
        );
        assert_eq!(
            sgr("#ff8000", true, all).as_deref(),
            Some("\x1b[48;2;255;128;0m")
        );
        // A number that is not a colour (the format code does not call this for -1).
        assert_eq!(colour_to_sgr(50, false, all, 256), None);
    }

    // A terminal with fewer colours gets the nearest colour it has: a bright one is its bright
    // colour with 16 colours and the plain one with 8.
    #[test]
    fn sgr_for_a_terminal_with_fewer_colours() {
        let no_rgb = term_flags::TERM_256COLOURS;
        let none = term_flags::empty();
        let sgr = |c: &str, bg: bool, flags, colours| {
            colour_to_sgr(colour_fromstring(c), bg, flags, colours)
        };
        assert_eq!(
            sgr("#ff0000", false, no_rgb, 256).as_deref(),
            Some("\x1b[38;5;196m")
        );
        for (colour, bg, colours, want) in [
            ("colour22", false, 8, "\x1b[32m"),
            ("colour16", true, 8, "\x1b[40m"),
            ("colour196", true, 8, "\x1b[41m"),
            ("colour196", true, 16, "\x1b[101m"),
            ("#ff0000", false, 8, "\x1b[31m"),
            ("#ff0000", false, 16, "\x1b[91m"),
            ("brightred", false, 8, "\x1b[31m"),
            ("brightred", false, 16, "\x1b[91m"),
        ] {
            assert_eq!(
                sgr(colour, bg, none, colours).as_deref(),
                Some(want),
                "{colour} {colours}"
            );
        }
    }

    #[test]
    fn theme_colour_with_no_client_is_its_terminal_colour() {
        let sgr = colour_toescape(None, colour_fromstring("themegreen"), false);
        assert_eq!(sgr.as_deref(), Some("\x1b[32m"));
    }

    #[test]
    fn byname_grey_any_case() {
        for name in ["grey", "gray", "Grey", "GRAY", "gRaY"] {
            assert_eq!(colour_byname(name), 0xbebebe | COLOUR_FLAG_RGB, "{name}");
        }
        for name in ["grey50", "Gray50", "GREY50"] {
            assert_eq!(
                colour_byname(name),
                colour_join_rgb(127, 127, 127),
                "{name}"
            );
        }
        assert_eq!(colour_byname("Grey101"), -1);
        assert_eq!(colour_byname("greyish"), -1);
    }

    #[test]
    fn theme_colour_names_round_trip() {
        for (i, name) in [
            "themeblack",
            "themewhite",
            "themelightgrey",
            "themedarkgrey",
            "themegreen",
            "themeyellow",
            "themered",
            "themeblue",
            "themecyan",
            "thememagenta",
        ]
        .into_iter()
        .enumerate()
        {
            let c = colour_fromstring(name);
            assert_eq!(c, i as i32 | COLOUR_FLAG_THEME, "{name}");
            assert_eq!(colour_tostring(c), name);
            assert_eq!(colour_fromstring(&name.to_uppercase()), c, "{name}");
        }
        assert_eq!(colour_fromstring("themepink"), -1);
        assert_eq!(colour_tostring(10 | COLOUR_FLAG_THEME), "invalid");
        assert_eq!(colour_tostring(0x1ff | COLOUR_FLAG_THEME), "invalid");
    }

    #[test]
    fn theme_colours_have_options_and_ansi_colours() {
        let dark = client_theme::THEME_DARK;
        let light = client_theme::THEME_LIGHT;
        assert_eq!(colour_theme_option(4, dark), Some("dark-theme-green"));
        assert_eq!(colour_theme_option(4, light), Some("light-theme-green"));
        assert_eq!(
            colour_theme_option(4, client_theme::THEME_UNKNOWN),
            Some("dark-theme-green")
        );
        assert_eq!(colour_theme_option(2, dark), Some("dark-theme-light-grey"));
        assert_eq!(colour_theme_option(10, dark), None);
        assert_eq!(colour_theme_terminal_colour(6), 1); // red
        assert_eq!(colour_theme_terminal_colour(2), 7); // light grey
        assert_eq!(colour_theme_terminal_colour(10), 8);
    }

    #[test]
    fn dim_leaves_theme_colours() {
        let c = 6 | COLOUR_FLAG_THEME;
        assert_eq!(colour_dim(c, 50), c);
        assert_eq!(colour_dim(c, 100), c);
    }

    #[test]
    fn dim_colours() {
        let rgb = colour_join_rgb(200, 100, 50);
        assert_eq!(colour_dim(rgb, 0), rgb);
        assert_eq!(colour_dim(rgb, 50), colour_join_rgb(100, 50, 25));
        assert_eq!(colour_dim(rgb, 40), colour_join_rgb(120, 60, 30));
        assert_eq!(colour_dim(rgb, 100), colour_join_rgb(0, 0, 0));
        assert_eq!(colour_dim(rgb, u32::MAX), colour_join_rgb(0, 0, 0));
        // Default colours stay as they are, a colour that is not known gives -1.
        assert_eq!(colour_dim(8, 50), 8);
        assert_eq!(colour_dim(9, 50), 9);
        assert_eq!(colour_dim(-1, 50), -1);
        assert_eq!(colour_dim(1, 40), colour_dim(colour_force_rgb(1), 40));
        assert_eq!(
            colour_dim(196 | COLOUR_FLAG_256, 40),
            colour_join_rgb(153, 0, 0)
        );
    }

    #[test]
    fn totheme_unknown() {
        assert!(colour_totheme(-1) == client_theme::THEME_UNKNOWN);
        // 8 is the default colour and 9 the terminal colour: no theme.
        assert!(colour_totheme(8) == client_theme::THEME_UNKNOWN);
        assert!(colour_totheme(9) == client_theme::THEME_UNKNOWN);
        assert!(colour_totheme(98) == client_theme::THEME_UNKNOWN);
    }

    #[test]
    fn totheme_basic_colours() {
        for c in [0, 90, 1, 4] {
            assert!(colour_totheme(c) == client_theme::THEME_DARK, "{c}");
        }
        for c in [7, 97, 93, 96] {
            assert!(colour_totheme(c) == client_theme::THEME_LIGHT, "{c}");
        }
    }

    #[test]
    fn totheme_rgb_brightness_limit() {
        // The sum of the components must be more than 382 for light.
        assert!(colour_totheme(colour_join_rgb(0x7f, 0x7f, 0x80)) == client_theme::THEME_DARK);
        assert!(colour_totheme(colour_join_rgb(0x7f, 0x80, 0x80)) == client_theme::THEME_LIGHT);
        assert!(colour_totheme(colour_join_rgb(0, 0, 0)) == client_theme::THEME_DARK);
        assert!(colour_totheme(colour_join_rgb(255, 255, 255)) == client_theme::THEME_LIGHT);
    }

    #[test]
    fn palette_set_out_of_range() {
        let mut p = colour_palette_init();
        assert_eq!(colour_palette_set(Some(&mut p), -1, 5), 0);
        assert_eq!(colour_palette_set(Some(&mut p), 256, 5), 0);
        assert!(p.palette.is_none());
        assert_eq!(colour_palette_set(Some(&mut p), 255, 5), 1);
        assert_eq!(colour_palette_get(Some(&p), 255 | COLOUR_FLAG_256), 5);
    }

    #[test]
    fn palette_copy_is_not_changed_by_the_palette() {
        let mut p = colour_palette_init();
        assert_eq!(colour_palette_set(Some(&mut p), 7, 3), 1);
        let copy = p.clone();
        // A change of an entry, and a reset of an entry, make a table of their own for `p`.
        assert_eq!(colour_palette_set(Some(&mut p), 7, 4), 1);
        assert_eq!(colour_palette_set(Some(&mut p), 8, 9), 1);
        assert_eq!(colour_palette_get(Some(&copy), 7 | COLOUR_FLAG_256), 3);
        assert_eq!(colour_palette_get(Some(&copy), 8 | COLOUR_FLAG_256), -1);
        assert_eq!(colour_palette_get(Some(&p), 7 | COLOUR_FLAG_256), 4);
        assert_eq!(colour_palette_get(Some(&p), 8 | COLOUR_FLAG_256), 9);
        let copy = p.clone();
        assert_eq!(colour_palette_set(Some(&mut p), 7, -1), 1);
        assert_eq!(colour_palette_get(Some(&copy), 7 | COLOUR_FLAG_256), 4);
        assert_eq!(colour_palette_get(Some(&p), 7 | COLOUR_FLAG_256), -1);
        // A clear of the palette leaves the copy.
        colour_palette_clear(Some(&mut p));
        assert_eq!(colour_palette_get(Some(&copy), 8 | COLOUR_FLAG_256), 9);
        assert_eq!(colour_palette_get(Some(&p), 8 | COLOUR_FLAG_256), -1);
    }

    #[test]
    fn totheme_256_colours() {
        assert!(colour_totheme(16 | COLOUR_FLAG_256) == client_theme::THEME_DARK);
        assert!(colour_totheme(231 | COLOUR_FLAG_256) == client_theme::THEME_LIGHT);
        assert!(colour_totheme(255 | COLOUR_FLAG_256) == client_theme::THEME_LIGHT);
    }

    use colour_parse_x11 as x11;

    // As a C string, the text ends at the first NUL.
    #[test]
    fn x11_text_ends_at_a_nul() {
        assert_eq!(x11(b"#ff8000\0junk"), colour_join_rgb(255, 128, 0));
        assert_eq!(x11(b"red\0blue"), x11(b"red"));
        assert_eq!(x11(b"#ff80\0"), -1);
        assert_eq!(x11(b"\0#ff8000"), -1);
    }

    // The text comes from a terminal or a pane: no input makes it panic.
    #[test]
    fn x11_random_text_does_not_panic() {
        const PARTS: [&[u8]; 24] = [
            b"rgb:",
            b"#",
            b"cmyk:",
            b"cmy:",
            b"/",
            b",",
            b".",
            b" ",
            b"-",
            b"+",
            b"0x",
            b"inf",
            b"nan",
            b"e",
            b"f",
            b"9",
            b"0",
            b"1",
            b"red",
            b"gray",
            b"\0",
            b"\xff",
            b"\xe4\xb8",
            b"99999999999",
        ];
        let mut seed: u64 = 0x2545_f491_4f6c_dd1d;
        let mut next = || {
            seed ^= seed << 13;
            seed ^= seed >> 7;
            seed ^= seed << 17;
            seed
        };
        for _ in 0..20000 {
            let mut text = Vec::new();
            for _ in 0..next() % 12 {
                text.extend_from_slice(PARTS[(next() % PARTS.len() as u64) as usize]);
            }
            let c = x11(&text);
            assert!(c == -1 || c & COLOUR_FLAG_RGB != 0);
        }
    }

    // The formats are chosen by the length of the text, and sscanf (glibc) reads each number.
    #[test]
    fn x11_hex_forms_depend_on_the_length() {
        let orange = colour_join_rgb(255, 128, 0);
        assert_eq!(x11(b"rgb:ff/80/00"), orange);
        assert_eq!(x11(b"rgb:FF/80/00"), orange);
        assert_eq!(x11(b"#ff8000"), orange);
        assert_eq!(x11(b"rgb:ffff/8000/0000"), orange);
        assert_eq!(x11(b"#ffff80000000"), orange);
        // The four digit forms keep the high byte of each number.
        assert_eq!(
            x11(b"rgb:12ab/34cd/56ef"),
            colour_join_rgb(0x12, 0x34, 0x56)
        );
        // A text of another length is not a hex colour: it is a name, and there is none.
        assert_eq!(x11(b"rgb:ff/80/000"), -1);
        assert_eq!(x11(b"#ff80000"), -1);
        assert_eq!(x11(b"rgb:ffff/8000/00000"), -1);
        assert_eq!(x11(b"#ffff8000000"), -1);
        // A number reads two digits at most and the rest of the text is not read.
        assert_eq!(x11(b"rgb:f/8/0000"), colour_join_rgb(15, 8, 0));
    }

    #[test]
    fn x11_numbers_take_spaces_signs_and_prefixes() {
        // %x skips white space and takes a sign.
        assert_eq!(x11(b"rgb: f/ 8/ 0"), colour_join_rgb(15, 8, 0));
        assert_eq!(x11(b"rgb:+f/+8/+0"), colour_join_rgb(15, 8, 0));
        assert_eq!(x11(b"rgb:-1/-1/-1"), colour_join_rgb(255, 255, 255));
        assert_eq!(x11(b"#-1-1-1"), colour_join_rgb(255, 255, 255));
        assert_eq!(x11(b"#-1-1-1-"), -1);
        assert_eq!(x11(b"#+f+f+f"), colour_join_rgb(15, 15, 15));
        assert_eq!(x11(b"#f f f "), colour_join_rgb(15, 15, 15));
        // A 0x prefix in two digits: the sscanf of the C library decides, as in tmux 3.8. glibc
        // 2.39 reads `0x` as 0 (`#0x1f20` is 0, 0x1f, 0x20); glibc 2.43 refuses it (-1).
        let scanned = |text: &std::ffi::CStr, format| {
            sscanf_rgb(text, format)
                .map_or(-1, |[r, g, b]| colour_join_rgb(r as u8, g as u8, b as u8))
        };
        assert_eq!(
            x11(b"rgb:0x/0x/0x"),
            scanned(c"rgb:0x/0x/0x", ScanRgb::RgbHex2)
        );
        assert_eq!(x11(b"#0x1f20"), scanned(c"#0x1f20", ScanRgb::HashHex2));
        // A letter that is not a digit stops the match.
        assert_eq!(x11(b"rgb:zz/80/00"), -1);
        assert_eq!(x11(b"#ff80zz"), -1);
    }

    #[test]
    fn x11_decimal_form() {
        assert_eq!(x11(b"1,2,3"), colour_join_rgb(1, 2, 3));
        assert_eq!(x11(b" 1, 2, 3"), colour_join_rgb(1, 2, 3));
        assert_eq!(x11(b"+1,+2,+3"), colour_join_rgb(1, 2, 3));
        // The text after the third number is not read.
        assert_eq!(x11(b"1,2,3junk"), colour_join_rgb(1, 2, 3));
        // The numbers keep the low byte, as the C cast does.
        assert_eq!(x11(b"256,257,-1"), colour_join_rgb(0, 1, 255));
        assert_eq!(x11(b"-1,-1,-1"), colour_join_rgb(255, 255, 255));
        assert_eq!(x11(b"4294967297,0,0"), colour_join_rgb(1, 0, 0));
        assert_eq!(x11(b"1,2"), -1);
        assert_eq!(x11(b"1 2 3"), -1);
        assert_eq!(x11(b"0x10,010,1"), -1);
    }

    #[test]
    fn x11_cmyk_and_cmy() {
        assert_eq!(x11(b"cmyk:0/0/0/0"), colour_join_rgb(255, 255, 255));
        assert_eq!(x11(b"cmyk:1/0/0/0"), colour_join_rgb(0, 255, 255));
        assert_eq!(x11(b"cmyk:0/0/0/1"), colour_join_rgb(0, 0, 0));
        assert_eq!(x11(b"cmyk:.5/.5/.5/0"), colour_join_rgb(127, 127, 127));
        assert_eq!(x11(b"cmy:0.5/0/0"), colour_join_rgb(127, 255, 255));
        // A hex float is a number for %lf.
        assert_eq!(x11(b"cmy:0x1/0/0"), colour_join_rgb(0, 255, 255));
        // Four numbers for cmy: the fourth is not read, and k stays 0.
        assert_eq!(x11(b"cmy:0/0/0/9"), colour_join_rgb(255, 255, 255));
        // Out of range, not a number, infinite: not a colour.
        assert_eq!(x11(b"cmyk:1.5/0/0/0"), -1);
        assert_eq!(x11(b"cmyk:-0.5/0/0/0"), -1);
        assert_eq!(x11(b"cmyk:inf/0/0/0"), -1);
        assert_eq!(x11(b"cmyk:nan/0/0/0"), -1);
        assert_eq!(x11(b"cmy:0/0/inf"), -1);
        assert_eq!(x11(b"cmyk:0/0/0"), -1);
        assert_eq!(x11(b"cmy:0/0"), -1);
        // %lf skips white space before a number, and -0 is in range.
        assert_eq!(x11(b"cmyk: 0/0/0/0"), colour_join_rgb(255, 255, 255));
        assert_eq!(x11(b"cmyk:0/ 0/0/0"), colour_join_rgb(255, 255, 255));
        assert_eq!(x11(b"cmyk:-0/0/0/0"), colour_join_rgb(255, 255, 255));
    }

    #[test]
    fn x11_names_ignore_spaces_at_the_ends() {
        let red = colour_byname("red");
        assert_ne!(red, -1);
        assert_eq!(x11(b"red"), red);
        assert_eq!(x11(b"  red  "), red);
        assert_eq!(x11(b" ReD"), red);
        assert_eq!(x11(b" grey50 "), colour_join_rgb(127, 127, 127));
        assert_eq!(x11(b"gray"), colour_join_rgb(0xbe, 0xbe, 0xbe));
        assert_eq!(x11(b""), -1);
        assert_eq!(x11(b"    "), -1);
        assert_eq!(x11(b"no such colour"), -1);
        // A name has no tab and no inner space trimmed.
        assert_eq!(x11(b"\tred"), -1);
        assert_eq!(x11(b"re d"), -1);
        // Bytes that are not UTF-8 are not a name.
        assert_eq!(x11(b"\xff"), -1);
        assert_eq!(x11(b" \xffed "), -1);
    }

    #[test]
    fn a_colour_with_a_byte_that_is_not_ascii_is_invalid() {
        for s in [
            "colouéx",
            "coloé",
            "colorée",
            "colou\u{fffd}1",
            "#aé123",
            "#é1234",
            "#12345é",
        ] {
            assert_eq!(colour_fromstring(s), -1, "{s}");
        }
    }

    #[test]
    fn a_colour_with_a_hash_has_six_hexadecimal_digits() {
        assert_eq!(colour_fromstring("#+1+2+3"), -1);
        assert_eq!(colour_fromstring("#12345g"), -1);
        assert_eq!(colour_fromstring("#1234567"), -1);
        assert_eq!(
            colour_fromstring("#A0b1C2"),
            colour_join_rgb(0xa0, 0xb1, 0xc2)
        );
        assert_eq!(colour_fromstring("COLOUR7"), 7 | COLOUR_FLAG_256);
        assert_eq!(colour_fromstring("color200"), 200 | COLOUR_FLAG_256);
    }
}
