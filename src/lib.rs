// Copyright (c) 2007 Nicholas Marriott <nicholas.marriott@gmail.com>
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
#![expect(rustdoc::broken_intra_doc_links, reason = "github markdown callout")]
#![cfg_attr(doc, doc = include_str!("../README.md"))]
#![cfg_attr(
    fuzzing,
    allow(
        private_interfaces,
        reason = "we use the fuzzing config flag to mark modules public which otherwise wouldn't be in order to fuzz internal implementations"
    )
)]
#![allow(
    non_camel_case_types,
    reason = "this lint is here instead of in Cargo.toml because of a bug in rust analyzer"
)]

mod libc;
pub(crate) use crate::libc::errno;
pub(crate) use crate::libc::*;
pub(crate) use crate::libc::{c_eprintln, c_println};
pub(crate) use crate::libc::{free_, memcpy__, streq_};

// libevent2
mod event_;
use terminfo_lean::expand::ExpandContext;

use crate::event_::*;

macro_rules! cfg_pub_mods {
    ($( mod $mod_name:ident; )*) => {
        $(
            #[cfg(fuzzing)]
            pub mod $mod_name;

            #[cfg(not(fuzzing))]
            mod $mod_name;
        )*
    };
}

cfg_pub_mods! {
    mod agent_detect;
    mod agent_setup;
    mod agent_place;
    mod agent_sidebar;
    mod agents;
    mod alerts;
    mod arguments;
    mod attributes;
    mod bar;
    mod bar_data;
    mod bar_plugin;
    mod bar_tools;
    mod bitstr;
    mod cfg_;
    mod client_;
    mod cmd_;
    mod cmd_parse;
    mod colour;
    mod compat;
    mod control;
    mod control_notify;
    mod control_state;
    mod environ_;
    mod events;
    mod events_payload;
    mod file;
    mod format;
    mod format_draw_;
    mod fuzzy;
    mod grid_;
    mod grid_reader_;
    mod grid_view;
    mod hooks;
    mod hyperlinks_;
    mod input;
    mod input_keys;
    mod job_;
    mod json;
    mod key_bindings_;
    mod key_string;
    mod keycode;
    mod layout;
    mod layout_custom;
    mod layout_json;
    mod layout_ops;
    mod layout_set;
    mod layout_size;
    mod layout_tree;
    mod menu_;
    mod mode_editor;
    mod mode_tree;
    mod monitor;
    mod names;
    mod options_;
    mod options_table;
    mod osdep;
    mod paste;
    mod persist;
    mod persist_saves;
    mod persist_state;
    mod popup;
    mod proc;
    mod prompt_;
    mod prompt_history;
    mod rb_index;
    mod regsub;
    mod resize;
    mod screen_;
    mod screen_redraw;
    mod screen_write;
    mod server;
    mod server_acl;
    mod server_client;
    mod server_fn;
    mod server_state;
    mod session_;
    mod sort;
    mod spawn;
    mod status;
    mod style_;
    mod sys;
    mod tmux;
    mod tmux_protocol;
    mod tty_;
    mod tty_acs;
    mod tty_draw;
    mod tty_features;
    mod tty_keys;
    mod tty_term_;
    mod utf8;
    mod utf8_combined;
    mod window_;
    mod window_border;
    mod window_buffer;
    mod window_client;
    mod window_clock;
    mod window_copy;
    mod window_customize;
    mod window_panes_;
    mod window_switch;
    mod window_tree;
    mod window_visible;
    mod xmalloc;
}

#[macro_use] // log_debug
mod log;
use std::{
    borrow::Cow,
    cmp,
    collections::VecDeque,
    ffi::{
        CStr, CString, c_int, c_long, c_longlong, c_short, c_uchar, c_uint, c_ulonglong, c_void,
    },
    mem::{MaybeUninit, size_of, zeroed},
    ptr::{NonNull, null, null_mut},
    sync::{
        Mutex,
        atomic::{self, AtomicBool, AtomicU32, AtomicU64},
    },
};

use crate::log::*;
pub use crate::tmux::tmux_main;
use crate::{
    agent_detect::*,
    agent_place::*,
    agent_sidebar::*,
    agents::*,
    alerts::*,
    arguments::*,
    attributes::*,
    bar::*,
    bar_data::*,
    bar_plugin::*,
    bar_tools::*,
    bitstr::*,
    cfg_::*,
    client_::*,
    cmd_::{
        cmd_find::*,
        cmd_queue::*,
        cmd_wait_for::{cmd_wait_for_client_lost, cmd_wait_for_flush},
        *,
    },
    cmd_parse::*,
    colour::*,
    compat::*,
    control::{control_write, *},
    control_notify::*,
    control_state::*,
    environ_::*,
    events::*,
    events_payload::*,
    file::*,
    format::*,
    format_draw_::*,
    fuzzy::*,
    grid_::*,
    grid_view::*,
    hooks::*,
    hyperlinks_::*,
    input::*,
    input_keys::*,
    job_::*,
    json::*,
    key_bindings_::*,
    key_string::*,
    keycode::*,
    layout::*,
    layout_custom::*,
    layout_json::*,
    layout_set::*,
    layout_size::*,
    layout_tree::*,
    menu_::*,
    mode_editor::ModeEditor,
    mode_tree::*,
    monitor::*,
    names::*,
    options_::options,
    options_table::*,
    osdep::*,
    paste::*,
    persist::*,
    popup::*,
    proc::*,
    prompt_::*,
    prompt_history::*,
    rb_index::RbIndex,
    regsub::regsub,
    resize::*,
    screen_::*,
    screen_redraw::*,
    screen_write::*,
    server::*,
    server_acl::*,
    server_client::*,
    server_fn::*,
    server_state::*,
    session_::*,
    sort::*,
    spawn::*,
    status::*,
    style_::*,
    tmux::*,
    tmux_protocol::*,
    tty_::*,
    tty_acs::*,
    tty_draw::*,
    tty_features::*,
    tty_keys::*,
    tty_term_::*,
    utf8::*,
    utf8_combined::*,
    window_::*,
    window_border::*,
    window_buffer::{BufferMode, WINDOW_BUFFER_MODE},
    window_client::{ClientMode, WINDOW_CLIENT_MODE, window_client_how_many},
    window_clock::{ClockMode, WINDOW_CLOCK_MODE, WINDOW_CLOCK_TABLE},
    window_copy::{window_copy_add, *},
    window_customize::{CustomizeMode, WINDOW_CUSTOMIZE_MODE},
    window_panes_::{PanesMode, WINDOW_PANES_MODE},
    window_switch::{SwitchMode, WINDOW_SWITCH_MODE, window_switch_zoom},
    window_tree::{TreeMode, WINDOW_TREE_MODE},
    window_visible::*,
    xmalloc::*,
};

#[cfg(feature = "sixel")]
mod image_;
#[cfg(feature = "sixel")]
mod image_sixel;
#[cfg(feature = "sixel")]
use image_::{ImageId, ImageList};
#[cfg(feature = "sixel")]
use image_sixel::sixel_image;

#[cfg(feature = "utempter")]
mod utempter;

macro_rules! env_or {
    ($key:literal, $default:expr) => {
        match std::option_env!($key) {
            Some(value) => value,
            None => $default,
        }
    };
}
// The tmux version retmux matches (not the crate version): plugins and scripts check it.
const TMUX_VERSION: &str = env_or!("TMUX_VERSION", "3.8");
const TMUX_CONF: &str = env_or!(
    "TMUX_CONF",
    "/etc/tmux.conf:~/.tmux.conf:$XDG_CONFIG_HOME/tmux/tmux.conf:~/.config/tmux/tmux.conf"
);
/// The configuration files that only retmux reads, after `TMUX_CONF` (not with `-f`).
const RETMUX_CONF: &str = env_or!(
    "RETMUX_CONF",
    "/etc/retmux.conf:~/.retmux.conf:$XDG_CONFIG_HOME/retmux/retmux.conf:~/.config/retmux/retmux.conf"
);
const TMUX_SOCK: &str = env_or!("TMUX_SOCK", "$TMUX_TMPDIR:/tmp/");
/// Mode bits that must not be set on the socket directory (default o+rwx).
const TMUX_SOCK_PERM: ::libc::mode_t = 7;
/// The default of `default-terminal`: `tmux-256color`, as tmux 3.8 picks on a host with that
/// terminfo entry. A build for a host without it sets `TMUX_TERM` (C: `configure --with-TERM`).
const TMUX_TERM: &str = env_or!("TMUX_TERM", "tmux-256color");
/// Whether the mouse option is on by default (tmux builds with `TMUX_MOUSE=1`).
const TMUX_MOUSE: i64 = 1;
const TMUX_LOCK_CMD: &str = env_or!("TMUX_LOCK_CMD", "lock -np");

// /usr/include/paths.h
const _PATH_TTY: *const u8 = c!("/dev/tty");
const _PATH_BSHELL: *const u8 = c!("/bin/sh");
const _PATH_BSHELL_STR: &str = "/bin/sh";
const _PATH_DEFPATH: *const u8 = c!("/usr/bin:/bin");
const _PATH_DEVNULL: *const u8 = c!("/dev/null");
const _PATH_VI: &str = "/usr/bin/vi";
const TTY_NAME_MAX: usize = 32;

#[inline]
const fn transmute_ptr<T>(value: Option<NonNull<T>>) -> *mut T {
    match value {
        Some(ptr) => ptr.as_ptr(),
        None => null_mut(),
    }
}

#[inline]
const unsafe fn ptr_to_ref<'a, T>(value: *const T) -> Option<&'a T> {
    unsafe { if value.is_null() { None } else { Some(&*value) } }
}

#[inline]
const unsafe fn ptr_to_mut_ref<'a, T>(value: *mut T) -> Option<&'a mut T> {
    unsafe {
        if value.is_null() {
            None
        } else {
            Some(&mut *value)
        }
    }
}

/// Minimum and maximum layout cell size, NOT including border lines.
const PANE_MINIMUM: u32 = 1;
const PANE_MAXIMUM: u32 = 10_000;

/// Automatic name refresh interval, in microseconds. Must be < 1 second.
const NAME_INTERVAL: libc::suseconds_t = 500000;

/// Visual option values
#[repr(i32)]
#[derive(Copy, Clone, Eq, PartialEq, num_enum::TryFromPrimitive)]
enum visual_option {
    VISUAL_OFF,
    VISUAL_ON,
    VISUAL_BOTH,
}

/// A single key: ASCII, Unicode, a user key, a function key or a mouse key,
/// with modifiers and flags. The bit layout is in `keycode.rs`.
type key_code = core::ffi::c_ulonglong;

// skipped C0 control characters

// C0 control characters
#[repr(u64)]
#[derive(Copy, Clone)]
enum c0 {
    C0_NUL,
    C0_SOH,
    C0_STX,
    C0_ETX,
    C0_EOT,
    C0_ENQ,
    C0_ASC,
    C0_BEL,
    C0_BS,
    C0_HT,
    C0_LF,
    C0_VT,
    C0_FF,
    C0_CR,
    C0_SO,
    C0_SI,
    C0_DLE,
    C0_DC1,
    C0_DC2,
    C0_DC3,
    C0_DC4,
    C0_NAK,
    C0_SYN,
    C0_ETB,
    C0_CAN,
    C0_EM,
    C0_SUB,
    C0_ESC,
    C0_FS,
    C0_GS,
    C0_RS,
    C0_US,
}

/// Termcap codes.
#[repr(u32)]
#[derive(Copy, Clone, num_enum::TryFromPrimitive)]
enum tty_code_code {
    TTYC_ACSC,
    TTYC_AM,
    TTYC_AX,
    TTYC_BCE,
    TTYC_BEL,
    TTYC_BIDI,
    TTYC_BLINK,
    TTYC_BOLD,
    TTYC_CIVIS,
    TTYC_CLEAR,
    TTYC_CLMG,
    TTYC_CMG,
    TTYC_CNORM,
    TTYC_COLORS,
    TTYC_CR,
    TTYC_CS,
    TTYC_CSR,
    TTYC_CUB,
    TTYC_CUB1,
    TTYC_CUD,
    TTYC_CUD1,
    TTYC_CUF,
    TTYC_CUF1,
    TTYC_CUP,
    TTYC_CUU,
    TTYC_CUU1,
    TTYC_CVVIS,
    TTYC_DCH,
    TTYC_DCH1,
    TTYC_DIM,
    TTYC_DL,
    TTYC_DL1,
    TTYC_DSBP,
    TTYC_DSEKS,
    TTYC_DSESC,
    TTYC_DSFCS,
    TTYC_DSMG,
    TTYC_E3,
    TTYC_ECH,
    TTYC_ED,
    TTYC_EL,
    TTYC_EL1,
    TTYC_ENACS,
    TTYC_ENBP,
    TTYC_ENEKS,
    TTYC_ENESC,
    TTYC_ENFCS,
    TTYC_ENMG,
    TTYC_FSL,
    TTYC_HLS,
    TTYC_HOME,
    TTYC_HPA,
    TTYC_ICH,
    TTYC_ICH1,
    TTYC_IL,
    TTYC_IL1,
    TTYC_IND,
    TTYC_INDN,
    TTYC_INVIS,
    TTYC_KCBT,
    TTYC_KCUB1,
    TTYC_KCUD1,
    TTYC_KCUF1,
    TTYC_KCUU1,
    TTYC_KDC2,
    TTYC_KDC3,
    TTYC_KDC4,
    TTYC_KDC5,
    TTYC_KDC6,
    TTYC_KDC7,
    TTYC_KDCH1,
    TTYC_KDN2,
    TTYC_KDN3,
    TTYC_KDN4,
    TTYC_KDN5,
    TTYC_KDN6,
    TTYC_KDN7,
    TTYC_KEND,
    TTYC_KEND2,
    TTYC_KEND3,
    TTYC_KEND4,
    TTYC_KEND5,
    TTYC_KEND6,
    TTYC_KEND7,
    TTYC_KF1,
    TTYC_KF10,
    TTYC_KF11,
    TTYC_KF12,
    TTYC_KF13,
    TTYC_KF14,
    TTYC_KF15,
    TTYC_KF16,
    TTYC_KF17,
    TTYC_KF18,
    TTYC_KF19,
    TTYC_KF2,
    TTYC_KF20,
    TTYC_KF21,
    TTYC_KF22,
    TTYC_KF23,
    TTYC_KF24,
    TTYC_KF25,
    TTYC_KF26,
    TTYC_KF27,
    TTYC_KF28,
    TTYC_KF29,
    TTYC_KF3,
    TTYC_KF30,
    TTYC_KF31,
    TTYC_KF32,
    TTYC_KF33,
    TTYC_KF34,
    TTYC_KF35,
    TTYC_KF36,
    TTYC_KF37,
    TTYC_KF38,
    TTYC_KF39,
    TTYC_KF4,
    TTYC_KF40,
    TTYC_KF41,
    TTYC_KF42,
    TTYC_KF43,
    TTYC_KF44,
    TTYC_KF45,
    TTYC_KF46,
    TTYC_KF47,
    TTYC_KF48,
    TTYC_KF49,
    TTYC_KF5,
    TTYC_KF50,
    TTYC_KF51,
    TTYC_KF52,
    TTYC_KF53,
    TTYC_KF54,
    TTYC_KF55,
    TTYC_KF56,
    TTYC_KF57,
    TTYC_KF58,
    TTYC_KF59,
    TTYC_KF6,
    TTYC_KF60,
    TTYC_KF61,
    TTYC_KF62,
    TTYC_KF63,
    TTYC_KF7,
    TTYC_KF8,
    TTYC_KF9,
    TTYC_KHOM2,
    TTYC_KHOM3,
    TTYC_KHOM4,
    TTYC_KHOM5,
    TTYC_KHOM6,
    TTYC_KHOM7,
    TTYC_KHOME,
    TTYC_KIC2,
    TTYC_KIC3,
    TTYC_KIC4,
    TTYC_KIC5,
    TTYC_KIC6,
    TTYC_KIC7,
    TTYC_KICH1,
    TTYC_KIND,
    TTYC_KLFT2,
    TTYC_KLFT3,
    TTYC_KLFT4,
    TTYC_KLFT5,
    TTYC_KLFT6,
    TTYC_KLFT7,
    TTYC_KMOUS,
    TTYC_KNP,
    TTYC_KNXT2,
    TTYC_KNXT3,
    TTYC_KNXT4,
    TTYC_KNXT5,
    TTYC_KNXT6,
    TTYC_KNXT7,
    TTYC_KPP,
    TTYC_KPRV2,
    TTYC_KPRV3,
    TTYC_KPRV4,
    TTYC_KPRV5,
    TTYC_KPRV6,
    TTYC_KPRV7,
    TTYC_KRI,
    TTYC_KRIT2,
    TTYC_KRIT3,
    TTYC_KRIT4,
    TTYC_KRIT5,
    TTYC_KRIT6,
    TTYC_KRIT7,
    TTYC_KUP2,
    TTYC_KUP3,
    TTYC_KUP4,
    TTYC_KUP5,
    TTYC_KUP6,
    TTYC_KUP7,
    TTYC_MS,
    TTYC_NOBR,
    TTYC_OL,
    TTYC_OP,
    TTYC_RECT,
    TTYC_REV,
    TTYC_RGB,
    TTYC_RI,
    TTYC_RIN,
    TTYC_RMACS,
    TTYC_RMCUP,
    TTYC_RMKX,
    TTYC_SE,
    TTYC_SETAB,
    TTYC_SETAF,
    TTYC_SETAL,
    TTYC_SETRGBB,
    TTYC_SETRGBF,
    TTYC_SETULC,
    TTYC_SETULC1,
    TTYC_SGR0,
    TTYC_SITM,
    TTYC_SMACS,
    TTYC_SMCUP,
    TTYC_SMKX,
    TTYC_SMOL,
    TTYC_SMSO,
    TTYC_SMUL,
    TTYC_SMULX,
    TTYC_SMXX,
    TTYC_SPB,
    TTYC_SXL,
    TTYC_SS,
    TTYC_SWD,
    TTYC_SYNC,
    TTYC_TC,
    TTYC_TSL,
    TTYC_U8,
    TTYC_VPA,
    TTYC_XT,
}

