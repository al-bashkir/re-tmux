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
use crate::*;

unsafe impl Sync for tty_feature {}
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
    "Setulc=\\E[58::2::%p1%{65536}%/%d::%p1%{256}%/%{255}%&%d::%p1%{255}%&%d%;m",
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

/// Terminal supports the OSC 9;4 progress bar.
static TTY_FEATURE_PROGRESSBAR_CAPABILITIES: &[&str] = &["Spb=\\E]9;4;%p1%d;%p2%d\\E\\\\"];
static TTY_FEATURE_PROGRESSBAR: tty_feature = tty_feature::new(
    "progressbar",
    TTY_FEATURE_PROGRESSBAR_CAPABILITIES,
    term_flags::empty(),
);

/// Terminal supports UTF-8.
static TTY_FEATURE_UTF8: tty_feature = tty_feature::new("utf8", &[], term_flags::empty());

/// Available terminal features.
static TTY_FEATURES: [&tty_feature; 23] = [
    &TTY_FEATURE_256,
    &TTY_FEATURE_APPESC,
    &TTY_FEATURE_BPASTE,
    &TTY_FEATURE_CCOLOUR,
    &TTY_FEATURE_CLIPBOARD,
    &TTY_FEATURE_HYPERLINKS,
    &TTY_FEATURE_CSTYLE,
    &TTY_FEATURE_EXTKEYS,
    &TTY_FEATURE_FOCUS,
    &TTY_FEATURE_IGNOREFKEYS,
    &TTY_FEATURE_MARGINS,
    &TTY_FEATURE_MOUSE,
    &TTY_FEATURE_OSC7,
    &TTY_FEATURE_OVERLINE,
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

/// Parse features for a client.
pub unsafe fn tty_parse_client_features(c: *mut client, s: &str, sep: *const u8) {
    unsafe {
        tty_parse_features(
            s,
            sep,
            &raw mut (*c).term_features,
            &raw mut (*c).term_nofeatures,
        );
    }
}

/// Parse a features list: a name ending in `@` is removed from `enabled` and added to
/// `disabled` (when there is one); a feature in `disabled` is not added.
pub unsafe fn tty_parse_features(s: &str, sep: *const u8, enabled: *mut i32, disabled: *mut i32) {
    unsafe {
        log_debug!("adding terminal features {}", s);

        let copy = xstrdup__(s);
        let mut loop_ = copy;
        let mut next;

        while {
            next = strsep(&raw mut loop_, sep);
            !next.is_null()
        } {
            let remove = *next != b'\0' && *next.add(strlen(next) - 1) == b'@';
            if remove {
                *next.add(strlen(next) - 1) = b'\0';
            }
            let Some(i) = TTY_FEATURES
                .iter()
                .position(|tf| libc::strcaseeq_(next, tf.name))
            else {
                log_debug!("unknown terminal feature: {}", _s(next));
                break;
            };

            let tf = TTY_FEATURES[i];
            if remove {
                log_debug!("removing terminal feature: {}", tf.name);
                *enabled &= !(1 << i);
                if !disabled.is_null() {
                    *disabled |= 1 << i;
                }
                continue;
            }
            if !disabled.is_null() && *disabled & (1 << i) != 0 {
                continue;
            }
            if !(*enabled) & (1 << i) != 0 {
                log_debug!("adding terminal feature: {}", tf.name);
                (*enabled) |= 1 << i;
            }
        }
        free_(copy);
    }
}

pub unsafe fn tty_get_features(feat: i32) -> *const u8 {
    static mut S_BUF: [MaybeUninit<u8>; 512] = [MaybeUninit::uninit(); 512];
    unsafe {
        let s: *mut u8 = (&raw mut S_BUF).cast();
        // const struct tty_feature *tf;

        *s = b'\0';
        for (i, tf) in TTY_FEATURES.iter().copied().enumerate() {
            if (!feat & (1 << i)) != 0 {
                continue;
            }

            strlcat_(s, tf.name, 512);
            strlcat_(s, ",", 512);
        }
        if *s != b'\0' {
            *s.add(strlen(s) - 1) = b'\0';
        }

        s
    }
}

/// Does the terminal have the feature `name`: either the feature flag is set, or all the
/// capabilities of the feature are there. An unknown name is not present (C compares with the
/// last feature in that case, because it tests `tf == NULL` after a loop that sets `tf` each time).
pub unsafe fn tty_feature_present(term: *mut tty_term, name: &str) -> bool {
    unsafe {
        if name == "utf8" {
            return (*(*(*term).tty).client).flags.intersects(client_flag::UTF8);
        }

        let Some((i, tf)) = TTY_FEATURES
            .iter()
            .copied()
            .enumerate()
            .find(|(_, tf)| tf.name == name)
        else {
            return false;
        };

        if (*term).applied_features & (1 << i) != 0 {
            return true;
        }

        // We don't just have the feature flag set. Check if the capabilities supported by the
        // client are actually set instead.
        if tf.capabilities.is_empty() || name == "ignorefkeys" {
            return false;
        }
        if !tf.flags.is_empty() && !(*term).flags.contains(tf.flags) {
            return false;
        }
        tf.capabilities.iter().all(|capability| {
            let capability = capability.split('=').next().unwrap_or_default();
            tty_term_has_name(term, capability)
        })
    }
}

pub unsafe fn tty_apply_features(term: *mut tty_term) -> bool {
    unsafe {
        let c = (*(*term).tty).client;
        let feat = (*c).term_features & !(*c).term_nofeatures;
        if feat == 0 {
            return false;
        }
        log_debug!("applying terminal features: {}", _s(tty_get_features(feat)));

        for (i, tf) in TTY_FEATURES.iter().copied().enumerate() {
            if ((*term).applied_features & (1 << i) != 0) || (!feat & (1 << i)) != 0 {
                continue;
            }

            log_debug!("applying terminal feature: {}", tf.name);
            for capability in tf.capabilities {
                log_debug!("adding capability: {}", capability);
                tty_term_apply(term, capability, 1, tf.flags);
            }
            (*term).flags |= tf.flags & !term_flags::TERM_NOREPLACE;
            if std::ptr::eq(tf, &TTY_FEATURE_UTF8) {
                (*c).flags |= client_flag::UTF8;
            }
        }
        if ((*term).applied_features | feat) == (*term).applied_features {
            return false;
        }
        (*term).applied_features |= feat;
    }

    true
}

pub unsafe fn tty_default_features(c: *mut client, name: *const u8, version: u32) {
    struct entry {
        name: &'static CStr,
        version: u32,
        features: &'static str,
    }
    macro_rules! TTY_FEATURES_BASE_MODERN_XTERM {
        () => {
            "256,RGB,bpaste,clipboard,mouse,strikethrough,title"
        };
    }

    // TODO note version isn't init in the C code
    #[rustfmt::skip]
    static TABLE: &[entry] = &[
        entry { name: c"mintty", features: concat!( TTY_FEATURES_BASE_MODERN_XTERM!(), ",appesc,ccolour,cstyle,extkeys,margins,overline,usstyle"), version: 0, },
        entry { name: c"tmux", features: concat!( TTY_FEATURES_BASE_MODERN_XTERM!(), ",ccolour,cstyle,extkeys,focus,overline,usstyle,hyperlinks,progressbar"), version: 0, },
        entry { name: c"rxvt-unicode", features: "256,bpaste,ccolour,cstyle,mouse,title,ignorefkeys", version: 0, },
        entry { name: c"iTerm2", features: concat!( TTY_FEATURES_BASE_MODERN_XTERM!(), ",cstyle,extkeys,margins,usstyle,sync,osc7,hyperlinks,progressbar"), version: 0, },
        entry { name: c"foot", features: concat!( TTY_FEATURES_BASE_MODERN_XTERM!(), ",ccolour,cstyle,extkeys,usstyle,sync,osc7,hyperlinks"), version: 0, },
        entry { name: c"WezTerm", features: concat!( TTY_FEATURES_BASE_MODERN_XTERM!(), ",ccolour,cstyle,extkeys,focus,hyperlinks,margins,usstyle"), version: 0, },
        entry { name: c"ghostty", features: concat!( TTY_FEATURES_BASE_MODERN_XTERM!(), ",ccolour,cstyle,extkeys,focus,margins,overline,hyperlinks,osc7,sync,usstyle,progressbar"), version: 0, },
        entry { name: c"Rio", features: concat!( TTY_FEATURES_BASE_MODERN_XTERM!(), ",ccolour,cstyle,focus,overline,hyperlinks,osc7,sync,usstyle,progressbar"), version: 0, },
        // xterm also supports DECSLRM and DECFRA, but they can be
        // disabled so not set it here - they will be added if
        // secondary DA shows VT420.
        entry { name: c"XTerm", features: concat!(TTY_FEATURES_BASE_MODERN_XTERM!(), ",ccolour,cstyle,extkeys,focus"), version: 0, },
    ];

    unsafe {
        for e in TABLE {
            if libc::strcmp(e.name.as_ptr().cast(), name) != 0 {
                continue;
            }
            if version != 0 && version < e.version {
                continue;
            }
            tty_parse_client_features(c, e.features, c!(","));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // tty_get_features writes a static buffer: one test at a time.
    static LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());

    fn default_features(name: &str) -> String {
        let _lock = LOCK
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let name = std::ffi::CString::new(name).unwrap();
        // SAFETY: a zeroed client has no features; name is a NUL-terminated string.
        unsafe {
            let mut c: client = zeroed();
            tty_default_features(&raw mut c, name.as_ptr().cast(), 0);
            _s(tty_get_features(c.term_features)).to_string()
        }
    }

    fn parse(sep: &CStr, lists: &[&str]) -> (String, String) {
        let _lock = LOCK
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        // SAFETY: a zeroed client has no features; sep is a NUL-terminated string.
        unsafe {
            let mut c: client = zeroed();
            for list in lists {
                tty_parse_client_features(&raw mut c, list, sep.as_ptr().cast());
            }
            (
                _s(tty_get_features(c.term_features)).to_string(),
                _s(tty_get_features(c.term_nofeatures)).to_string(),
            )
        }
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
        let _lock = LOCK
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let mut feat = 0;
        // SAFETY: feat is a valid int and the strings are NUL-terminated.
        unsafe {
            tty_parse_features("mouse,sync", c!(","), &raw mut feat, null_mut());
            tty_parse_features("sync@,title", c!(","), &raw mut feat, null_mut());
            assert_eq!(_s(tty_get_features(feat)).to_string(), "mouse,title");
            tty_parse_features("sync", c!(","), &raw mut feat, null_mut());
            assert_eq!(_s(tty_get_features(feat)).to_string(), "mouse,sync,title");
        }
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
        let _lock = LOCK
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        // SAFETY: the result is a C string in a static buffer, copied under the lock.
        unsafe {
            assert_eq!(_s(tty_get_features(0)).to_string(), "");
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
            "margins",
            "usstyle",
        ] {
            assert!(features.split(',').any(|x| x == f), "{f} not in {features}");
        }
        // No overline in the list of WezTerm.
        assert!(
            !features.split(',').any(|x| x == "overline"),
            "overline in {features}"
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

    // A nested tmux asks the outer one for extended keys.
    #[test]
    fn tmux_has_extended_keys() {
        let features = default_features("tmux");
        for f in ["256", "RGB", "extkeys", "focus", "hyperlinks"] {
            assert!(features.split(',').any(|x| x == f), "{f} not in {features}");
        }
    }
}
