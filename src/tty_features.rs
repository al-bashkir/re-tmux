// Copyright (c) 2020 Nicholas Marriott <nicholas.marriott@gmail.com>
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

use crate::*;

#[repr(C)]
struct tty_feature {
    name: &'static str,
    capabilities: &'static [&'static str],
    flags: term_flags,
}
impl tty_feature {
    const fn new(
        name: &'static str,
        capabilities: &'static [&'static str],
        flags: term_flags,
    ) -> Self {
        Self {
            name,
            capabilities,
            flags,
        }
    }
}

static TTY_FEATURE_TITLE_CAPABILITIES: &[&str] = &[
    "tsl=\\E]0;", // should be using TS really
    "fsl=\\a",
];
static TTY_FEATURE_TITLE: tty_feature =
    tty_feature::new("title", TTY_FEATURE_TITLE_CAPABILITIES, term_flags::empty());

/// Terminal has OSC 7 working directory.
static TTY_FEATURE_OSC7_CAPABILITIES: &[&str] = &["Swd=\\E]7;", "fsl=\\a"];
static TTY_FEATURE_OSC7: tty_feature =
    tty_feature::new("osc7", TTY_FEATURE_OSC7_CAPABILITIES, term_flags::empty());

/// Terminal has mouse support.
static TTY_FEATURE_MOUSE_CAPABILITIES: &[&str] = &["kmous=\\E[M"];
static TTY_FEATURE_MOUSE: tty_feature =
    tty_feature::new("mouse", TTY_FEATURE_MOUSE_CAPABILITIES, term_flags::empty());

/// Terminal can set the clipboard with OSC 52.
static TTY_FEATURE_CLIPBOARD_CAPABILITIES: &[&str] = &["Ms=\\E]52;%p1%s;%p2%s\\a"];
static TTY_FEATURE_CLIPBOARD: tty_feature = tty_feature::new(
    "clipboard",
    TTY_FEATURE_CLIPBOARD_CAPABILITIES,
    term_flags::empty(),
);

/// Terminal supports OSC 8 hyperlinks.
// tmux gates this on ncurses > 5.8 for the %l operator; terminfo-lean has it.
static TTY_FEATURE_HYPERLINKS_CAPABILITIES: &[&str] =
    &["Hls=\\E]8;%?%p1%l%tid=%p1%s%;;%p2%s\\E\\\\"];
static TTY_FEATURE_HYPERLINKS: tty_feature = tty_feature::new(
    "hyperlinks",
    TTY_FEATURE_HYPERLINKS_CAPABILITIES,
    term_flags::empty(),
);

/// Terminal supports RGB colour. This replaces setab and setaf also since
/// terminals with RGB have versions that do not allow setting colours from the
/// 256 palette.
static TTY_FEATURE_RGB_CAPABILITIES: &[&str] = &[
    "AX",
    "setrgbf=\\E[38;2;%p1%d;%p2%d;%p3%dm",
    "setrgbb=\\E[48;2;%p1%d;%p2%d;%p3%dm",
    "setab=\\E[%?%p1%{8}%<%t4%p1%d%e%p1%{16}%<%t10%p1%{8}%-%d%e48;5;%p1%d%;m",
    "setaf=\\E[%?%p1%{8}%<%t3%p1%d%e%p1%{16}%<%t9%p1%{8}%-%d%e38;5;%p1%d%;m",
];
static TTY_FEATURE_RGB: tty_feature = tty_feature::new(
    "RGB",
    TTY_FEATURE_RGB_CAPABILITIES,
    term_flags::TERM_256COLOURS.union(term_flags::TERM_RGBCOLOURS),
);

/// Terminal supports 256 colours.
static TTY_FEATURE_256_CAPABILITIES: &[&str] = &[
    "AX",
    "setab=\\E[%?%p1%{8}%<%t4%p1%d%e%p1%{16}%<%t10%p1%{8}%-%d%e48;5;%p1%d%;m",
    "setaf=\\E[%?%p1%{8}%<%t3%p1%d%e%p1%{16}%<%t9%p1%{8}%-%d%e38;5;%p1%d%;m",
];
static TTY_FEATURE_256: tty_feature = tty_feature::new(
    "256",
    TTY_FEATURE_256_CAPABILITIES,
    term_flags::TERM_256COLOURS,
);