const WHITESPACE: &[u8] = b"\t ";

#[repr(i32)]
#[derive(Copy, Clone, Eq, PartialEq, num_enum::TryFromPrimitive)]
enum modekey {
    MODEKEY_EMACS = 0,
    MODEKEY_VI = 1,
}

bitflags::bitflags! {
    /// Grid flags.
    #[repr(transparent)]
    #[derive(Copy, Clone, Eq, PartialEq)]
    struct mode_flag : i32 {
        const MODE_CURSOR = 0x1;
        const MODE_INSERT = 0x2;
        const MODE_KCURSOR = 0x4;
        const MODE_KKEYPAD = 0x8;
        const MODE_WRAP = 0x10;
        const MODE_MOUSE_STANDARD = 0x20;
        const MODE_MOUSE_BUTTON = 0x40;
        const MODE_CURSOR_BLINKING = 0x80;
        const MODE_MOUSE_UTF8 = 0x100;
        const MODE_MOUSE_SGR = 0x200;
        const MODE_BRACKETPASTE = 0x400;
        const MODE_FOCUSON = 0x800;
        const MODE_MOUSE_ALL = 0x1000;
        const MODE_ORIGIN = 0x2000;
        const MODE_CRLF = 0x4000;
        const MODE_KEYS_EXTENDED = 0x8000;
        const MODE_CURSOR_VERY_VISIBLE = 0x10000;
        const MODE_CURSOR_BLINKING_SET = 0x20000;
        const MODE_KEYS_EXTENDED_2 = 0x40000;
        const MODE_THEME_UPDATES = 0x80000;
        const MODE_SYNC = 0x100000;
    }
}

#[expect(dead_code)]
const ALL_MODES: i32 = 0xffffff;
const ALL_MOUSE_MODES: mode_flag = mode_flag::MODE_MOUSE_STANDARD
    .union(mode_flag::MODE_MOUSE_BUTTON)
    .union(mode_flag::MODE_MOUSE_ALL);
const MOTION_MOUSE_MODES: mode_flag = mode_flag::MODE_MOUSE_BUTTON.union(mode_flag::MODE_MOUSE_ALL);
const CURSOR_MODES: mode_flag = mode_flag::MODE_CURSOR
    .union(mode_flag::MODE_CURSOR_BLINKING)
    .union(mode_flag::MODE_CURSOR_VERY_VISIBLE);
const EXTENDED_KEY_MODES: mode_flag =
    mode_flag::MODE_KEYS_EXTENDED.union(mode_flag::MODE_KEYS_EXTENDED_2);

// Mouse protocol constants.
const MOUSE_PARAM_MAX: u32 = 0xff;
const MOUSE_PARAM_UTF8_MAX: u32 = 0x7ff;
const MOUSE_PARAM_BTN_OFF: u32 = 0x20;
const MOUSE_PARAM_POS_OFF: u32 = 0x21;

// Colour flags.
const COLOUR_FLAG_256: i32 = 0x01000000;
const COLOUR_FLAG_RGB: i32 = 0x02000000;
const COLOUR_FLAG_THEME: i32 = 0x04000000;

/// The number of theme colours: black, white, light grey, dark grey, green, yellow, red, blue, cyan
/// and magenta (the index of a colour with `COLOUR_FLAG_THEME`).
const COLOUR_THEME_COUNT: usize = 10;

/// The index of the theme colour light grey.
const COLOUR_THEME_LIGHT_GREY: i32 = 2;

/// The index of the theme colour green.
const COLOUR_THEME_GREEN: i32 = 4;

/// The index of the theme colour yellow.
const COLOUR_THEME_YELLOW: i32 = 5;

/// The index of the theme colour red.
const COLOUR_THEME_RED: i32 = 6;

/// The index of the theme colour cyan.
const COLOUR_THEME_CYAN: i32 = 8;

/// Special colours.
#[expect(non_snake_case)]
#[inline]
fn COLOUR_DEFAULT(c: i32) -> bool {
    c == 8 || c == 9
}

// Grid attributes. Anything above 0xff is stored in an extended cell.
bitflags::bitflags! {
    /// Grid flags.
    #[repr(transparent)]
    #[derive(Copy, Clone, Eq, PartialEq)]
    struct grid_attr : u16 {
        const GRID_ATTR_BRIGHT = 0x1;
        const GRID_ATTR_DIM = 0x2;
        const GRID_ATTR_UNDERSCORE = 0x4;
        const GRID_ATTR_BLINK = 0x8;
        const GRID_ATTR_REVERSE = 0x10;
        const GRID_ATTR_HIDDEN = 0x20;
        const GRID_ATTR_ITALICS = 0x40;
        const GRID_ATTR_CHARSET = 0x80; // alternative character set
        const GRID_ATTR_STRIKETHROUGH = 0x100;
        const GRID_ATTR_UNDERSCORE_2 = 0x200;
        const GRID_ATTR_UNDERSCORE_3 = 0x400;
        const GRID_ATTR_UNDERSCORE_4 = 0x800;
        const GRID_ATTR_UNDERSCORE_5 = 0x1000;
        const GRID_ATTR_OVERLINE = 0x2000;
        const GRID_ATTR_NOATTR = 0x4000;
    }
}

/// All underscore attributes.
const GRID_ATTR_ALL_UNDERSCORE: grid_attr = grid_attr::GRID_ATTR_UNDERSCORE
    .union(grid_attr::GRID_ATTR_UNDERSCORE_2)
    .union(grid_attr::GRID_ATTR_UNDERSCORE_3)
    .union(grid_attr::GRID_ATTR_UNDERSCORE_4)
    .union(grid_attr::GRID_ATTR_UNDERSCORE_5);

bitflags::bitflags! {
    /// Grid flags.
    #[repr(transparent)]
    #[derive(Copy, Clone, Eq, PartialEq)]
    struct grid_flag : u8 {
        const FG256 = 0x1;
        const BG256 = 0x2;
        const PADDING = 0x4;
        const EXTENDED = 0x8;
        const SELECTED = 0x10;
        const NOPALETTE = 0x20;
        const CLEARED = 0x40;
        const TAB = 0x80;
    }
}

bitflags::bitflags! {
    /// Grid line flags.
    #[repr(transparent)]
    #[derive(Copy, Clone, Eq, PartialEq)]
    struct grid_line_flag: u16 {
        const WRAPPED       = 1 << 0; // 0x1
        const EXTENDED      = 1 << 1; // 0x2
        const DEAD          = 1 << 2; // 0x4
        const START_PROMPT  = 1 << 3; // 0x8
        const SECOND_PROMPT = 1 << 4; // 0x10
        const START_COMMAND = 1 << 5; // 0x20
        const START_OUTPUT  = 1 << 6; // 0x40
        const END_OUTPUT    = 1 << 7; // 0x80
        const HYPERLINK     = 1 << 8; // 0x100

        /// All OSC 133 flags.
        const OSC133_FLAGS = Self::START_PROMPT.bits()
            | Self::SECOND_PROMPT.bits()
            | Self::START_COMMAND.bits()
            | Self::START_OUTPUT.bits()
            | Self::END_OUTPUT.bits();
    }
}

bitflags::bitflags! {
    /// Grid string flags.
    #[repr(transparent)]
    #[derive(Copy, Clone, Eq, PartialEq)]
    struct grid_string_flags: i32 {
        const GRID_STRING_WITH_SEQUENCES = 0x1;
        const GRID_STRING_ESCAPE_SEQUENCES = 0x2;
        const GRID_STRING_TRIM_SPACES = 0x4;
        const GRID_STRING_USED_ONLY = 0x8;
        const GRID_STRING_EMPTY_CELLS = 0x10;
    }
}

/// Cell border characters. Border cells are named for the directions they connect to: U for up, D
/// for down, L for left and R for right.
#[repr(i32)]
#[derive(Copy, Clone, Debug, Eq, PartialEq)]
enum cell_type {
    CELL_INSIDE = 0,
    CELL_UD = 1,
    CELL_LR = 2,
    CELL_RD = 3,
    CELL_LD = 4,
    CELL_RU = 5,
    CELL_LU = 6,
    CELL_LRD = 7,
    CELL_LRU = 8,
    CELL_URD = 9,
    CELL_ULD = 10,
    CELL_LRUD = 11,
    CELL_NONE = 12,
}

/// Cell borders.
const CELL_BORDERS: [u8; 13] = *b" xqlkmjwvtun~";
const SIMPLE_BORDERS: [u8; 13] = *b" |-+++++++++.";
const PADDED_BORDERS: [u8; 13] = [b' '; 13];

/// Grid cell data.
#[repr(C)]
#[derive(Copy, Clone)]
struct grid_cell {
    data: utf8_data,
    attr: grid_attr,
    flags: grid_flag,
    fg: i32,
    bg: i32,
    us: i32,
    link: u32,
}

impl grid_cell {
    /// All zero: no character, no attributes, colour 0 (not the default colour, which is 8).
    const ZERO: Self = Self::new(
        utf8_data::new(*b"", 0, 0, 0),
        grid_attr::empty(),
        grid_flag::empty(),
        0,
        0,
        0,
        0,
    );

    const fn new(
        data: utf8_data,
        attr: grid_attr,
        flags: grid_flag,
        fg: i32,
        bg: i32,
        us: i32,
        link: u32,
    ) -> Self {
        Self {
            data,
            attr,
            flags,
            fg,
            bg,
            us,
            link,
        }
    }
}

/// Grid extended cell entry.
#[derive(Copy, Clone, Default)]
#[repr(C, packed)]
struct grid_extd_entry {
    data: utf8_char,
    attr: u16,
    flags: u8,
    fg: i32,
    bg: i32,
    us: i32,
    link: u32,
}

/// A cell in a line. The 4 bytes are the attribute, the foreground colour, the background colour
/// and the byte of the character; for an extended cell they are the offset of its entry in the
/// extended data of the line, as a `u32` in the byte order of the machine (as the union of C).
#[derive(Copy, Clone)]
#[repr(C)]
struct grid_cell_entry {
    bytes: [u8; 4],
    flags: grid_flag,
}

impl grid_cell_entry {
    const fn new(attr: u8, fg: u8, bg: u8, data: u8, flags: grid_flag) -> Self {
        Self {
            bytes: [attr, fg, bg, data],
            flags,
        }
    }

    /// The offset of the extended entry (for a cell with the flag `EXTENDED`).
    fn offset(self) -> u32 {
        u32::from_ne_bytes(self.bytes)
    }

    fn set_offset(&mut self, offset: u32) {
        self.bytes = offset.to_ne_bytes();
    }

    fn attr(self) -> u8 {
        self.bytes[0]
    }

    fn fg(self) -> u8 {
        self.bytes[1]
    }

    fn bg(self) -> u8 {
        self.bytes[2]
    }

    /// The byte of the character.
    fn data(self) -> u8 {
        self.bytes[3]
    }

    fn set_attr(&mut self, attr: u8) {
        self.bytes[0] = attr;
    }

    fn set_fg(&mut self, fg: u8) {
        self.bytes[1] = fg;
    }

    fn set_bg(&mut self, bg: u8) {
        self.bytes[2] = bg;
    }

    fn set_data(&mut self, data: u8) {
        self.bytes[3] = data;
    }
}

/// OSC 133 data for a grid line.
#[derive(Copy, Clone, Default)]
#[repr(C)]
struct osc133_data {
    prompt_col: u16,
    cmd_col: u16,
    out_start_col: u16,
    out_end_col: u16,
    exit_status: u8,
}

const GRID_HISTORY: i32 = 0x1; // scroll lines into history

/// Entire grid of cells.
#[repr(C)]
struct grid {
    flags: i32,

    sx: u32,
    sy: u32,

    hscrolled: u32,
    hsize: u32,
    hlimit: u32,

    /// Counters of the lines that scrolled into the history and that were collected from it, and
    /// of the changes that make the line indexes useless (a clear, a reflow); copy mode compares
    /// them with a snapshot to update its copy of the history without cloning it. They wrap.
    scroll_added: u32,
    scroll_collected: u32,
    scroll_generation: u32,

    /// The lines: the history, then the screen. The length is always `hsize + sy`.
    linedata: VecDeque<grid_line>,
}

/// Virtual cursor in a grid.
struct grid_reader<'a> {
    gd: &'a grid,
    cx: u32,
    cy: u32,
}

