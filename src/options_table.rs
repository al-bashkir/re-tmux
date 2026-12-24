// Copyright (c) 2011 Nicholas Marriott <nicholas.marriott@gmail.com>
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

// This file has a tables with all the server, session and window
// options. These tables are the master copy of the options with their real
//(user-visible) types, range limits and default values. At start these are
// copied into the runtime global options trees (which only has number and
// string types). These tables are then used to look up the real type when the
// user sets an option or its value needs to be shown.

// Choice option type lists.
static OPTIONS_TABLE_MODE_KEYS_LIST: [&str; 2] = ["emacs", "vi"];
static OPTIONS_TABLE_UNICODE_CLUSTER_WIDTH_LIST: [&str; 3] = ["1", "2", "separate"];
static OPTIONS_TABLE_CLOCK_MODE_STYLE_LIST: [&str; 4] =
    ["12", "24", "12-with-seconds", "24-with-seconds"];
static OPTIONS_TABLE_STATUS_LIST: [&str; 6] = ["off", "on", "2", "3", "4", "5"];
static OPTIONS_TABLE_MESSAGE_LINE_LIST: [&str; 5] = ["0", "1", "2", "3", "4"];
static OPTIONS_TABLE_STATUS_KEYS_LIST: [&str; 2] = ["emacs", "vi"];
static OPTIONS_TABLE_STATUS_JUSTIFY_LIST: [&str; 4] =
    ["left", "centre", "right", "absolute-centre"];
static OPTIONS_TABLE_STATUS_POSITION_LIST: [&str; 2] = ["top", "bottom"];
static OPTIONS_TABLE_SIDE_STATUS_LIST: [&str; 3] = ["off", "left", "right"];
static OPTIONS_TABLE_BELL_ACTION_LIST: [&str; 4] = ["none", "any", "current", "other"];
static OPTIONS_TABLE_VISUAL_BELL_LIST: [&str; 3] = ["off", "on", "both"];
static OPTIONS_TABLE_CURSOR_STYLE_LIST: [&str; 7] = [
    "default",
    "blinking-block",
    "block",
    "blinking-underline",
    "underline",
    "blinking-bar",
    "bar",
];
static OPTIONS_TABLE_COPY_CURSOR_STYLE_LIST: [&str; 8] = [
    "inherit",
    "default",
    "blinking-block",
    "block",
    "blinking-underline",
    "underline",
    "blinking-bar",
    "bar",
];
static OPTIONS_TABLE_PANE_SCROLLBARS_LIST: [&str; 4] = ["off", "modal", "on", "auto-hide"];
static OPTIONS_TABLE_PANE_SCROLLBARS_POSITION_LIST: [&str; 2] = ["right", "left"];
static OPTIONS_TABLE_PANE_STATUS_LIST: [&str; 5] =
    ["off", "top", "bottom", "top-floating", "bottom-floating"];
static OPTIONS_TABLE_PANE_BORDER_INDICATORS_LIST: [&str; 4] = ["off", "colour", "arrows", "both"];
static OPTIONS_TABLE_PANE_BORDER_LINES_LIST: [&str; 8] = [
    "single", "double", "heavy", "simple", "number", "spaces", "none", "rounded",
];
static OPTIONS_TABLE_PANE_BORDER_TYPE_LIST: [&str; 3] = ["joined", "separate", "separate-active"];
static OPTIONS_TABLE_MENU_BORDER_LINES_LIST: [&str; 7] = [
    "single", "double", "heavy", "simple", "rounded", "padded", "none",
];
static OPTIONS_TABLE_SET_CLIPBOARD_LIST: [&str; 3] = ["off", "external", "on"];
static OPTIONS_TABLE_GET_CLIPBOARD_LIST: [&str; 4] = ["off", "buffer", "request", "both"];
static OPTIONS_TABLE_WINDOW_SIZE_LIST: [&str; 4] = ["largest", "smallest", "manual", "latest"];
static OPTIONS_TABLE_REMAIN_ON_EXIT_LIST: [&str; 5] = ["off", "on", "failed", "key", "failed-key"];
static OPTIONS_TABLE_DESTROY_UNATTACHED_LIST: [&str; 4] = ["off", "on", "keep-last", "keep-group"];
static OPTIONS_TABLE_DETACH_ON_DESTROY_LIST: [&str; 5] =
    ["off", "on", "no-detached", "previous", "next"];
static OPTIONS_TABLE_EXTENDED_KEYS_LIST: [&str; 3] = ["off", "on", "always"];
static OPTIONS_TABLE_EXTENDED_KEYS_FORMAT_LIST: [&str; 2] = ["csi-u", "xterm"];
static OPTIONS_TABLE_ALLOW_PASSTHROUGH_LIST: [&str; 3] = ["off", "on", "all"];
static OPTIONS_TABLE_THEME_LIST: [&str; 4] = ["detect", "terminal", "light", "dark"];
static OPTIONS_TABLE_COPY_MODE_LINE_NUMBERS_LIST: [&str; 5] =
    ["off", "default", "absolute", "relative", "hybrid"];

#[rustfmt::skip]
/// Map of name conversions.
pub static OPTIONS_OTHER_NAMES: [options_name_map; 8] = [
    options_name_map::new("display-panes-color", "display-panes-colour"),
    options_name_map::new("display-panes-active-color", "display-panes-active-colour"),
    options_name_map::new("clock-mode-color", "clock-mode-colour"),
    options_name_map::new("cursor-color", "cursor-colour"),
    options_name_map::new("copy-mode-cursor-color", "copy-mode-cursor-colour"),
    options_name_map::new("prompt-cursor-color", "prompt-cursor-colour"),
    options_name_map::new("prompt-command-cursor-color", "prompt-command-cursor-colour"),
    options_name_map::new("pane-colors", "pane-colours"),
];

/// Status line format.
pub const OPTIONS_TABLE_STATUS_FORMAT1: &str = concat!(
    "#[align=left range=left #{E:status-left-style}]",
    "#[push-default]",
    "#{T;=/#{status-left-length}:status-left}",
    "#[pop-default]",
    "#[norange default]",
    "#[list=on align=#{status-justify}]",
    "#[list=left-marker]<#[list=right-marker]>#[list=on]",
    "#{W:",
    "#[range=window|#{window_index} ",
    "#{E:window-status-style}",
    "#{?#{&&:#{window_last_flag},",
    "#{!=:#{E:window-status-last-style},default}}, ",
    "#{E:window-status-last-style},",
    "}",
    "#{?#{&&:#{window_bell_flag},",
    "#{!=:#{E:window-status-bell-style},default}}, ",
    "#{E:window-status-bell-style},",
    "#{?#{&&:#{||:#{window_activity_flag},",
    "#{window_silence_flag}},",
    "#{!=:",
    "#{E:window-status-activity-style},",
    "default}}, ",
    "#{E:window-status-activity-style},",
    "}",
    "}",
    "]",
    "#[push-default]",
    "#{T:window-status-format}",
    "#[pop-default]",
    "#[norange default]",
    "#{?loop_last_flag,,#{E:window-status-separator}}",
    ",",
    "#[range=window|#{window_index} list=focus ",
    "#{?#{!=:#{E:window-status-current-style},default},",
    "#{E:window-status-current-style},",
    "#{E:window-status-style}",
    "}",
    "#{?#{&&:#{window_last_flag},",
    "#{!=:#{E:window-status-last-style},default}}, ",
    "#{E:window-status-last-style},",
    "}",
    "#{?#{&&:#{window_bell_flag},",
    "#{!=:#{E:window-status-bell-style},default}}, ",
    "#{E:window-status-bell-style},",
    "#{?#{&&:#{||:#{window_activity_flag},",
    "#{window_silence_flag}},",
    "#{!=:",
    "#{E:window-status-activity-style},",
    "default}}, ",
    "#{E:window-status-activity-style},",
    "}",
    "}",
    "]",
    "#[push-default]",
    "#{T:window-status-current-format}",
    "#[pop-default]",
    "#[norange list=on default]",
    "#{?loop_last_flag,,#{E:window-status-separator}}",
    "}",
    "#[nolist align=right range=right #{E:status-right-style}]",
    "#[push-default]",
    "#{T;=/#{status-right-length}:status-right}",
    "#[pop-default]",
    "#[norange default]"
);

/// The default of `side-status-format`: the sessions (when there is more than one), with the
/// windows of the session of the client below its row, or else the windows.
const OPTIONS_TABLE_SIDE_STATUS_FORMAT: &str = {
    macro_rules! window {
        () => {
            concat!(
                "#[range=window|#{window_index} #{E:window-status-style}]",
                "#I:#W#{?window_flags,#{window_flags}, }",
                "#[norange default]#[nl]"
            )
        };
    }
    macro_rules! current {
        () => {
            concat!(
                "#[range=window|#{window_index} list=focus ",
                "#{?#{!=:#{E:window-status-current-style},default},",
                "#{E:window-status-current-style},",
                "#{E:window-status-style}",
                "}",
                "]",
                "#I:#W#{?window_flags,#{window_flags}, }",
                "#[norange list=on default]#[nl]"
            )
        };
    }
    macro_rules! branch {
        () => {
            concat!(
                "#[acs fg=themelightgrey]#{?window_end_flag,mq,tq}+",
                "#[noacs default] "
            )
        };
    }
    concat!(
        "#[list=on]",
        "#[list=left-marker]#[acs]-#[noacs]#[nl]",
        "#[list=right-marker]#[acs].#[noacs]#[nl]",
        "#{?#{e|>:#{server_sessions},1},",
        "#{S:",
        "#[range=session|#{session_id}]",
        "#{session_name}",
        "#[norange]#[nl]",
        "#{?#{==:#{session_name},#{client_session}},",
        "#{W:",
        branch!(),
        window!(),
        ",",
        branch!(),
        current!(),
        "}",
        ",}",
        "}",
        ",",
        "#{W:",
        window!(),
        ",",
        current!(),
        "}",
        "}"
    )
};

pub const OPTIONS_TABLE_STATUS_FORMAT2: &str = concat!(
    "#[align=left]",
    "#{R: ,#{e|-:#{w;T;=/#{status-left-length}:status-left},3}}P: ",
    "#[norange default]",
    "#[list=on align=#{status-justify}]",
    "#[list=left-marker]<#[list=right-marker]>#[list=on]",
    "#{P:",
    "#[range=pane|#{pane_id} ",
    "#{E:pane-status-style}",
    "]",
    "#[push-default]",
    "#{T:window-pane-status-format}",
    "#[pop-default]",
    "#[norange list=on default]",
    "#{?loop_last_flag,,#{E:window-status-separator}}",
    ",",
    "#[range=pane|#{pane_id} list=focus ",
    "#{?#{!=:#{E:pane-status-current-style},default},",
    "#{E:pane-status-current-style},",
    "#{E:pane-status-style}",
    "}",
    "]",
    "#[push-default]",
    "#{T:window-pane-current-status-format}",
    "#[pop-default]",
    "#[norange list=on default]",
    "#{?loop_last_flag,,#{E:window-status-separator}}",
    "}"
);

pub const OPTIONS_TABLE_STATUS_FORMAT3: &str = concat!(
    "#[align=left]",
    "#{R: ,#{e|-:#{w;T;=/#{status-left-length}:status-left},3}}S: ",
    "#[norange default]",
    "#[list=on align=#{status-justify}]",
    "#[list=left-marker]<#[list=right-marker]>#[list=on]",
    "#{S:",
    "#[range=session|#{session_id} ",
    "#{E:session-status-style}",
    "]",
    "#[push-default]",
    "#S#{q/h:session_alert}",
    "#[pop-default]",
    "#[norange list=on default]  ",
    ",",
    "#[range=session|#{session_id} list=focus ",
    "#{?#{!=:#{E:session-status-current-style},default},",
    "#{E:session-status-current-style},",
    "#{E:session-status-style}",
    "}",
    "]",
    "#[push-default]",
    "#S*#{q/h:session_alert}",
    "#[pop-default]",
    "#[norange list=on default] ",
    "}"
);

// The text of a hook. Unlike a plain literal, it takes concat! as well.
macro_rules! options_table_hook_text {
    ($text:expr) => {
        Some(concat!($text))
    };
}

// Helpers for hook options.
macro_rules! options_table_hook {
    ($hook_name:expr, $default_value:expr, $hook_text:expr) => {
        options_table_entry {
            name: $hook_name,
            type_: options_table_type::OPTIONS_TABLE_COMMAND,
            scope: OPTIONS_TABLE_SESSION,
            flags: OPTIONS_TABLE_IS_ARRAY | OPTIONS_TABLE_IS_HOOK,
            default_str: Some($default_value),
            separator: Some(""),
            text: options_table_hook_text!($hook_text),
            ..options_table_entry::const_default()
        }
    };
}