/// Terminal supports the separate resets of ECMA-48 third edition.
static TTY_FEATURE_ECMASGR: tty_feature =
    tty_feature::new("ecmasgr", &["Esgr"], term_flags::empty());

/// Terminal supports overline.
static TTY_FEATURE_OVERLINE_CAPABILITIES: &[&str] = &["Smol=\\E[53m"];
static TTY_FEATURE_OVERLINE: tty_feature = tty_feature::new(
    "overline",
    TTY_FEATURE_OVERLINE_CAPABILITIES,
    term_flags::empty(),
);

/// Terminal supports underscore styles.
static TTY_FEATURE_USSTYLE_CAPABILITIES: &[&str] = &[
    "Smulx=\\E[4::%p1%dm",
    "Setulc=\\E[58::2::%p1%{65536}%/%d::%p1%{256}%/%{255}%&%d::%p1%{255}%&%dm",
    "Setulc1=\\E[58::5::%p1%dm",
    "ol=\\E[59m",
];
static TTY_FEATURE_USSTYLE: tty_feature = tty_feature::new(
    "usstyle",
    TTY_FEATURE_USSTYLE_CAPABILITIES,
    term_flags::empty(),
);

/// Terminal supports bracketed paste.
static TTY_FEATURE_BPASTE_CAPABILITIES: &[&str] = &["Enbp=\\E[?2004h", "Dsbp=\\E[?2004l"];
static TTY_FEATURE_BPASTE: tty_feature = tty_feature::new(
    "bpaste",
    TTY_FEATURE_BPASTE_CAPABILITIES,
    term_flags::empty(),
);

/// Terminal supports focus reporting.
static TTY_FEATURE_FOCUS_CAPABILITIES: &[&str] = &["Enfcs=\\E[?1004h", "Dsfcs=\\E[?1004l"];
static TTY_FEATURE_FOCUS: tty_feature =
    tty_feature::new("focus", TTY_FEATURE_FOCUS_CAPABILITIES, term_flags::empty());

/// Terminal supports application escape key mode.
static TTY_FEATURE_APPESC_CAPABILITIES: &[&str] = &["Enesc=\\E[?7727h", "Dsesc=\\E[?7727l"];
static TTY_FEATURE_APPESC: tty_feature = tty_feature::new(
    "appesc",
    TTY_FEATURE_APPESC_CAPABILITIES,
    term_flags::empty(),
);

/// Terminal supports cursor styles.
static TTY_FEATURE_CSTYLE_CAPABILITIES: &[&str] = &["Ss=\\E[%p1%d q", "Se=\\E[2 q"];
static TTY_FEATURE_CSTYLE: tty_feature = tty_feature::new(
    "cstyle",
    TTY_FEATURE_CSTYLE_CAPABILITIES,
    term_flags::TERM_NOREPLACE,
);

/// Terminal supports cursor colours.
static TTY_FEATURE_CCOLOUR_CAPABILITIES: &[&str] = &["Cs=\\E]12;%p1%s\\a", "Cr=\\E]112\\a"];
static TTY_FEATURE_CCOLOUR: tty_feature = tty_feature::new(
    "ccolour",
    TTY_FEATURE_CCOLOUR_CAPABILITIES,
    term_flags::empty(),
);

/// Terminal supports strikethrough.
static TTY_FEATURE_STRIKETHROUGH_CAPABILITIES: &[&str] = &["smxx=\\E[9m"];
static TTY_FEATURE_STRIKETHROUGH: tty_feature = tty_feature::new(
    "strikethrough",
    TTY_FEATURE_STRIKETHROUGH_CAPABILITIES,
    term_flags::empty(),
);