/// Style alignment.
#[repr(i32)]
#[derive(Copy, Clone, Eq, PartialEq)]
enum style_align {
    STYLE_ALIGN_DEFAULT,
    STYLE_ALIGN_LEFT,
    STYLE_ALIGN_CENTRE,
    STYLE_ALIGN_RIGHT,
    STYLE_ALIGN_ABSOLUTE_CENTRE,
}

/// Style list.
#[repr(i32)]
#[derive(Copy, Clone, Eq, PartialEq)]
enum style_list {
    STYLE_LIST_OFF,
    STYLE_LIST_ON,
    STYLE_LIST_FOCUS,
    STYLE_LIST_LEFT_MARKER,
    STYLE_LIST_RIGHT_MARKER,
}

/// Style range.
#[repr(i32)]
#[derive(Copy, Clone, Eq, PartialEq)]
enum style_range_type {
    STYLE_RANGE_NONE,
    STYLE_RANGE_LEFT,
    STYLE_RANGE_RIGHT,
    STYLE_RANGE_PANE,
    STYLE_RANGE_WINDOW,
    STYLE_RANGE_SESSION,
    STYLE_RANGE_USER,
    STYLE_RANGE_CONTROL,
}

#[derive(Copy, Clone)]
struct style_range {
    type_: style_range_type,
    argument: u32,
    string: [u8; 16],
    start: u32,
    /// not included
    end: u32,
}
/// The ranges of a line, in the order of the text. All zero bytes is the empty list: the memory
/// of a client is zeroed, and a `Vec` of zero bytes is not valid.
type style_ranges = Option<Box<[style_range]>>;

/// Ranges connected with a status line.
#[repr(C)]
struct style_line_entry {
    /// The text that the line was last drawn from. All zero bytes is none (it is a `Box`).
    expanded: Option<CString>,
    ranges: style_ranges,
}

/// Default style width and pad.
const STYLE_WIDTH_DEFAULT: i32 = -1;
const STYLE_PAD_DEFAULT: i32 = -1;

/// Style default.
#[repr(i32)]
#[derive(Copy, Clone, Eq, PartialEq)]
enum style_default_type {
    STYLE_DEFAULT_BASE,
    STYLE_DEFAULT_PUSH,
    STYLE_DEFAULT_POP,
    STYLE_DEFAULT_SET,
}

/// Style option.
#[repr(C)]
#[derive(Copy, Clone)]
struct style {
    gc: grid_cell,
    ignore: i32,
    dim: i32,

    fill: i32,
    align: style_align,
    list: style_list,

    range_type: style_range_type,
    range_argument: u32,
    range_string: [u8; 16],

    width: i32,
    width_percentage: i32,
    pad: i32,

    default_type: style_default_type,

    /// The number of the hyperlink of the style in the set of the styles (0 for none).
    link: u32,
}

impl style {
    /// All zero: the first value of each enum, no range and no size.
    const ZERO: Self = Self {
        gc: grid_cell::ZERO,
        ignore: 0,
        dim: 0,
        fill: 0,
        align: style_align::STYLE_ALIGN_DEFAULT,
        list: style_list::STYLE_LIST_OFF,
        range_type: style_range_type::STYLE_RANGE_NONE,
        range_argument: 0,
        range_string: [0; 16],
        width: 0,
        width_percentage: 0,
        pad: 0,
        default_type: style_default_type::STYLE_DEFAULT_BASE,
        link: 0,
    };
}

/// Cursor style.
#[repr(i32)]
#[derive(Copy, Clone, Eq, PartialEq)]
enum screen_cursor_style {
    SCREEN_CURSOR_DEFAULT,
    SCREEN_CURSOR_BLOCK,
    SCREEN_CURSOR_UNDERLINE,
    SCREEN_CURSOR_BAR,
}

/// Progress bar, OSC 9;4.
#[repr(i32)]
#[derive(Copy, Clone, Debug, Eq, PartialEq)]
enum progress_bar_state {
    PROGRESS_BAR_HIDDEN = 0,
    PROGRESS_BAR_NORMAL = 1,
    PROGRESS_BAR_ERROR = 2,
    PROGRESS_BAR_INDETERMINATE = 3,
    PROGRESS_BAR_PAUSED = 4,
}

#[repr(C)]
#[derive(Copy, Clone)]
struct progress_bar {
    state: progress_bar_state,
    progress: i32,
}

/// Virtual screen. Some code makes a screen from zero bytes (`screen::default` is that value), so
/// all zero bytes must be a valid screen (the owned fields are `Option<Box<..>>`). A screen is not `Clone`: a copy would copy the
/// grids (`std::mem::take` moves a screen out).
#[repr(C)]
struct screen {
    /// the title (none until `screen_new`; read it with `title`)
    title: Option<Box<CString>>,
    /// the path (none until a program sets it)
    path: Option<Box<CString>>,
    /// the pushed titles, the newest last (none until the first push). The Box makes the field
    /// one pointer, null for none: Rust promises that all zero bytes are `None` only for that.
    #[expect(clippy::box_collection)]
    titles: Option<Box<Vec<CString>>>,

    /// grid data (none until `screen_new`)
    grid: Option<Box<grid>>,

    /// cursor x
    cx: u32,
    /// cursor y
    cy: u32,

    /// cursor style
    cstyle: screen_cursor_style,
    default_cstyle: screen_cursor_style,
    /// cursor colour
    ccolour: i32,
    /// default cursor colour
    default_ccolour: i32,

    /// scroll region top
    rupper: u32,
    /// scroll region bottom
    rlower: u32,

    mode: mode_flag,
    default_mode: mode_flag,

    saved_cx: u32,
    saved_cy: u32,
    /// the grid saved by the alternate screen (none when the screen is not in it)
    saved_grid: Option<Box<grid>>,
    saved_cell: grid_cell,
    saved_flags: i32,

    /// the tab stops (none until `screen_reset_tabs`)
    tabs: Option<Box<BitStr>>,
    /// the selection (none for no selection)
    sel: Option<Box<screen_sel>>,

    /// The images on the screen, the oldest first (none until there is one). The store has the
    /// images; an ID that the store does not know any more is dropped when a list is walked.
    #[cfg(feature = "sixel")]
    images: ImageList,
    /// The images saved by the alternate screen.
    #[cfg(feature = "sixel")]
    saved_images: ImageList,

    /// The lines that a screen write context collects (none until the first context; one line
    /// for each row). The Box makes the field one pointer, null for none (see `titles`).
    #[expect(clippy::box_collection)]
    write_list: Option<Box<Vec<screen_write_cline>>>,

    hyperlinks: Option<HyperlinksId>,
    progress_bar: progress_bar,
}

const SCREEN_WRITE_SYNC: i32 = 0x1;
/// A floating pane overlaps the pane (valid only with `SCREEN_WRITE_CHECKED_IF_OBSCURED`).
const SCREEN_WRITE_OBSCURED: i32 = 0x2;
const SCREEN_WRITE_CHECKED_IF_OBSCURED: i32 = 0x4;

/// What a screen write context writes to besides its screen: it sets up the `tty_ctx` of each
/// write.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum WriteTarget {
    /// No terminal: the context writes to the screen only (the context has no pane).
    #[default]
    None,
    /// The terminals that show the pane of the context.
    Pane,
    /// The terminals that show a popup (the screen is the screen of the popup).
    Popup(PopupId),
    /// The backing screen of a view mode: the writes do not reach a terminal.
    Copy,
}

/// Screen write context: it writes to one screen, which it borrows for `'a`. A context that is made
/// from a raw pointer (`screen_write_start` and the functions like it) has the lifetime that its
/// caller gives it, and the caller keeps the screen valid and unused by others for that time.
struct screen_write_ctx<'a> {
    wp: *mut window_pane,
    /// The window of `wp`, looked up once when the context starts (null if the context has no
    /// pane). The writes run for each line of output, and a pane does not change its window while
    /// a context writes.
    window: *mut window,
    s: *mut screen,

    flags: i32,

    target: WriteTarget,

    /// The item that the cells written next are collected in (the default item when it is empty).
    item: screen_write_citem,
    scrolled: u32,
    bg: u32,

    screen: std::marker::PhantomData<&'a mut screen>,
}

/// Box border lines option.
#[repr(i32)]
#[derive(Copy, Clone, Default, Eq, PartialEq, num_enum::TryFromPrimitive)]
enum box_lines {
    #[default]
    BOX_LINES_DEFAULT = -1,
    BOX_LINES_SINGLE,
    BOX_LINES_DOUBLE,
    BOX_LINES_HEAVY,
    BOX_LINES_SIMPLE,
    BOX_LINES_ROUNDED,
    BOX_LINES_PADDED,
    BOX_LINES_NONE,
}

/// Pane border lines option.
#[repr(i32)]
#[derive(Copy, Clone, Default, Eq, PartialEq, num_enum::TryFromPrimitive)]
enum pane_lines {
    #[default]
    PANE_LINES_SINGLE,
    PANE_LINES_DOUBLE,
    PANE_LINES_HEAVY,
    PANE_LINES_SIMPLE,
    PANE_LINES_NUMBER,
    PANE_LINES_SPACES,
    PANE_LINES_NONE,
}

#[repr(i32)]
#[derive(Copy, Clone, num_enum::TryFromPrimitive)]
enum pane_border_indicator {
    PANE_BORDER_OFF,
    PANE_BORDER_COLOUR,
    PANE_BORDER_ARROWS,
    PANE_BORDER_BOTH,
}

// Mode returned by window_pane_mode function.
const WINDOW_PANE_NO_MODE: i32 = 0;
const WINDOW_PANE_COPY_MODE: i32 = 1;
const WINDOW_PANE_VIEW_MODE: i32 = 2;

/// An item that code gives to a menu (adapter for the modes that have a static list of items with
/// a name and a key, and no command): the menu expands it into a `MenuEntry`.
#[derive(Default)]
struct menu_item {
    name: Cow<'static, str>,
    key: key_code,
}
impl menu_item {
    const fn new(name: &'static str, key: key_code) -> Self {
        Self {
            name: Cow::Borrowed(name),
            key,
        }
    }
}

/// An item of a menu, with its name and command expanded. A line (no name) has no key and no
/// command.
#[derive(Default)]
struct MenuEntry {
    name: Vec<u8>,
    key: key_code,
    command: Option<Vec<u8>>,
}

struct menu {
    title: Vec<u8>,
    items: Vec<MenuEntry>,
    width: u32,
}

/// Window mode flag: the pane status line is hidden while the pane is zoomed.
const WINDOW_MODE_HIDE_PANE_STATUS: i32 = 0x1;
/// Window mode flag: setting another mode replaces this one instead of stacking on it.
const WINDOW_MODE_NO_STACK: i32 = 0x2;
/// Window mode flag: the mode fills the window.
const WINDOW_MODE_FILL_WINDOW: i32 = 0x4;
/// Window mode flag: the scrollbars are hidden while the window is zoomed with this mode active.
const WINDOW_MODE_HIDE_SCROLLBARS: i32 = 0x8;

/// Window mode. Windows can be in several modes and this is used to call the
/// right function to handle input and output.
#[repr(C)]
struct window_mode {
    name: &'static str,
    default_format: Option<&'static str>,

    /// `WINDOW_MODE_*`.
    flags: i32,

    /// The functions of the mode. Call them through the functions of `window_.rs` (for example
    /// `window_pane_mode_key`), not directly.
    ops: ModeOps,
}

/// The functions of a mode. Each one gets the ID of the mode (and IDs and values), finds the data
/// of the mode in a short scope and calls no server code inside it.
#[expect(clippy::type_complexity)]
struct ModeOps {
    /// Start the mode. The screen is the one that the pane shows while the mode is the first one;
    /// none if the mode cannot start.
    init: fn(
        ModeId,
        Option<CmdqItemId>,
        Option<cmd_find_state>,
        Option<&args>,
    ) -> Option<NonNull<screen>>,
    free: fn(ModeId),
    resize: fn(ModeId, u32, u32),
    update: Option<fn(ModeId)>,
    style_changed: Option<fn(ModeId)>,
    key: Option<
        fn(
            ModeId,
            Option<ClientId>,
            Option<SessionId>,
            Option<WinlinkId>,
            key_code,
            Option<&mouse_event>,
        ),
    >,
    key_table: Option<fn(ModeId) -> &'static CStr>,
    command: Option<
        fn(
            ModeId,
            Option<ClientId>,
            Option<SessionId>,
            Option<WinlinkId>,
            &args,
            Option<&mouse_event>,
        ),
    >,
    formats: Option<fn(ModeId, &mut format_tree)>,
    get_screen: Option<fn(ModeId) -> Option<NonNull<screen>>>,
    /// Run the function on the screen that the pane shows while the mode is the first one (it is
    /// not the backing screen of `get_screen`). No call if the mode is gone, or has no screen.
    with_screen: fn(ModeId, &mut dyn FnMut(&mut screen)),
}

/// The screen that a pane shows: its base screen, or the screen of its first mode (the mode owns
/// that screen, and the mode code gives it out in a closure: `window_pane_with_shown_screen`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum ShownScreen {
    Base,
    Mode(ModeId),
}

/// Active window mode. The table `modes` of the server state owns it (see `ModeId`): the entry
/// stays at one address from `window_pane_set_mode` until the mode leaves the pane.
#[repr(C)]
struct window_mode_entry {
    id: ModeId,
    /// The pane of the mode.
    pane: PaneId,
    /// The pane that the mode shows, when it is not the pane of the mode (`copy-mode -s`). It can
    /// be gone while the mode lives. Read it as a pointer with `swp_ptr`.
    swp: Option<PaneId>,

    mode: &'static window_mode,
    /// The data of the mode: the functions of the mode get it by the ID of the mode, in a short
    /// scope of the table.
    mode_data: ModeData,

    prefix: u32,

    kill: bool,
}

impl window_mode_entry {
    /// The pointer of the pane that the mode shows (`swp`), or null if there is none or it is
    /// gone.
    fn swp_ptr(&self) -> *mut window_pane {
        self.swp.map_or(null_mut(), pane_ptr_any)
    }

    /// Does the mode show another pane than its own (`copy-mode -s`)?
    fn shows_other_pane(&self) -> bool {
        self.swp != Some(self.pane)
    }
}

/// The data of a mode, owned by the entry of the mode in the table `modes`.
enum ModeData {
    /// The entry has no data yet (the mode makes it in `init`), or the mode took it out to free it.
    None,
    Buffer(Box<BufferMode>),
    Client(Box<ClientMode>),
    Tree(Box<TreeMode>),
    Customize(Box<CustomizeMode>),
    Clock(Box<ClockMode>),
    /// The data of the copy mode and the view mode. The functions of these modes get it by the ID
    /// of the mode (`window_copy_with`).
    Copy(Box<window_copy_mode_data>),
    Switch(Box<SwitchMode>),
    Panes(Box<PanesMode>),
}

/// Offsets into pane buffer.
#[repr(C)]
#[derive(Copy, Clone)]
struct window_pane_offset {
    used: usize,
}

/// Queued pane resize.
#[derive(Copy, Clone)]
struct window_pane_resize {
    sx: u32,
    sy: u32,

    osx: u32,
    osy: u32,
}