macro_rules! options_table_pane_hook {
    ($hook_name:expr, $default_value:expr, $hook_text:expr) => {
        options_table_entry {
            name: $hook_name,
            type_: options_table_type::OPTIONS_TABLE_COMMAND,
            scope: OPTIONS_TABLE_WINDOW | OPTIONS_TABLE_PANE,
            flags: OPTIONS_TABLE_IS_ARRAY | OPTIONS_TABLE_IS_HOOK,
            default_str: Some($default_value),
            separator: Some(""),
            text: options_table_hook_text!($hook_text),
            ..options_table_entry::const_default()
        }
    };
}

macro_rules! options_table_window_hook {
    ($hook_name:expr, $default_value:expr, $hook_text:expr) => {
        options_table_entry {
            name: $hook_name,
            type_: options_table_type::OPTIONS_TABLE_COMMAND,
            scope: OPTIONS_TABLE_WINDOW,
            flags: OPTIONS_TABLE_IS_ARRAY | OPTIONS_TABLE_IS_HOOK,
            default_str: Some($default_value),
            separator: Some(""),
            text: options_table_hook_text!($hook_text),
            ..options_table_entry::const_default()
        }
    };
}

macro_rules! options_table_after_hook {
    ($command_name:literal) => {
        options_table_hook!(
            concat!("after-", $command_name),
            "",
            concat!("Run after the ", $command_name, " command completes.")
        )
    };
}