/// Terminal supports synchronized updates.
static TTY_FEATURE_SYNC_CAPABILITIES: &[&str] = &["Sync=\\E[?2026%?%p1%{1}%-%tl%eh%;"];
static TTY_FEATURE_SYNC: tty_feature =
    tty_feature::new("sync", TTY_FEATURE_SYNC_CAPABILITIES, term_flags::empty());

/// Terminal supports extended keys.
static TTY_FEATURE_EXTKEYS_CAPABILITIES: &[&str] = &["Eneks=\\E[>4;2m", "Dseks=\\E[>4m"];
static TTY_FEATURE_EXTKEYS: tty_feature = tty_feature::new(
    "extkeys",
    TTY_FEATURE_EXTKEYS_CAPABILITIES,
    term_flags::empty(),
);

/// Terminal supports DECSLRM margins.
static TTY_FEATURE_MARGINS_CAPABILITIES: &[&str] = &[
    "Enmg=\\E[?69h",
    "Dsmg=\\E[?69l",
    "Clmg=\\E[s",
    "Cmg=\\E[%i%p1%d;%p2%ds",
];
static TTY_FEATURE_MARGINS: tty_feature = tty_feature::new(
    "margins",
    TTY_FEATURE_MARGINS_CAPABILITIES,
    term_flags::TERM_DECSLRM,
);

/// Terminal supports DECFRA rectangle fill.
static TTY_FEATURE_RECTFILL_CAPABILITIES: &[&str] = &["Rect"];
static TTY_FEATURE_RECTFILL: tty_feature = tty_feature::new(
    "rectfill",
    TTY_FEATURE_RECTFILL_CAPABILITIES,
    term_flags::TERM_DECFRA,
);

/// Use builtin function keys only.
static TTY_FEATURE_IGNOREFKEYS_CAPABILITIES: &[&str] = &[
    "kf0@", "kf1@", "kf2@", "kf3@", "kf4@", "kf5@", "kf6@", "kf7@", "kf8@", "kf9@", "kf10@",
    "kf11@", "kf12@", "kf13@", "kf14@", "kf15@", "kf16@", "kf17@", "kf18@", "kf19@", "kf20@",
    "kf21@", "kf22@", "kf23@", "kf24@", "kf25@", "kf26@", "kf27@", "kf28@", "kf29@", "kf30@",
    "kf31@", "kf32@", "kf33@", "kf34@", "kf35@", "kf36@", "kf37@", "kf38@", "kf39@", "kf40@",
    "kf41@", "kf42@", "kf43@", "kf44@", "kf45@", "kf46@", "kf47@", "kf48@", "kf49@", "kf50@",
    "kf51@", "kf52@", "kf53@", "kf54@", "kf55@", "kf56@", "kf57@", "kf58@", "kf59@", "kf60@",
    "kf61@", "kf62@", "kf63@",
];

static TTY_FEATURE_IGNOREFKEYS: tty_feature = tty_feature::new(
    "ignorefkeys",
    TTY_FEATURE_IGNOREFKEYS_CAPABILITIES,
    term_flags::empty(),
);

/// Terminal has sixel capability.
static TTY_FEATURE_SIXEL_CAPABILITIES: &[&str] = &["Sxl"];
static TTY_FEATURE_SIXEL: tty_feature = tty_feature::new(
    "sixel",
    TTY_FEATURE_SIXEL_CAPABILITIES,
    term_flags::TERM_SIXEL,
);

/// Terminal supports the Kitty graphics protocol.
static TTY_FEATURE_KITTYGRAPHICS: tty_feature =
    tty_feature::new("kittygraphics", &[], term_flags::TERM_KITTYGRAPHICS);

/// Terminal moves images with scroll regions.
static TTY_FEATURE_IMAGESCROLL: tty_feature =
    tty_feature::new("imagescroll", &["Iscrl"], term_flags::empty());

/// Terminal supports the OSC 9;4 progress bar.
static TTY_FEATURE_PROGRESSBAR_CAPABILITIES: &[&str] = &["Spb=\\E]9;4;%p1%d;%p2%d\\E\\\\"];
static TTY_FEATURE_PROGRESSBAR: tty_feature = tty_feature::new(
    "progressbar",
    TTY_FEATURE_PROGRESSBAR_CAPABILITIES,
    term_flags::empty(),
);