bitflags::bitflags! {
    #[repr(transparent)]
    #[derive(Copy, Clone, Eq, PartialEq)]
    struct window_pane_flags : i32 {
        const PANE_REDRAW = 0x1;
        const PANE_DROP = 0x2;
        const PANE_FOCUSED = 0x4;
        const PANE_VISITED = 0x8;
        const PANE_ZOOMED = 0x10;
        const PANE_NEWSTATUS = 0x20;
        const PANE_INPUTOFF = 0x40;
        const PANE_CHANGED = 0x80;
        const PANE_EXITED = 0x100;
        const PANE_STATUSREADY = 0x200;
        const PANE_STATUSDRAWN = 0x400;
        const PANE_EMPTY = 0x800;
        const PANE_STYLECHANGED = 0x1000;
        const PANE_THEMECHANGED = 0x2000;
        const PANE_UNSEENCHANGES = 0x4000;
        const PANE_REDRAWSCROLLBAR = 0x8000;
        const PANE_DESTROYED = 0x10000;
        const PANE_CMDRUNNING = 0x20000;
        const PANE_ACTIVITY = 0x40000;
        const PANE_CLOSEONCLICK = 0x80000;
        const PANE_CAPTUREALLKEYS = 0x100000;
        const PANE_FLOATOVERZOOM = 0x200000;
        const PANE_CLOSEONCANCEL = 0x400000;
    }
}

/// Child window structure.
#[repr(C)]
struct window_pane {
    id: u32,
    active_point: u32,

    /// The window of the pane. Write it with `window_pane_link_window_id`. Read it as a pointer
    /// with `window_ptr`.
    window_id: Option<WindowId>,
    /// Taken at the free of the pane (`window_pane_free`), so the order of the free stays as it
    /// is. The parent of the set is the options of the window.
    options: Option<Box<options>>,

    /// The cell of the pane in the layout tree of its window (none while the window is zoomed,
    /// or for a pane that is not in the layout).
    layout_cell: Option<LayoutCellId>,
    /// The cell that the pane had when the window was zoomed.
    saved_layout_cell: Option<LayoutCellId>,

    sx: u32,
    sy: u32,

    xoff: i32,
    yoff: i32,

    flags: window_pane_flags,

    sb_slider_y: u32,
    sb_slider_h: u32,
    sb_auto_visible: bool,
    /// The timer that hides an auto-hide scrollbar.
    sb_auto_timer: Timer,

    scrollbar_style: style,

    /// The command and its arguments as the pane runs them (empty: a login shell). Each word ends
    /// at its first NUL byte, as a C string does.
    argv: Vec<CString>,
    /// The shell of the pane, as a path.
    shell: Option<CString>,
    /// The working directory that the pane started in.
    cwd: Option<CString>,

    pid: pid_t,
    tty: [u8; TTY_NAME_MAX],
    status: i32,
    dead_time: timeval,
    /// new-pane -W: the command queue item that waits for the pane to exit.
    wait_item: Option<CmdqItemId>,
    /// The editor that runs in this pane (see `spawn_editor`).
    editor: *mut spawn_editor_state,

    output_generation: u64,
    /// Time in ms of the last agent name check of the pane (src/agents.rs), 0 for never.
    agent_checked: u64,
    last_output_time: time_t,
    last_prompt_time: time_t,
    cmd_start_time: time_t,
    cmd_end_time: time_t,
    cmd_status: i32,

    /// The pty of the pane, or -1. It closes after the event is dropped.
    fd: i32,
    /// The event of the pty, set with `fd` and cleared with it: none if the pty is closed.
    event: Option<BufferEvent>,

    offset: window_pane_offset,
    base_offset: usize,

    /// The resizes of the pane that the program in it has not been told yet, the oldest first.
    resize_queue: VecDeque<window_pane_resize>,
    resize_timer: Timer,
    sync_timer: Timer,
    /// The lines (one byte each, 1 for dirty) that were changed while the pane was in sync mode.
    sync_dirty: *mut u8,
    sync_dirty_size: u32,

    /// The input parser of the pty of the pane. The pane drops it in `window_pane_destroy`, before
    /// the pane itself goes (its drop writes to the pane).
    ictx: Option<Box<input_ctx>>,

    cached_gc: grid_cell,
    cached_active_gc: grid_cell,
    cached_dim: u32,
    cached_active_dim: u32,
    palette: colour_palette,
    last_theme: client_theme,
    border_status_line: style_line_entry,

    /// The event of the pipe, and its end of the socket pair. They are set and cleared together;
    /// the event is first so that a drop of the pane frees it before the descriptor closes.
    pipe_event: Option<BufferEvent>,
    pipe_fd: Option<std::os::fd::OwnedFd>,
    pipe_pid: pid_t,
    pipe_offset: window_pane_offset,

    screen: ShownScreen,
    base: screen,

    status_screen: screen,

    /// The modes of the pane, newest first (the first is the one that shows). The entries are in
    /// the table `modes` of the server state.
    modes: Vec<ModeId>,

    /// The text of the last search in a mode of the pane. Write it with `set_searchstr`.
    searchstr: Option<CString>,
    searchregex: i32,

    /// The open prompt of the pane, or none. Write it with `window_pane_store_prompt`.
    prompt_id: Option<PromptId>,
    prompt_cx: u32,

    border_gc_set: i32,
    border_gc: grid_cell,
    active_border_gc_set: i32,
    active_border_gc: grid_cell,

    control_bg: i32,
    control_fg: i32,
}

impl window_pane {
    /// The pointer of the window of the pane, or null if it has none (adapter for the old code
    /// that reads it through a raw pointer). It dereferences nothing.
    fn window_ptr(&self) -> *mut window {
        self.window_id.map_or(null_mut(), window_ptr_any)
    }

    /// Is the pane the active pane of its window? It looks the window up once.
    fn is_active(&self) -> bool {
        let w = self.window_ptr();
        // SAFETY: `window_ptr` gives null or the pointer of a window in its table, and nothing frees
        // a window while this function reads one field.
        !w.is_null() && unsafe { (*w).active_id == Some(PaneId(self.id)) }
    }

    /// The text of the last search as a C string, or null if the pane has none (for the tests that
    /// read it as C does). The pointer is valid until the next `set_searchstr`.
    #[cfg(test)]
    fn searchstr_ptr(&self) -> *const u8 {
        self.searchstr
            .as_ref()
            .map_or(std::ptr::null(), |s| s.as_ptr().cast())
    }

    /// Set the text of the last search. It ends at its first NUL byte, as a C string does.
    fn set_searchstr(&mut self, s: &[u8]) {
        let end = s.iter().position(|&b| b == 0).unwrap_or(s.len());
        self.searchstr = CString::new(&s[..end]).ok();
    }

    /// The options of the pane. A pane has them from its creation until `window_pane_free`, so
    /// this stops the process if they are gone.
    fn options_ref(&self) -> &options {
        self.options
            .as_deref()
            .unwrap_or_else(|| fatalx("the pane has no options"))
    }
}

bitflags::bitflags! {
    #[repr(transparent)]
    #[derive(Copy, Clone, Eq, PartialEq)]
    struct window_flag: i32 {
        const BELL = 0x1;
        const ACTIVITY = 0x2;
        const SILENCE = 0x4;
        const ZOOMED = 0x8;
        const WASZOOMED = 0x10;
        const RESIZE = 0x20;
    }
}
const WINDOW_ALERTFLAGS: window_flag = window_flag::BELL
    .union(window_flag::ACTIVITY)
    .union(window_flag::SILENCE);

/// Window structure.
#[repr(C)]
struct window {
    id: u32,
    /// The client that used the window last (the size of the window follows it with the option
    /// `window-size latest`). It is none for a client that was gone when it was set.
    latest: Option<ClientId>,

    /// The name of the window. Read it with `name_bytes`; write it with
    /// `set_name_bytes` or `window_set_name_id`.
    name: CString,
    /// The timer that ends the wait before the next automatic rename.
    name_event: Timer,
    name_time: timeval,

    /// The timer of the option `monitor-silence`, and the timer that delays the update of the
    /// offset of a client after a cursor move.
    alerts_timer: Timer,
    offset_timer: Timer,

    activity_time: timeval,
    creation_time: timeval,

    /// The active pane. Write it with `window_link_active_id`. Read it as a pointer with
    /// `active_ptr`.
    active_id: Option<PaneId>,
    /// The modal pane (a floating pane that takes the keys and the mouse), or none. Write it with
    /// `window_link_modal_id`. Read it as a pointer with `modal_ptr`.
    modal_id: Option<PaneId>,
    /// The pane that was active when the modal pane was made.
    modal_last: Option<PaneId>,
    /// The pane that was zoomed before `window_push_zoom`, if any.
    was_zoomed: Option<PaneId>,
    /// The stack of the last used panes, the last used pane first. A pane in it has
    /// `PANE_VISITED`. Change it with `pane_list_insert` and the other `pane_list_*` functions.
    last_panes: Vec<PaneItem>,
    /// the panes in z-index order, floating panes first
    z_index: Vec<PaneItem>,
    /// The panes in list order.
    panes: Vec<PaneItem>,

    lastlayout: i32,
    /// The layout cells, the root of the layout that is drawn, and the root that is saved while
    /// the window is zoomed.
    layout: LayoutTree,
    /// The layout string that the window had before the last select-layout.
    old_layout: Option<CString>,

    sx: u32,
    sy: u32,
    manual_sx: u32,
    manual_sy: u32,
    xpixel: u32,
    ypixel: u32,

    new_sx: u32,
    new_sy: u32,
    new_xpixel: u32,
    new_ypixel: u32,

    /// Increased when the layout changes, so the redraw scenes cached by clients are rebuilt.
    redraw_scene_generation: u64,

    /// The menu shown on the window.
    menu: Option<MenuId>,
    menu_last_px: u32,
    menu_last_py: u32,

    last_new_pane_x: u32,
    last_new_pane_y: u32,

    /// Cache of the options pane-scrollbars and pane-scrollbars-position (a lookup is slow when
    /// the visible ranges are worked out); `options_push_changes` keeps them up to date.
    sb: i32,
    sb_pos: i32,

    inside_cell: grid_cell,
    outside_cell: grid_cell,
    flags: window_flag,

    alerts_queued: i32,

    /// Taken at the free of the window (`window_destroy`), so the order of the free stays as it is.
    options: Option<Box<options>>,

    /// The winlinks that show the window, in the order of the links.
    winlinks: Vec<WinlinkId>,
}

impl window {
    /// The pointer of the active pane, or null if there is none (adapter for the old code that
    /// reads it through a raw pointer). It dereferences nothing.
    fn active_ptr(&self) -> *mut window_pane {
        self.active_id.map_or(null_mut(), pane_ptr_any)
    }

    /// The pointer of the modal pane, or null if there is none (adapter for the old code that
    /// reads it through a raw pointer). It dereferences nothing.
    fn modal_ptr(&self) -> *mut window_pane {
        self.modal_id.map_or(null_mut(), pane_ptr_any)
    }

    /// The name of the window.
    fn name_bytes(&self) -> &[u8] {
        self.name.to_bytes()
    }

    /// Set the name of the window, without an event. The name ends at its first NUL byte, as a C
    /// string does.
    fn set_name_bytes(&mut self, name: &[u8]) {
        let end = name.iter().position(|&b| b == 0).unwrap_or(name.len());
        self.name = CString::new(&name[..end]).unwrap_or_default();
    }

    /// The options of the window. A window has them from its creation until `window_destroy`, so
    /// this stops the process if they are gone.
    fn options_ref(&self) -> &options {
        self.options
            .as_deref()
            .unwrap_or_else(|| fatalx("the window has no options"))
    }
}

bitflags::bitflags! {
    #[repr(transparent)]
    #[derive(Copy, Clone, Eq, PartialEq)]
    struct winlink_flags: i32 {
        const WINLINK_BELL = 0x1;
        const WINLINK_ACTIVITY = 0x2;
        const WINLINK_SILENCE = 0x4;
        const WINLINK_VISITED = 0x8;
    }
}
const WINLINK_ALERTFLAGS: winlink_flags = winlink_flags::WINLINK_BELL
    .union(winlink_flags::WINLINK_ACTIVITY)
    .union(winlink_flags::WINLINK_SILENCE);

/// A window in a session. The table of winlinks owns it as a `Box`, so a pointer to it stays valid
/// until `session_winlink_remove`, as the pointer of a C winlink does until it is freed.
struct winlink {
    /// The ID in the table of winlinks (never repeats). The index of the session has it.
    id: WinlinkId,
    idx: i32,
    /// The session of the winlink, or none until `winlink_set_session_id` runs. Read it as a
    /// pointer with `session_ptr`.
    session_id: Option<SessionId>,
    /// The window that `window_ref` holds, and it stays when the reference goes (as the pointer
    /// of C does) until the winlink is freed: the code that sees a winlink while its window is
    /// destroyed reads the same window. Only `winlink_set_window_id` and
    /// `winlink_swap_windows_id` write it. Read it as a pointer with `window_ptr`.
    window_id: Option<WindowId>,
    /// The reference to the window. `session_winlink_remove` takes it out before the winlink leaves the
    /// index of its session, as C removes the reference there: the last reference destroys the
    /// window.
    window_ref: Option<Held<WindowId>>,

    flags: winlink_flags,
}

/// The winlinks of a session by window index (the IDs in the table of winlinks).
type winlinks = RbIndex<i32, WinlinkId>;
/// The stack of the last windows of a session: the first ID is the top. A winlink in it has the
/// flag `WINLINK_VISITED`.
type winlink_stack = Vec<WinlinkId>;

/// Window size option.
#[repr(i32)]
#[derive(Copy, Clone, Eq, PartialEq, num_enum::TryFromPrimitive)]
enum window_size_option {
    WINDOW_SIZE_LARGEST,
    WINDOW_SIZE_SMALLEST,
    WINDOW_SIZE_MANUAL,
    WINDOW_SIZE_LATEST,
}

/// Pane border status option.
#[repr(i32)]
#[derive(Copy, Clone, Eq, PartialEq, num_enum::TryFromPrimitive)]
enum pane_status {
    PANE_STATUS_OFF,
    PANE_STATUS_TOP,
    PANE_STATUS_BOTTOM,
    PANE_STATUS_TOP_FLOATING,
    PANE_STATUS_BOTTOM_FLOATING,
}

/// Pane scrollbars option.
const PANE_SCROLLBARS_OFF: i32 = 0;
const PANE_SCROLLBARS_MODAL: i32 = 1;
const PANE_SCROLLBARS_ALWAYS: i32 = 2;
const PANE_SCROLLBARS_AUTOHIDE: i32 = 3;

/// Pane scrollbars position option.
const PANE_SCROLLBARS_RIGHT: i32 = 0;
const PANE_SCROLLBARS_LEFT: i32 = 1;

/// Pane scrollbars width, padding and fill character.
const PANE_SCROLLBARS_DEFAULT_PADDING: i32 = 0;
const PANE_SCROLLBARS_DEFAULT_WIDTH: i32 = 1;
const PANE_SCROLLBARS_CHARACTER: u8 = b' ';