pub static OPTIONS_TABLE: [options_table_entry;
    289 + cfg!(feature = "utempter") as usize + 3 * cfg!(feature = "images") as usize] = [
    options_table_entry {
        name: "ambiguous-width",
        type_: options_table_type::OPTIONS_TABLE_NUMBER,
        scope: OPTIONS_TABLE_SERVER,
        minimum: 1,
        maximum: 2,
        default_num: 1,
        text: Some("Width of characters with ambiguous East Asian width."),
        ..options_table_entry::const_default()
    },
    options_table_entry {
        name: "backspace",
        type_: options_table_type::OPTIONS_TABLE_KEY,
        scope: OPTIONS_TABLE_SERVER,
        default_num: b'\x7f' as i64,
        text: Some("The key to send for backspace."),
        choices: &[],
        ..options_table_entry::const_default()
    },
    options_table_entry {
        name: "buffer-limit",
        type_: options_table_type::OPTIONS_TABLE_NUMBER,
        scope: OPTIONS_TABLE_SERVER,
        minimum: 1,
        maximum: i32::MAX as u32,
        default_num: 50,
        text: Some(
            "The maximum number of automatic buffers. When this is reached, the oldest buffer is deleted.",
        ),
        choices: &[],
        ..options_table_entry::const_default()
    },
    options_table_entry {
        name: "clear-on-attach",
        type_: options_table_type::OPTIONS_TABLE_FLAG,
        scope: OPTIONS_TABLE_SERVER,
        default_num: 1,
        text: Some(
            "Whether to use the alternate screen and clear it when a client is attached. When disabled, tmux does not enter the alternate screen on attach so terminal content before tmux remains in scrollback.",
        ),
        ..options_table_entry::const_default()
    },
    options_table_entry {
        name: "command-alias",
        type_: options_table_type::OPTIONS_TABLE_STRING,
        scope: OPTIONS_TABLE_SERVER,
        flags: OPTIONS_TABLE_IS_ARRAY,
        default_str: Some(
            "split-pane=split-window,splitp=split-window,server-info=show-messages -JT,info=show-messages -JT,choose-window=choose-tree -w,choose-session=choose-tree -s,help=list-commands -h",
        ),
        separator: Some(","),
        text: Some(
            "Array of command aliases. Each entry is an alias and a command separated by '='.",
        ),
        ..options_table_entry::const_default()
    },
    options_table_entry {
        name: "codepoint-widths",
        type_: options_table_type::OPTIONS_TABLE_STRING,
        scope: OPTIONS_TABLE_SERVER,
        flags: OPTIONS_TABLE_IS_ARRAY,
        default_str: Some(""),
        separator: Some(","),
        text: Some("Array of override widths for Unicode codepoints."),
        ..options_table_entry::const_default()
    },
    options_table_entry {
        name: "copy-command",
        type_: options_table_type::OPTIONS_TABLE_STRING,
        scope: OPTIONS_TABLE_SERVER,
        default_str: Some(""),
        text: Some("Shell command run when text is copied. If empty, no command is run."),
        ..options_table_entry::const_default()
    },
    options_table_entry {
        name: "cursor-colour",
        type_: options_table_type::OPTIONS_TABLE_STRING,
        scope: OPTIONS_TABLE_WINDOW | OPTIONS_TABLE_PANE,
        flags: OPTIONS_TABLE_IS_COLOUR,
        default_str: Some(""),
        text: Some("Colour of the cursor."),
        ..options_table_entry::const_default()
    },
    options_table_entry {
        name: "cursor-style",
        type_: options_table_type::OPTIONS_TABLE_CHOICE,
        scope: OPTIONS_TABLE_WINDOW | OPTIONS_TABLE_PANE,
        choices: &OPTIONS_TABLE_CURSOR_STYLE_LIST,
        default_num: 0,
        text: Some("Style of the cursor."),
        ..options_table_entry::const_default()
    },
    options_table_entry {
        name: "default-client-command",
        type_: options_table_type::OPTIONS_TABLE_COMMAND,
        scope: OPTIONS_TABLE_SERVER,
        default_str: Some("new-session"),
        text: Some("Default command to run when tmux is run without a command."),
        ..options_table_entry::const_default()
    },
    options_table_entry {
        name: "default-terminal",
        type_: options_table_type::OPTIONS_TABLE_STRING,
        scope: OPTIONS_TABLE_SERVER,
        default_str: Some(TMUX_TERM),
        text: Some("Default for the 'TERM' environment variable."),
        ..options_table_entry::const_default()
    },
    options_table_entry {
        name: "disable-backoff",
        type_: options_table_type::OPTIONS_TABLE_FLAG,
        scope: OPTIONS_TABLE_SERVER,
        default_num: 0,
        text: Some("Whether to disable output backoff for slow clients."),
        ..options_table_entry::const_default()
    },
    options_table_entry {
        name: "editor",
        type_: options_table_type::OPTIONS_TABLE_STRING,
        scope: OPTIONS_TABLE_SERVER,
        default_str: Some(_PATH_VI),
        text: Some("Editor run to edit files."),
        ..options_table_entry::const_default()
    },
    options_table_entry {
        name: "escape-time",
        type_: options_table_type::OPTIONS_TABLE_NUMBER,
        scope: OPTIONS_TABLE_SERVER,
        minimum: 0,
        maximum: i32::MAX as u32,
        default_num: 10,
        unit: Some("milliseconds"),
        text: Some("Time to wait before assuming a key is Escape."),
        ..options_table_entry::const_default()
    },
    options_table_entry {
        name: "exit-empty",
        type_: options_table_type::OPTIONS_TABLE_FLAG,
        scope: OPTIONS_TABLE_SERVER,
        default_num: 1,
        text: Some("Whether the server should exit if there are no sessions."),
        ..options_table_entry::const_default()
    },
    options_table_entry {
        name: "exit-unattached",
        type_: options_table_type::OPTIONS_TABLE_FLAG,
        scope: OPTIONS_TABLE_SERVER,
        default_num: 0,
        text: Some("Whether the server should exit if there are no attached clients."),
        ..options_table_entry::const_default()
    },
    options_table_entry {
        name: "extended-keys",
        type_: options_table_type::OPTIONS_TABLE_CHOICE,
        scope: OPTIONS_TABLE_SERVER,
        choices: &OPTIONS_TABLE_EXTENDED_KEYS_LIST,
        default_num: 0,
        text: Some("Whether to request extended key sequences from terminals that support it."),
        ..options_table_entry::const_default()
    },
    options_table_entry {
        name: "extended-keys-format",
        type_: options_table_type::OPTIONS_TABLE_CHOICE,
        scope: OPTIONS_TABLE_SERVER,
        choices: &OPTIONS_TABLE_EXTENDED_KEYS_FORMAT_LIST,
        default_num: 1,
        text: Some("The format of emitted extended key sequences."),
        ..options_table_entry::const_default()
    },
    options_table_entry {
        name: "focus-events",
        type_: options_table_type::OPTIONS_TABLE_FLAG,
        scope: OPTIONS_TABLE_SERVER,
        default_num: 0,
        text: Some("Whether to send focus events to applications."),
        ..options_table_entry::const_default()
    },
    options_table_entry {
        name: "get-clipboard",
        type_: options_table_type::OPTIONS_TABLE_CHOICE,
        scope: OPTIONS_TABLE_SERVER,
        choices: &OPTIONS_TABLE_GET_CLIPBOARD_LIST,
        default_num: 1,
        text: Some(
            "When an application requests the clipboard, whether to ignore the request ('off'); respond with the newest buffer ('buffer'); request the clipboard from the most recently used terminal ('request'); or to request the clipboard, create a buffer, and send it to the application ('both').",
        ),
        ..options_table_entry::const_default()
    },
    options_table_entry {
        name: "history-file",
        type_: options_table_type::OPTIONS_TABLE_STRING,
        scope: OPTIONS_TABLE_SERVER,
        default_str: Some(""),
        text: Some(
            "Location of the command prompt history file. Empty does not write a history file.",
        ),
        ..options_table_entry::const_default()
    },
    #[cfg(feature = "images")]
    options_table_entry {
        name: "image-size-limit",
        type_: options_table_type::OPTIONS_TABLE_NUMBER,
        scope: OPTIONS_TABLE_SERVER,
        minimum: 1,
        maximum: u32::MAX,
        default_num: 64 * 1024 * 1024,
        unit: Some("bytes"),
        text: Some("Maximum size of an uploaded or decoded image."),
        ..options_table_entry::const_default()
    },
    #[cfg(feature = "images")]
    options_table_entry {
        name: "image-total-count-limit",
        type_: options_table_type::OPTIONS_TABLE_NUMBER,
        scope: OPTIONS_TABLE_SERVER,
        minimum: 1,
        maximum: i32::MAX as u32,
        default_num: 1000,
        text: Some("Maximum number of stored images."),
        ..options_table_entry::const_default()
    },
    #[cfg(feature = "images")]
    options_table_entry {
        name: "image-total-size-limit",
        type_: options_table_type::OPTIONS_TABLE_NUMBER,
        scope: OPTIONS_TABLE_SERVER,
        minimum: 1,
        maximum: u32::MAX,
        default_num: 1024 * 1024 * 1024,
        unit: Some("bytes"),
        text: Some("Maximum total image pixel memory."),
        ..options_table_entry::const_default()
    },
    options_table_entry {
        name: "input-buffer-size",
        type_: options_table_type::OPTIONS_TABLE_NUMBER,
        scope: OPTIONS_TABLE_SERVER,
        minimum: INPUT_BUF_DEFAULT_SIZE as u32,
        maximum: u32::MAX,
        default_num: INPUT_BUF_DEFAULT_SIZE as i64,
        text: Some("Number of bytes accepted in a single input before dropping."),
        ..options_table_entry::const_default()
    },
    options_table_entry {
        name: "menu-style",
        type_: options_table_type::OPTIONS_TABLE_STRING,
        scope: OPTIONS_TABLE_WINDOW,
        flags: OPTIONS_TABLE_IS_STYLE,
        default_str: Some("bg=themedarkgrey,fg=themewhite"),
        separator: Some(","),
        text: Some("Default style of menu."),
        ..options_table_entry::const_default()
    },
    options_table_entry {
        name: "menu-selected-style",
        type_: options_table_type::OPTIONS_TABLE_STRING,
        scope: OPTIONS_TABLE_WINDOW,
        flags: OPTIONS_TABLE_IS_STYLE,
        default_str: Some("bg=themeyellow,fg=themeblack"),
        separator: Some(","),
        text: Some("Default style of selected menu item."),
        ..options_table_entry::const_default()
    },
    options_table_entry {
        name: "menu-border-style",
        type_: options_table_type::OPTIONS_TABLE_STRING,
        scope: OPTIONS_TABLE_WINDOW,
        default_str: Some("bg=themedarkgrey,fg=themelightgrey"),
        flags: OPTIONS_TABLE_IS_STYLE,
        separator: Some(","),
        text: Some("Default style of menu borders."),
        ..options_table_entry::const_default()
    },
    options_table_entry {
        name: "menu-border-lines",
        type_: options_table_type::OPTIONS_TABLE_CHOICE,
        scope: OPTIONS_TABLE_WINDOW,
        choices: &OPTIONS_TABLE_MENU_BORDER_LINES_LIST,
        default_num: box_lines::BOX_LINES_SINGLE as i64,
        text: Some(
            "Type of characters used to draw menu border lines. Some of these are only supported on terminals with UTF-8 support.",
        ),
        ..options_table_entry::const_default()
    },
    options_table_entry {
        name: "message-limit",
        type_: options_table_type::OPTIONS_TABLE_NUMBER,
        scope: OPTIONS_TABLE_SERVER,
        minimum: 0,
        maximum: i32::MAX as u32,
        default_num: 1000,
        text: Some("Maximum number of server messages to keep."),
        ..options_table_entry::const_default()
    },
    options_table_entry {
        name: "prefix-timeout",
        type_: options_table_type::OPTIONS_TABLE_NUMBER,
        scope: OPTIONS_TABLE_SERVER,
        minimum: 0,
        maximum: i32::MAX as u32,
        default_num: 0,
        unit: Some("milliseconds"),
        text: Some(
            "The timeout for the prefix key if no subsequent key is pressed. Zero means disabled.",
        ),
        ..options_table_entry::const_default()
    },
    options_table_entry {
        name: "prompt-history-limit",
        type_: options_table_type::OPTIONS_TABLE_NUMBER,
        scope: OPTIONS_TABLE_SERVER,
        minimum: 0,
        maximum: i32::MAX as u32,
        default_num: 100,
        text: Some("Maximum number of commands to keep in history."),
        ..options_table_entry::const_default()
    },
    options_table_entry {
        name: "set-clipboard",
        type_: options_table_type::OPTIONS_TABLE_CHOICE,
        scope: OPTIONS_TABLE_SERVER,
        choices: &OPTIONS_TABLE_SET_CLIPBOARD_LIST,
        default_num: 1,
        text: Some(
            "Whether to attempt to set the system clipboard ('on' or 'external') and whether to allow applications to create paste buffers with an escape sequence ('on' only).",
        ),
        ..options_table_entry::const_default()
    },
    options_table_entry {
        name: "terminal-overrides",
        type_: options_table_type::OPTIONS_TABLE_STRING,
        scope: OPTIONS_TABLE_SERVER,
        flags: OPTIONS_TABLE_IS_ARRAY,
        default_str: Some("linux*:AX@"),
        separator: Some(","),
        text: Some("List of terminal capabilities overrides."),
        ..options_table_entry::const_default()
    },
    options_table_entry {
        name: "terminal-features",
        type_: options_table_type::OPTIONS_TABLE_STRING,
        scope: OPTIONS_TABLE_SERVER,
        flags: OPTIONS_TABLE_IS_ARRAY,
        default_str: Some(
            "xterm*:clipboard:ccolour:cstyle:focus:title,screen*:title,rxvt*:ignorefkeys",
        ),
        separator: Some(","),
        text: Some("List of terminal features, used if they cannot be automatically detected."),
        ..options_table_entry::const_default()
    },
    options_table_entry {
        name: "theme",
        type_: options_table_type::OPTIONS_TABLE_CHOICE,
        scope: OPTIONS_TABLE_SERVER,
        choices: &OPTIONS_TABLE_THEME_LIST,
        default_num: 0,
        text: Some(
            "Whether tmux should detect the terminal theme, use terminal ANSI colours, or force the light or dark theme.",
        ),
        ..options_table_entry::const_default()
    },
    options_table_entry {
        name: "dark-theme-black",
        scope: OPTIONS_TABLE_SERVER,
        flags: OPTIONS_TABLE_IS_COLOUR,
        default_str: Some("#{?#{e|>=:#{client_colours},256},gray5,black}"),
        text: Some("Dark theme colour for black."),
        ..options_table_entry::const_default()
    },
    options_table_entry {
        name: "dark-theme-white",
        scope: OPTIONS_TABLE_SERVER,
        flags: OPTIONS_TABLE_IS_COLOUR,
        default_str: Some("#{?#{e|>=:#{client_colours},256},gray90,white}"),
        text: Some("Dark theme colour for white."),
        ..options_table_entry::const_default()
    },
    options_table_entry {
        name: "dark-theme-light-grey",
        scope: OPTIONS_TABLE_SERVER,
        flags: OPTIONS_TABLE_IS_COLOUR,
        default_str: Some("#{?#{e|>=:#{client_colours},256},gray70,white}"),
        text: Some("Dark theme colour for light grey."),
        ..options_table_entry::const_default()
    },
    options_table_entry {
        name: "dark-theme-dark-grey",
        scope: OPTIONS_TABLE_SERVER,
        flags: OPTIONS_TABLE_IS_COLOUR,
        default_str: Some("#{?#{e|>=:#{client_colours},256},gray15,black}"),
        text: Some("Dark theme colour for dark grey."),
        ..options_table_entry::const_default()
    },
    options_table_entry {
        name: "dark-theme-green",
        scope: OPTIONS_TABLE_SERVER,
        flags: OPTIONS_TABLE_IS_COLOUR,
        default_str: Some("#{?#{e|>=:#{client_colours},256},yellowgreen,green}"),
        text: Some("Dark theme colour for green."),
        ..options_table_entry::const_default()
    },
    options_table_entry {
        name: "dark-theme-yellow",
        scope: OPTIONS_TABLE_SERVER,
        flags: OPTIONS_TABLE_IS_COLOUR,
        default_str: Some("#{?#{e|>=:#{client_colours},256},darkgoldenrod,yellow}"),
        text: Some("Dark theme colour for yellow."),
        ..options_table_entry::const_default()
    },
    options_table_entry {
        name: "dark-theme-red",
        scope: OPTIONS_TABLE_SERVER,
        flags: OPTIONS_TABLE_IS_COLOUR,
        default_str: Some("#{?#{e|>=:#{client_colours},256},indianred,red}"),
        text: Some("Dark theme colour for red."),
        ..options_table_entry::const_default()
    },
    options_table_entry {
        name: "dark-theme-blue",
        scope: OPTIONS_TABLE_SERVER,
        flags: OPTIONS_TABLE_IS_COLOUR,
        default_str: Some("#{?#{e|>=:#{client_colours},256},skyblue3,blue}"),
        text: Some("Dark theme colour for blue."),
        ..options_table_entry::const_default()
    },
    options_table_entry {
        name: "dark-theme-cyan",
        scope: OPTIONS_TABLE_SERVER,
        flags: OPTIONS_TABLE_IS_COLOUR,
        default_str: Some("#{?#{e|>=:#{client_colours},256},cadetblue,cyan}"),
        text: Some("Dark theme colour for cyan."),
        ..options_table_entry::const_default()
    },
    options_table_entry {
        name: "dark-theme-magenta",
        scope: OPTIONS_TABLE_SERVER,
        flags: OPTIONS_TABLE_IS_COLOUR,
        default_str: Some("#{?#{e|>=:#{client_colours},256},mediumpurple,magenta}"),
        text: Some("Dark theme colour for magenta."),
        ..options_table_entry::const_default()
    },
    options_table_entry {
        name: "light-theme-black",
        scope: OPTIONS_TABLE_SERVER,
        flags: OPTIONS_TABLE_IS_COLOUR,
        default_str: Some("#{?#{e|>=:#{client_colours},256},gray95,black}"),
        text: Some("Light theme colour for black."),
        ..options_table_entry::const_default()
    },
    options_table_entry {
        name: "light-theme-white",
        scope: OPTIONS_TABLE_SERVER,
        flags: OPTIONS_TABLE_IS_COLOUR,
        default_str: Some("#{?#{e|>=:#{client_colours},256},gray10,white}"),
        text: Some("Light theme colour for white."),
        ..options_table_entry::const_default()
    },
    options_table_entry {
        name: "light-theme-light-grey",
        scope: OPTIONS_TABLE_SERVER,
        flags: OPTIONS_TABLE_IS_COLOUR,
        default_str: Some("#{?#{e|>=:#{client_colours},256},gray80,white}"),
        text: Some("Light theme colour for light grey."),
        ..options_table_entry::const_default()
    },
    options_table_entry {
        name: "light-theme-dark-grey",
        scope: OPTIONS_TABLE_SERVER,
        flags: OPTIONS_TABLE_IS_COLOUR,
        default_str: Some("#{?#{e|>=:#{client_colours},256},gray45,black}"),
        text: Some("Light theme colour for dark grey."),
        ..options_table_entry::const_default()
    },
    options_table_entry {
        name: "light-theme-green",
        scope: OPTIONS_TABLE_SERVER,
        flags: OPTIONS_TABLE_IS_COLOUR,
        default_str: Some("#{?#{e|>=:#{client_colours},256},seagreen,green}"),
        text: Some("Light theme colour for green."),
        ..options_table_entry::const_default()
    },
    options_table_entry {
        name: "light-theme-yellow",
        scope: OPTIONS_TABLE_SERVER,
        flags: OPTIONS_TABLE_IS_COLOUR,
        default_str: Some("#{?#{e|>=:#{client_colours},256},darkgoldenrod,yellow}"),
        text: Some("Light theme colour for yellow."),
        ..options_table_entry::const_default()
    },
    options_table_entry {
        name: "light-theme-red",
        scope: OPTIONS_TABLE_SERVER,
        flags: OPTIONS_TABLE_IS_COLOUR,
        default_str: Some("#{?#{e|>=:#{client_colours},256},indianred4,red}"),
        text: Some("Light theme colour for red."),
        ..options_table_entry::const_default()
    },
    options_table_entry {
        name: "light-theme-blue",
        scope: OPTIONS_TABLE_SERVER,
        flags: OPTIONS_TABLE_IS_COLOUR,
        default_str: Some("#{?#{e|>=:#{client_colours},256},steelblue,blue}"),
        text: Some("Light theme colour for blue."),
        ..options_table_entry::const_default()
    },
    options_table_entry {
        name: "light-theme-cyan",
        scope: OPTIONS_TABLE_SERVER,
        flags: OPTIONS_TABLE_IS_COLOUR,
        default_str: Some("#{?#{e|>=:#{client_colours},256},darkcyan,cyan}"),
        text: Some("Light theme colour for cyan."),
        ..options_table_entry::const_default()
    },
    options_table_entry {
        name: "light-theme-magenta",
        scope: OPTIONS_TABLE_SERVER,
        flags: OPTIONS_TABLE_IS_COLOUR,
        default_str: Some("#{?#{e|>=:#{client_colours},256},purple4,magenta}"),
        text: Some("Light theme colour for magenta."),
        ..options_table_entry::const_default()
    },
    options_table_entry {
        name: "unicode-cluster-width",
        type_: options_table_type::OPTIONS_TABLE_CHOICE,
        scope: OPTIONS_TABLE_SERVER,
        choices: &OPTIONS_TABLE_UNICODE_CLUSTER_WIDTH_LIST,
        default_num: 2,
        text: Some(
            "How to handle Unicode clusters such as Indic conjuncts: joined and one or two columns wide, or each character separately.",
        ),
        ..options_table_entry::const_default()
    },
    options_table_entry {
        name: "user-keys",
        type_: options_table_type::OPTIONS_TABLE_STRING,
        scope: OPTIONS_TABLE_SERVER,
        flags: OPTIONS_TABLE_IS_ARRAY,
        default_str: Some(""),
        separator: Some(","),
        text: Some(
            "User key assignments. Each sequence in the list is translated into a key: 'User0', 'User1' and so on.",
        ),
        ..options_table_entry::const_default()
    },
    #[cfg(feature = "utempter")]
    options_table_entry {
        name: "utmp",
        type_: options_table_type::OPTIONS_TABLE_FLAG,
        scope: OPTIONS_TABLE_SERVER,
        default_num: 1,
        text: Some("Whether to maintain utmp records."),
        ..options_table_entry::const_default()
    },
    options_table_entry {
        name: "variation-selector-always-wide",
        type_: options_table_type::OPTIONS_TABLE_FLAG,
        scope: OPTIONS_TABLE_SERVER,
        default_num: 1,
        text: Some("If the Unicode VS16 codepoint should always be treated as a wide character."),
        ..options_table_entry::const_default()
    },
    // Session options.
    options_table_entry {
        name: "activity-action",
        type_: options_table_type::OPTIONS_TABLE_CHOICE,
        scope: OPTIONS_TABLE_SESSION,
        choices: &OPTIONS_TABLE_BELL_ACTION_LIST,
        default_num: alert_option::ALERT_OTHER as i64,
        text: Some("Action to take on an activity alert."),
        ..options_table_entry::const_default()
    },
    options_table_entry {
        name: "assume-paste-time",
        type_: options_table_type::OPTIONS_TABLE_NUMBER,
        scope: OPTIONS_TABLE_SESSION,
        minimum: 0,
        maximum: i32::MAX as u32,
        default_num: 1,
        unit: Some("milliseconds"),
        text: Some("Maximum time between input to assume it is pasting rather than typing."),
        ..options_table_entry::const_default()
    },
    options_table_entry {
        name: "base-index",
        type_: options_table_type::OPTIONS_TABLE_NUMBER,
        scope: OPTIONS_TABLE_SESSION,
        minimum: 0,
        maximum: i32::MAX as u32,
        default_num: 0,
        text: Some("Default index of the first window in each session."),
        ..options_table_entry::const_default()
    },
    options_table_entry {
        name: "bell-action",
        type_: options_table_type::OPTIONS_TABLE_CHOICE,
        scope: OPTIONS_TABLE_SESSION,
        choices: &OPTIONS_TABLE_BELL_ACTION_LIST,
        default_num: alert_option::ALERT_ANY as i64,
        text: Some("Action to take on a bell alert."),
        ..options_table_entry::const_default()
    },
    options_table_entry {
        name: "default-command",
        type_: options_table_type::OPTIONS_TABLE_STRING,
        scope: OPTIONS_TABLE_SESSION,
        default_str: Some(""),
        text: Some("Default command to run in new panes. If empty, a shell is started."),
        ..options_table_entry::const_default()
    },
    options_table_entry {
        name: "default-shell",
        type_: options_table_type::OPTIONS_TABLE_STRING,
        scope: OPTIONS_TABLE_SESSION,
        default_str: Some(_PATH_BSHELL_STR),
        text: Some("Location of default shell."),
        ..options_table_entry::const_default()
    },
    options_table_entry {
        name: "default-size",
        type_: options_table_type::OPTIONS_TABLE_STRING,
        scope: OPTIONS_TABLE_SESSION,
        pattern: Some(c"[0-9]*x[0-9]*"),
        default_str: Some("80x24"),
        text: Some("Initial size of new sessions."),
        ..options_table_entry::const_default()
    },
    options_table_entry {
        name: "destroy-unattached",
        type_: options_table_type::OPTIONS_TABLE_CHOICE,
        scope: OPTIONS_TABLE_SESSION,
        choices: &OPTIONS_TABLE_DESTROY_UNATTACHED_LIST,
        default_num: 0,
        text: Some(
            "Whether to destroy sessions when they have no attached clients, or keep the last session whether in the group.",
        ),
        ..options_table_entry::const_default()
    },
    options_table_entry {
        name: "detach-on-destroy",
        type_: options_table_type::OPTIONS_TABLE_CHOICE,
        scope: OPTIONS_TABLE_SESSION,
        choices: &OPTIONS_TABLE_DETACH_ON_DESTROY_LIST,
        default_num: 1,
        text: Some(
            "Whether to detach when a session is destroyed, or switch the client to another session if any exist.",
        ),
        ..options_table_entry::const_default()
    },
    options_table_entry {
        name: "display-time",
        type_: options_table_type::OPTIONS_TABLE_NUMBER,
        scope: OPTIONS_TABLE_SESSION,
        minimum: 0,
        maximum: i32::MAX as u32,
        default_num: 750,
        unit: Some("milliseconds"),
        text: Some("Time for which status line messages should appear."),
        ..options_table_entry::const_default()
    },
    options_table_entry {
        name: "focus-follows-mouse",
        type_: options_table_type::OPTIONS_TABLE_FLAG,
        scope: OPTIONS_TABLE_SESSION,
        default_num: 0,
        text: Some("Whether moving the mouse into a pane selects it."),
        ..options_table_entry::const_default()
    },
    options_table_entry {
        name: "history-limit",
        type_: options_table_type::OPTIONS_TABLE_NUMBER,
        scope: OPTIONS_TABLE_SESSION,
        minimum: 0,
        maximum: i32::MAX as u32,
        default_num: 2000,
        unit: Some("lines"),
        text: Some(
            "Maximum number of lines to keep in the history for each pane. If changed, the new value applies only to new panes.",
        ),
        ..options_table_entry::const_default()
    },
    options_table_entry {
        name: "initial-repeat-time",
        type_: options_table_type::OPTIONS_TABLE_NUMBER,
        scope: OPTIONS_TABLE_SESSION,
        minimum: 0,
        maximum: 2000000,
        default_num: 0,
        unit: Some("milliseconds"),
        text: Some(
            "Time to wait for a key binding to repeat the first time the key is pressed, if it is bound with the '-r' flag. Subsequent presses use the 'repeat-time' option.",
        ),
        ..options_table_entry::const_default()
    },
    options_table_entry {
        name: "key-table",
        type_: options_table_type::OPTIONS_TABLE_STRING,
        scope: OPTIONS_TABLE_SESSION,
        default_str: Some("root"),
        text: Some("Default key table. Key presses are first looked up in this table."),
        ..options_table_entry::const_default()
    },
    options_table_entry {
        name: "lock-after-time",
        type_: options_table_type::OPTIONS_TABLE_NUMBER,
        scope: OPTIONS_TABLE_SESSION,
        minimum: 0,
        maximum: i32::MAX as u32,
        default_num: 0,
        unit: Some("seconds"),
        text: Some("Time after which a client is locked if not used."),
        ..options_table_entry::const_default()
    },
    options_table_entry {
        name: "lock-command",
        type_: options_table_type::OPTIONS_TABLE_STRING,
        scope: OPTIONS_TABLE_SESSION,
        default_str: Some(TMUX_LOCK_CMD),
        text: Some("Shell command to run to lock a client."),
        ..options_table_entry::const_default()
    },
    options_table_entry {
        name: "message-command-style",
        type_: options_table_type::OPTIONS_TABLE_STRING,
        scope: OPTIONS_TABLE_SESSION,
        default_str: Some(
            "bg=themeblack,fg=themeyellow,#{?#{m/r:(^|#,)IS(PANE|MODE)($|#,),#{prompt_flags}},,fill=themeblack}",
        ),
        flags: OPTIONS_TABLE_IS_STYLE,
        separator: Some(","),
        text: Some(
            "Style of the command prompt when in command mode, if 'status-keys' is set to 'vi'.",
        ),
        ..options_table_entry::const_default()
    },
    options_table_entry {
        name: "message-format",
        type_: options_table_type::OPTIONS_TABLE_STRING,
        scope: OPTIONS_TABLE_SESSION,
        default_str: Some(concat!(
            "#[#{?#{command_prompt},",
            "#{E:message-command-style},",
            "#{E:message-style}}]",
            "#{message}"
        )),
        text: Some(
            "Format string for the prompt and message area. The '#{message}' placeholder is replaced with the content.",
        ),
        ..options_table_entry::const_default()
    },
    options_table_entry {
        name: "message-line",
        type_: options_table_type::OPTIONS_TABLE_CHOICE,
        scope: OPTIONS_TABLE_SESSION,
        choices: &OPTIONS_TABLE_MESSAGE_LINE_LIST,
        default_num: 0,
        text: Some("Position (line) of messages and the command prompt."),
        ..options_table_entry::const_default()
    },
    options_table_entry {
        name: "message-style",
        type_: options_table_type::OPTIONS_TABLE_STRING,
        scope: OPTIONS_TABLE_SESSION,
        default_str: Some(
            "bg=themeyellow,fg=themeblack,#{?#{m/r:(^|#,)IS(PANE|MODE)($|#,),#{prompt_flags}},,fill=themeyellow}",
        ),
        flags: OPTIONS_TABLE_IS_STYLE,
        separator: Some(","),
        text: Some(
            "Style of messages and the command prompt. A 'fill' attribute controls background clearing and a 'width' attribute (fixed or percentage) constrains the prompt area width.",
        ),
        ..options_table_entry::const_default()
    },
    options_table_entry {
        name: "mouse",
        type_: options_table_type::OPTIONS_TABLE_FLAG,
        scope: OPTIONS_TABLE_SESSION,
        default_num: TMUX_MOUSE,
        text: Some(
            "Whether the mouse is recognised and mouse key bindings are executed. Applications inside panes can use the mouse even when 'off'.",
        ),
        ..options_table_entry::const_default()
    },
    options_table_entry {
        name: "mouse-pointer",
        type_: options_table_type::OPTIONS_TABLE_FLAG,
        scope: OPTIONS_TABLE_SESSION,
        default_num: 0,
        text: Some("Whether to change the mouse pointer shape on terminals that support it."),
        ..options_table_entry::const_default()
    },
    options_table_entry {
        name: "prefix",
        type_: options_table_type::OPTIONS_TABLE_KEY,
        scope: OPTIONS_TABLE_SESSION,
        default_num: b'b' as i64 | KEYC_CTRL as i64,
        text: Some("The prefix key."),
        ..options_table_entry::const_default()
    },
    options_table_entry {
        name: "prefix2",
        type_: options_table_type::OPTIONS_TABLE_KEY,
        scope: OPTIONS_TABLE_SESSION,
        default_num: KEYC_NONE as i64,
        text: Some("A second prefix key."),
        ..options_table_entry::const_default()
    },
    options_table_entry {
        name: "renumber-windows",
        type_: options_table_type::OPTIONS_TABLE_FLAG,
        scope: OPTIONS_TABLE_SESSION,
        default_num: 0,
        text: Some("Whether windows are automatically renumbered rather than leaving gaps."),
        ..options_table_entry::const_default()
    },
    options_table_entry {
        name: "repeat-time",
        type_: options_table_type::OPTIONS_TABLE_NUMBER,
        scope: OPTIONS_TABLE_SESSION,
        minimum: 0,
        maximum: 2000000,
        default_num: 500,
        unit: Some("milliseconds"),
        text: Some("Time to wait for a key binding to repeat, if it is bound with the '-r' flag."),
        ..options_table_entry::const_default()
    },
    options_table_entry {
        name: "set-titles",
        type_: options_table_type::OPTIONS_TABLE_FLAG,
        scope: OPTIONS_TABLE_SESSION,
        default_num: 0,
        text: Some("Whether to set the terminal title, if supported."),
        ..options_table_entry::const_default()
    },
    options_table_entry {
        name: "set-titles-string",
        type_: options_table_type::OPTIONS_TABLE_STRING,
        scope: OPTIONS_TABLE_SESSION,
        default_str: Some("#S:#I:#W - \"#T\" #{session_alerts}"),
        text: Some("Format of the terminal title to set."),
        ..options_table_entry::const_default()
    },
    options_table_entry {
        name: "side-status",
        type_: options_table_type::OPTIONS_TABLE_CHOICE,
        scope: OPTIONS_TABLE_SESSION,
        choices: &OPTIONS_TABLE_SIDE_STATUS_LIST,
        default_num: 0,
        text: Some("Whether to draw a vertical status line at the left or right of the terminal."),
        ..options_table_entry::const_default()
    },
    options_table_entry {
        name: "side-status-format",
        type_: options_table_type::OPTIONS_TABLE_STRING,
        scope: OPTIONS_TABLE_SESSION,
        default_str: Some(OPTIONS_TABLE_SIDE_STATUS_FORMAT),
        text: Some("Format for the side status line."),
        ..options_table_entry::const_default()
    },
    options_table_entry {
        name: "side-status-style",
        type_: options_table_type::OPTIONS_TABLE_STRING,
        scope: OPTIONS_TABLE_SESSION,
        default_str: Some("fg=themegreen"),
        flags: OPTIONS_TABLE_IS_STYLE,
        separator: Some(","),
        text: Some("Style of the side status line."),
        ..options_table_entry::const_default()
    },
    options_table_entry {
        name: "side-status-width",
        type_: options_table_type::OPTIONS_TABLE_NUMBER,
        scope: OPTIONS_TABLE_SESSION,
        minimum: 1,
        maximum: i16::MAX as u32,
        default_num: 14,
        text: Some("Width of the side status line."),
        ..options_table_entry::const_default()
    },
    options_table_entry {
        name: "silence-action",
        type_: options_table_type::OPTIONS_TABLE_CHOICE,
        scope: OPTIONS_TABLE_SESSION,
        choices: &OPTIONS_TABLE_BELL_ACTION_LIST,
        default_num: alert_option::ALERT_OTHER as i64,
        text: Some("Action to take on a silence alert."),
        ..options_table_entry::const_default()
    },
    options_table_entry {
        name: "status",
        type_: options_table_type::OPTIONS_TABLE_CHOICE,
        scope: OPTIONS_TABLE_SESSION,
        choices: &OPTIONS_TABLE_STATUS_LIST,
        default_num: 1,
        text: Some("Number of lines in the status line."),
        ..options_table_entry::const_default()
    },
    options_table_entry {
        name: "status-bg",
        type_: options_table_type::OPTIONS_TABLE_COLOUR,
        scope: OPTIONS_TABLE_SESSION,
        default_num: 8,
        text: Some(
            "Background colour of the status line. This option is deprecated, use 'status-style' instead.",
        ),
        ..options_table_entry::const_default()
    },
    options_table_entry {
        name: "status-fg",
        type_: options_table_type::OPTIONS_TABLE_COLOUR,
        scope: OPTIONS_TABLE_SESSION,
        default_num: 8,
        text: Some(
            "Foreground colour of the status line. This option is deprecated, use 'status-style' instead.",
        ),
        ..options_table_entry::const_default()
    },
    options_table_entry {
        name: "status-format",
        type_: options_table_type::OPTIONS_TABLE_STRING,
        scope: OPTIONS_TABLE_SESSION,
        flags: OPTIONS_TABLE_IS_ARRAY,
        default_arr: &[
            OPTIONS_TABLE_STATUS_FORMAT1,
            OPTIONS_TABLE_STATUS_FORMAT2,
            OPTIONS_TABLE_STATUS_FORMAT3,
        ],
        text: Some(
            "Formats for the status lines. Each array member is the format for one status line. The default status line is made up of several components which may be configured individually with other options such as 'status-left'.",
        ),
        ..options_table_entry::const_default()
    },
    options_table_entry {
        name: "status-interval",
        type_: options_table_type::OPTIONS_TABLE_NUMBER,
        scope: OPTIONS_TABLE_SESSION,
        minimum: 0,
        maximum: i32::MAX as u32,
        default_num: 15,
        unit: Some("seconds"),
        text: Some("Number of seconds between status line updates."),
        ..options_table_entry::const_default()
    },
    options_table_entry {
        name: "status-justify",
        type_: options_table_type::OPTIONS_TABLE_CHOICE,
        scope: OPTIONS_TABLE_SESSION,
        choices: &OPTIONS_TABLE_STATUS_JUSTIFY_LIST,
        default_num: 0,
        text: Some("Position of the window list in the status line."),
        ..options_table_entry::const_default()
    },
    options_table_entry {
        name: "status-keys",
        type_: options_table_type::OPTIONS_TABLE_CHOICE,
        scope: OPTIONS_TABLE_SESSION,
        choices: &OPTIONS_TABLE_STATUS_KEYS_LIST,
        default_num: modekey::MODEKEY_EMACS as i64,
        text: Some("Key set to use at the command prompt."),
        ..options_table_entry::const_default()
    },
    options_table_entry {
        name: "status-left",
        type_: options_table_type::OPTIONS_TABLE_STRING,
        scope: OPTIONS_TABLE_SESSION,
        default_str: Some("[#{session_name}] "),
        text: Some("Contents of the left side of the status line."),
        ..options_table_entry::const_default()
    },
    options_table_entry {
        name: "status-left-length",
        type_: options_table_type::OPTIONS_TABLE_NUMBER,
        scope: OPTIONS_TABLE_SESSION,
        minimum: 0,
        maximum: i16::MAX as u32,
        default_num: 10,
        text: Some("Maximum width of the left side of the status line."),
        ..options_table_entry::const_default()
    },
    options_table_entry {
        name: "status-left-style",
        type_: options_table_type::OPTIONS_TABLE_STRING,
        scope: OPTIONS_TABLE_SESSION,
        default_str: Some("default"),
        flags: OPTIONS_TABLE_IS_STYLE,
        separator: Some(","),
        text: Some("Style of the left side of the status line."),
        ..options_table_entry::const_default()
    },
    options_table_entry {
        name: "status-position",
        type_: options_table_type::OPTIONS_TABLE_CHOICE,
        scope: OPTIONS_TABLE_SESSION,
        choices: &OPTIONS_TABLE_STATUS_POSITION_LIST,
        default_num: 1,
        text: Some("Position of the status line."),
        ..options_table_entry::const_default()
    },
    options_table_entry {
        name: "status-right",
        type_: options_table_type::OPTIONS_TABLE_STRING,
        scope: OPTIONS_TABLE_SESSION,
        default_str: Some(
            "#{?window_bigger,[#{window_offset_x}#,#{window_offset_y}] ,}\"#{=21:pane_title}\" %H:%M %d-%b-%y",
        ),
        text: Some("Contents of the right side of the status line."),
        ..options_table_entry::const_default()
    },
    options_table_entry {
        name: "status-right-length",
        type_: options_table_type::OPTIONS_TABLE_NUMBER,
        scope: OPTIONS_TABLE_SESSION,
        minimum: 0,
        maximum: i16::MAX as u32,
        default_num: 40,
        text: Some("Maximum width of the right side of the status line."),
        ..options_table_entry::const_default()
    },
    options_table_entry {
        name: "status-right-style",
        type_: options_table_type::OPTIONS_TABLE_STRING,
        scope: OPTIONS_TABLE_SESSION,
        default_str: Some("default"),
        flags: OPTIONS_TABLE_IS_STYLE,
        separator: Some(","),
        text: Some("Style of the right side of the status line."),
        ..options_table_entry::const_default()
    },
    options_table_entry {
        name: "status-style",
        type_: options_table_type::OPTIONS_TABLE_STRING,
        scope: OPTIONS_TABLE_SESSION,
        default_str: Some("bg=themegreen,fg=themeblack"),
        flags: OPTIONS_TABLE_IS_STYLE,
        separator: Some(","),
        text: Some("Style of the status line."),
        ..options_table_entry::const_default()
    },
    options_table_entry {
        name: "prompt-completion-format",
        type_: options_table_type::OPTIONS_TABLE_STRING,
        scope: OPTIONS_TABLE_SESSION,
        default_str: Some(
            "#[dim]#{?is_selected,#[reverse],}#{q/e:completion_prefix}#[default,bold,underscore]#{?is_selected,#[reverse],}#{q/e:completion_suffix}",
        ),
        text: Some("Format of each inline command prompt completion."),
        ..options_table_entry::const_default()
    },
    options_table_entry {
        name: "prompt-cursor-colour",
        type_: options_table_type::OPTIONS_TABLE_STRING,
        scope: OPTIONS_TABLE_SESSION,
        flags: OPTIONS_TABLE_IS_COLOUR,
        default_str: Some(""),
        text: Some("Colour of the cursor when in the command prompt."),
        ..options_table_entry::const_default()
    },
    options_table_entry {
        name: "prompt-command-cursor-colour",
        type_: options_table_type::OPTIONS_TABLE_STRING,
        scope: OPTIONS_TABLE_SESSION,
        flags: OPTIONS_TABLE_IS_COLOUR,
        default_str: Some(""),
        text: Some(
            "Colour of the cursor in the command prompt when in command mode, if 'status-keys' is set to 'vi'.",
        ),
        ..options_table_entry::const_default()
    },
    options_table_entry {
        name: "prompt-cursor-style",
        type_: options_table_type::OPTIONS_TABLE_CHOICE,
        scope: OPTIONS_TABLE_SESSION,
        choices: &OPTIONS_TABLE_CURSOR_STYLE_LIST,
        default_num: 0,
        text: Some("Style of the cursor when in the command prompt."),
        ..options_table_entry::const_default()
    },
    options_table_entry {
        name: "prompt-command-cursor-style",
        type_: options_table_type::OPTIONS_TABLE_CHOICE,
        scope: OPTIONS_TABLE_SESSION,
        choices: &OPTIONS_TABLE_CURSOR_STYLE_LIST,
        default_num: 0,
        text: Some(
            "Style of the cursor in the command prompt when in command mode, if 'status-keys' is set to 'vi'.",
        ),
        ..options_table_entry::const_default()
    },
    options_table_entry {
        name: "pane-status-current-style",
        type_: options_table_type::OPTIONS_TABLE_STRING,
        scope: OPTIONS_TABLE_WINDOW,
        default_str: Some("underscore"),
        flags: OPTIONS_TABLE_IS_STYLE,
        separator: Some(","),
        text: Some("Style of the current pane in the status line."),
        ..options_table_entry::const_default()
    },
    options_table_entry {
        name: "pane-status-style",
        type_: options_table_type::OPTIONS_TABLE_STRING,
        scope: OPTIONS_TABLE_WINDOW,
        default_str: Some("default"),
        flags: OPTIONS_TABLE_IS_STYLE,
        separator: Some(","),
        text: Some("Style of panes in the status line, except the current pane."),
        ..options_table_entry::const_default()
    },
    options_table_entry {
        name: "session-status-current-style",
        type_: options_table_type::OPTIONS_TABLE_STRING,
        scope: OPTIONS_TABLE_WINDOW,
        default_str: Some("underscore"),
        flags: OPTIONS_TABLE_IS_STYLE,
        separator: Some(","),
        text: Some("Style of the current session in the status line."),
        ..options_table_entry::const_default()
    },
    options_table_entry {
        name: "session-status-style",
        type_: options_table_type::OPTIONS_TABLE_STRING,
        scope: OPTIONS_TABLE_WINDOW,
        default_str: Some("default"),
        flags: OPTIONS_TABLE_IS_STYLE,
        separator: Some(","),
        text: Some("Style of sessions in the status line, except the current session."),
        ..options_table_entry::const_default()
    },
    options_table_entry {
        name: "update-environment",
        type_: options_table_type::OPTIONS_TABLE_STRING,
        scope: OPTIONS_TABLE_SESSION,
        flags: OPTIONS_TABLE_IS_ARRAY,
        default_str: Some(
            "DISPLAY KRB5CCNAME MSYSTEM SSH_ASKPASS SSH_AUTH_SOCK SSH_AGENT_PID SSH_CONNECTION WAYLAND_DISPLAY WINDOWID XAUTHORITY XDG_CURRENT_DESKTOP XDG_SESSION_DESKTOP XDG_SESSION_TYPE",
        ),
        text: Some(
            "List of environment variables to update in the session environment when a client is attached.",
        ),
        ..options_table_entry::const_default()
    },
    options_table_entry {
        name: "visual-activity",
        type_: options_table_type::OPTIONS_TABLE_CHOICE,
        scope: OPTIONS_TABLE_SESSION,
        choices: &OPTIONS_TABLE_VISUAL_BELL_LIST,
        default_num: visual_option::VISUAL_OFF as i64,
        text: Some(
            "How activity alerts should be shown: a message ('on'), a message and a bell ('both') or nothing ('off').",
        ),
        ..options_table_entry::const_default()
    },
    options_table_entry {
        name: "visual-bell",
        type_: options_table_type::OPTIONS_TABLE_CHOICE,
        scope: OPTIONS_TABLE_SESSION,
        choices: &OPTIONS_TABLE_VISUAL_BELL_LIST,
        default_num: visual_option::VISUAL_OFF as i64,
        text: Some(
            "How bell alerts should be shown: a message ('on'), a message and a bell ('both') or nothing ('off').",
        ),
        ..options_table_entry::const_default()
    },
    options_table_entry {
        name: "visual-silence",
        type_: options_table_type::OPTIONS_TABLE_CHOICE,
        scope: OPTIONS_TABLE_SESSION,
        choices: &OPTIONS_TABLE_VISUAL_BELL_LIST,
        default_num: visual_option::VISUAL_OFF as i64,
        text: Some(
            "How silence alerts should be shown: a message ('on'), a message and a bell ('both') or nothing ('off').",
        ),
        ..options_table_entry::const_default()
    },
    options_table_entry {
        name: "word-separators",
        type_: options_table_type::OPTIONS_TABLE_STRING,
        scope: OPTIONS_TABLE_SESSION,
        default_str: Some("!\"#$%&'()*+,-./:;<=>?@[\\]^`{|}~"),
        text: Some(
            "Characters considered to separate words; a space matches any character with the Unicode White_Space property.",
        ),
        ..options_table_entry::const_default()
    },
    // Window options
    options_table_entry {
        name: "aggressive-resize",
        type_: options_table_type::OPTIONS_TABLE_FLAG,
        scope: OPTIONS_TABLE_WINDOW,
        default_num: 0,
        text: Some(
            "When 'window-size' is 'smallest', whether the maximum size of a window is the smallest attached session where it is the current window ('on') or the smallest session it is linked to ('off').",
        ),
        ..options_table_entry::const_default()
    },
    options_table_entry {
        name: "allow-passthrough",
        type_: options_table_type::OPTIONS_TABLE_CHOICE,
        scope: OPTIONS_TABLE_WINDOW | OPTIONS_TABLE_PANE,
        choices: &OPTIONS_TABLE_ALLOW_PASSTHROUGH_LIST,
        default_num: 0,
        text: Some(
            "Whether applications are allowed to use the escape sequence to bypass tmux. Can be 'off' (disallowed), 'on' (allowed if the pane is visible), or 'all' (allowed even if the pane is invisible).",
        ),
        ..options_table_entry::const_default()
    },
    options_table_entry {
        name: "allow-rename",
        type_: options_table_type::OPTIONS_TABLE_FLAG,
        scope: OPTIONS_TABLE_WINDOW | OPTIONS_TABLE_PANE,
        default_num: 0,
        text: Some(
            "Whether applications are allowed to use the escape sequence to rename windows.",
        ),
        ..options_table_entry::const_default()
    },
    options_table_entry {
        name: "allow-set-title",
        type_: options_table_type::OPTIONS_TABLE_FLAG,
        scope: OPTIONS_TABLE_WINDOW | OPTIONS_TABLE_PANE,
        default_num: 1,
        text: Some(
            "Whether applications are allowed to use the escape sequence to set the pane title.",
        ),
        ..options_table_entry::const_default()
    },
    options_table_entry {
        name: "alternate-screen",
        type_: options_table_type::OPTIONS_TABLE_FLAG,
        scope: OPTIONS_TABLE_WINDOW | OPTIONS_TABLE_PANE,
        default_num: 1,
        text: Some("Whether applications are allowed to use the alternate screen."),
        ..options_table_entry::const_default()
    },
    options_table_entry {
        name: "automatic-rename",
        type_: options_table_type::OPTIONS_TABLE_FLAG,
        scope: OPTIONS_TABLE_WINDOW,
        default_num: 1,
        text: Some("Whether windows are automatically renamed."),
        ..options_table_entry::const_default()
    },
    options_table_entry {
        name: "automatic-rename-format",
        type_: options_table_type::OPTIONS_TABLE_STRING,
        scope: OPTIONS_TABLE_WINDOW,
        default_str: Some("#{?pane_in_mode,[tmux],#{pane_current_command}}#{?pane_dead,[dead],}"),
        text: Some("Format used to automatically rename windows."),
        ..options_table_entry::const_default()
    },
    options_table_entry {
        name: "clock-mode-colour",
        type_: options_table_type::OPTIONS_TABLE_STRING,
        scope: OPTIONS_TABLE_WINDOW,
        flags: OPTIONS_TABLE_IS_COLOUR,
        default_str: Some("themeblue"),
        text: Some("Colour of the clock in clock mode."),
        ..options_table_entry::const_default()
    },
    options_table_entry {
        name: "clock-mode-style",
        type_: options_table_type::OPTIONS_TABLE_CHOICE,
        scope: OPTIONS_TABLE_WINDOW,
        choices: &OPTIONS_TABLE_CLOCK_MODE_STYLE_LIST,
        default_num: 1,
        text: Some("Time format of the clock in clock mode."),
        ..options_table_entry::const_default()
    },
    options_table_entry {
        name: "display-panes-active-colour",
        type_: options_table_type::OPTIONS_TABLE_STRING,
        scope: OPTIONS_TABLE_WINDOW,
        flags: OPTIONS_TABLE_IS_COLOUR,
        default_str: Some("themered"),
        text: Some("Colour of the active pane for 'display-panes'."),
        ..options_table_entry::const_default()
    },
    options_table_entry {
        name: "display-panes-border-style",
        type_: options_table_type::OPTIONS_TABLE_STRING,
        scope: OPTIONS_TABLE_WINDOW,
        default_str: Some("bg=themedarkgrey,fg=themelightgrey"),
        flags: OPTIONS_TABLE_IS_STYLE,
        separator: Some(","),
        text: Some("Style of the pane borders in 'display-panes'."),
        ..options_table_entry::const_default()
    },
    options_table_entry {
        name: "display-panes-colour",
        type_: options_table_type::OPTIONS_TABLE_STRING,
        scope: OPTIONS_TABLE_WINDOW,
        flags: OPTIONS_TABLE_IS_COLOUR,
        default_str: Some("themeblue"),
        text: Some("Colour of not active panes for 'display-panes'."),
        ..options_table_entry::const_default()
    },
    options_table_entry {
        name: "display-panes-format",
        type_: options_table_type::OPTIONS_TABLE_STRING,
        scope: OPTIONS_TABLE_WINDOW,
        default_str: Some("#[align=right]#{pane_unzoomed_width}x#{pane_unzoomed_height}"),
        text: Some("Format of text shown by 'display-panes', expanded for each pane."),
        ..options_table_entry::const_default()
    },
    options_table_entry {
        name: "display-panes-time",
        type_: options_table_type::OPTIONS_TABLE_NUMBER,
        scope: OPTIONS_TABLE_WINDOW,
        minimum: 1,
        maximum: i32::MAX as u32,
        default_num: 1000,
        unit: Some("milliseconds"),
        text: Some("Time for which 'display-panes' should show pane numbers."),
        ..options_table_entry::const_default()
    },
    options_table_entry {
        name: "copy-mode-cursor-colour",
        type_: options_table_type::OPTIONS_TABLE_STRING,
        scope: OPTIONS_TABLE_WINDOW,
        flags: OPTIONS_TABLE_IS_COLOUR,
        default_str: Some(""),
        text: Some("Colour of the cursor in copy mode."),
        ..options_table_entry::const_default()
    },
    options_table_entry {
        name: "copy-mode-cursor-style",
        type_: options_table_type::OPTIONS_TABLE_CHOICE,
        scope: OPTIONS_TABLE_WINDOW,
        choices: &OPTIONS_TABLE_COPY_CURSOR_STYLE_LIST,
        default_num: 0,
        text: Some("Style of the cursor in copy mode."),
        ..options_table_entry::const_default()
    },
    options_table_entry {
        name: "copy-mode-match-style",
        type_: options_table_type::OPTIONS_TABLE_STRING,
        scope: OPTIONS_TABLE_WINDOW,
        default_str: Some("bg=themecyan,fg=themeblack"),
        flags: OPTIONS_TABLE_IS_STYLE,
        separator: Some(","),
        text: Some("Style of search matches in copy mode."),
        ..options_table_entry::const_default()
    },
    options_table_entry {
        name: "copy-mode-current-match-style",
        type_: options_table_type::OPTIONS_TABLE_STRING,
        scope: OPTIONS_TABLE_WINDOW,
        default_str: Some("bg=thememagenta,fg=themeblack"),
        flags: OPTIONS_TABLE_IS_STYLE,
        separator: Some(","),
        text: Some("Style of the current search match in copy mode."),
        ..options_table_entry::const_default()
    },
    options_table_entry {
        name: "copy-mode-mark-style",
        type_: options_table_type::OPTIONS_TABLE_STRING,
        scope: OPTIONS_TABLE_WINDOW,
        default_str: Some("bg=themeyellow,fg=themeblack"),
        flags: OPTIONS_TABLE_IS_STYLE,
        separator: Some(","),
        text: Some("Style of the marked line in copy mode."),
        ..options_table_entry::const_default()
    },
    options_table_entry {
        name: "copy-mode-pointer-shape",
        type_: options_table_type::OPTIONS_TABLE_STRING,
        scope: OPTIONS_TABLE_WINDOW | OPTIONS_TABLE_PANE,
        default_str: Some("xterm"),
        text: Some("Format of the mouse pointer shape in copy mode."),
        ..options_table_entry::const_default()
    },
    options_table_entry {
        name: "copy-mode-position-format",
        type_: options_table_type::OPTIONS_TABLE_STRING,
        scope: OPTIONS_TABLE_WINDOW | OPTIONS_TABLE_PANE,
        default_str: Some(
            "#[align=right]#{t/p:top_line_time}#{?#{e|>:#{top_line_time},0}, ,}[#{copy_position}/#{copy_position_limit}]#{?search_timed_out, (timed out),#{?search_count_present, (#{?#{==:#{search_count},0},0 matches,#{?search_count_partial,#{search_count}+ matches,#{?#{==:#{search_count},1},1 of 1 match,#{?search_count_current,#{search_count_current} of #{search_count} matches,#{search_count} matches}}}}),}}",
        ),
        text: Some("Format of the position indicator in copy mode."),
        ..options_table_entry::const_default()
    },
    options_table_entry {
        name: "copy-mode-position-style",
        type_: options_table_type::OPTIONS_TABLE_STRING,
        scope: OPTIONS_TABLE_WINDOW,
        default_str: Some("#{E:mode-style}"),
        flags: OPTIONS_TABLE_IS_STYLE,
        separator: Some(","),
        text: Some("Style of position indicator in copy mode."),
        ..options_table_entry::const_default()
    },
    options_table_entry {
        name: "copy-mode-selection-style",
        type_: options_table_type::OPTIONS_TABLE_STRING,
        scope: OPTIONS_TABLE_WINDOW,
        default_str: Some("#{E:mode-style}"),
        flags: OPTIONS_TABLE_IS_STYLE,
        separator: Some(","),
        text: Some("Style of selection in copy mode."),
        ..options_table_entry::const_default()
    },
    options_table_entry {
        name: "copy-mode-current-line-number-style",
        type_: options_table_type::OPTIONS_TABLE_STRING,
        scope: OPTIONS_TABLE_WINDOW,
        default_str: Some("fg=themeyellow"),
        flags: OPTIONS_TABLE_IS_STYLE,
        separator: Some(","),
        text: Some("Style of current line number in copy mode."),
        ..options_table_entry::const_default()
    },
    options_table_entry {
        name: "copy-mode-current-line-style",
        type_: options_table_type::OPTIONS_TABLE_STRING,
        scope: OPTIONS_TABLE_WINDOW,
        default_str: Some("default"),
        flags: OPTIONS_TABLE_IS_STYLE,
        separator: Some(","),
        text: Some("Style of the line containing the cursor in copy mode."),
        ..options_table_entry::const_default()
    },
    options_table_entry {
        name: "copy-mode-line-number-style",
        type_: options_table_type::OPTIONS_TABLE_STRING,
        scope: OPTIONS_TABLE_WINDOW,
        default_str: Some("fg=themelightgrey,dim"),
        flags: OPTIONS_TABLE_IS_STYLE,
        separator: Some(","),
        text: Some("Style of line numbers in copy mode."),
        ..options_table_entry::const_default()
    },
    options_table_entry {
        name: "copy-mode-line-numbers",
        type_: options_table_type::OPTIONS_TABLE_CHOICE,
        scope: OPTIONS_TABLE_WINDOW,
        choices: &OPTIONS_TABLE_COPY_MODE_LINE_NUMBERS_LIST,
        default_num: 0,
        text: Some("Line number mode in copy mode."),
        ..options_table_entry::const_default()
    },
    options_table_entry {
        name: "copy-mode-keep-column",
        type_: options_table_type::OPTIONS_TABLE_FLAG,
        scope: OPTIONS_TABLE_WINDOW,
        default_num: 0,
        text: Some("Keep the cursor column when moving vertically in copy mode."),
        ..options_table_entry::const_default()
    },
    options_table_entry {
        name: "fill-character",
        type_: options_table_type::OPTIONS_TABLE_STRING,
        scope: OPTIONS_TABLE_WINDOW,
        default_str: Some("#{?is_inside,#[bg=themedarkgrey] ,#[fg=themelightgrey]#[acs]~}"),
        text: Some("Format used to fill unused parts of window."),
        ..options_table_entry::const_default()
    },
    options_table_entry {
        name: "main-pane-height",
        type_: options_table_type::OPTIONS_TABLE_STRING,
        scope: OPTIONS_TABLE_WINDOW,
        default_str: Some("24"),
        text: Some(
            "Height of the main pane in the 'main-horizontal' layout. This may be a percentage, for example '10%'.",
        ),
        ..options_table_entry::const_default()
    },
    options_table_entry {
        name: "main-pane-width",
        type_: options_table_type::OPTIONS_TABLE_STRING,
        scope: OPTIONS_TABLE_WINDOW,
        default_str: Some("80"),
        text: Some(
            "Width of the main pane in the 'main-vertical' layout. This may be a percentage, for example '10%'.",
        ),
        ..options_table_entry::const_default()
    },
    options_table_entry {
        name: "mode-keys",
        type_: options_table_type::OPTIONS_TABLE_CHOICE,
        scope: OPTIONS_TABLE_WINDOW,
        choices: &OPTIONS_TABLE_MODE_KEYS_LIST,
        default_num: modekey::MODEKEY_EMACS as i64,
        text: Some("Key set used in copy mode."),
        ..options_table_entry::const_default()
    },
    options_table_entry {
        name: "mode-style",
        type_: options_table_type::OPTIONS_TABLE_STRING,
        scope: OPTIONS_TABLE_WINDOW,
        flags: OPTIONS_TABLE_IS_STYLE,
        default_str: Some("noattr,bg=themeyellow,fg=themeblack"),
        separator: Some(","),
        text: Some("Style of indicators and highlighting in modes."),
        ..options_table_entry::const_default()
    },
    options_table_entry {
        name: "monitor-activity",
        type_: options_table_type::OPTIONS_TABLE_FLAG,
        scope: OPTIONS_TABLE_WINDOW,
        default_num: 0,
        text: Some("Whether an alert is triggered by activity."),
        ..options_table_entry::const_default()
    },
    options_table_entry {
        name: "monitor-bell",
        type_: options_table_type::OPTIONS_TABLE_FLAG,
        scope: OPTIONS_TABLE_WINDOW,
        default_num: 1,
        text: Some("Whether an alert is triggered by a bell."),
        ..options_table_entry::const_default()
    },
    options_table_entry {
        name: "monitor-silence",
        type_: options_table_type::OPTIONS_TABLE_NUMBER,
        scope: OPTIONS_TABLE_WINDOW,
        minimum: 0,
        maximum: i32::MAX as u32,
        default_num: 0,
        text: Some("Time after which an alert is triggered by silence. Zero means no alert."),
        ..options_table_entry::const_default()
    },
    options_table_entry {
        name: "other-pane-height",
        type_: options_table_type::OPTIONS_TABLE_STRING,
        scope: OPTIONS_TABLE_WINDOW,
        default_str: Some("0"),
        text: Some(
            "Height of the other panes in the 'main-horizontal' layout. This may be a percentage, for example '10%'.",
        ),
        ..options_table_entry::const_default()
    },
    options_table_entry {
        name: "other-pane-width",
        type_: options_table_type::OPTIONS_TABLE_STRING,
        scope: OPTIONS_TABLE_WINDOW,
        default_str: Some("0"),
        text: Some(
            "Height of the other panes in the 'main-vertical' layout. This may be a percentage, for example '10%'.",
        ),
        ..options_table_entry::const_default()
    },
    options_table_entry {
        name: "pane-active-border-style",
        type_: options_table_type::OPTIONS_TABLE_STRING,
        scope: OPTIONS_TABLE_WINDOW | OPTIONS_TABLE_PANE,
        default_str: Some(
            "fg=#{?pane_modal_flag,themeblue,#{?pane_marked,thememagenta,#{?synchronize-panes,themered,#{?pane_in_mode,themeyellow,themegreen}}}}",
        ),
        flags: OPTIONS_TABLE_IS_STYLE,
        separator: Some(","),
        text: Some("Style of the active pane border."),
        ..options_table_entry::const_default()
    },
    options_table_entry {
        name: "pane-base-index",
        type_: options_table_type::OPTIONS_TABLE_NUMBER,
        scope: OPTIONS_TABLE_WINDOW,
        minimum: 0,
        maximum: u16::MAX as u32,
        default_num: 0,
        text: Some("Index of the first pane in each window."),
        ..options_table_entry::const_default()
    },
    options_table_entry {
        name: "pane-border-format",
        type_: options_table_type::OPTIONS_TABLE_STRING,
        scope: OPTIONS_TABLE_WINDOW | OPTIONS_TABLE_PANE,
        default_str: Some(
            "#{?pane_active,#[reverse],}#{pane_index}#[default] \"#{pane_title}\"#{?#{mouse},#[align=right]#[range=control|7][#{?#{pane_floating_flag},t,f}]#[norange]#[range=control|8][#{?#{window_zoomed_flag},u,z}]#[norange]#[range=control|9][x]#[norange],}",
        ),
        text: Some("Format of text in the pane status lines."),
        ..options_table_entry::const_default()
    },
    options_table_entry {
        name: "pane-border-indicators",
        type_: options_table_type::OPTIONS_TABLE_CHOICE,
        scope: OPTIONS_TABLE_WINDOW,
        choices: &OPTIONS_TABLE_PANE_BORDER_INDICATORS_LIST,
        default_num: pane_border_indicator::PANE_BORDER_COLOUR as i64,
        text: Some(
            "Whether to indicate the active pane by colouring border or displaying arrow markers.",
        ),
        ..options_table_entry::const_default()
    },
    options_table_entry {
        name: "pane-border-lines",
        type_: options_table_type::OPTIONS_TABLE_CHOICE,
        scope: OPTIONS_TABLE_WINDOW | OPTIONS_TABLE_PANE,
        choices: &OPTIONS_TABLE_PANE_BORDER_LINES_LIST,
        default_num: pane_lines::PANE_LINES_SINGLE as i64,
        text: Some(
            "Type of characters used to draw pane border lines. Some of these are only supported on terminals with UTF-8 support.",
        ),
        ..options_table_entry::const_default()
    },
    options_table_entry {
        name: "pane-border-status",
        type_: options_table_type::OPTIONS_TABLE_CHOICE,
        scope: OPTIONS_TABLE_WINDOW | OPTIONS_TABLE_PANE,
        choices: &OPTIONS_TABLE_PANE_STATUS_LIST,
        default_num: pane_status::PANE_STATUS_OFF as i64,
        text: Some("Position of the pane status lines."),
        ..options_table_entry::const_default()
    },
    options_table_entry {
        name: "pane-border-style",
        type_: options_table_type::OPTIONS_TABLE_STRING,
        scope: OPTIONS_TABLE_WINDOW | OPTIONS_TABLE_PANE,
        default_str: Some("fg=themelightgrey"),
        flags: OPTIONS_TABLE_IS_STYLE,
        separator: Some(","),
        text: Some("Style of the pane status lines."),
        ..options_table_entry::const_default()
    },
    options_table_entry {
        name: "pane-border-type",
        type_: options_table_type::OPTIONS_TABLE_CHOICE,
        scope: OPTIONS_TABLE_WINDOW,
        choices: &OPTIONS_TABLE_PANE_BORDER_TYPE_LIST,
        default_num: PANE_BORDER_TYPE_JOINED as i64,
        text: Some(
            "How pane borders are drawn: 'joined' shares borders between adjacent panes, 'separate' draws a full border around each pane, 'separate-active' uses the same layout but only draws the border around the active pane.",
        ),
        ..options_table_entry::const_default()
    },
    options_table_entry {
        name: "pane-colours",
        type_: options_table_type::OPTIONS_TABLE_COLOUR,
        scope: OPTIONS_TABLE_WINDOW | OPTIONS_TABLE_PANE,
        default_str: Some(""),
        flags: OPTIONS_TABLE_IS_ARRAY,
        text: Some("The default colour palette for colours zero to 255."),
        ..options_table_entry::const_default()
    },
    options_table_entry {
        name: "pane-scrollbars",
        type_: options_table_type::OPTIONS_TABLE_CHOICE,
        scope: OPTIONS_TABLE_WINDOW,
        choices: &OPTIONS_TABLE_PANE_SCROLLBARS_LIST,
        default_num: PANE_SCROLLBARS_OFF as i64,
        text: Some("Pane scrollbar state: off, on, modal, or auto-hide."),
        ..options_table_entry::const_default()
    },
    options_table_entry {
        name: "pane-scrollbars-timeout",
        type_: options_table_type::OPTIONS_TABLE_NUMBER,
        scope: OPTIONS_TABLE_WINDOW,
        minimum: 0,
        maximum: i32::MAX as u32,
        default_num: 500,
        unit: Some("milliseconds"),
        text: Some("Time before modal and auto-hide pane scrollbars disappear."),
        ..options_table_entry::const_default()
    },
    options_table_entry {
        name: "pane-scrollbars-style",
        type_: options_table_type::OPTIONS_TABLE_STRING,
        scope: OPTIONS_TABLE_WINDOW | OPTIONS_TABLE_PANE,
        default_str: Some("bg=themedarkgrey,fg=themelightgrey,width=1,pad=0"),
        flags: OPTIONS_TABLE_IS_STYLE,
        separator: Some(","),
        text: Some("Style of the pane scrollbar."),
        ..options_table_entry::const_default()
    },
    options_table_entry {
        name: "pane-scrollbars-position",
        type_: options_table_type::OPTIONS_TABLE_CHOICE,
        scope: OPTIONS_TABLE_WINDOW,
        choices: &OPTIONS_TABLE_PANE_SCROLLBARS_POSITION_LIST,
        default_num: PANE_SCROLLBARS_RIGHT as i64,
        text: Some("Pane scrollbar position."),
        ..options_table_entry::const_default()
    },
    options_table_entry {
        name: "pointer-shape",
        type_: options_table_type::OPTIONS_TABLE_STRING,
        scope: OPTIONS_TABLE_WINDOW | OPTIONS_TABLE_PANE,
        default_str: Some(
            "#{?#{&&:#{border_side},#{||:#{==:#{mouse_location},Border},#{==:#{mouse_location},SideStatusBorder}}},#{?#{&&:#{pane_floating_flag},#{==:#{border_side},Top}},fleur,#{?#{||:#{==:#{border_side},Left},#{==:#{border_side},Right}},sb_h_double_arrow,sb_v_double_arrow}},#{?#{&&:#{==:#{mouse_location},Pane},#{&&:#{mouse_meta},#{pane_floating_flag}}},fleur,left_ptr}}",
        ),
        text: Some("Format of the mouse pointer shape."),
        ..options_table_entry::const_default()
    },
    options_table_entry {
        name: "remain-on-exit",
        type_: options_table_type::OPTIONS_TABLE_CHOICE,
        scope: OPTIONS_TABLE_WINDOW | OPTIONS_TABLE_PANE,
        choices: &OPTIONS_TABLE_REMAIN_ON_EXIT_LIST,
        default_num: 0,
        text: Some(
            "Whether panes should remain ('on'), remain until a key is pressed after any exit ('key') or after a failure ('failed-key'), or be automatically killed ('off' or 'failed') when the program inside exits.",
        ),
        ..options_table_entry::const_default()
    },
    options_table_entry {
        name: "remain-on-exit-format",
        type_: options_table_type::OPTIONS_TABLE_STRING,
        scope: OPTIONS_TABLE_WINDOW | OPTIONS_TABLE_PANE,
        default_str: Some(
            "Pane is dead (#{?#{!=:#{pane_dead_status},},status #{pane_dead_status},}#{?#{!=:#{pane_dead_signal},},signal #{pane_dead_signal},}, #{t:pane_dead_time})",
        ),
        text: Some(
            "Message shown after the program in a pane has exited, if remain-on-exit is enabled.",
        ),
        ..options_table_entry::const_default()
    },
    options_table_entry {
        name: "scroll-on-clear",
        type_: options_table_type::OPTIONS_TABLE_FLAG,
        scope: OPTIONS_TABLE_WINDOW | OPTIONS_TABLE_PANE,
        default_num: 1,
        text: Some(
            "Whether the contents of the screen should be scrolled into history when clearing the whole screen.",
        ),
        ..options_table_entry::const_default()
    },
    options_table_entry {
        name: "switch-mode-match-style",
        type_: options_table_type::OPTIONS_TABLE_STRING,
        scope: OPTIONS_TABLE_WINDOW | OPTIONS_TABLE_PANE,
        default_str: Some("bg=cyan fg=black"),
        flags: OPTIONS_TABLE_IS_STYLE,
        separator: Some(","),
        text: Some("Style of matched characters in switch mode."),
        ..options_table_entry::const_default()
    },
    options_table_entry {
        name: "synchronize-panes",
        type_: options_table_type::OPTIONS_TABLE_FLAG,
        scope: OPTIONS_TABLE_WINDOW | OPTIONS_TABLE_PANE,
        default_num: 0,
        text: Some("Whether typing should be sent to all panes simultaneously."),
        ..options_table_entry::const_default()
    },
    options_table_entry {
        name: "tiled-layout-min-columns",
        type_: options_table_type::OPTIONS_TABLE_NUMBER,
        scope: OPTIONS_TABLE_WINDOW,
        minimum: 1,
        maximum: u16::MAX as u32,
        default_num: 1,
        text: Some("Minimum number of columns in the 'tiled' layout. "),
        ..options_table_entry::const_default()
    },
    options_table_entry {
        name: "tiled-layout-max-columns",
        type_: options_table_type::OPTIONS_TABLE_NUMBER,
        scope: OPTIONS_TABLE_WINDOW,
        minimum: 0,
        maximum: u16::MAX as u32,
        default_num: 0,
        text: Some("Maximum number of columns in the 'tiled' layout. A value of 0 means no limit."),
        ..options_table_entry::const_default()
    },
    options_table_entry {
        name: "tree-mode-border-style",
        type_: options_table_type::OPTIONS_TABLE_STRING,
        scope: OPTIONS_TABLE_WINDOW,
        default_str: Some("bg=themedarkgrey,fg=themelightgrey"),
        flags: OPTIONS_TABLE_IS_STYLE,
        separator: Some(","),
        text: Some("Style of borders in tree mode."),
        ..options_table_entry::const_default()
    },
    options_table_entry {
        name: "tree-mode-preview-format",
        type_: options_table_type::OPTIONS_TABLE_STRING,
        scope: OPTIONS_TABLE_WINDOW | OPTIONS_TABLE_PANE,
        default_str: Some(
            "#{?pane_format,#{pane_index}:#{pane_title},#{window_index}:#{window_name}}",
        ),
        text: Some("Format of the preview indicator in tree mode."),
        ..options_table_entry::const_default()
    },
    options_table_entry {
        name: "tree-mode-preview-style",
        type_: options_table_type::OPTIONS_TABLE_STRING,
        scope: OPTIONS_TABLE_WINDOW,
        default_str: Some(
            "fg=#{?#{||:#{&&:#{pane_format},#{pane_active}},#{&&:#{window_format},#{window_active}}},themered,themeblue}",
        ),
        flags: OPTIONS_TABLE_IS_STYLE,
        separator: Some(","),
        text: Some("Style of preview indicator in tree mode."),
        ..options_table_entry::const_default()
    },
    options_table_entry {
        name: "tree-mode-selection-style",
        type_: options_table_type::OPTIONS_TABLE_STRING,
        scope: OPTIONS_TABLE_WINDOW,
        default_str: Some("#{E:mode-style}"),
        flags: OPTIONS_TABLE_IS_STYLE,
        separator: Some(","),
        text: Some("Style of the selected line in tree mode."),
        ..options_table_entry::const_default()
    },
    options_table_entry {
        name: "window-active-style",
        type_: options_table_type::OPTIONS_TABLE_STRING,
        scope: OPTIONS_TABLE_WINDOW | OPTIONS_TABLE_PANE,
        default_str: Some("default"),
        flags: OPTIONS_TABLE_IS_STYLE,
        separator: Some(","),
        text: Some("Default style of the active pane."),
        ..options_table_entry::const_default()
    },
    options_table_entry {
        name: "window-default-command",
        type_: options_table_type::OPTIONS_TABLE_STRING,
        scope: OPTIONS_TABLE_WINDOW,
        default_str: Some(""),
        text: Some("Default command to run in new panes. If set, overrides 'default-command'."),
        ..options_table_entry::const_default()
    },
    options_table_entry {
        name: "window-pane-current-status-format",
        type_: options_table_type::OPTIONS_TABLE_STRING,
        scope: OPTIONS_TABLE_WINDOW,
        default_str: Some("#P:[#T]#{?pane_flags,#{pane_flags}, }"),
        text: Some("Format of the current window pane in the status line."),
        ..options_table_entry::const_default()
    },
    options_table_entry {
        name: "window-pane-status-format",
        type_: options_table_type::OPTIONS_TABLE_STRING,
        scope: OPTIONS_TABLE_WINDOW,
        default_str: Some("#P:[#T]#{?pane_flags,#{pane_flags}, }"),
        text: Some("Format of window panes in the status line, except the current pane."),
        ..options_table_entry::const_default()
    },
    options_table_entry {
        name: "window-size",
        type_: options_table_type::OPTIONS_TABLE_CHOICE,
        scope: OPTIONS_TABLE_WINDOW,
        choices: &OPTIONS_TABLE_WINDOW_SIZE_LIST,
        default_num: window_size_option::WINDOW_SIZE_LATEST as i64,
        text: Some(
            "How window size is calculated. 'latest' uses the size of the most recently used client, 'largest' the largest client, 'smallest' the smallest client and 'manual' a size set by the 'resize-window' command.",
        ),
        ..options_table_entry::const_default()
    },
    options_table_entry {
        name: "window-style",
        type_: options_table_type::OPTIONS_TABLE_STRING,
        scope: OPTIONS_TABLE_WINDOW | OPTIONS_TABLE_PANE,
        default_str: Some("default"),
        flags: OPTIONS_TABLE_IS_STYLE,
        separator: Some(","),
        text: Some("Default style of panes that are not the active pane."),
        ..options_table_entry::const_default()
    },
    options_table_entry {
        name: "window-status-activity-style",
        type_: options_table_type::OPTIONS_TABLE_STRING,
        scope: OPTIONS_TABLE_WINDOW,
        default_str: Some("reverse"),
        flags: OPTIONS_TABLE_IS_STYLE,
        separator: Some(","),
        text: Some("Style of windows in the status line with an activity alert."),
        ..options_table_entry::const_default()
    },
    options_table_entry {
        name: "window-status-bell-style",
        type_: options_table_type::OPTIONS_TABLE_STRING,
        scope: OPTIONS_TABLE_WINDOW,
        default_str: Some("reverse"),
        flags: OPTIONS_TABLE_IS_STYLE,
        separator: Some(","),
        text: Some("Style of windows in the status line with a bell alert."),
        ..options_table_entry::const_default()
    },
    options_table_entry {
        name: "window-status-current-format",
        type_: options_table_type::OPTIONS_TABLE_STRING,
        scope: OPTIONS_TABLE_WINDOW,
        default_str: Some("#I:#W#{?window_flags,#{window_flags}, }"),
        text: Some("Format of the current window in the status line."),
        ..options_table_entry::const_default()
    },
    options_table_entry {
        name: "window-status-current-style",
        type_: options_table_type::OPTIONS_TABLE_STRING,
        scope: OPTIONS_TABLE_WINDOW,
        default_str: Some("underscore"),
        flags: OPTIONS_TABLE_IS_STYLE,
        separator: Some(","),
        text: Some("Style of the current window in the status line."),
        ..options_table_entry::const_default()
    },
    options_table_entry {
        name: "window-status-format",
        type_: options_table_type::OPTIONS_TABLE_STRING,
        scope: OPTIONS_TABLE_WINDOW,
        default_str: Some("#I:#W#{?window_flags,#{window_flags}, }"),
        text: Some("Format of windows in the status line, except the current window."),
        ..options_table_entry::const_default()
    },
    options_table_entry {
        name: "window-status-last-style",
        type_: options_table_type::OPTIONS_TABLE_STRING,
        scope: OPTIONS_TABLE_WINDOW,
        default_str: Some("default"),
        flags: OPTIONS_TABLE_IS_STYLE,
        separator: Some(","),
        text: Some("Style of the last window in the status line."),
        ..options_table_entry::const_default()
    },
    options_table_entry {
        name: "window-status-separator",
        type_: options_table_type::OPTIONS_TABLE_STRING,
        scope: OPTIONS_TABLE_WINDOW,
        default_str: Some(" "),
        text: Some("Separator between windows in the status line."),
        ..options_table_entry::const_default()
    },
    options_table_entry {
        name: "window-status-style",
        type_: options_table_type::OPTIONS_TABLE_STRING,
        scope: OPTIONS_TABLE_WINDOW,
        default_str: Some("default"),
        flags: OPTIONS_TABLE_IS_STYLE,
        separator: Some(","),
        text: Some("Style of windows in the status line, except the current and last windows."),
        ..options_table_entry::const_default()
    },
    options_table_entry {
        name: "wrap-search",
        type_: options_table_type::OPTIONS_TABLE_FLAG,
        scope: OPTIONS_TABLE_WINDOW,
        default_num: 1,
        text: Some("Whether searching in copy mode should wrap at the top or bottom."),
        ..options_table_entry::const_default()
    },
    options_table_entry {
        name: "xterm-keys",
        type_: options_table_type::OPTIONS_TABLE_FLAG,
        scope: OPTIONS_TABLE_WINDOW,
        default_num: 1,
        text: Some(
            "Whether xterm-style function key sequences should be sent. This option is no longer used.",
        ),
        ..options_table_entry::const_default()
    },
    // Hook options.
    options_table_after_hook!("bind-key"),
    options_table_after_hook!("capture-pane"),
    options_table_after_hook!("copy-mode"),
    options_table_after_hook!("display-message"),
    options_table_after_hook!("display-panes"),
    options_table_after_hook!("kill-pane"),
    options_table_after_hook!("list-buffers"),
    options_table_after_hook!("list-clients"),
    options_table_after_hook!("list-keys"),
    options_table_after_hook!("list-panes"),
    options_table_after_hook!("list-sessions"),
    options_table_after_hook!("list-windows"),
    options_table_after_hook!("load-buffer"),
    options_table_after_hook!("lock-server"),
    options_table_after_hook!("new-session"),
    options_table_after_hook!("new-window"),
    options_table_after_hook!("paste-buffer"),
    options_table_after_hook!("pipe-pane"),
    options_table_after_hook!("refresh-client"),
    options_table_after_hook!("rename-session"),
    options_table_after_hook!("rename-window"),
    options_table_after_hook!("resize-pane"),
    options_table_after_hook!("resize-window"),
    options_table_after_hook!("save-buffer"),
    options_table_after_hook!("select-layout"),
    options_table_after_hook!("select-pane"),
    options_table_after_hook!("select-window"),
    options_table_after_hook!("send-keys"),
    options_table_after_hook!("set-buffer"),
    options_table_after_hook!("set-environment"),
    options_table_after_hook!("set-hook"),
    options_table_after_hook!("set-option"),
    options_table_after_hook!("show-environment"),
    options_table_after_hook!("show-messages"),
    options_table_after_hook!("show-options"),
    options_table_after_hook!("split-window"),
    options_table_after_hook!("swap-window"),
    options_table_after_hook!("unbind-key"),
    options_table_hook!("alert-activity", "", "Run when a window has activity."),
    options_table_hook!("alert-bell", "", "Run when a window has received a bell."),
    options_table_hook!("alert-silence", "", "Run when a window has been silent."),
    options_table_hook!(
        "client-active",
        "",
        "Run when a client becomes the latest active client of its session."
    ),
    options_table_hook!("client-attached", "", "Run when a client is attached."),
    options_table_hook!("client-created", "", "Run when a client is created."),
    options_table_hook!("client-closed", "", "Run when a client is closed."),
    options_table_hook!("client-detached", "", "Run when a client is detached."),
    options_table_hook!("client-focus-in", "", "Run when focus enters a client."),
    options_table_hook!("client-focus-out", "", "Run when focus exits a client."),
    options_table_hook!("client-resized", "", "Run when a client is resized."),
    options_table_hook!(
        "client-session-changed",
        "",
        "Run when a client's attached session is changed."
    ),
    options_table_hook!(
        "client-light-theme",
        "",
        "Run when a client switches to a light theme."
    ),
    options_table_hook!(
        "client-dark-theme",
        "",
        "Run when a client switches to a dark theme."
    ),
    options_table_hook!("command-error", "", "Run when a command fails."),
    options_table_hook!(
        "key-table-changed",
        "",
        "Run when a client's key table is changed."
    ),
    options_table_hook!(
        "marked-pane-changed",
        "",
        "Run when the marked pane is set or cleared."
    ),
    options_table_pane_hook!(
        "pane-activity",
        "",
        "Run when there is new output in a pane."
    ),
    options_table_pane_hook!("pane-bell", "", "Run when a pane receives a bell."),
    options_table_pane_hook!(
        "pane-command-finished",
        "",
        "Run when an OSC 133 command finishes in a pane."
    ),
    options_table_pane_hook!(
        "pane-command-started",
        "",
        "Run when an OSC 133 command starts in a pane."
    ),
    options_table_pane_hook!(
        "pane-created",
        "",
        "Run when a pane is created or respawned."
    ),
    options_table_pane_hook!(
        "pane-died",
        "",
        "Run when the program running in a pane exits, but remain-on-exit is on so the pane has not closed."
    ),
    options_table_pane_hook!(
        "pane-exited",
        "",
        "Run when the program running in a pane exits."
    ),
    options_table_pane_hook!(
        "pane-focus-in",
        "",
        "Run when the focus enters a pane, if the focus-events option is on."
    ),
    options_table_pane_hook!(
        "pane-focus-out",
        "",
        "Run when the focus exits a pane, if the focus-events option is on."
    ),
    options_table_pane_hook!(
        "pane-invisible",
        "",
        "Run when a pane is no longer visible on any attached client."
    ),
    options_table_pane_hook!("pane-mode-changed", "", "Run when a pane changes mode."),
    options_table_pane_hook!("pane-mode-entered", "", "Run when a pane enters a mode."),
    options_table_pane_hook!("pane-mode-exited", "", "Run when a pane exits a mode."),
    options_table_pane_hook!(
        "pane-moved",
        "",
        "Run when a pane is moved to another window."
    ),
    options_table_pane_hook!(
        "pane-prompt-closed",
        "",
        "Run when a prompt in a pane is closed."
    ),
    options_table_pane_hook!(
        "pane-prompt-opened",
        "",
        "Run when a prompt is opened in a pane."
    ),
    options_table_pane_hook!("pane-resized", "", "Run when a pane is resized."),
    options_table_pane_hook!(
        "pane-set-clipboard",
        "",
        "Run when the terminal clipboard is set using the xterm escape sequence."
    ),
    options_table_pane_hook!(
        "pane-shell-prompt",
        "",
        "Run when an OSC 133 shell prompt starts in a pane."
    ),
    options_table_pane_hook!(
        "pane-title-changed",
        "",
        "Run when a pane title is changed."
    ),
    options_table_pane_hook!(
        "pane-visible",
        "",
        "Run when a pane becomes visible on an attached client."
    ),
    options_table_hook!("session-closed", "", "Run when a session is closed."),
    options_table_hook!("session-created", "", "Run when a new session is created."),
    options_table_hook!(
        "session-added-to-group",
        "",
        "Run when a session is added to a session group."
    ),
    options_table_hook!("session-renamed", "", "Run when a session is renamed."),
    options_table_hook!(
        "session-removed-from-group",
        "",
        "Run when a session is removed from a session group."
    ),
    options_table_hook!(
        "session-window-changed",
        "",
        "Run when a session changes its active window."
    ),
    options_table_window_hook!("window-created", "", "Run when a window is created."),
    options_table_window_hook!("window-closed", "", "Run when a window is closed."),
    options_table_window_hook!(
        "window-layout-changed",
        "",
        "Run when a window layout is changed."
    ),
    options_table_hook!(
        "window-linked",
        "",
        "Run when a window is linked into a session."
    ),
    options_table_window_hook!(
        "window-pane-changed",
        "",
        "Run when a window changes its active pane."
    ),
    options_table_window_hook!("window-renamed", "", "Run when a window is renamed."),
    options_table_window_hook!(
        "window-resized",
        "",
        "Run when a window is resized. This may be after the client-resized hook is run."
    ),
    options_table_window_hook!("window-unzoomed", "", "Run when a window is unzoomed."),
    options_table_window_hook!("window-zoomed", "", "Run when a window is zoomed."),
    options_table_hook!(
        "window-unlinked",
        "",
        "Run when a window is unlinked from a session."
    ),
];