/// Terminal supports OSC 7501 program status.
static TTY_FEATURE_PROGRAMSTATUS: tty_feature =
    tty_feature::new("programstatus", &[], term_flags::TERM_PROGRAMSTATUS);

/// Terminal supports setting the mouse pointer shape with OSC 22.
static TTY_FEATURE_POINTER_CAPABILITIES: &[&str] = &["Spt=\\E]22;%p1%s\\a"];
static TTY_FEATURE_POINTER: tty_feature = tty_feature::new(
    "pointer",
    TTY_FEATURE_POINTER_CAPABILITIES,
    term_flags::empty(),
);

/// Terminal supports UTF-8.
static TTY_FEATURE_UTF8: tty_feature = tty_feature::new("utf8", &[], term_flags::empty());

/// Available terminal features.
static TTY_FEATURES: [&tty_feature; 28] = [
    &TTY_FEATURE_256,
    &TTY_FEATURE_APPESC,
    &TTY_FEATURE_BPASTE,
    &TTY_FEATURE_CCOLOUR,
    &TTY_FEATURE_CLIPBOARD,
    &TTY_FEATURE_CSTYLE,
    &TTY_FEATURE_ECMASGR,
    &TTY_FEATURE_EXTKEYS,
    &TTY_FEATURE_FOCUS,
    &TTY_FEATURE_HYPERLINKS,
    &TTY_FEATURE_IGNOREFKEYS,
    &TTY_FEATURE_IMAGESCROLL,
    &TTY_FEATURE_KITTYGRAPHICS,
    &TTY_FEATURE_MARGINS,
    &TTY_FEATURE_MOUSE,
    &TTY_FEATURE_OSC7,
    &TTY_FEATURE_OVERLINE,
    &TTY_FEATURE_PROGRAMSTATUS,
    &TTY_FEATURE_POINTER,
    &TTY_FEATURE_PROGRESSBAR,
    &TTY_FEATURE_RECTFILL,
    &TTY_FEATURE_RGB,
    &TTY_FEATURE_SIXEL,
    &TTY_FEATURE_STRIKETHROUGH,
    &TTY_FEATURE_SYNC,
    &TTY_FEATURE_TITLE,
    &TTY_FEATURE_USSTYLE,
    &TTY_FEATURE_UTF8,
];

/// Parse a features list, in which the bytes of `sep` split the names (and, as with `strsep`, an
/// empty name is not a feature): a name ending in `@` is removed from `enabled` and added to
/// `disabled` (when there is one); a feature in `disabled` is not added. An unknown name ends the
/// list. The list and the separators end at their first NUL.
pub fn tty_parse_features(s: &[u8], sep: &[u8], enabled: &mut i32, mut disabled: Option<&mut i32>) {
    let (s, sep) = (until_nul(s), until_nul(sep));
    log_debug!("adding terminal features {}", _b(s));

    for name in s.split(|b| sep.contains(b)) {
        let (name, remove) = match name.split_last() {
            Some((b'@', rest)) => (rest, true),
            _ => (name, false),
        };
        let Some(i) = TTY_FEATURES
            .iter()
            .position(|tf| name.eq_ignore_ascii_case(tf.name.as_bytes()))
        else {
            log_debug!("unknown terminal feature: {}", _b(name));
            break;
        };

        let tf = TTY_FEATURES[i];
        if remove {
            log_debug!("removing terminal feature: {}", tf.name);
            *enabled &= !(1 << i);
            if let Some(disabled) = disabled.as_deref_mut() {
                *disabled |= 1 << i;
            }
            continue;
        }
        if disabled.as_deref().is_some_and(|d| d & (1 << i) != 0) {
            continue;
        }
        if !*enabled & (1 << i) != 0 {
            log_debug!("adding terminal feature: {}", tf.name);
            *enabled |= 1 << i;
        }
    }
}