/// Layout direction.
#[repr(i32)]
#[derive(Copy, Clone, Debug, Eq, PartialEq, num_enum::TryFromPrimitive)]
enum layout_type {
    LAYOUT_LEFTRIGHT,
    LAYOUT_TOPBOTTOM,
    LAYOUT_WINDOWPANE,
}

/// The layout cell is of a floating pane (it is a child of the root cell, outside the tiling).
const LAYOUT_CELL_FLOATING: i32 = 0x1;

/// Dump a layout in the old (version 1) string format.
const LAYOUT_CUSTOM_OLD_FORMAT: i32 = 0x1;

/// Layout cell sizes and position.
#[repr(C)]
#[derive(Copy, Clone)]
struct layout_geometry {
    sx: u32,
    sy: u32,
    xoff: i32,
    yoff: i32,
}

/// Layout cell. A `LayoutTree` owns it (see `layout_tree.rs`).
struct layout_cell {
    id: LayoutCellId,
    type_: layout_type,

    /// `LAYOUT_CELL_FLOATING`.
    flags: i32,

    parent: Option<LayoutCellId>,

    g: layout_geometry,
    /// Size and position the cell had as a floating cell (`u32::MAX` / `i32::MAX`: none).
    fg: layout_geometry,

    wp: Option<PaneId>,
    /// The cells of a node, in order.
    cells: Vec<LayoutItem>,
}

bitflags::bitflags! {
    #[repr(transparent)]
    #[derive(Copy, Clone)]
    struct environ_flags: i32 {
        const ENVIRON_HIDDEN = 0x1;
    }
}
const ENVIRON_HIDDEN: environ_flags = environ_flags::ENVIRON_HIDDEN;

/// A group of sessions that share their windows. The sessions are in the order that they joined
/// (the order of every list and format of the group). The name never changes.
struct session_group {
    name: Cow<'static, str>,
    sessions: Vec<SessionId>,
}

impl session_group {
    /// The number of sessions in the group.
    fn count(&self) -> u32 {
        self.sessions.len() as u32
    }

    /// The number of clients that are attached to the sessions of the group.
    fn attached_count(&self) -> u32 {
        self.sessions
            .iter()
            .map(|&s| with_state(|st| st.sessions.with_any(s, |s| s.attached)).unwrap_or(0))
            .sum()
    }
}

const SESSION_ALERTED: i32 = 0x1;

#[repr(C)]
struct session {
    id: u32,
    name: Cow<'static, str>,
    /// The working directory, owned. None after `session_destroy` (the C code freed it there).
    cwd: Option<std::ffi::CString>,

    creation_time: timeval,
    last_attached_time: timeval,
    activity_time: timeval,
    last_activity_time: timeval,

    lock_timer: Timer,

    /// The current winlink. Only `session_set_curw_id` writes it. Read it as a pointer with
    /// `curw_ptr`.
    curw_id: Option<WinlinkId>,
    lastw: winlink_stack,
    windows: winlinks,

    statusat: i32,
    statuslines: u32,

    /// Taken at the free of the session (`session_free`), so the order of the free stays as it is.
    options: Option<Box<options>>,

    flags: i32,

    attached: u32,

    tio: Option<Box<termios>>,

    /// The environment of the session. Taken at the free of the session (`session_free`), so the
    /// order of the free stays as it is.
    environ: Option<Environ>,
}

impl session {
    /// The pointer of the current winlink, or null if there is none (adapter for the old code that
    /// reads it through a raw pointer). It dereferences nothing.
    fn curw_ptr(&self) -> *mut winlink {
        self.curw_id.map_or(null_mut(), winlink_ptr)
    }

    /// The options of the session. A session has them from its creation until `session_free`, so
    /// this stops the process if they are gone.
    fn options_ref(&self) -> &options {
        self.options
            .as_deref()
            .unwrap_or_else(|| fatalx("the session has no options"))
    }

    /// The working directory as a C string, or null after `session_destroy` (adapter for the old
    /// code that reads it through a raw pointer). The pointer is valid until the next
    /// `session_set_cwd` or `session_destroy` of this session.
    fn cwd_ptr(&self) -> *const u8 {
        self.cwd.as_ref().map_or(null(), |c| c.as_ptr().cast())
    }
}

const MOUSE_MASK_BUTTONS: u32 = 195;
const MOUSE_MASK_SHIFT: u32 = 4;
const MOUSE_MASK_META: u32 = 8;
const MOUSE_MASK_CTRL: u32 = 16;
const MOUSE_MASK_DRAG: u32 = 32;
const MOUSE_MASK_MODIFIERS: u32 = MOUSE_MASK_SHIFT | MOUSE_MASK_META | MOUSE_MASK_CTRL;

// Mouse wheel type.
const MOUSE_WHEEL_UP: u32 = 64;
const MOUSE_WHEEL_DOWN: u32 = 65;

// Mouse button type.
const MOUSE_BUTTON_1: u32 = 0;
const MOUSE_BUTTON_2: u32 = 1;
const MOUSE_BUTTON_3: u32 = 2;
const MOUSE_BUTTON_6: u32 = 66;
const MOUSE_BUTTON_7: u32 = 67;
const MOUSE_BUTTON_8: u32 = 128;
const MOUSE_BUTTON_9: u32 = 129;
const MOUSE_BUTTON_10: u32 = 130;
const MOUSE_BUTTON_11: u32 = 131;

// Mouse helpers.
#[expect(non_snake_case)]
#[inline]
fn MOUSE_BUTTONS(b: u32) -> u32 {
    b & MOUSE_MASK_BUTTONS
}
#[expect(non_snake_case)]
#[inline]
fn MOUSE_WHEEL(b: u32) -> bool {
    ((b) & MOUSE_MASK_BUTTONS) == MOUSE_WHEEL_UP || ((b) & MOUSE_MASK_BUTTONS) == MOUSE_WHEEL_DOWN
}
#[expect(non_snake_case)]
#[inline]
fn MOUSE_DRAG(b: u32) -> bool {
    b & MOUSE_MASK_DRAG != 0
}
#[expect(non_snake_case)]
#[inline]
fn MOUSE_RELEASE(b: u32) -> bool {
    b & MOUSE_MASK_BUTTONS == 3
}

/// Mouse input.
#[repr(C)]
#[derive(Copy, Clone, Default)]
struct mouse_event {
    valid: bool,
    ignore: i32,

    key: key_code,

    statusat: i32,
    statuslines: u32,
    /// The columns of the agents sidebar: the window area starts at this terminal column.
    sidebar: u32,

    x: u32,
    y: u32,
    b: u32,

    lx: u32,
    ly: u32,
    lb: u32,

    ox: u32,
    oy: u32,

    s: i32,
    w: i32,
    wp: i32,

    sgr_type: u32,
    sgr_b: u32,
}

/// Key event. A copy does not own the client reference, and it shares the bytes.
#[derive(Clone)]
struct key_event {
    /// The client that handles the key, if it is not the client of the command queue item that
    /// runs the key (send-keys -K): holds a reference.
    client: Option<ClientId>,

    key: key_code,
    m: mouse_event,

    /// The bytes the key was parsed from, or none.
    buf: Option<std::rc::Rc<[u8]>>,
}

bitflags::bitflags! {
    #[repr(transparent)]
    #[derive(Copy, Clone)]
    struct term_flags: i32 {
        const TERM_256COLOURS = 0x1;
        const TERM_NOAM = 0x2;
        const TERM_DECSLRM = 0x4;
        const TERM_DECFRA = 0x8;
        const TERM_RGBCOLOURS = 0x10;
        const TERM_VT100LIKE = 0x20;
        const TERM_SIXEL = 0x40;
        const TERM_INVALIDMS = 0x80;
        const TERM_NOREPLACE = 0x100;
    }
}

/// Terminal definition.
#[repr(C)]
struct tty_term {
    /// Set by `insert_term`, when the table takes the terminal.
    id: TermId,
    name: Vec<u8>,
    applied_features: i32,

    acs: [[u8; 2]; c_uchar::MAX as usize + 1],

    codes: Vec<TtyCode>,
    /// The variables of the expansion of the capabilities. A `RefCell` so that the readers take
    /// `&tty_term`.
    expand_context: std::cell::RefCell<ExpandContext>,
    flags: term_flags,
}

bitflags::bitflags! {
    #[repr(transparent)]
    #[derive(Copy, Clone)]
    struct tty_flags: i32 {
        const TTY_NOCURSOR = 0x1;
        const TTY_FREEZE = 0x2;
        const TTY_TIMER = 0x4;
        const TTY_NOBLOCK = 0x8;
        const TTY_STARTED = 0x10;
        const TTY_OPENED = 0x20;
        const TTY_OSC52QUERY = 0x40;
        const TTY_BLOCK = 0x80;
        const TTY_HAVEDA = 0x100;
        const TTY_HAVEXDA = 0x200;
        const TTY_SYNCING = 0x400;
        const TTY_HAVEDA2 = 0x800;
        const TTY_WINSIZEQUERY = 0x1000;
        const TTY_WAITFG = 0x2000;
        const TTY_WAITBG = 0x4000;
        const TTY_BRACKETPASTE = 0x8000;
        const TTY_HAVESYNC = 0x10000;
    }
}
const TTY_ALL_REQUEST_FLAGS: tty_flags = tty_flags::TTY_HAVEDA
    .union(tty_flags::TTY_HAVEDA2)
    .union(tty_flags::TTY_HAVEXDA)
    .union(tty_flags::TTY_HAVESYNC);

/// Terminal style context: the default cell, the palette and the hyperlinks that apply to what is
/// drawn. A null palette or no hyperlinks means none.
#[derive(Copy, Clone)]
#[repr(C)]
struct tty_style_ctx {
    defaults: *const grid_cell,
    palette: *const colour_palette,
    dim: u32,
    hyperlinks: Option<HyperlinksId>,
}

/// Client terminal.
#[repr(C)]
struct tty {
    client: *mut client,
    /// The timers carry the ID of the client in their callbacks.
    start_timer: Timer,
    clipboard_timer: Timer,
    last_requests: time_t,

    sx: u32,
    sy: u32,

    xpixel: u32,
    ypixel: u32,

    cx: u32,
    cy: u32,
    cstyle: screen_cursor_style,
    ccolour: i32,

    oflag: i32,
    oox: u32,
    ooy: u32,
    osx: u32,
    osy: u32,

    mode: mode_flag,
    fg: i32,
    bg: i32,

    rlower: u32,
    rupper: u32,

    rleft: u32,
    rright: u32,

    /// The read event, the bytes read and not used yet, the write event and the bytes to write.
    /// They are made when the tty opens (`tty_open`) and dropped when it closes (`tty_close`).
    /// Their callbacks carry the ID of the client.
    event_in: Option<Event>,
    in_: Option<EvBuffer>,
    event_out: Option<Event>,
    out: Option<EvBuffer>,
    timer: Timer,
    discarded: usize,
    /// The number of bytes that were added to the output (`client_written`).
    written: usize,

    tio: termios,
    /// The ranges of `tty_check_overlay_range` when there is no overlay, made when first used.
    /// Boxed so that a zeroed tty is valid.
    r: Option<Box<visible_ranges>>,

    cell: grid_cell,
    last_cell: grid_cell,

    flags: tty_flags,

    term: *mut tty_term,

    mouse_last_x: u32,
    mouse_last_y: u32,
    mouse_last_b: u32,
    mouse_drag_flag: i32,
    mouse_drag_status: i32,
    mouse_drag_x: u32,
    mouse_drag_y: u32,
    mouse_scrolling_flag: i32,
    mouse_slider_mpos: i32,
    mouse_last_pane: i32,
    mouse_drag_update: MouseDragUpdate,
    mouse_drag_release: MouseDragRelease,

    key_timer: Timer,
    key_tree: Option<Box<tty_key>>,
}

/// The object that a `tty_ctx` draws for. `tty_write` asks it which clients get a command (and
/// how the context fits each client), and a command that has to redraw everything asks it to
/// mark itself for a redraw. It names the object by ID: the object can be gone when the command
/// runs.
#[derive(Copy, Clone)]
#[repr(u32)]
enum TtyTarget {
    /// No object: no client gets the command. All zero bits, as in a zeroed `tty_ctx`.
    #[expect(dead_code, reason = "only made by zeroing the tty_ctx")]
    None,
    /// A pane, drawn by the screen writer.
    Pane(PaneId),
    /// A pane, for the image commands: they have no redraw.
    #[cfg(feature = "sixel")]
    PaneImage(PaneId),
    /// A popup.
    Popup(PopupId),
}

bitflags::bitflags! {
    /// Special values of a `tty_ctx`.
    #[repr(transparent)]
    #[derive(Copy, Clone)]
    struct tty_ctx_flags: i32 {
        /// The cells come from a wrapped line.
        const TTY_CTX_WRAPPED = 0x1;
        /// Send the command even when the pane is not visible (passthrough when allow-passthrough
        /// is "all").
        const TTY_CTX_INVISIBLE_PANES = 0x2;
        /// The window is bigger than the client.
        const TTY_CTX_WINDOW_BIGGER = 0x4;
        const TTY_CTX_SYNC = 0x8;
        const TTY_CTX_OVERLAY_SYNC = 0x10;
        /// Reset the cached cursor position after the cell.
        const TTY_CTX_CELL_INVALIDATE = 0x20;
        /// A floating pane overlaps the pane.
        const TTY_CTX_PANE_OBSCURED = 0x40;
    }
}

/// The data a command of a `tty_ctx` works on (a union in C). `None` (all zero bits, as in a
/// zeroed `tty_ctx`) is what C sees as a count of 0.
#[derive(Copy, Clone)]
#[repr(u32)]
enum tty_ctx_data {
    #[cfg_attr(
        not(test),
        expect(dead_code, reason = "only made by zeroing the tty_ctx")
    )]
    None,
    /// A count: characters, lines, columns.
    N(u32),
    #[cfg(feature = "sixel")]
    Image(ImageId),
}

impl tty_ctx_data {
    /// The count, 0 if there is none.
    fn n(self) -> u32 {
        match self {
            tty_ctx_data::N(n) => n,
            _ => 0,
        }
    }
}

/// What a command of a `tty_ctx` reads that is not a number or a flag: the screen, a cell, and
/// bytes (the cells of a line, a raw string, the data of a selection). The code that writes to the
/// terminals (`tty_send`) makes it from what it borrows, so the commands only read it for the
/// time of the write.
struct tty_src<'a> {
    /// The screen of the write. An image drawn alone (`tty_draw_images`) has none.
    s: Option<&'a screen>,
    /// The cell of a cell command, or of the attributes of a line of cells.
    cell: Option<&'a grid_cell>,
    /// The cells (as bytes) of a line, a raw string, or the data of a selection.
    bytes: &'a [u8],
    /// The clipboards of a selection (the flags, up to their NUL).
    clip: Option<&'a [u8]>,
}

#[repr(C)]
struct tty_ctx {
    target: TtyTarget,

    flags: tty_ctx_flags,

    data: tty_ctx_data,

    // Cursor and region position before the screen was updated - this is
    // where the command should be applied; the values in the screen have
    // already been updated.
    ocx: u32,
    ocy: u32,

    orupper: u32,
    orlower: u32,

    // Target region (usually pane) offset and size.
    xoff: u32,
    yoff: u32,
    rxoff: u32,
    ryoff: u32,
    sx: u32,
    sy: u32,