/// The names of the features in the set, separated by commas, in the order of the table.
pub fn tty_get_features(feat: i32) -> String {
    TTY_FEATURES
        .iter()
        .enumerate()
        .filter(|(i, _)| feat & (1 << i) != 0)
        .map(|(_, tf)| tf.name)
        .collect::<Vec<_>>()
        .join(",")
}

/// Does the terminal have the feature `name`: either the feature flag is set, or all the
/// capabilities of the feature are there. An unknown name is not present (C compares with the
/// last feature in that case, because it tests `tf == NULL` after a loop that sets `tf` each time).
/// `utf8` is whether the client of the terminal shows UTF-8: the feature "utf8" is that flag.
pub fn tty_feature_present(term: &tty_term, name: &str, utf8: bool) -> bool {
    if name == "utf8" {
        return utf8;
    }

    let Some((i, tf)) = TTY_FEATURES
        .iter()
        .copied()
        .enumerate()
        .find(|(_, tf)| tf.name == name)
    else {
        return false;
    };

    if term.applied_features & (1 << i) != 0 {
        return true;
    }

    // We don't just have the feature flag set. Check if the capabilities supported by the
    // client are actually set instead.
    if tf.capabilities.is_empty() || name == "ignorefkeys" {
        return false;
    }
    if !tf.flags.is_empty() && !term.flags.contains(tf.flags) {
        return false;
    }
    tf.capabilities.iter().all(|capability| {
        let capability = capability.split('=').next().unwrap_or_default();
        term.has_name(capability)
    })
}

/// What `tty_apply_features` did to the terminal.
pub struct AppliedFeatures {
    /// The terminal got a new feature.
    pub new: bool,
    /// The feature "utf8" was applied: the client shows UTF-8 from now on.
    pub utf8: bool,
}

/// Apply the features `feat` (the features of a client that are not disabled) to its terminal.
/// The caller sets the UTF-8 flag of the client when `utf8` is true.
pub fn tty_apply_features(feat: i32, term: &mut tty_term) -> AppliedFeatures {
    let mut applied = AppliedFeatures {
        new: false,
        utf8: false,
    };
    if feat == 0 {
        return applied;
    }
    log_debug!("applying terminal features: {}", tty_get_features(feat));

    for (i, tf) in TTY_FEATURES.iter().copied().enumerate() {
        if (term.applied_features & (1 << i) != 0) || (!feat & (1 << i)) != 0 {
            continue;
        }

        log_debug!("applying terminal feature: {}", tf.name);
        for capability in tf.capabilities {
            log_debug!("adding capability: {}", capability);
            tty_term_apply(term, capability.as_bytes(), true, tf.flags);
        }
        term.flags |= tf.flags & !term_flags::TERM_NOREPLACE;
        if std::ptr::eq(tf, &raw const TTY_FEATURE_RGB) {
            term.flags |= term_flags::TERM_DIRECTRGB;
        }
        if std::ptr::eq(tf, &raw const TTY_FEATURE_UTF8) {
            applied.utf8 = true;
        }
    }
    if (term.applied_features | feat) == term.applied_features {
        return applied;
    }
    term.applied_features |= feat;
    applied.new = true;
    applied
}