    // The background colour used for clearing (erasing).
    bg: u32,

    // The default colours and palette. style_ctx.defaults points at defaults (see
    // screen_write_initctx), so a tty_ctx must not be moved after it is set up.
    defaults: grid_cell,
    style_ctx: tty_style_ctx,

    // Containing region (usually window) offset and size.
    wox: u32,
    woy: u32,
    wsx: u32,
    wsy: u32,
}

/// A saved message of the log: the text up to its first NUL byte, the number and the time.
#[derive(Clone)]
struct message_entry {
    msg: Vec<u8>,
    msg_num: u32,
    msg_time: timeval,
}

/// Arguments parsing type.
#[repr(C)]
#[derive(Eq, PartialEq)]
enum args_parse_type {
    #[expect(dead_code, reason = "no callback refuses an argument now")]
    ARGS_PARSE_INVALID,
    ARGS_PARSE_STRING,
    ARGS_PARSE_COMMANDS_OR_STRING,
    #[expect(dead_code)]
    ARGS_PARSE_COMMANDS,
}

type args_parse_cb = Option<fn(&args, u32) -> args_parse_type>;
#[repr(C)]
struct args_parse {
    template: &'static str,
    lower: i32,
    upper: i32,
    cb: args_parse_cb,
}

impl args_parse {
    const fn new(template: &'static str, lower: i32, upper: i32, cb: args_parse_cb) -> Self {
        Self {
            template,
            lower,
            upper,
            cb,
        }
    }
}

/// Command find structures.
#[repr(C)]
#[derive(Copy, Clone, Default)]
enum cmd_find_type {
    #[default]
    CMD_FIND_PANE,
    CMD_FIND_WINDOW,
    CMD_FIND_SESSION,
}

/// The target of a command: a session, a winlink, a window and a pane, by ID. A state is a plain
/// value. It has no reference to the objects, so an object can go away while a state names it: use
/// `is_valid` before you trust a state that lived for some time. An ID never repeats,
/// so a stale state is never valid by accident.
#[derive(Copy, Clone, Default)]
struct cmd_find_state {
    flags: cmd_find_flags,

    s: Option<SessionId>,
    wl: Option<WinlinkId>,
    w: Option<WindowId>,
    wp: Option<PaneId>,
    idx: i32,
}

impl cmd_find_state {
    /// The state of no target (idx 0 and no flags: what a zeroed state was).
    const EMPTY: Self = Self {
        flags: cmd_find_flags::empty(),
        s: None,
        wl: None,
        w: None,
        wp: None,
        idx: 0,
    };

    /// The pointer of the session of the state, or null if it has none or the session is gone
    /// (adapter for old code that reads a pointer). It dereferences nothing.
    fn s_ptr(&self) -> *mut session {
        self.s.map_or(null_mut(), session_ptr_any)
    }

    /// The pointer of the winlink of the state, or null if it has none or the winlink is gone
    /// (adapter for old code that reads a pointer).
    fn wl_ptr(&self) -> *mut winlink {
        self.wl.map_or(null_mut(), winlink_ptr)
    }

    /// The session of the state, or none if it has none or the session is gone.
    fn live_s(&self) -> Option<SessionId> {
        self.s
            .filter(|&s| with_state(|st| st.sessions.get(s).is_some()))
    }

    /// The window of the state, or none if it has none or the window is gone.
    fn live_w(&self) -> Option<WindowId> {
        self.w
            .filter(|&w| with_state(|st| st.windows.get(w).is_some()))
    }

    /// The pane of the state, or none if it has none or the pane is gone.
    fn live_wp(&self) -> Option<PaneId> {
        self.wp
            .filter(|&wp| with_state(|st| st.panes.get(wp).is_some()))
    }
}

bitflags::bitflags! {
    // Command find flags.
    #[repr(transparent)]
    #[derive(Copy, Clone, Default, Eq, PartialEq)]
    struct cmd_find_flags: i32 {
        const CMD_FIND_PREFER_UNATTACHED = 0x1;
        const CMD_FIND_QUIET = 0x2;
        const CMD_FIND_WINDOW_INDEX = 0x4;
        const CMD_FIND_DEFAULT_MARKED = 0x8;
        const CMD_FIND_EXACT_SESSION = 0x10;
        const CMD_FIND_EXACT_WINDOW = 0x20;
        const CMD_FIND_CANFAIL = 0x40;
    }
}

// Command return values.
#[repr(i32)]
#[derive(Copy, Clone, Eq, PartialEq)]
enum cmd_retval {
    CMD_RETURN_ERROR = -1,
    CMD_RETURN_NORMAL = 0,
    CMD_RETURN_WAIT,
    CMD_RETURN_STOP,
}

bitflags::bitflags! {
    #[repr(transparent)]
    #[derive(Copy, Clone, Default, Eq, PartialEq)]
    struct cmd_parse_input_flags: i32 {
        const CMD_PARSE_QUIET = 0x1;
        const CMD_PARSE_PARSEONLY = 0x2;
        const CMD_PARSE_NOALIAS = 0x4;
        const CMD_PARSE_VERBOSE = 0x8;
        const CMD_PARSE_ONEGROUP = 0x10;
    }
}

/// Where a command string comes from. The parser changes the flags and the line while it runs
/// (as C does), so they are cells.
#[derive(Default)]
struct cmd_parse_input<'a> {
    flags: std::cell::Cell<cmd_parse_input_flags>,

    file: Option<&'a [u8]>,
    line: std::cell::Cell<u32>,

    item: Option<CmdqItemId>,
    c: Option<ClientId>,
    fs: cmd_find_state,
}

impl cmd_parse_input<'_> {
    /// Set the flags in `add`.
    fn add_flags(&self, add: cmd_parse_input_flags) {
        self.flags.set(self.flags.get() | add);
    }

    /// Clear the flags in `remove`.
    fn remove_flags(&self, remove: cmd_parse_input_flags) {
        self.flags.set(self.flags.get() - remove);
    }

    /// True if one of the flags is set.
    fn has_flags(&self, flags: cmd_parse_input_flags) -> bool {
        self.flags.get().intersects(flags)
    }

    /// Go on to the next line (the number wraps as a C `u_int` does).
    fn next_line(&self) {
        self.line.set(self.line.get().wrapping_add(1));
    }
}

bitflags::bitflags! {
    /// Command queue flags.
    #[repr(transparent)]
    #[derive(Copy, Clone, Eq, PartialEq)]
    struct cmdq_state_flags: i32 {
        const CMDQ_STATE_REPEAT = 0x1;
        const CMDQ_STATE_CONTROL = 0x2;
        const CMDQ_STATE_NOHOOKS = 0x4;
    }
}

// Command definition flag.
#[repr(C)]
#[derive(Copy, Clone, Default)]
struct cmd_entry_flag {
    flag: u8,
    type_: cmd_find_type,
    flags: cmd_find_flags,
}

impl cmd_entry_flag {
    const fn new(flag: u8, type_: cmd_find_type, flags: cmd_find_flags) -> Self {
        Self { flag, type_, flags }
    }

    const fn zeroed() -> Self {
        Self {
            flag: b'\0',
            type_: cmd_find_type::CMD_FIND_PANE,
            flags: cmd_find_flags::empty(),
        }
    }
}

bitflags::bitflags! {
    #[repr(transparent)]
    #[derive(Copy, Clone, Eq, PartialEq)]
    struct cmd_flag: i32 {
        const CMD_STARTSERVER = 0x1;
        const CMD_READONLY = 0x2;
        const CMD_AFTERHOOK = 0x4;
        const CMD_CLIENT_CFLAG = 0x8;
        const CMD_CLIENT_TFLAG = 0x10;
        const CMD_CLIENT_CANFAIL = 0x20;
    }
}

// Command definition.
#[repr(C)]
struct cmd_entry {
    name: &'static str,
    alias: Option<&'static str>,

    args: args_parse,
    usage: &'static str,

    source: cmd_entry_flag,
    target: cmd_entry_flag,

    flags: cmd_flag,

    exec: CmdExec,
}

/// What a command runs. Every command has the one form, a function that gets the command and the
/// ID of its queue item. It is an enum so that the entries of the commands keep their text.
#[derive(Copy, Clone)]
enum CmdExec {
    /// A function of a command: it gets the command and the ID of its queue item.
    Safe(fn(&cmd, CmdqItemId) -> cmd_retval),
}

// Status line.
const STATUS_LINES_LIMIT: usize = 5;
#[repr(C)]
struct status_line {
    /// The timer that redraws the status line (`status-interval`). Its callback gets the ID of the
    /// client in the bits. All zero bytes are a timer that was not set.
    timer: Timer,

    screen: screen,
    /// The screen that a message or a prompt is drawn on while one is shown (`status_push_screen`
    /// makes it, and the last `status_pop_screen` frees it). With none, the own screen is the
    /// active one.
    pushed: Option<Box<screen>>,
    references: c_int,

    prompt_cx: u32,

    style: grid_cell,
    entries: [style_line_entry; STATUS_LINES_LIMIT],
}

impl status_line {
    /// The pointer of the active screen: the pushed screen, or the own screen (adapter for the
    /// code that keeps a screen pointer to read it). It is valid until the screen is popped or the
    /// client is freed (the box of the pushed screen does not move), and it is for reads only.
    fn active_ptr(&self) -> *const screen {
        std::ptr::from_ref(self.pushed.as_deref().unwrap_or(&self.screen))
    }
}

/// Prompt type.
const PROMPT_NTYPES: u32 = 2;
#[repr(u32)]
#[derive(Copy, Clone, Debug, Default, Eq, PartialEq, num_enum::TryFromPrimitive)]
enum prompt_type {
    #[default]
    PROMPT_TYPE_COMMAND = 0,
    PROMPT_TYPE_SEARCH,
    PROMPT_TYPE_INVALID = 0xff,
}

/// Visible range array element.
#[derive(Copy, Clone)]
struct visible_range {
    /// Start.
    px: u32,
    /// Length.
    nx: u32,
}

/// Visible areas not obstructed. The ranges are in order from left to right.
#[derive(Default, Clone)]
struct visible_ranges {
    ranges: Vec<visible_range>,
}

/// Client theme, this is worked out from the background colour if not reported by terminal.
#[repr(i32)]
#[derive(Copy, Clone, Eq, PartialEq)]
enum client_theme {
    THEME_UNKNOWN,
    THEME_LIGHT,
    THEME_DARK,
}

/// What a prompt callback tells the prompt to do.
#[derive(Copy, Clone, Eq, PartialEq)]
enum prompt_result {
    /// Keep the prompt open.
    PROMPT_CONTINUE,
    /// Close the prompt.
    PROMPT_CLOSE,
}

/// What a key did in a prompt (the result of `status_prompt_key`), and why the input callback is
/// called.
#[derive(Copy, Clone, Debug, Eq, PartialEq)]
enum prompt_key_result {
    /// The key is for the caller.
    PROMPT_KEY_NOT_HANDLED,
    /// The prompt used the key (the callback is called for each change of an incremental prompt).
    PROMPT_KEY_HANDLED,
    /// The prompt is closed (the callback is called with this when the input is done).
    PROMPT_KEY_CLOSE,
    /// A movement key in an incremental prompt.
    PROMPT_KEY_MOVE,
}

bitflags::bitflags! {
    #[repr(transparent)]
    #[derive(Copy, Clone, Eq, PartialEq)]
    struct client_flag: u64 {
        const TERMINAL           = 0x0000000001u64;
        const LOGIN              = 0x0000000002u64;
        const EXIT               = 0x0000000004u64;
        const REDRAWWINDOW       = 0x0000000008u64;
        const REDRAWSTATUS       = 0x0000000010u64;
        const REPEAT             = 0x0000000020u64;
        const SUSPENDED          = 0x0000000040u64;
        const ATTACHED           = 0x0000000080u64;
        const EXITED             = 0x0000000100u64;
        const DEAD               = 0x0000000200u64;
        const REDRAWBORDERS      = 0x0000000400u64;
        const READONLY           = 0x0000000800u64;
        const NOSTARTSERVER      = 0x0000001000u64;
        const CONTROL            = 0x0000002000u64;
        const CONTROLCONTROL     = 0x0000004000u64;
        const FOCUSED            = 0x0000008000u64;
        const UTF8               = 0x0000010000u64;
        const IGNORESIZE         = 0x0000020000u64;
        const IDENTIFIED         = 0x0000040000u64;
        const STATUSFORCE        = 0x0000080000u64;
        const DOUBLECLICK        = 0x0000100000u64;
        const TRIPLECLICK        = 0x0000200000u64;
        const SIZECHANGED        = 0x0000400000u64;
        const STATUSOFF          = 0x0000800000u64;
        const REDRAWSTATUSALWAYS = 0x0001000000u64;
        const REDRAWOVERLAY      = 0x0002000000u64;
        const CONTROL_NOOUTPUT   = 0x0004000000u64;
        const DEFAULTSOCKET      = 0x0008000000u64;
        const STARTSERVER        = 0x0010000000u64;
        const REDRAWMENU         = 0x0020000000u64;
        const NOFORK           = 0x0040000000u64;
        const REDRAWSCROLLBARS   = 0x0080000000u64;
        const CONTROL_PAUSEAFTER = 0x0100000000u64;
        const CONTROL_WAITEXIT   = 0x0200000000u64;
        const WINDOWSIZECHANGED  = 0x0400000000u64;
        const CONTROL_NEWLAYOUTS = 0x0800000000u64;
        const BRACKETPASTING    = 0x1000000000u64;
        const ASSUMEPASTING      = 0x2000000000u64;
        const WRITE_ACK          = 0x4000000000u64;
        const NO_DETACH_ON_DESTROY = 0x8000000000u64;
        const CONTROL_DISCARD    = 0x10000000000u64;
    }
}

const CLIENT_ALLREDRAWFLAGS: client_flag = client_flag::REDRAWWINDOW
    .union(client_flag::REDRAWSTATUS)
    .union(client_flag::REDRAWSTATUSALWAYS)
    .union(client_flag::REDRAWBORDERS)
    .union(client_flag::REDRAWOVERLAY)
    .union(client_flag::REDRAWMENU);
const CLIENT_UNATTACHEDFLAGS: client_flag = client_flag::DEAD
    .union(client_flag::SUSPENDED)
    .union(client_flag::EXIT);
const CLIENT_NODETACHFLAGS: client_flag = client_flag::DEAD.union(client_flag::EXIT);
const CLIENT_NOSIZEFLAGS: client_flag = client_flag::DEAD
    .union(client_flag::SUSPENDED)
    .union(client_flag::EXIT);

/// Maximum time to be pasting.
const CLIENT_PASTE_TIME_LIMIT: time_t = 5;

bitflags::bitflags! {
    #[repr(transparent)]
    #[derive(Copy, Clone, Default, Eq, PartialEq)]
    struct prompt_flags: u32 {
        const PROMPT_SINGLE = 0x1;
        const PROMPT_NUMERIC = 0x2;
        const PROMPT_INCREMENTAL = 0x4;
        const PROMPT_NOFORMAT = 0x8;
        const PROMPT_KEY = 0x10;
        const PROMPT_ACCEPT = 0x20;
        const PROMPT_QUOTENEXT = 0x40;
        const PROMPT_BSPACE_EXIT = 0x80;
        const PROMPT_NOFREEZE = 0x100;
        const PROMPT_COMMANDMODE = 0x200;
        const PROMPT_ISPANE = 0x400;
        const PROMPT_ISMODE = 0x800;
        const PROMPT_EDITARROWS = 0x1000;
    }
}

#[repr(C)]
struct client {
    /// The name of the client (its terminal, or `client-PID`), or none until the identify
    /// messages end (the bytes before the NUL of a C string, none is the null pointer of C). All
    /// zero bytes are none. Read it with `client_name_of`.
    name: Option<Box<[u8]>>,
    /// The peer of the client in the peers table: none before the client has one and after it is
    /// lost. All zero bytes are none.
    peer: Option<PeerId>,
    /// The name of the user of the peer, made by the first format that asks for it. The strings of
    /// a client (this one, `title`, `path`, `cwd`, `term_name`, `ttyname`, `exit_session` and
    /// `exit_message`) are the bytes before the NUL of the C string, and none is the null pointer
    /// of C. They are boxed slices: all zero bytes are none, as the client is made from zero
    /// bytes.
    user: Option<Box<[u8]>>,

    control_state: Option<Box<ControlState>>,
    pause_age: c_uint,

    pid: pid_t,
    /// The input descriptor of the client (its stdin, from the identify messages), or none. The
    /// client owns it: it closes when the field is dropped or taken. The fields are boxed because
    /// all zero bytes are none, as the client is made from zero bytes (a bare `Option<OwnedFd>` is
    /// none at -1, and at zero it would own descriptor 0).
    fd: Option<Box<std::os::fd::OwnedFd>>,
    /// The output descriptor of the client (its stdout), or none: see `fd`.
    out_fd: Option<Box<std::os::fd::OwnedFd>>,
    retval: c_int,

    creation_time: timeval,
    activity_time: timeval,
    last_activity_time: timeval,

    /// The environment that the client sent. The client owns it. All zero bytes are none.
    environ: Option<Box<Environ>>,

    title: Option<Box<[u8]>>,
    path: Option<Box<[u8]>>,
    cwd: Option<Box<[u8]>>,
    progress_bar: progress_bar,

    term_name: Option<Box<[u8]>>,
    term_features: c_int,
    term_nofeatures: c_int,
    /// The XTVERSION reply of the terminal (the bytes before the NUL of a C string), or none. All
    /// zero bytes are none.
    term_type: Option<Box<[u8]>>,
    /// The capabilities that the terminal sent, in the order they came (each is the bytes before
    /// the NUL of the C string). None for no capability: all zero bytes are none.
    term_caps: Option<Box<[Box<[u8]>]>>,

    ttyname: Option<Box<[u8]>>,
    tty: tty,

    discarded: usize,
    redraw: usize,

    /// The cached scene of the window the client draws (see `screen_redraw.rs`).
    redraw_scene: Option<Box<redraw_scene>>,

    repeat_timer: Timer,

    click_timer: Timer,
    click_loc: c_int,
    click_wp: c_int,

    exit_timer: Timer,
    click_button: c_uint,
    click_event: mouse_event,

    status: status_line,
    /// The timer that redraws the status line for an animation of a format (see `cycle_start_timer` in `format.rs`).
    cycle_timer: Timer,
    theme: client_theme,
    /// The terminal colour for each theme colour, 8 (default) if none.
    theme_colours: [i32; COLOUR_THEME_COUNT],

    flags: client_flag,

    exit_type: exit_type,
    exit_msgtype: msgtype,
    exit_session: Option<Box<[u8]>>,
    exit_message: Option<Box<[u8]>>,

    /// The key table of the client, or none until the client is made. The client holds a reference
    /// to the table. All zero bytes are none.
    keytable: Option<KeyTableId>,
    last_key: key_code,
    paste_time: time_t,

    message_ignore_keys: c_int,
    message_ignore_styles: c_int,
    /// The text of the message of the status line (no NUL), or none. All zero bytes are none.
    message_string: Option<Box<[u8]>>,
    /// The timer that clears the message (`display-time`). Its callback gets the ID of the client
    /// in the bits.
    message_timer: Timer,

    /// The open prompt of the status line, or none. Write it with `status_store_prompt`.
    prompt_id: Option<PromptId>,

    /// The session of the client, or none. Set only by `client_store_session`. All zero bytes are
    /// none, as the client is made from zero bytes. Read it as a pointer with `session_ptr`.
    session: Option<SessionId>,
    /// The session that the client had before. The session can be freed: C leaves the pointer as
    /// it is, so this ID says which session it was. Set only by `client_save_last_session_id` and
    /// `client_clear_last_session_id`. All zero bytes are none.
    last_session: Option<SessionId>,

    references: c_int,

    /// The window that `pan_ox` and `pan_oy` are for, or none. All zero bytes are none.
    pan_window: Option<WindowId>,
    pan_ox: c_uint,
    pan_oy: c_uint,

    /// The overlay that the client shows: what it does and the ID of its popup. Zero bytes are
    /// none.
    overlay: Option<(&'static overlay_ops, PopupId)>,
    /// True while the overlay hides cells: the tty asks it which cells it may draw. The popup
    /// turns it off while it draws its own cells, and while it parses the output of its job.
    overlay_clip: bool,

    files: client_files,
    source_file_depth: c_uint,

    /// Internal ID: the key in the client table, in arrival order.
    id: u64,

    /// The agents sidebar (`src/agent_sidebar.rs`). All zero means hidden.
    agent_sidebar: AgentSidebar,
}

/// A field of a client that holds a C string (see `client::text`).
#[derive(Clone, Copy)]
enum ClientText {
    Name,
    User,
    TermName,
    TermType,
    TtyName,
    /// The name of the key table of the client.
    KeyTable,
}

/// The name of a client (`client::name`), or "(null)" for a client with none, as `%s` of C prints a
/// null pointer. It takes the field, not the client: the callers of the tty code hold a reference
/// to another field of the client while they log.
fn client_name_of(name: &Option<Box<[u8]>>) -> &[u8] {
    name.as_deref().unwrap_or(b"(null)")
}

impl client {
    /// The session of the client as a pointer, or null if it has none (adapter for old code).
    fn session_ptr(&self) -> *mut session {
        self.session.map_or(null_mut(), session_ptr_any)
    }

    /// The text of a field: none if the field is null (the client has not sent it yet). The bytes
    /// are those of the C string, up to its NUL.
    fn text(&self, which: ClientText) -> Option<Vec<u8>> {
        match which {
            ClientText::Name => self.name.as_deref().map(<[u8]>::to_vec),
            ClientText::User => self.user.as_deref().map(<[u8]>::to_vec),
            ClientText::TermName => self.term_name.as_deref().map(<[u8]>::to_vec),
            ClientText::TermType => self.term_type.as_deref().map(<[u8]>::to_vec),
            ClientText::TtyName => self.ttyname.as_deref().map(<[u8]>::to_vec),
            // The client holds a reference to its key table, so the table is there while the client
            // is, also when it left the index.
            ClientText::KeyTable => self.keytable.and_then(key_table_name_any),
        }
    }

    /// The number of colours of the terminal: none if it is not started or has no terminal
    /// description.
    fn tty_colours(&self) -> Option<u32> {
        let term = self.tty.term;
        if !self.tty.flags.intersects(tty_flags::TTY_STARTED) || term.is_null() {
            return None;
        }
        // SAFETY: a terminal that is started has its terminal description, which `tty_term_free`
        // frees when the terminal stops, and the caller has the client.
        unsafe {
            Some(if (*term).flags.intersects(term_flags::TERM_RGBCOLOURS) {
                16777216
            } else if (*term).flags.intersects(term_flags::TERM_256COLOURS) {
                256
            } else {
                match tty_term_number(term, tty_code_code::TTYC_COLORS) as u32 {
                    0..8 => 2,
                    8..16 => 8,
                    _ => 16,
                }
            })
        }
    }

    /// Does the terminal lack the `Ms` capability in a valid form (`TERM_INVALIDMS`)? It is false
    /// if the client has no terminal description.
    fn has_invalid_ms(&self) -> bool {
        let term = self.tty.term;
        // SAFETY: the terminal description of a client is valid while the client is (`tty_term_free`
        // frees it when the terminal stops, and nothing runs while the caller has the client).
        !term.is_null() && unsafe { (*term).flags.intersects(term_flags::TERM_INVALIDMS) }
    }

    /// Is the client attached to a session and able to show a mode (`choose-client` lists these)?
    fn is_attached(&self) -> bool {
        self.session.is_some() && !self.flags.intersects(CLIENT_UNATTACHEDFLAGS)
    }

    /// The environment of the client, or none if it has none.
    fn environ_ref(&self) -> Option<&Environ> {
        self.environ.as_deref()
    }

    /// The number of the input descriptor, or -1 if there is none (for the readers that take a
    /// number, as in C). The client still owns the descriptor.
    fn fd_raw(&self) -> c_int {
        self.fd
            .as_deref()
            .map_or(-1, std::os::fd::AsRawFd::as_raw_fd)
    }

    /// The number of the output descriptor, or -1 if there is none: see `fd_raw`.
    fn out_fd_raw(&self) -> c_int {
        self.out_fd
            .as_deref()
            .map_or(-1, std::os::fd::AsRawFd::as_raw_fd)
    }
}

/// Monitor.
#[repr(i32)]
#[derive(Copy, Clone, Eq, PartialEq)]
enum monitor_type {
    MONITOR_SESSION,
    MONITOR_PANE,
    MONITOR_ALL_PANES,
    MONITOR_WINDOW,
    MONITOR_ALL_WINDOWS,
}
/// Report the first value of a subscription as a change.
const MONITOR_NOTIFY_INITIAL: u32 = 0x1;
/// Report only a value that is true.
const MONITOR_NOTIFY_TRUE: u32 = 0x2;
/// A change that a monitor reports: the strings end at their first NUL, as C strings do.
struct monitor_change<'a> {
    name: &'a [u8],
    value: &'a [u8],
    last: Option<&'a [u8]>,

    c: *mut client,
    s: *mut session,
    wl: *mut winlink,
    wp: *mut window_pane,
}
type monitor_cb = unsafe fn(*mut monitor_change<'_>, *mut c_void);

const KEY_BINDING_REPEAT: i32 = 0x1;

/// A key binding. It is in a table of bindings as a `Box`, so the pointer that old code keeps
/// stays valid until the binding is removed from the table (see `key_bindings_.rs`). A binding
/// holds one reference of its command list. The note has no NUL.
struct key_binding {
    key: key_code,
    cmdlist: std::rc::Rc<cmd_list>,
    note: Option<Vec<u8>>,

    flags: i32,
}

/// The bindings of a key table by key, in key order.
type key_bindings = std::collections::BTreeMap<key_code, Box<key_binding>>;

/// A key table. It is in `ServerState::key_tables` (the box keeps its address while old code uses
/// a pointer), and its name is in the index of the names. The references to it are in its entry.
struct key_table {
    /// The name, which the bindings of the table point to (`key_binding::tablename`).
    name: CString,
    id: KeyTableId,
    activity_time: timeval,
    key_bindings: key_bindings,
    default_key_bindings: key_bindings,
}

// Option data.

// Option table entries.
#[repr(i32)]
#[derive(Clone, Copy, PartialEq, Eq)]
enum options_table_type {
    OPTIONS_TABLE_STRING,
    OPTIONS_TABLE_NUMBER,
    OPTIONS_TABLE_KEY,
    OPTIONS_TABLE_COLOUR,
    OPTIONS_TABLE_FLAG,
    OPTIONS_TABLE_CHOICE,
    OPTIONS_TABLE_COMMAND,
}

const OPTIONS_TABLE_SERVER: i32 = 0x1;
const OPTIONS_TABLE_SESSION: i32 = 0x2;
const OPTIONS_TABLE_WINDOW: i32 = 0x4;
const OPTIONS_TABLE_PANE: i32 = 0x8;

const OPTIONS_TABLE_IS_ARRAY: i32 = 0x1;
const OPTIONS_TABLE_IS_HOOK: i32 = 0x2;
const OPTIONS_TABLE_IS_STYLE: i32 = 0x4;
const OPTIONS_TABLE_IS_COLOUR: i32 = 0x8;

#[repr(C)]
struct options_table_entry {
    name: &'static str,
    type_: options_table_type,
    scope: i32,
    flags: i32,
    minimum: u32,
    maximum: u32,

    choices: &'static [&'static str],

    default_str: Option<&'static str>,
    default_num: c_longlong,
    /// The items of an array option; empty for an option that uses `default_str`.
    default_arr: &'static [&'static str],

    separator: Option<&'static str>,
    pattern: Option<&'static CStr>,

    text: Option<&'static str>,
    unit: Option<&'static str>,
}

impl options_table_entry {
    pub const fn const_default() -> Self {
        Self {
            name: "",
            type_: options_table_type::OPTIONS_TABLE_STRING,
            scope: 0,
            flags: 0,
            minimum: 0,
            maximum: 0,
            choices: &[],
            default_str: None,
            default_num: 0,
            default_arr: &[],
            separator: None,
            pattern: None,
            text: None,
            unit: None,
        }
    }
}

#[repr(C)]
struct options_name_map {
    from: &'static str,
    to: &'static str,
}
impl options_name_map {
    const fn new(from: &'static str, to: &'static str) -> Self {
        Self { from, to }
    }
}

bitflags::bitflags! {
    #[repr(transparent)]
    #[derive(Copy, Clone, Eq, PartialEq)]
    struct spawn_flags: i32 {
        const SPAWN_KILL = 0x1;
        const SPAWN_DETACHED = 0x2;
        const SPAWN_RESPAWN = 0x4;
        const SPAWN_BEFORE = 0x8;
        const SPAWN_NONOTIFY = 0x10;
        const SPAWN_FULLSIZE = 0x20;
        const SPAWN_EMPTY = 0x40;
        const SPAWN_ZOOM = 0x80;
        const SPAWN_FLOATING = 0x100;
        const SPAWN_HORIZONTAL = 0x200;
        const SPAWN_SPLIT = 0x400;
        const SPAWN_MODAL = 0x800;
        const SPAWN_FLOATOVERZOOM = 0x1000;
    }
}

// TODO inline these and remove the definitions
const SPAWN_KILL: spawn_flags = spawn_flags::SPAWN_KILL;
const SPAWN_DETACHED: spawn_flags = spawn_flags::SPAWN_DETACHED;
const SPAWN_RESPAWN: spawn_flags = spawn_flags::SPAWN_RESPAWN;
const SPAWN_BEFORE: spawn_flags = spawn_flags::SPAWN_BEFORE;
const SPAWN_NONOTIFY: spawn_flags = spawn_flags::SPAWN_NONOTIFY;
const SPAWN_FULLSIZE: spawn_flags = spawn_flags::SPAWN_FULLSIZE;
const SPAWN_EMPTY: spawn_flags = spawn_flags::SPAWN_EMPTY;
const SPAWN_ZOOM: spawn_flags = spawn_flags::SPAWN_ZOOM;

/// Spawn common context.
#[repr(C)]
struct spawn_context {
    /// The ID of the command queue item, plus one (so that the zeroed value is none).
    item: Option<std::num::NonZeroU64>,