/// Add the features of the terminal `name` to the features of a client (`enabled` and `disabled`
/// are its `term_features` and `term_nofeatures`).
pub fn tty_default_features(enabled: &mut i32, disabled: &mut i32, name: &CStr, version: u32) {
    struct entry {
        name: &'static CStr,
        version: u32,
        features: &'static str,
    }
    macro_rules! TTY_FEATURES_BASE_MODERN_XTERM {
        () => {
            "256,RGB,bpaste,clipboard,ecmasgr,mouse,strikethrough,title"
        };
    }

    // TODO note version isn't init in the C code
    #[rustfmt::skip]
    static TABLE: &[entry] = &[
        entry { name: c"mintty", features: concat!( TTY_FEATURES_BASE_MODERN_XTERM!(), ",appesc,ccolour,cstyle,extkeys,margins,overline,usstyle"), version: 0, },
        entry { name: c"tmux", features: concat!( TTY_FEATURES_BASE_MODERN_XTERM!(), ",ccolour,cstyle,extkeys,focus,overline,usstyle,hyperlinks,progressbar"), version: 0, },
        entry { name: c"rxvt-unicode", features: "256,bpaste,ccolour,cstyle,mouse,title,ignorefkeys", version: 0, },
        entry { name: c"iTerm2", features: concat!( TTY_FEATURES_BASE_MODERN_XTERM!(), ",cstyle,extkeys,margins,usstyle,sync,osc7,hyperlinks,pointer,progressbar"), version: 0, },
        entry { name: c"foot", features: concat!( TTY_FEATURES_BASE_MODERN_XTERM!(), ",ccolour,cstyle,extkeys,usstyle,sync,osc7,hyperlinks,pointer"), version: 0, },
        entry { name: c"WezTerm", features: concat!( TTY_FEATURES_BASE_MODERN_XTERM!(), ",ccolour,cstyle,extkeys,focus,hyperlinks,imagescroll,overline,sixel,sync,usstyle"), version: 0, },
        entry { name: c"ghostty", features: concat!( TTY_FEATURES_BASE_MODERN_XTERM!(), ",ccolour,cstyle,extkeys,focus,hyperlinks,imagescroll,kittygraphics,margins,osc7,overline,progressbar,sync,usstyle"), version: 0, },
        entry { name: c"kitty", features: concat!( TTY_FEATURES_BASE_MODERN_XTERM!(), ",ccolour,cstyle,extkeys,focus,hyperlinks,imagescroll,kittygraphics,osc7,pointer,progressbar,sync,usstyle"), version: 0, },
        entry { name: c"Rio", features: concat!( TTY_FEATURES_BASE_MODERN_XTERM!(), ",ccolour,cstyle,focus,overline,hyperlinks,osc7,sync,usstyle,progressbar"), version: 0, },
        // xterm also supports DECSLRM and DECFRA, but they can be
        // disabled so not set it here - they will be added if
        // secondary DA shows VT420.
        entry { name: c"XTerm", features: concat!(TTY_FEATURES_BASE_MODERN_XTERM!(), ",ccolour,cstyle,extkeys,focus,pointer"), version: 0, },
    ];

    for e in TABLE {
        if e.name != name {
            continue;
        }
        if version != 0 && version < e.version {
            continue;
        }
        tty_parse_features(e.features.as_bytes(), b",", enabled, Some(&mut *disabled));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn default_features(name: &str) -> String {
        let name = std::ffi::CString::new(name).unwrap();
        // The features of a client that has none.
        let (mut enabled, mut disabled) = (0, 0);
        tty_default_features(&mut enabled, &mut disabled, &name, 0);
        tty_get_features(enabled)
    }

    fn parse(sep: &CStr, lists: &[&str]) -> (String, String) {
        // The features of a client that has none.
        let (mut enabled, mut disabled) = (0, 0);
        for list in lists {
            tty_parse_features(
                list.as_bytes(),
                sep.to_bytes(),
                &mut enabled,
                Some(&mut disabled),
            );
        }
        (tty_get_features(enabled), tty_get_features(disabled))
    }

    #[test]
    fn at_suffix_removes_and_blocks_a_feature() {
        let (on, off) = parse(c":", &["mouse:sync", "sync@:title"]);
        assert_eq!(on, "mouse,title");
        assert_eq!(off, "sync");
        // A disabled feature is not added again, also with another case.
        let (on, off) = parse(c":", &["MOUSE@", "mouse:sync"]);
        assert_eq!(on, "sync");
        assert_eq!(off, "mouse");
    }

    #[test]
    fn unknown_feature_ends_the_list() {
        // A lone @ is the empty name: unknown, as C.
        let (on, off) = parse(c",", &["mouse,nothing,sync", "@,title"]);
        assert_eq!(on, "mouse");
        assert_eq!(off, "");
    }

    #[test]
    fn at_without_disabled_list_only_removes() {
        let mut feat = 0;
        tty_parse_features(b"mouse,sync", b",", &mut feat, None);
        tty_parse_features(b"sync@,title", b",", &mut feat, None);
        assert_eq!(tty_get_features(feat), "mouse,title");
        tty_parse_features(b"sync", b",", &mut feat, None);
        assert_eq!(tty_get_features(feat), "mouse,sync,title");
    }

    /// The features that one list switches on, from nothing.
    fn listed(sep: &CStr, list: &str) -> String {
        parse(sep, &[list]).0
    }

    #[test]
    fn every_separator_of_the_set_splits() {
        assert_eq!(listed(c":,", "mouse:sync,title"), "mouse,sync,title");
        // The other separators are not separators.
        assert_eq!(listed(c":", "mouse,sync"), "");
        assert_eq!(listed(c"", "mouse"), "mouse");
    }

    #[test]
    fn an_empty_name_ends_the_list() {
        assert_eq!(listed(c",", ",mouse"), "");
        assert_eq!(listed(c",", "mouse,,sync"), "mouse");
        assert_eq!(listed(c",", "mouse,"), "mouse");
        assert_eq!(listed(c",", ""), "");
        assert_eq!(listed(c",", "mouse@@"), "");
    }

    #[test]
    fn names_ignore_case_and_the_list_is_in_table_order() {
        assert_eq!(listed(c",", "SYNC,Mouse"), "mouse,sync");
        assert_eq!(listed(c",", "title,sync,mouse"), "mouse,sync,title");
    }
    #[test]
    fn the_list_of_a_zero_set_is_empty() {
        assert_eq!(tty_get_features(0), "");
    }

    #[test]
    fn the_list_and_the_separators_end_at_their_first_nul() {
        let mut feat = 0;
        tty_parse_features(b"mouse\0sync", b",", &mut feat, None);
        assert_eq!(tty_get_features(feat), "mouse");
        let mut feat = 0;
        tty_parse_features(b"mouse,sync", b":\0,", &mut feat, None);
        assert_eq!(tty_get_features(feat), "");
    }

    // The list comes from the command line, an option or the terminal: no list makes it panic.
    #[test]
    fn random_lists_do_not_panic() {
        const PIECES: [&[u8]; 14] = [
            b"mouse", b"sync", b"title", b"256", b"RGB", b"@", b",", b":", b"nothing", b"\0", b" ",
            b"\xff", b"MOUSE", b"",
        ];
        let mut seed: u64 = 0x9e37_79b9_7f4a_7c15;
        let mut next = || {
            seed ^= seed << 13;
            seed ^= seed >> 7;
            seed ^= seed << 17;
            seed
        };
        for _ in 0..20000 {
            let mut list = Vec::new();
            for _ in 0..next() % 8 {
                list.extend_from_slice(PIECES[(next() % PIECES.len() as u64) as usize]);
            }
            let (mut enabled, mut disabled) = (0, 0);
            tty_parse_features(&list, b":,", &mut enabled, Some(&mut disabled));
            // A feature that is off is never on.
            assert_eq!(enabled & disabled, 0, "{list:?}");
            _ = tty_get_features(enabled);
        }
    }

    #[test]
    fn foot_has_extended_keys() {
        let features = default_features("foot");
        for f in [
            "256",
            "RGB",
            "ccolour",
            "cstyle",
            "extkeys",
            "usstyle",
            "sync",
            "osc7",
            "hyperlinks",
        ] {
            assert!(features.split(',').any(|x| x == f), "{f} not in {features}");
        }
    }

    #[test]
    fn wezterm_features() {
        let features = default_features("WezTerm");
        for f in [
            "256",
            "RGB",
            "clipboard",
            "mouse",
            "title",
            "ccolour",
            "cstyle",
            "extkeys",
            "focus",
            "hyperlinks",
            "overline",
            "sync",
            "usstyle",
        ] {
            assert!(features.split(',').any(|x| x == f), "{f} not in {features}");
        }
        // The margins of WezTerm do not work.
        assert!(
            !features.split(',').any(|x| x == "margins"),
            "margins in {features}"
        );
    }

    #[test]
    fn ghostty_features() {
        let features = default_features("ghostty");
        for f in [
            "256",
            "RGB",
            "clipboard",
            "mouse",
            "title",
            "ccolour",
            "cstyle",
            "extkeys",
            "focus",
            "margins",
            "overline",
            "hyperlinks",
            "osc7",
            "sync",
            "usstyle",
            "progressbar",
        ] {
            assert!(features.split(',').any(|x| x == f), "{f} not in {features}");
        }
    }

    #[test]
    fn rio_features() {
        let features = default_features("Rio");
        for f in [
            "256",
            "RGB",
            "clipboard",
            "mouse",
            "title",
            "ccolour",
            "cstyle",
            "focus",
            "overline",
            "hyperlinks",
            "osc7",
            "sync",
            "usstyle",
            "progressbar",
        ] {
            assert!(features.split(',').any(|x| x == f), "{f} not in {features}");
        }
        assert!(
            !features.split(',').any(|x| x == "extkeys"),
            "extkeys in {features}"
        );
    }

    // The whole table of tty-features.c of tmux, in the order of the feature list.
    #[test]
    fn every_terminal_has_the_features_of_tmux() {
        let table = [
            (
                "mintty",
                "256,appesc,bpaste,ccolour,clipboard,cstyle,ecmasgr,extkeys,margins,mouse,overline,RGB,strikethrough,title,usstyle",
            ),
            (
                "tmux",
                "256,bpaste,ccolour,clipboard,cstyle,ecmasgr,extkeys,focus,hyperlinks,mouse,overline,progressbar,RGB,strikethrough,title,usstyle",
            ),
            (
                "rxvt-unicode",
                "256,bpaste,ccolour,cstyle,ignorefkeys,mouse,title",
            ),
            (
                "iTerm2",
                "256,bpaste,clipboard,cstyle,ecmasgr,extkeys,hyperlinks,margins,mouse,osc7,pointer,progressbar,RGB,strikethrough,sync,title,usstyle",
            ),
            (
                "foot",
                "256,bpaste,ccolour,clipboard,cstyle,ecmasgr,extkeys,hyperlinks,mouse,osc7,pointer,RGB,strikethrough,sync,title,usstyle",
            ),
            (
                "WezTerm",
                "256,bpaste,ccolour,clipboard,cstyle,ecmasgr,extkeys,focus,hyperlinks,imagescroll,mouse,overline,RGB,sixel,strikethrough,sync,title,usstyle",
            ),
            (
                "ghostty",
                "256,bpaste,ccolour,clipboard,cstyle,ecmasgr,extkeys,focus,hyperlinks,imagescroll,kittygraphics,margins,mouse,osc7,overline,progressbar,RGB,strikethrough,sync,title,usstyle",
            ),
            (
                "kitty",
                "256,bpaste,ccolour,clipboard,cstyle,ecmasgr,extkeys,focus,hyperlinks,imagescroll,kittygraphics,mouse,osc7,pointer,progressbar,RGB,strikethrough,sync,title,usstyle",
            ),
            (
                "Rio",
                "256,bpaste,ccolour,clipboard,cstyle,ecmasgr,focus,hyperlinks,mouse,osc7,overline,progressbar,RGB,strikethrough,sync,title,usstyle",
            ),
            (
                "XTerm",
                "256,bpaste,ccolour,clipboard,cstyle,ecmasgr,extkeys,focus,mouse,pointer,RGB,strikethrough,title",
            ),
        ];
        for (name, features) in table {
            assert_eq!(default_features(name), features, "{name}");
        }
    }

    // A nested tmux asks the outer one for extended keys.
    #[test]
    fn tmux_has_extended_keys() {
        let features = default_features("tmux");
        for f in ["256", "RGB", "extkeys", "focus", "hyperlinks"] {
            assert!(features.split(',').any(|x| x == f), "{f} not in {features}");
        }
    }
}