    s: *mut session,
    wl: *mut winlink,
    tc: *mut client,

    wp0: *mut window_pane,
    /// The ID of the layout cell of the new pane, plus one (so that the zeroed value is none).
    lc: Option<std::num::NonZeroU64>,

    name: *const u8,
    argv: *mut *mut u8,
    argc: i32,
    environ: *mut Environ,

    idx: i32,
    cwd: *const u8,

    flags: spawn_flags,
}

impl spawn_context {
    /// Set the command queue item that makes the window or pane.
    fn set_item(&mut self, item: CmdqItemId) {
        self.item = std::num::NonZeroU64::new(item.0.wrapping_add(1));
    }

    /// The command queue item that makes the window or pane, if there is one.
    fn item(&self) -> Option<CmdqItemId> {
        self.item.map(|id| CmdqItemId(id.get().wrapping_sub(1)))
    }

    /// Set the layout cell of the new pane.
    fn set_cell(&mut self, lc: LayoutCellId) {
        self.lc = std::num::NonZeroU64::new(lc.0.wrapping_add(1));
    }

    /// The layout cell of the new pane, if there is one.
    fn cell(&self) -> Option<LayoutCellId> {
        self.lc.map(|id| LayoutCellId(id.get().wrapping_sub(1)))
    }
}

const WINDOW_MINIMUM: u32 = PANE_MINIMUM;
const WINDOW_MAXIMUM: u32 = 10_000;

#[repr(i32)]
enum exit_type {
    #[expect(dead_code)]
    CLIENT_EXIT_RETURN,
    CLIENT_EXIT_SHUTDOWN,
    CLIENT_EXIT_DETACH,
}

bitflags::bitflags! {
    #[repr(transparent)]
    #[derive(Copy, Clone, Default, Eq, PartialEq)]
    struct job_flag: i32 {
        const JOB_NOWAIT = 1;
        const JOB_KEEPWRITE = 2;
        const JOB_PTY = 4;
        const JOB_DEFAULTSHELL = 8;
        const JOB_SHOWSTDERR = 0x10;
    }
}

/// A static C string that a table of a `static` can hold, and that old code reads as a pointer.
#[derive(Copy, Clone)]
struct SyncCharPtr(&'static CStr);
impl SyncCharPtr {
    const fn new(value: &'static CStr) -> Self {
        Self(value)
    }
    const fn as_ptr(&self) -> *const u8 {
        self.0.as_ptr().cast()
    }
}

unsafe fn _s(ptr: impl ToU8Ptr) -> DisplayCStrPtr {
    DisplayCStrPtr(ptr.to_u8_ptr())
}
trait ToU8Ptr {
    fn to_u8_ptr(self) -> *const u8;
}
impl ToU8Ptr for *mut u8 {
    fn to_u8_ptr(self) -> *const u8 {
        self.cast()
    }
}
impl ToU8Ptr for *const u8 {
    fn to_u8_ptr(self) -> *const u8 {
        self
    }
}
impl ToU8Ptr for *mut i8 {
    fn to_u8_ptr(self) -> *const u8 {
        self.cast()
    }
}
impl ToU8Ptr for *const i8 {
    fn to_u8_ptr(self) -> *const u8 {
        self.cast()
    }
}
impl ToU8Ptr for SyncCharPtr {
    fn to_u8_ptr(self) -> *const u8 {
        self.as_ptr()
    }
}
// TODO struct should have some sort of lifetime
/// Display wrapper for a *`c_char` pointer
#[repr(transparent)]
struct DisplayCStrPtr(*const u8);
impl std::fmt::Display for DisplayCStrPtr {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        if self.0.is_null() {
            return f.write_str("(null)");
        }

        // TODO alignment

        let len = if let Some(width) = f.precision() {
            unsafe { libc::strnlen(self.0, width) }
        } else if let Some(width) = f.width() {
            unsafe { libc::strnlen(self.0, width) }
        } else {
            unsafe { libc::strlen(self.0) }
        };

        let s: &[u8] = unsafe { std::slice::from_raw_parts(self.0, len) };
        let s = std::str::from_utf8(s).unwrap_or("%s-invalid-utf8");
        f.write_str(s)
    }
}

/// The safe twin of `_s` for bytes that are not a C string pointer. It prints
/// by the same rules (see `DisplayCStrPtr`): it stops at the first NUL, a
/// precision or a width is the most bytes it prints, and bytes that are not
/// valid UTF-8 print as `%s-invalid-utf8`.
fn _b(bytes: &[u8]) -> DisplayBytes<'_> {
    DisplayBytes(bytes)
}
struct DisplayBytes<'a>(&'a [u8]);
impl std::fmt::Display for DisplayBytes<'_> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let len = self.0.iter().position(|&b| b == 0).unwrap_or(self.0.len());
        let len = f
            .precision()
            .or(f.width())
            .map_or(len, |most| most.min(len));
        let s = std::str::from_utf8(self.0.split_at(len).0).unwrap_or("%s-invalid-utf8");
        f.write_str(s)
    }
}

// TOOD make usable in const context
// https://stackoverflow.com/a/63904992
macro_rules! function_name {
    () => {{
        fn f() {}
        fn type_name_of<T>(_: T) -> &'static str {
            std::any::type_name::<T>()
        }
        let name = type_name_of(f);

        // Find and cut the rest of the path
        match &name[..name.len() - 3].rfind(':') {
            Some(pos) => &name[pos + 1..name.len() - 3],
            None => &name[..name.len() - 3],
        }
    }};
}
pub(crate) use function_name;

/// The items of `a1`, then the items of `a2` (for a table of a `static`: the lengths are checked
/// when the table is built). The two arrays have at least one item between them: the new array is
/// filled with the first item before the copy.
const fn concat_array<const N: usize, const M: usize, const O: usize, T: Copy>(
    a1: [T; N],
    a2: [T; M],
) -> [T; O] {
    assert!(N + M == O);
    assert!(N + M > 0);

    let mut out = [if N > 0 { a1[0] } else { a2[0] }; O];

    let mut i: usize = 0;
    while i < N {
        out[i] = a1[i];
        i += 1;
    }
    while i < N + M {
        out[i] = a2[i - N];
        i += 1;
    }

    out
}

pub(crate) unsafe fn cstr_to_str<'a>(ptr: *const u8) -> Cow<'a, str> {
    unsafe { cstr_to_str_(ptr).unwrap() }
}

/// C strings hold bytes, not always UTF-8 (argv, shell output, pane
/// titles). Borrow valid UTF-8; copy anything else with U+FFFD for each
/// bad sequence, so bad bytes never panic the server.
pub(crate) unsafe fn cstr_to_str_<'a>(ptr: *const u8) -> Option<Cow<'a, str>> {
    unsafe {
        if ptr.is_null() {
            return None;
        }
        let len = libc::strlen(ptr);

        let bytes = std::slice::from_raw_parts(ptr.cast::<u8>(), len);

        Some(String::from_utf8_lossy(bytes))
    }
}

/// The bytes of a C string, none for a null pointer.
///
/// # Safety
/// `p` is null or a NUL-terminated string which lives as long as `'a`.
pub(crate) unsafe fn cstr_bytes<'a>(p: *const u8) -> Option<&'a [u8]> {
    // SAFETY: as the caller says.
    (!p.is_null()).then(|| unsafe { std::ffi::CStr::from_ptr(p.cast()) }.to_bytes())
}

/// The bytes of `s` before its first NUL: the text a C function reads from it.
pub(crate) fn until_nul(s: &[u8]) -> &[u8] {
    s.split_at(s.iter().position(|&b| b == 0).unwrap_or(s.len()))
        .0
}

/// The raw bytes as an `OsStr`, for paths and environment values, which must
/// not change (`cstr_to_str` would replace bytes that are not UTF-8).
pub(crate) unsafe fn cstr_to_os<'a>(ptr: *const u8) -> &'a std::ffi::OsStr {
    use std::os::unix::ffi::OsStrExt as _;
    unsafe { std::ffi::OsStr::from_bytes(CStr::from_ptr(ptr.cast()).to_bytes()) }
}

// ideally we could just use c string literal until we transition to &str everywhere
// unfortunately, some platforms people use have
macro_rules! c {
    ($s:literal) => {{
        // Checked at compile time: a literal with a NUL inside does not build.
        const S: &::core::ffi::CStr = $crate::cstring_concat!($s);
        S.as_ptr().cast::<u8>()
    }};
}
pub(crate) use c;

macro_rules! const_unwrap_result {
    ($e:expr) => {
        match $e {
            Ok(value) => value,
            _ => panic!("const_unwrap_result"),
        }
    };
}
pub(crate) use const_unwrap_result;

macro_rules! cstring_concat {
    ($($e:expr),* $(,)?) => {
        $crate::const_unwrap_result!(::core::ffi::CStr::from_bytes_with_nul(concat!($($e),*, "\0").as_bytes()))
    };
}
pub(crate) use cstring_concat;

trait Reverseable {
    fn maybe_reverse(self, reversed: bool) -> Self;
}
impl Reverseable for cmp::Ordering {
    fn maybe_reverse(self, reversed: bool) -> Self {
        if reversed { self.reverse() } else { self }
    }
}

#[cfg(test)]
mod static_table_tests {
    use super::*;

    /// A table built when the program is compiled, as the tables of the input parser are.
    static JOINED: [u8; 5] = concat_array([1, 2], [3, 4, 5]);
    static JOINED_WITH_EMPTY: [u8; 3] = concat_array([], [7, 8, 9]);
    static NAMES: [SyncCharPtr; 2] = [SyncCharPtr::new(c"first"), SyncCharPtr::new(c"second")];

    #[test]
    fn concat_array_keeps_the_items_in_order() {
        assert_eq!(JOINED, [1, 2, 3, 4, 5]);
        assert_eq!(JOINED_WITH_EMPTY, [7, 8, 9]);
        let tail: [u8; 2] = concat_array([6, 5], []);
        assert_eq!(tail, [6, 5]);
    }

    #[test]
    fn a_static_c_string_gives_its_pointer() {
        // SAFETY: the pointers are the ones of C strings that live for ever.
        let names = NAMES.map(|name| unsafe { CStr::from_ptr(name.as_ptr().cast()) });
        assert_eq!(names, [c"first", c"second"]);
    }

    #[test]
    fn cstr_bytes_of_null_and_a_string() {
        // SAFETY: a null pointer and a NUL-terminated string.
        unsafe {
            assert_eq!(cstr_bytes(std::ptr::null()), None);
            assert_eq!(cstr_bytes(c"ab".as_ptr().cast()), Some(&b"ab"[..]));
            assert_eq!(cstr_bytes(c"".as_ptr().cast()), Some(&b""[..]));
        }
    }
}

#[cfg(test)]
mod display_string_tests {
    use super::*;

    /// How a test formats the string.
    #[derive(Clone, Copy)]
    enum Spec {
        Plain,
        /// `{:.N}`
        Precision(usize),
        /// `{:N}`
        Width(usize),
        /// `{:W.P}`
        WidthPrecision(usize, usize),
    }

    /// Format `bytes` (they have no NUL terminator) with one of the Display
    /// wrappers of a C string.
    type Render = fn(&[u8], Spec) -> String;

    fn render_s(bytes: &[u8], spec: Spec) -> String {
        let mut c_string = bytes.to_vec();
        c_string.push(0);
        let ptr = c_string.as_ptr();
        // SAFETY: `c_string` ends with a NUL and lives for the whole call.
        match spec {
            Spec::Plain => format!("{}", unsafe { _s(ptr) }),
            Spec::Precision(p) => format!("{:.*}", p, unsafe { _s(ptr) }),
            Spec::Width(w) => format!("{:w$}", unsafe { _s(ptr) }),
            Spec::WidthPrecision(w, p) => format!("{:w$.p$}", unsafe { _s(ptr) }),
        }
    }

    fn render_b(bytes: &[u8], spec: Spec) -> String {
        match spec {
            Spec::Plain => format!("{}", _b(bytes)),
            Spec::Precision(p) => format!("{:.*}", p, _b(bytes)),
            Spec::Width(w) => format!("{:w$}", _b(bytes)),
            Spec::WidthPrecision(w, p) => format!("{:w$.p$}", _b(bytes)),
        }
    }

    const RENDERERS: &[(&str, Render)] = &[("_s", render_s), ("_b", render_b)];

    /// The result of `_s` today and of `_b`, also where it looks wrong: a width cuts the
    /// string like a precision does and never pads, and bytes that are not
    /// valid UTF-8 (after the cut) give a fixed text.
    #[test]
    fn display_rules() {
        use Spec::*;
        const BAD: &str = "%s-invalid-utf8";
        let cases: &[(&str, &[u8], Spec, &str)] = &[
            ("empty", b"", Plain, ""),
            ("plain", b"hello", Plain, "hello"),
            ("stop at NUL", b"ab\0cd", Plain, "ab"),
            ("NUL first", b"\0abc", Plain, ""),
            ("precision cuts", b"hello", Precision(3), "hel"),
            ("precision 0", b"hello", Precision(0), ""),
            ("precision no pad", b"hello", Precision(10), "hello"),
            ("precision after NUL", b"ab\0cd", Precision(4), "ab"),
            ("width cuts", b"hello", Width(3), "hel"),
            ("width 0", b"hello", Width(0), ""),
            ("width no pad", b"hello", Width(10), "hello"),
            ("width after NUL", b"ab\0cd", Width(4), "ab"),
            (
                "precision wins over width",
                b"hello",
                WidthPrecision(4, 2),
                "he",
            ),
            (
                "precision 0 wins over width",
                b"hello",
                WidthPrecision(4, 0),
                "",
            ),
            ("utf-8", "h\u{e9}llo".as_bytes(), Plain, "h\u{e9}llo"),
            (
                "cut inside a character",
                "\u{e9}".as_bytes(),
                Precision(1),
                BAD,
            ),
            (
                "cut after a character",
                "\u{e9}x".as_bytes(),
                Precision(2),
                "\u{e9}",
            ),
            ("invalid byte", b"f\xffo", Plain, BAD),
            ("invalid byte cut before", b"f\xffo", Precision(1), "f"),
            ("invalid byte cut after", b"f\xffo", Precision(2), BAD),
            ("invalid byte after NUL", b"ab\0\xff", Plain, "ab"),
            ("invalid byte, width", b"f\xffo", Width(3), BAD),
            ("lone lead byte", b"\xc3", Plain, BAD),
            ("overlong", b"\xc0\x80", Plain, BAD),
            ("surrogate", b"\xed\xa0\x80", Plain, BAD),
        ];
        for (name, render) in RENDERERS {
            for (case, bytes, spec, want) in cases {
                assert_eq!(render(bytes, *spec), *want, "{name}: {case}");
            }
        }
    }

    #[test]
    fn null_pointer() {
        let null: *const u8 = std::ptr::null();
        // SAFETY: a null pointer is allowed.
        unsafe {
            assert_eq!(format!("{}", _s(null)), "(null)");
            assert_eq!(format!("{:.2}", _s(null)), "(null)");
            assert_eq!(format!("{:8}", _s(null)), "(null)");
            assert_eq!(format!("{}", _s(null.cast_mut())), "(null)");
        }
    }
}
