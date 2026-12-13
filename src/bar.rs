//! The own status bar of retmux (no C file). The user lists segments in `@bar`; `bar_line` makes
//! one tmux format line from them, and `status_redraw` draws it as line 0 with `format_draw`.
//!
//! The line goes through `format_expand_time` (strftime first) and then `format_draw`. A text of
//! the user in the line is escaped for both: see `escape_style` and `escape_text`.
use crate::agent_sidebar::{Style, cell_style, parse_style, style_cell};
use crate::options_::options_get_user;
use crate::*;

/// The style of the bar when `@bar-style` is not set.
const DEFAULT_BAR_STYLE: &str = "bg=#44475a,fg=#f8f8f2";
/// The style of the sessions when `@bar-sessions-style` is not set.
const DEFAULT_SESSIONS_STYLE: &str = "bg=#50fa7b,fg=#282a36";
/// The style added to the sessions while the prefix key is held.
const DEFAULT_SESSIONS_PREFIX_STYLE: &str = "bg=#f1fa8c";
/// The style of the attached session when `@bar-sessions-active-style` is not set.
const DEFAULT_SESSIONS_ACTIVE_STYLE: &str = "bold";
/// The style of a tab (a window or a pane) and of the current one, when their options are not set.
const DEFAULT_TAB_STYLE: &str = "bg=#44475a,fg=#f8f8f2";
const DEFAULT_CURRENT_TAB_STYLE: &str = "bg=#6272a4,fg=#f8f8f2";
/// The text of a window tab and of a pane tab when their formats are not set. They have no `,`
/// that is not inside a `#{...}`, so they can be in a loop as they are.
const DEFAULT_WINDOWS_FORMAT: &str = " #I #W#{?window_flags,#{window_flags},} ";
const DEFAULT_PANES_FORMAT: &str = " #P:[#T]#{?pane_flags,#{pane_flags}, } ";
/// The style of a command segment when `@bar-plugin-<name>-style` is not set: cyan on dark gray.
const DEFAULT_PLUGIN_STYLE: &str = "bg=#8be9fd,fg=#282a36";
/// The Powerline glyphs (U+E0B0 and U+E0B2) when `@bar-separator-left` and `-right` are not set.
const DEFAULT_SEPARATOR_LEFT: &str = "\u{e0b0}";
const DEFAULT_SEPARATOR_RIGHT: &str = "\u{e0b2}";
/// A client narrower than this uses `@bar-narrow`.
const DEFAULT_NARROW_WIDTH: u32 = 140;
/// The styles that tmux puts on a window tab for an event (the last window, a bell, an activity),
/// as the status line of tmux does (`OPTIONS_TABLE_STATUS_FORMAT1`). Each starts with a space.
const WINDOW_EVENT_STYLES: &str = concat!(
    "#{?#{&&:#{window_last_flag},#{!=:#{E:window-status-last-style},default}}, ",
    "#{E:window-status-last-style},}",
    "#{?#{&&:#{window_bell_flag},#{!=:#{E:window-status-bell-style},default}}, ",
    "#{E:window-status-bell-style},",
    "#{?#{&&:#{||:#{window_activity_flag},#{window_silence_flag}},",
    "#{!=:#{E:window-status-activity-style},default}}, ",
    "#{E:window-status-activity-style},}}"
);

/// A segment of the bar, or the free space.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BarWord {
    Sessions,
    Windows,
    Panes,
    StatusLeft,
    StatusRight,
    /// The free space: it splits the words into the left, the centre and the right group.
    Fill,
    /// The data segments: see `bar_data.rs`.
    Battery,
    CpuUsage,
    RamUsage,
    Time,
    Uptime,
    CpuArch,
    TmuxRamUsage,
    SysTemp,
    NetworkBandwidth,
    NetworkVpn,
    Cwd,
    AttachedClients,
    SynchronizePanes,
    SshSession,
    Continuum,
    /// The tool segments: see `bar_tools.rs`.
    Git,
    Hg,
    Fossil,
    Terraform,
    KubernetesContext,
    Krbtgt,
    Network,
    NetworkPing,
    NetworkPublicIp,
    Weather,
    GpuUsage,
    GpuRamUsage,
    GpuPowerDraw,
    Mpc,
    Playerctl,
    SpotifyTui,
    Spr,
    MacPlayer,
    /// A command segment of the user (`@bar-plugin-<name>-command`): see `bar_plugin.rs`. The name
    /// is next to the word in the list of `bar_words_named`.
    Plugin,
}

impl BarWord {
    /// Is it a data segment: a styled block that has a `Block` in the input? This is the one list
    /// that the line builder uses (with `data_name`, `default_style` and `data_markup`).
    pub fn is_data(self) -> bool {
        matches!(
            self,
            BarWord::Battery
                | BarWord::CpuUsage
                | BarWord::RamUsage
                | BarWord::Time
                | BarWord::Uptime
                | BarWord::CpuArch
                | BarWord::TmuxRamUsage
                | BarWord::SysTemp
                | BarWord::NetworkBandwidth
                | BarWord::NetworkVpn
                | BarWord::Cwd
                | BarWord::AttachedClients
                | BarWord::SynchronizePanes
                | BarWord::SshSession
                | BarWord::Continuum
                | BarWord::Plugin
        ) || self.is_tool()
    }

    /// Is it a tool segment: its text comes from a tool that runs in the background, in the
    /// directory of the active pane (see `bar_tools.rs`)?
    pub fn is_tool(self) -> bool {
        matches!(
            self,
            BarWord::Git
                | BarWord::Hg
                | BarWord::Fossil
                | BarWord::Terraform
                | BarWord::KubernetesContext
                | BarWord::Krbtgt
                | BarWord::Network
                | BarWord::NetworkPing
                | BarWord::NetworkPublicIp
                | BarWord::Weather
                | BarWord::GpuUsage
                | BarWord::GpuRamUsage
                | BarWord::GpuPowerDraw
                | BarWord::Mpc
                | BarWord::Playerctl
                | BarWord::SpotifyTui
                | BarWord::Spr
                | BarWord::MacPlayer
        )
    }
}

/// The words of `@bar` as `bar_words_named` reads them, with no command segments (for the tests).
#[cfg(test)]
pub fn bar_words(text: &[u8]) -> Vec<BarWord> {
    bar_words_named(text, |_| false)
        .into_iter()
        .map(|(word, _)| word)
        .collect()
}

/// The words of `@bar`: separated by spaces, in order, each with its name. A word that
/// `is_command` says has a command is a command segment (`BarWord::Plugin`), also when it is the
/// name of a data segment; the structure words (`sessions`, `windows`, `panes`, `status-left`,
/// `status-right`, `fill`) never are. An unknown word is skipped, and so is a third `fill`.
pub fn bar_words_named(text: &[u8], is_command: impl Fn(&[u8]) -> bool) -> Vec<(BarWord, &[u8])> {
    let mut words = Vec::new();
    let mut fills = 0;
    for word in text.split(|&b| b == b' ').filter(|w| !w.is_empty()) {
        let built_in = match word {
            b"sessions" => BarWord::Sessions,
            b"windows" => BarWord::Windows,
            b"panes" => BarWord::Panes,
            b"status-left" => BarWord::StatusLeft,
            b"status-right" => BarWord::StatusRight,
            b"battery" => BarWord::Battery,
            b"cpu-usage" => BarWord::CpuUsage,
            b"ram-usage" => BarWord::RamUsage,
            b"time" => BarWord::Time,
            b"uptime" => BarWord::Uptime,
            b"cpu-arch" => BarWord::CpuArch,
            b"tmux-ram-usage" => BarWord::TmuxRamUsage,
            b"sys-temp" => BarWord::SysTemp,
            b"network-bandwidth" => BarWord::NetworkBandwidth,
            b"network-vpn" => BarWord::NetworkVpn,
            b"cwd" => BarWord::Cwd,
            b"attached-clients" => BarWord::AttachedClients,
            b"synchronize-panes" => BarWord::SynchronizePanes,
            b"ssh-session" => BarWord::SshSession,
            b"continuum" => BarWord::Continuum,
            b"git" => BarWord::Git,
            b"hg" => BarWord::Hg,
            b"fossil" => BarWord::Fossil,
            b"terraform" => BarWord::Terraform,
            b"kubernetes-context" => BarWord::KubernetesContext,
            b"krbtgt" => BarWord::Krbtgt,
            b"network" => BarWord::Network,
            b"network-ping" => BarWord::NetworkPing,
            b"network-public-ip" => BarWord::NetworkPublicIp,
            b"weather" => BarWord::Weather,
            b"gpu-usage" => BarWord::GpuUsage,
            b"gpu-ram-usage" => BarWord::GpuRamUsage,
            b"gpu-power-draw" => BarWord::GpuPowerDraw,
            b"mpc" => BarWord::Mpc,
            b"playerctl" => BarWord::Playerctl,
            b"spotify-tui" => BarWord::SpotifyTui,
            b"spr" => BarWord::Spr,
            b"mac-player" => BarWord::MacPlayer,
            b"fill" if fills < 2 => {
                fills += 1;
                BarWord::Fill
            }
            b"fill" => continue,
            _ => BarWord::Plugin,
        };
        // `Plugin` above stands for a word that is not built in: a command, or skipped.
        match built_in {
            structure if !structure.is_data() => words.push((structure, word)),
            _ if is_command(word) => words.push((BarWord::Plugin, word)),
            BarWord::Plugin => {}
            data => words.push((data, word)),
        }
    }
    words
}

/// A style as text, for `#[...]`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SegmentStyle {
    /// A style that parses back to the same colours and attributes (the default colours are left
    /// out, so they stay the ones of the text before).
    pub text: Vec<u8>,
    /// The background colour as text: `#44475a`, `colour33`, `default`.
    pub bg: Vec<u8>,
}

/// The options of the segment `sessions`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SessionsOptions {
    /// The style of the segment (with the prefix style on top while the prefix is held).
    pub style: SegmentStyle,
    /// The style of the sessions that have a client, as text; none for plain text.
    pub active_style: Option<Vec<u8>>,
    /// The name of a session that has a client is in `[` `]`.
    pub bracket: bool,
    /// A session without a client shows its whole name, not the first character.
    pub full_inactive: bool,
    /// The text between two names, as the user wrote it.
    pub separator: Vec<u8>,
}

/// The options of the segments `windows` and `panes`: a list of tabs.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TabsOptions {
    /// The style of a tab.
    pub style: SegmentStyle,
    /// The style of the current tab.
    pub current_style: SegmentStyle,
    /// The markup of the text of a tab. It is the default text, or `#{T:@bar-windows-format}` when
    /// the option is set: tmux reads the option itself, so a `,` in it does not split the loop.
    pub format: Vec<u8>,
    /// The same for the current tab.
    pub current_format: Vec<u8>,
}

/// The glyphs of the Powerline joins, as the user wrote them.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Separators {
    /// For the left and the centre group (it points right, U+E0B0 by default).
    pub left: Vec<u8>,
    /// For the right group (it points left, U+E0B2 by default).
    pub right: Vec<u8>,
}

/// A data segment, ready to draw.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Block {
    pub word: BarWord,
    /// The text of the block with its padding spaces, escaped as a text of the line (or the time
    /// format, which is a format on purpose). Empty: the word draws nothing and takes no join.
    pub markup: Vec<u8>,
    pub style: SegmentStyle,
}

/// All that `bar_line` needs.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BarInput {
    pub words: Vec<BarWord>,
    /// One block for each data word of `words`, in the same order.
    pub blocks: Vec<Block>,
    pub style: SegmentStyle,
    pub sessions: SessionsOptions,
    pub windows: TabsOptions,
    pub panes: TabsOptions,
    /// The glyphs, or None when `@bar-powerline` is not `on`.
    pub powerline: Option<Separators>,
}

/// The text of a style option: the colours that are not the default, then the attributes.
pub fn segment_style(style: &Style) -> SegmentStyle {
    let mut parts = Vec::new();
    if style.fg != 8 {
        parts.push(format!("fg={}", colour_tostring(style.fg)));
    }
    if style.bg != 8 {
        parts.push(format!("bg={}", colour_tostring(style.bg)));
    }
    let attr = attributes_tostring(grid_attr::from_bits_truncate(style.attr));
    if attr != "none" {
        parts.push(attr.trim_end_matches(',').to_string());
    }
    SegmentStyle {
        text: parts.join(",").into_bytes(),
        bg: colour_tostring(style.bg).as_bytes().to_vec(),
    }
}

/// Escape `text` for the inside of `#[...]` (a style): `#` and `%` are doubled, `,` and `}` have a
/// `#` in front of them, so they do not end a branch of `#{?...}` or a loop.
pub fn escape_style(text: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(text.len());
    for &b in text {
        match b {
            b'#' => out.extend_from_slice(b"##"),
            b'%' => out.extend_from_slice(b"%%"),
            b',' | b'}' => out.extend_from_slice(&[b'#', b]),
            _ => out.push(b),
        }
    }
    out
}

/// Escape `text` for a text that is drawn as it is. Like `escape_style`, and a `#` is also
/// doubled for `format_draw`, which draws one `#` for two. The format keeps a run of `#` before a
/// `[` as it is (a style start for `format_draw`), so only that run is not doubled again.
pub fn escape_text(text: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(text.len());
    let mut i = 0;
    while i < text.len() {
        if text[i] == b'#' {
            let run = text[i..].iter().take_while(|&&b| b == b'#').count();
            let factor = if text.get(i + run) == Some(&b'[') {
                2
            } else {
                4
            };
            out.resize(out.len() + run * factor, b'#');
            i += run;
        } else {
            out.extend_from_slice(&escape_style(&text[i..=i]));
            i += 1;
        }
    }
    out
}

/// Make an escaped text safe for the branch of a condition in a loop: `format_expand_time` runs
/// strftime on the line, on the template of the loop and on the branch, so each `%` that
/// `escape_style` doubled once needs two more doublings (8 in all). The `#` and `,` are read once.
fn in_loop(escaped: Vec<u8>) -> Vec<u8> {
    let mut out = Vec::with_capacity(escaped.len());
    for b in escaped {
        if b == b'%' {
            out.extend_from_slice(b"%%%%");
        } else {
            out.push(b);
        }
    }
    out
}

/// Make an `escape_style` text safe for a branch of `#{W:...}` or `#{P:...}`: the branch passes
/// strftime once more than the line, so each `%` is doubled again (a `#` stays as it is: measured
/// with a regress script).
fn to_tabs(escaped: Vec<u8>) -> Vec<u8> {
    let mut out = Vec::with_capacity(escaped.len());
    for b in escaped {
        out.push(b);
        if b == b'%' {
            out.push(b);
        }
    }
    out
}

/// Add `#[style]` to `out`; `style` is the text of a style.
fn push_style(out: &mut Vec<u8>, style: &[u8]) {
    out.extend_from_slice(b"#[");
    out.extend_from_slice(&escape_style(style));
    out.push(b']');
}

/// The segment `sessions`: a space, the sessions in the style of the segment, a space. Then the
/// colours of the bar again.
fn push_sessions(out: &mut Vec<u8>, o: &SessionsOptions) {
    push_style(out, &o.style.text);
    // The pushed default makes a `#[default]` in the loop come back to the style of the segment.
    // The loop goes by name (/n), as list-sessions and switch-client -n and -p: `#{S:` alone goes
    // in the order the sessions were made.
    out.extend_from_slice(b"#[push-default] #{S/n:#[range=session|#{session_id}]");
    out.extend_from_slice(b"#{?session_attached,");
    if let Some(active) = &o.active_style {
        out.extend_from_slice(b"#[");
        out.extend_from_slice(&in_loop(escape_style(active)));
        out.push(b']');
    }
    out.extend_from_slice(if o.bracket { b"[#S]" } else { b"#S" });
    if o.active_style.is_some() {
        out.extend_from_slice(b"#[default]");
    }
    out.push(b',');
    out.extend_from_slice(if o.full_inactive {
        b"#S".as_slice()
    } else {
        b"#{=1:session_name}"
    });
    out.extend_from_slice(b"}#[norange]#{?loop_last_flag,,");
    out.extend_from_slice(&in_loop(escape_text(&o.separator)));
    out.extend_from_slice(b"}} #[pop-default]#[default]");
}

/// The join of two neighbours with the backgrounds `from` and `to`: a glyph in the colour of one
/// on the other, and nothing when the backgrounds are the same. `joins` is the glyphs and whether
/// the group is the right one (its glyph points left and has the colours the other way round).
/// `in_tabs` is for a branch of a tab loop (`to_tabs`); the text of the line has `escape_style`
/// only. A glyph is drawn as it is, so it is not `escape_text`: the line keeps a `##` as it is,
/// and `format_draw` shows one `#` for it (measured, with a regress script).
fn push_join(out: &mut Vec<u8>, joins: (&Separators, bool), from: &[u8], to: &[u8], in_tabs: bool) {
    let (seps, right) = joins;
    if from == to {
        return;
    }
    let (fg, bg) = if right { (to, from) } else { (from, to) };
    let colours = [b"fg=", fg, b",bg=", bg].concat();
    let glyph = if right { &seps.right } else { &seps.left };
    let (colours, glyph) = (escape_style(&colours), escape_style(glyph));
    let (colours, glyph) = if in_tabs {
        (to_tabs(colours), to_tabs(glyph))
    } else {
        (colours, glyph)
    };
    out.extend_from_slice(b"#[");
    out.extend_from_slice(&colours);
    out.push(b']');
    out.extend_from_slice(&glyph);
    // The next text has the colours of the bar again.
    out.extend_from_slice(b"#[default]");
}

/// The segment `windows` or `panes`: a loop over the tabs, as the status lines of tmux have it
/// (`range=` makes a tab a click range). The tab that is the list has the markers for a list that
/// is too wide and a focus on the current tab. With `joins` the current tab has a join glyph on
/// each side, against the colour of the other tabs.
fn push_tabs(
    out: &mut Vec<u8>,
    o: &TabsOptions,
    windows: bool,
    list: bool,
    joins: Option<(&Separators, bool)>,
) {
    let (open, range, events): (&[u8], &[u8], &str) = if windows {
        (
            b"#{W:",
            b"range=window|#{window_index}",
            WINDOW_EVENT_STYLES,
        )
    } else {
        (b"#{P:", b"range=pane|#{pane_id}", "")
    };
    if list {
        out.extend_from_slice(b"#[list=on]#[list=left-marker]<#[list=right-marker]>#[list=on]");
    }
    out.extend_from_slice(open);
    for (current, style, format) in [
        (false, &o.style, &o.format),
        (true, &o.current_style, &o.current_format),
    ] {
        if current {
            out.push(b',');
        }
        let join = joins.filter(|_| current && o.style.bg != o.current_style.bg);
        out.extend_from_slice(b"#[");
        out.extend_from_slice(range);
        if current && list {
            out.extend_from_slice(b" list=focus");
        }
        if let Some(joins) = join {
            // The glyph is in the range, before the style of the tab.
            out.push(b']');
            push_join(out, joins, &o.style.bg, &o.current_style.bg, true);
            out.extend_from_slice(b"#[default");
        }
        out.push(b' ');
        out.extend_from_slice(&in_loop(escape_style(&style.text)));
        out.extend_from_slice(events.as_bytes());
        out.extend_from_slice(b"]#[push-default]");
        out.extend_from_slice(format);
        out.extend_from_slice(b"#[pop-default]");
        if let Some(joins) = join {
            push_join(out, joins, &o.current_style.bg, &o.style.bg, true);
        }
        out.extend_from_slice(if list {
            b"#[norange list=on default]"
        } else {
            b"#[norange default]"
        });
    }
    out.push(b'}');
    if list {
        out.extend_from_slice(b"#[nolist]");
    }
}

/// The segment `status-left` or `status-right` (`side` is `left` or `right`): the option of tmux,
/// as the status line of tmux draws it (`OPTIONS_TABLE_STATUS_FORMAT1`): the style of the side,
/// the text cut to its length, a click range. Then the colours of the bar again. The text is a
/// format that tmux expands (also with strftime), so the strings of a theme work as they are.
fn push_side(out: &mut Vec<u8>, bar_style: &[u8], side: &str) {
    out.extend_from_slice(
        format!(
            "#[range={side} #{{E:status-{side}-style}}]#[push-default]\
             #{{T;=/#{{status-{side}-length}}:status-{side}}}#[pop-default]#[norange]#[default]"
        )
        .as_bytes(),
    );
    push_style(out, bar_style);
}

/// The format line of the bar (the template for `status_draw_line`).
pub fn bar_line(input: &BarInput) -> Vec<u8> {
    let mut out = Vec::new();
    // The line starts with the style of the bar, so a change of it changes the line.
    push_style(&mut out, &input.style.text);
    let aligns: &[&[u8]] = &[b"left", b"centre", b"right"];
    // Each word with its block (a data word with no block, or an empty one, draws nothing).
    let mut blocks = input.blocks.iter();
    let words: Vec<(BarWord, Option<&Block>)> = input
        .words
        .iter()
        .map(|&word| (word, word.is_data().then(|| blocks.next()).flatten()))
        .collect();
    let groups: Vec<Vec<(BarWord, Option<&Block>)>> = words
        .split(|&(w, _)| w == BarWord::Fill)
        .take(3)
        .map(|group| {
            group
                .iter()
                .filter(|(word, block)| {
                    !word.is_data() || block.is_some_and(|b| !b.markup.is_empty())
                })
                .copied()
                .collect()
        })
        .collect();
    let mut has_list = false;
    for (i, group) in groups.iter().enumerate() {
        // One group is on the left, two are left and right, three are left, centre and right.
        let place = match (groups.len(), i) {
            (2, 1) => 2,
            (_, i) => i,
        };
        out.extend_from_slice(b"#[align=");
        out.extend_from_slice(aligns[place]);
        out.push(b']');
        // The joins of the group: the glyph of the group, and whether it is the right one.
        let right = place == 2;
        let seps = input.powerline.as_ref().map(|seps| (seps, right));
        // The background of each word (the sides have none: they draw their own joins).
        let bgs: Vec<Option<&[u8]>> = group
            .iter()
            .map(|&(word, block)| word_bg(input, word, block))
            .collect();
        let join = |out: &mut Vec<u8>, from: Option<&[u8]>, to: Option<&[u8]>| {
            if let (Some(seps), Some(from), Some(to)) = (seps, from, to) {
                push_join(out, seps, from, to, false);
            }
        };
        for (k, &(word, block)) in group.iter().enumerate() {
            // The start of the left group is the edge of the screen: no join. Where the group
            // starts after the free space, the bar background is the neighbour.
            let before = match k {
                0 => (place != 0).then_some(input.style.bg.as_slice()),
                _ => bgs[k - 1],
            };
            join(&mut out, before, bgs[k]);
            match word {
                BarWord::Sessions => push_sessions(&mut out, &input.sessions),
                // A bar has one list: the first of the two segments (format_draw has one list).
                BarWord::Windows | BarWord::Panes => {
                    let windows = word == BarWord::Windows;
                    let tabs = if windows {
                        &input.windows
                    } else {
                        &input.panes
                    };
                    push_tabs(
                        &mut out,
                        tabs,
                        windows,
                        !std::mem::replace(&mut has_list, true),
                        seps,
                    );
                }
                BarWord::StatusLeft => push_side(&mut out, &input.style.text, "left"),
                BarWord::StatusRight => push_side(&mut out, &input.style.text, "right"),
                // A data word has a block; the free space has none and draws nothing.
                BarWord::Fill => {}
                _ => {
                    if let Some(block) = block {
                        push_block(&mut out, block);
                    }
                }
            }
        }
        // The end of the right group is the edge of the screen; the others meet the free space.
        if place != 2 {
            join(
                &mut out,
                bgs.last().copied().flatten(),
                Some(&input.style.bg),
            );
        }
    }
    out
}

/// A data segment: its style, its text (it has its padding), then the colours of the bar again.
fn push_block(out: &mut Vec<u8>, block: &Block) {
    if !block.style.text.is_empty() {
        push_style(out, &block.style.text);
    }
    out.extend_from_slice(&block.markup);
    out.extend_from_slice(b"#[default]");
}

/// The background of a segment as text, or None for a word without one (the sides, `fill`).
fn word_bg<'a>(input: &'a BarInput, word: BarWord, block: Option<&'a Block>) -> Option<&'a [u8]> {
    let bg: &[u8] = match word {
        BarWord::Sessions => &input.sessions.style.bg,
        BarWord::Windows => &input.windows.style.bg,
        BarWord::Panes => &input.panes.style.bg,
        BarWord::StatusLeft | BarWord::StatusRight | BarWord::Fill => return None,
        // A data word: the background of its block.
        _ => &block?.style.bg,
    };
    // A style with no background is drawn on the bar, so it joins with the bar's background.
    Some(if bg == b"default" {
        &input.style.bg
    } else {
        bg
    })
}

/// `over` on `base`: the colours of `over` that are not the default and the attributes of both.
fn style_over(base: Style, over: Style) -> Style {
    Style {
        fg: if over.fg != 8 { over.fg } else { base.fg },
        bg: if over.bg != 8 { over.bg } else { base.bg },
        attr: base.attr | over.attr,
    }
}

/// The style of the option `name` (its value is expanded for the client), or `default` when the
/// option is not set.
unsafe fn option_style(c: *mut client, oo: &options, name: &CStr, default: &str) -> Style {
    let set = name
        .to_str()
        .is_ok_and(|name| options_get_user(oo, name).is_some());
    if set {
        // SAFETY: the caller gives a valid client.
        cell_style(&unsafe { style_cell(c, oo, name) })
    } else {
        parse_style(default)
    }
}

/// Is the prefix of the client held? (As `format_cb_client_prefix`.)
unsafe fn prefix_held(c: *mut client) -> bool {
    // SAFETY: the caller gives a valid client, which has a key table.
    unsafe {
        (*c).keytable
            .is_some_and(|table| !server_client_is_default_key_table(client_id_of(c), table))
    }
}

/// The options of `@bar-<kind>-*` (`kind` is `windows` or `panes`).
unsafe fn tabs_options(
    c: *mut client,
    oo: &options,
    kind: &str,
    default_format: &str,
) -> TabsOptions {
    // The format is a reference when the option is set: tmux expands it itself.
    let format = |name: &str| {
        if options_get_user(oo, &format!("@bar-{kind}-{name}")).is_some() {
            format!("#{{T:@bar-{kind}-{name}}}")
        } else {
            default_format.to_string()
        }
        .into_bytes()
    };
    let style = |name: &str, default: &str| {
        let option = CString::new(format!("@bar-{kind}-{name}")).unwrap();
        // SAFETY: the caller gives a valid client.
        segment_style(&unsafe { option_style(c, oo, &option, default) })
    };
    TabsOptions {
        style: style("style", DEFAULT_TAB_STYLE),
        current_style: style("current-style", DEFAULT_CURRENT_TAB_STYLE),
        format: format("format"),
        current_format: format("current-format"),
    }
}

/// The words of a client `width` columns wide: those of `@bar-narrow` when they are set and the
/// client is narrower than `@bar-narrow-width`, else those of `@bar`.
fn word_list<'a>(
    bar: &'a [u8],
    narrow: Option<&'a [u8]>,
    width: u32,
    narrow_width: Option<&[u8]>,
) -> &'a [u8] {
    let limit = narrow_width
        .and_then(|text| std::str::from_utf8(text).ok()?.parse().ok())
        .unwrap_or(DEFAULT_NARROW_WIDTH);
    match narrow {
        Some(words) if !words.is_empty() && width < limit => words,
        _ => bar,
    }
}

/// The options of the bar of the client, or None when `@bar` of its session is not set or empty.
pub unsafe fn bar_input(c: *mut client) -> Option<BarInput> {
    // SAFETY: the caller gives a valid client.
    unsafe {
        let oo = client_options(&*c);
        let words = options_get_user(oo, "@bar").filter(|text| !text.is_empty())?;
        let mut sessions_style =
            option_style(c, oo, c"@bar-sessions-style", DEFAULT_SESSIONS_STYLE);
        if prefix_held(c) {
            let prefix = option_style(
                c,
                oo,
                c"@bar-sessions-prefix-style",
                DEFAULT_SESSIONS_PREFIX_STYLE,
            );
            sessions_style = style_over(sessions_style, prefix);
        }
        let active_style = match options_get_user(oo, "@bar-sessions-active-style") {
            Some(text) if text.eq_ignore_ascii_case(b"none") => None,
            _ => Some(
                segment_style(&option_style(
                    c,
                    oo,
                    c"@bar-sessions-active-style",
                    DEFAULT_SESSIONS_ACTIVE_STYLE,
                ))
                .text,
            )
            .filter(|text| !text.is_empty()),
        };
        let narrow = options_get_user(oo, "@bar-narrow");
        let named = bar_words_named(
            word_list(
                &words,
                narrow.as_deref(),
                (*c).tty.sx,
                options_get_user(oo, "@bar-narrow-width").as_deref(),
            ),
            |name| has_command(oo, name),
        );
        // The commands are expanded with a tree of the client that runs no jobs: made only when
        // there is a command word, or a tool word (it asks for the directory of the pane).
        let tree = if named
            .iter()
            .any(|&(word, _)| word == BarWord::Plugin || word.is_tool())
        {
            let id = client_id_of(c);
            let mut ft = FormatTree::new(
                Some(id),
                None,
                FORMAT_NONE,
                format_flags::FORMAT_STATUS | format_flags::FORMAT_NOJOBS,
            );
            ft.defaults(Some(id), None, None, None);
            Some(ft)
        } else {
            None
        };
        let blocks = named
            .iter()
            .filter(|(word, _)| word.is_data())
            .map(|&(word, name)| {
                let (style_name, default, markup) = if word == BarWord::Plugin {
                    let style_name = format!("@bar-plugin-{}-style", String::from_utf8_lossy(name));
                    (
                        style_name,
                        DEFAULT_PLUGIN_STYLE,
                        // The tree is made for a plugin word: this word has it.
                        tree.as_ref()
                            .map_or_else(Vec::new, |ft| plugin_markup(name, c, ft)),
                    )
                } else {
                    let style_name = format!("@bar-{}-style", data_name(word));
                    let markup = if word.is_tool() {
                        // The tree is made for a tool word: this word has it.
                        tree.as_ref()
                            .map_or_else(Vec::new, |ft| tool_markup(word, c, ft))
                    } else {
                        data_markup(word, c)
                    };
                    (style_name, default_style(word), markup)
                };
                let style_name = CString::new(style_name).unwrap();
                Block {
                    word,
                    markup,
                    style: segment_style(&option_style(c, oo, &style_name, default)),
                }
            })
            .collect();
        drop(tree);
        // The commands that no bar shows any more go.
        plugin_tidy(std::time::Instant::now());
        let words = named.iter().map(|&(word, _)| word).collect();
        Some(BarInput {
            words,
            blocks,
            style: segment_style(&option_style(c, oo, c"@bar-style", DEFAULT_BAR_STYLE)),
            sessions: SessionsOptions {
                style: segment_style(&sessions_style),
                active_style,
                bracket: options_get_user(oo, "@bar-sessions-active-format").as_deref()
                    == Some(b"bracket"),
                full_inactive: options_get_user(oo, "@bar-sessions-inactive-format").as_deref()
                    == Some(b"full"),
                separator: options_get_user(oo, "@bar-sessions-separator")
                    .unwrap_or_else(|| b" ".to_vec()),
            },
            windows: tabs_options(c, oo, "windows", DEFAULT_WINDOWS_FORMAT),
            panes: tabs_options(c, oo, "panes", DEFAULT_PANES_FORMAT),
            powerline: (options_get_user(oo, "@bar-powerline").as_deref() == Some(b"on")).then(
                || {
                    let glyph = |name: &str, default: &str| {
                        options_get_user(oo, name).unwrap_or_else(|| default.as_bytes().to_vec())
                    };
                    Separators {
                        left: glyph("@bar-separator-left", DEFAULT_SEPARATOR_LEFT),
                        right: glyph("@bar-separator-right", DEFAULT_SEPARATOR_RIGHT),
                    }
                },
            ),
        })
    }
}

/// The cell of `@bar-style`: the base of line 0 when the bar is on.
pub unsafe fn bar_base_cell(c: *mut client) -> grid_cell {
    // SAFETY: the caller gives a valid client.
    let style = unsafe { option_style(c, client_options(&*c), c"@bar-style", DEFAULT_BAR_STYLE) };
    let mut gc = GRID_DEFAULT_CELL;
    gc.fg = style.fg;
    gc.bg = style.bg;
    gc.attr |= grid_attr::from_bits_truncate(style.attr);
    gc
}

/// Redraw the status line of each client whose session has a bar: for the events that change
/// what the bar shows.
fn bar_event_cb(_name: &str, _ep: &event_payload, _sink_data: *mut c_void) {
    // SAFETY: the clients are live.
    unsafe { bar_redraw_clients() }
}

/// Redraw the status line of each client whose session has a bar.
pub unsafe fn bar_redraw_clients() {
    for c in all_clients().map(NonNull::as_ptr) {
        // SAFETY: the client is live; the session of a client is valid while the client is.
        unsafe {
            if (*c).session.is_some()
                && options_get_user(client_options(&*c), "@bar")
                    .is_some_and(|text| !text.is_empty())
            {
                server_status_client(c);
            }
        }
    }
}

/// Add the event sinks: once, when the server starts.
pub fn bar_init() {
    for name in [
        "session-created",
        "session-closed",
        "session-renamed",
        "client-session-changed",
        "client-attached",
        "client-detached",
    ] {
        events_add_sink(name, bar_event_cb, null_mut());
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn style(text: &str) -> SegmentStyle {
        segment_style(&parse_style(text))
    }

    fn input(words: &[u8]) -> BarInput {
        BarInput {
            words: bar_words(words),
            style: style("bg=#44475a,fg=#f8f8f2"),
            sessions: SessionsOptions {
                style: style("bg=#50fa7b,fg=#282a36"),
                active_style: Some(b"bold".to_vec()),
                bracket: false,
                full_inactive: false,
                separator: b" ".to_vec(),
            },
            windows: TabsOptions {
                style: style("bg=#44475a,fg=#f8f8f2"),
                current_style: style("bg=#6272a4,fg=#f8f8f2"),
                format: DEFAULT_WINDOWS_FORMAT.as_bytes().to_vec(),
                current_format: DEFAULT_WINDOWS_FORMAT.as_bytes().to_vec(),
            },
            panes: TabsOptions {
                style: style("bg=#44475a,fg=#f8f8f2"),
                current_style: style("bg=#6272a4,fg=#f8f8f2"),
                format: DEFAULT_PANES_FORMAT.as_bytes().to_vec(),
                current_format: DEFAULT_PANES_FORMAT.as_bytes().to_vec(),
            },
            powerline: None,
            blocks: Vec::new(),
        }
    }

    fn has(line: &[u8], needle: &[u8]) -> bool {
        line.windows(needle.len()).any(|w| w == needle)
    }

    fn find(line: &[u8], needle: &[u8]) -> usize {
        line.windows(needle.len())
            .position(|w| w == needle)
            .unwrap_or_else(|| panic!("{needle:?} not in {}", String::from_utf8_lossy(line)))
    }

    #[test]
    fn words_keep_order_and_skip_unknown() {
        assert_eq!(
            bar_words(b"status-right sessions foo windows"),
            [BarWord::StatusRight, BarWord::Sessions, BarWord::Windows]
        );
    }

    #[test]
    fn third_fill_is_dropped() {
        assert_eq!(
            bar_words(b"sessions fill fill windows fill panes"),
            [
                BarWord::Sessions,
                BarWord::Fill,
                BarWord::Fill,
                BarWord::Windows,
                BarWord::Panes
            ]
        );
    }

    #[test]
    fn escape_style_escapes_specials() {
        assert_eq!(
            escape_style(b"bg=#50fa7b,fg=red%}"),
            b"bg=##50fa7b#,fg=red%%#}"
        );
    }

    #[test]
    fn escape_text_escapes_hash_for_draw() {
        // A `#` before `[` stays as one `##` (the format keeps it for the draw, which shows one
        // `#` and a literal `[`); any other `#` is doubled twice (the format halves it once, the
        // draw halves it again).
        assert_eq!(escape_text(b"#[x],"), b"##[x]#,");
        assert_eq!(escape_text(b"a#b"), b"a####b");
        assert_eq!(escape_text(b"##[x"), b"####[x");
        assert_eq!(escape_text(b"#,"), b"#####,");
        assert_eq!(escape_text(b"%"), b"%%");
    }

    #[test]
    fn groups_are_aligned() {
        let line = bar_line(&input(b"sessions fill sessions"));
        let left = find(&line, b"#[align=left]");
        let right = find(&line, b"#[align=right]");
        let first = find(&line, b"#{S/n:");
        assert!(left < first && first < right);
        assert!(find(&line[right..], b"#{S/n:") > 0);
        assert!(!has(&line, b"#[align=centre]"));

        let line = bar_line(&input(b"sessions fill sessions fill sessions"));
        assert!(has(&line, b"#[align=centre]"));
    }

    #[test]
    fn sessions_markup() {
        let line = bar_line(&input(b"sessions"));
        assert!(has(&line, b"#[range=session|#{session_id}]"));
        assert!(has(&line, b"#{?session_attached,"));
        assert!(has(&line, b"#{=1:session_name}"));
        assert!(has(&line, b"loop_last_flag"));
        assert!(has(&line, b"#[bold]#S#[default]"));
        assert!(!has(&line, b"[#S]"));

        let mut bracket = input(b"sessions");
        bracket.sessions.bracket = true;
        assert!(has(&bar_line(&bracket), b"[#S]"));

        let mut full = input(b"sessions");
        full.sessions.full_inactive = true;
        assert!(!has(&bar_line(&full), b"#{=1:"));

        let mut plain = input(b"sessions");
        plain.sessions.active_style = None;
        let line = bar_line(&plain);
        let start = find(&line, b"#{?session_attached,") + 20;
        let end = find(&line[start..], b",#{=1:session_name}");
        assert!(!has(&line[start..start + end], b"#["));
    }

    #[test]
    fn separator_is_escaped_for_the_loop() {
        let mut sep = input(b"sessions");
        sep.sessions.separator = b"#[x]%,}".to_vec();
        let line = bar_line(&sep);
        assert!(has(&line, b"##[x]%%%%%%%%#,#}"));
    }

    #[test]
    fn windows_markup() {
        let line = bar_line(&input(b"windows"));
        assert!(has(&line, b"#{W:"));
        assert!(has(&line, b"range=window|#{window_index}"));
        // The styles are in the tabs, with the `#` and the `,` escaped for the loop.
        assert!(has(
            &line,
            b"range=window|#{window_index} fg=##f8f8f2#,bg=##44475a"
        ));
        assert!(has(&line, b"list=focus fg=##f8f8f2#,bg=##6272a4"));
        assert!(has(&line, b" #I #W#{?window_flags,#{window_flags},} "));
        assert!(has(&line, b"window-status-bell-style"));
        assert!(has(&line, b"#[list=left-marker]<#[list=right-marker]>"));
        assert!(!has(&line, b"window-status-format"));
        assert!(!has(&line, b"window-status-separator"));
    }

    #[test]
    fn set_format_is_a_reference() {
        let mut tabs = input(b"windows panes");
        tabs.windows.format = b"#{T:@bar-windows-format}".to_vec();
        tabs.panes.current_format = b"#{T:@bar-panes-current-format}".to_vec();
        let line = bar_line(&tabs);
        assert!(has(
            &line,
            b"#[push-default]#{T:@bar-windows-format}#[pop-default]"
        ));
        assert!(has(
            &line,
            b"#[push-default]#{T:@bar-panes-current-format}#[pop-default]"
        ));
    }

    #[test]
    fn panes_markup() {
        let line = bar_line(&input(b"panes"));
        assert!(has(&line, b"#{P:"));
        assert!(has(&line, b"range=pane|#{pane_id}"));
        assert!(has(&line, b" #P:[#T]#{?pane_flags,#{pane_flags}, } "));
        assert!(has(&line, b"list=focus"));
        assert!(!has(&line, b"#{W:"));
        assert!(!has(&line, b"window-status-bell-style"));
    }

    #[test]
    fn only_first_tab_segment_is_the_list() {
        let count = |line: &[u8], needle: &[u8]| {
            line.windows(needle.len()).filter(|w| *w == needle).count()
        };
        let line = bar_line(&input(b"windows panes"));
        assert_eq!(count(&line, b"list=focus"), 1);
        assert_eq!(count(&line, b"list=left-marker"), 1);
        assert!(find(&line, b"list=focus") < find(&line, b"#{P:"));
        let line = bar_line(&input(b"panes windows"));
        assert!(find(&line, b"list=focus") < find(&line, b"#{W:"));
        // Two segments of the same kind: only the first is the list.
        let line = bar_line(&input(b"windows windows"));
        assert_eq!(count(&line, b"list=focus"), 1);
    }

    #[test]
    fn status_sides_markup() {
        let line = bar_line(&input(b"status-left status-right"));
        for side in ["left", "right"] {
            let text = format!(
                "#[range={side} #{{E:status-{side}-style}}]#[push-default]\
                 #{{T;=/#{{status-{side}-length}}:status-{side}}}#[pop-default]#[norange]"
            );
            assert!(has(&line, text.as_bytes()), "{side}");
        }
        assert!(find(&line, b"range=left") < find(&line, b"range=right"));
        // The bar style comes back after the text of a side.
        let end = find(&line, b"#[pop-default]#[norange]") + 24;
        assert!(has(&line[end..], b"#[fg=##f8f8f2#,bg=##44475a]"));
    }

    const GL: &str = "\u{e0b0}";
    const GR: &str = "\u{e0b2}";

    fn powerline(words: &[u8]) -> BarInput {
        let mut on = input(words);
        on.powerline = Some(Separators {
            left: GL.as_bytes().to_vec(),
            right: GR.as_bytes().to_vec(),
        });
        on
    }

    fn count(line: &[u8], needle: &str) -> usize {
        let needle = needle.as_bytes();
        line.windows(needle.len()).filter(|w| *w == needle).count()
    }

    #[test]
    fn no_joins_when_off() {
        let line = bar_line(&input(b"sessions windows fill status-right fill sessions"));
        assert_eq!(count(&line, GL) + count(&line, GR), 0);
        // On is a different line.
        let on = bar_line(&powerline(b"sessions windows"));
        assert_ne!(on, bar_line(&input(b"sessions windows")));
    }

    #[test]
    fn join_between_different_bgs() {
        let line = bar_line(&powerline(b"sessions windows"));
        let join = format!("#[fg=##50fa7b#,bg=##44475a]{GL}");
        let at = find(&line, join.as_bytes());
        // Between the end of the sessions and the start of the tabs.
        assert!(find(&line, b"#{S/n:") < at && at < find(&line, b"#{W:"));
        // The tabs have the bar background: no join at the end of the group.
        assert!(!has(&line[find(&line, b"#[nolist]")..], GL.as_bytes()));
    }

    #[test]
    fn no_join_for_equal_bgs() {
        let line = bar_line(&powerline(b"windows panes"));
        let between = &line[find(&line, b"#[nolist]")..find(&line, b"#{P:")];
        assert_eq!(count(between, GL) + count(between, GR), 0);
        // Nothing before the tabs and nothing after the panes either (the bar has their colour).
        assert!(!has(&line[..find(&line, b"#{W:")], GL.as_bytes()));
        assert!(line.ends_with(b"}"));
    }

    #[test]
    fn no_join_next_to_status_right() {
        let line = bar_line(&powerline(b"sessions status-right"));
        assert_eq!(count(&line, GL) + count(&line, GR), 0);
        let line = bar_line(&powerline(b"sessions windows fill status-right"));
        let right = &line[find(&line, b"#[align=right]")..];
        assert_eq!(count(right, GL) + count(right, GR), 0);
        // Nor before status-left (the one glyph is the end of the group, after the sessions); and
        // two segments with a side between them have no join to the side or to each other.
        let line = bar_line(&powerline(b"status-left sessions"));
        assert_eq!(count(&line, GL), 1);
        let line = bar_line(&powerline(b"sessions status-left windows panes"));
        let join = format!("#[fg=##50fa7b#,bg=##44475a]{GL}");
        assert_eq!(count(&line, &join), 0);
        let line = bar_line(&powerline(b"sessions status-left sessions"));
        assert_eq!(count(&line, GL), 1);
    }

    #[test]
    fn right_group_uses_right_glyph() {
        // The start of the group joins the bar background: the colour of the segment is the glyph.
        let line = bar_line(&powerline(b"windows fill sessions"));
        let right = &line[find(&line, b"#[align=right]")..];
        let join = format!("#[fg=##50fa7b#,bg=##44475a]{GR}");
        assert!(find(right, join.as_bytes()) < find(right, b"#{S/n:"));
        assert_eq!(count(right, GL), 0);
        // Between two segments: the glyph has the colour of the next one.
        let line = bar_line(&powerline(b"fill sessions windows"));
        let join = format!("#[fg=##44475a#,bg=##50fa7b]{GR}");
        assert!(find(&line, b"#{S/n:") < find(&line, join.as_bytes()));
        assert!(find(&line, join.as_bytes()) < find(&line, b"#{W:"));
    }

    #[test]
    fn group_end_joins_bar_bg() {
        let line = bar_line(&powerline(b"sessions"));
        let join = format!("#[fg=##50fa7b#,bg=##44475a]{GL}");
        assert!(find(&line, b"#{S/n:") < find(&line, join.as_bytes()));
        assert_eq!(count(&line, GL), 1);
        // In the centre: a join at both ends, from the bar and to the bar.
        let line = bar_line(&powerline(b"fill sessions fill"));
        let start = format!("#[fg=##44475a#,bg=##50fa7b]{GL}");
        let end = format!("#[fg=##50fa7b#,bg=##44475a]{GL}");
        let centre = &line[find(&line, b"#[align=centre]")..];
        assert!(find(centre, start.as_bytes()) < find(centre, b"#{S/n:"));
        assert!(find(centre, b"#{S/n:") < find(centre, end.as_bytes()));
        // At the screen edge there is no join: the start of the left group and the end of the
        // right group.
        let line = bar_line(&powerline(b"sessions fill sessions"));
        let right_at = find(&line, b"#[align=right]");
        assert!(!has(&line[..find(&line, b"#{S/n:")], GL.as_bytes()));
        assert_eq!(count(&line[right_at..], GL), 0);
        assert_eq!(count(&line[right_at..], GR), 1);
    }

    #[test]
    fn current_tab_has_joins() {
        let line = bar_line(&powerline(b"windows"));
        // In the loop: the glyph before the current tab and the one after it, the tabs against
        // the current tab (left glyph, as in the left group).
        let before = format!("#[fg=##44475a#,bg=##6272a4]{GL}");
        let after = format!("#[fg=##6272a4#,bg=##44475a]{GL}");
        assert!(find(&line, b"list=focus") < find(&line, before.as_bytes()));
        assert!(find(&line, before.as_bytes()) < find(&line, after.as_bytes()));
        assert_eq!(count(&line, GL), 2);
        // Panes too, and in the right group with the right glyph, mirrored.
        let line = bar_line(&powerline(b"fill panes"));
        let before = format!("#[fg=##6272a4#,bg=##44475a]{GR}");
        let after = format!("#[fg=##44475a#,bg=##6272a4]{GR}");
        assert!(find(&line, before.as_bytes()) < find(&line, after.as_bytes()));
        assert_eq!(count(&line, GR), 2);
        assert_eq!(count(&line, GL), 0);
        // The same background for the tabs and the current tab: no join.
        let mut same = powerline(b"windows");
        same.windows.current_style = same.windows.style.clone();
        assert_eq!(count(&bar_line(&same), GL), 0);
    }

    #[test]
    fn glyph_text_is_escaped() {
        let mut on = powerline(b"sessions windows");
        on.powerline = Some(Separators {
            left: b"#%,}".to_vec(),
            right: Vec::new(),
        });
        let line = bar_line(&on);
        // Outside a loop (between the segments): the text of escape_style.
        assert!(has(&line, b"##%%#,#}#[default]"));
        // In the tab loop (the current tab): the % of one more strftime pass.
        assert!(has(&line, b"##%%%%#,#}#[default]"));
    }

    fn block(word: BarWord, markup: &str, style_text: &str) -> Block {
        Block {
            word,
            markup: markup.as_bytes().to_vec(),
            style: style(style_text),
        }
    }

    const PINK: &str = "bg=#ff79c6,fg=#282a36";
    const ORANGE: &str = "bg=#ffb86c,fg=#282a36";

    #[test]
    fn data_words_are_known() {
        assert_eq!(
            bar_words(b"battery cpu-usage ram-usage time sessions"),
            [
                BarWord::Battery,
                BarWord::CpuUsage,
                BarWord::RamUsage,
                BarWord::Time,
                BarWord::Sessions
            ]
        );
        assert_eq!(
            bar_words(b"uptime cpu-arch tmux-ram-usage sys-temp network-bandwidth network-vpn"),
            [
                BarWord::Uptime,
                BarWord::CpuArch,
                BarWord::TmuxRamUsage,
                BarWord::SysTemp,
                BarWord::NetworkBandwidth,
                BarWord::NetworkVpn
            ]
        );
        assert_eq!(
            bar_words(b"cwd attached-clients synchronize-panes ssh-session continuum"),
            [
                BarWord::Cwd,
                BarWord::AttachedClients,
                BarWord::SynchronizePanes,
                BarWord::SshSession,
                BarWord::Continuum
            ]
        );
        assert!(BarWord::Cwd.is_data() && BarWord::Continuum.is_data());
        assert!(BarWord::NetworkVpn.is_data() && BarWord::Uptime.is_data());
        assert!(BarWord::Battery.is_data() && BarWord::Time.is_data());
        assert!(!BarWord::Sessions.is_data() && !BarWord::Fill.is_data());
    }

    #[test]
    fn data_block_is_a_styled_text() {
        let mut data = input(b"battery");
        data.blocks = vec![block(BarWord::Battery, " 87% ", PINK)];
        let line = bar_line(&data);
        assert!(has(&line, b"#[fg=##282a36#,bg=##ff79c6] 87% #[default]"));
        // The block is in the group, after the alignment.
        assert!(find(&line, b"#[align=left]") < find(&line, b" 87% "));
        // The blocks go to their words in order, also across the free space.
        let mut data = input(b"battery fill time");
        data.blocks = vec![
            block(BarWord::Battery, " A ", PINK),
            block(BarWord::Time, " B ", ORANGE),
        ];
        let line = bar_line(&data);
        assert!(find(&line, b" A ") < find(&line, b"#[align=right]"));
        assert!(find(&line, b"#[align=right]") < find(&line, b" B "));
    }

    #[test]
    fn data_block_without_text_draws_nothing() {
        // An empty markup and a word with no block (a missing source): no style, no join.
        let mut data = powerline(b"sessions battery cpu-usage");
        data.blocks = vec![block(BarWord::Battery, "", PINK)];
        let line = bar_line(&data);
        assert!(!has(&line, b"ff79c6"));
        assert_eq!(count(&line, GL), 1);
        // The one join is the end of the group, after the sessions: green on the bar.
        let join = format!("#[fg=##50fa7b#,bg=##44475a]{GL}");
        assert_eq!(count(&line, &join), 1);
        // The same without blocks at all.
        let line = bar_line(&powerline(b"sessions battery"));
        assert_eq!(line, bar_line(&powerline(b"sessions")));
    }

    #[test]
    fn a_block_with_no_bg_joins_with_the_bar_bg() {
        // uptime has the style `default`: it is drawn on the bar, so its joins use the bar bg.
        let mut data = powerline(b"battery uptime cpu-usage");
        data.blocks = vec![
            block(BarWord::Battery, " B ", PINK),
            block(BarWord::Uptime, " U ", "default"),
            block(BarWord::CpuUsage, " C ", ORANGE),
        ];
        let line = bar_line(&data);
        for join in [
            format!("#[fg=##ff79c6#,bg=##44475a]{GL}"),
            format!("#[fg=##44475a#,bg=##ffb86c]{GL}"),
        ] {
            assert_eq!(count(&line, &join), 1, "{join}");
        }
        assert_eq!(count(&line, "default#,") + count(&line, "=default]"), 0);
    }

    #[test]
    fn data_blocks_have_joins() {
        let mut data = powerline(b"sessions battery cpu-usage");
        data.blocks = vec![
            block(BarWord::Battery, " B ", PINK),
            block(BarWord::CpuUsage, " C ", ORANGE),
        ];
        let line = bar_line(&data);
        // Green to pink, pink to orange, orange to the bar (the left glyph, the colour of the
        // segment before on the background of the next).
        for join in [
            format!("#[fg=##50fa7b#,bg=##ff79c6]{GL}"),
            format!("#[fg=##ff79c6#,bg=##ffb86c]{GL}"),
            format!("#[fg=##ffb86c#,bg=##44475a]{GL}"),
        ] {
            assert_eq!(count(&line, &join), 1, "{join}");
        }
        assert!(find(&line, b" B ") < find(&line, b" C "));
        // Two blocks with the same background touch without a glyph.
        let mut same = powerline(b"battery battery");
        same.blocks = vec![
            block(BarWord::Battery, " B ", PINK),
            block(BarWord::Battery, " B ", PINK),
        ];
        assert_eq!(count(&bar_line(&same), GL), 1);
        // In the right group the glyph points left: the colour of the next block on the one before.
        let mut right = powerline(b"fill battery cpu-usage");
        right.blocks = data.blocks.clone();
        let line = bar_line(&right);
        for join in [
            format!("#[fg=##ff79c6#,bg=##44475a]{GR}"),
            format!("#[fg=##ffb86c#,bg=##ff79c6]{GR}"),
        ] {
            assert_eq!(count(&line, &join), 1, "{join}");
        }
        assert_eq!(count(&line, GL), 0);
    }

    #[test]
    fn data_block_with_the_bar_style_keeps_no_style_text() {
        // A style that is all defaults has no `#[]` in the line.
        let mut data = input(b"battery");
        data.blocks = vec![block(BarWord::Battery, " x ", "default")];
        assert!(!has(&bar_line(&data), b"#[]"));
    }
    #[test]
    fn style_round_trip() {
        let sy = parse_style("bg=#50fa7b,fg=#282a36,bold");
        let text = segment_style(&sy);
        assert_eq!(text.bg, b"#50fa7b");
        let back = parse_style(std::str::from_utf8(&text.text).unwrap());
        assert_eq!(back, sy);
        assert_ne!(sy.attr, 0);
        assert!(segment_style(&parse_style("default")).text.is_empty());
    }

    #[test]
    fn git_is_a_tool_word_and_a_command_still_wins() {
        assert_eq!(bar_words(b"git"), [BarWord::Git]);
        assert!(BarWord::Git.is_tool() && BarWord::Git.is_data());
        assert!(!BarWord::Battery.is_tool() && !BarWord::Plugin.is_tool());
        let named = bar_words_named(b"git", |_| true);
        assert_eq!(named, [(BarWord::Plugin, &b"git"[..])]);
    }

    #[test]
    fn hg_fossil_and_terraform_are_tool_words() {
        for (name, word) in [
            (&b"hg"[..], BarWord::Hg),
            (b"fossil", BarWord::Fossil),
            (b"terraform", BarWord::Terraform),
            (b"kubernetes-context", BarWord::KubernetesContext),
            (b"krbtgt", BarWord::Krbtgt),
            (b"network", BarWord::Network),
            (b"network-ping", BarWord::NetworkPing),
            (b"network-public-ip", BarWord::NetworkPublicIp),
            (b"weather", BarWord::Weather),
            (b"gpu-usage", BarWord::GpuUsage),
            (b"gpu-ram-usage", BarWord::GpuRamUsage),
            (b"gpu-power-draw", BarWord::GpuPowerDraw),
            (b"mpc", BarWord::Mpc),
            (b"playerctl", BarWord::Playerctl),
            (b"spotify-tui", BarWord::SpotifyTui),
            (b"spr", BarWord::Spr),
            (b"mac-player", BarWord::MacPlayer),
        ] {
            assert_eq!(bar_words(name), [word]);
            assert!(word.is_tool() && word.is_data());
            assert_eq!(bar_words_named(name, |_| true), [(BarWord::Plugin, name)]);
        }
    }

    #[test]
    fn a_command_word_wins_over_a_built_in_word() {
        let named = |text: &[u8], command: bool| {
            bar_words_named(text, |_| command)
                .into_iter()
                .map(|(word, name)| (word, name.to_vec()))
                .collect::<Vec<_>>()
        };
        assert_eq!(
            named(b"battery x", true),
            [
                (BarWord::Plugin, b"battery".to_vec()),
                (BarWord::Plugin, b"x".to_vec())
            ]
        );
        // No command: the built-in word, and an unknown word is skipped.
        assert_eq!(
            named(b"battery x", false),
            [(BarWord::Battery, b"battery".to_vec())]
        );
        // The structure words are never a command segment.
        let words = named(
            b"sessions windows panes status-left status-right fill",
            true,
        );
        assert_eq!(
            words.iter().map(|(word, _)| *word).collect::<Vec<_>>(),
            [
                BarWord::Sessions,
                BarWord::Windows,
                BarWord::Panes,
                BarWord::StatusLeft,
                BarWord::StatusRight,
                BarWord::Fill
            ]
        );
        // The list that has no names is the same as before.
        assert_eq!(bar_words(b"battery x"), [BarWord::Battery]);
        assert!(BarWord::Plugin.is_data());
    }

    #[test]
    fn a_command_block_is_drawn_and_joined_as_a_data_block() {
        let mut data = powerline(b"sessions battery");
        data.words = bar_words_named(b"sessions battery", |_| true)
            .into_iter()
            .map(|(word, _)| word)
            .collect();
        data.blocks = vec![block(BarWord::Plugin, " mine ", PINK)];
        let line = bar_line(&data);
        assert!(has(&line, b"#[fg=##282a36#,bg=##ff79c6] mine #[default]"));
        let join = format!("#[fg=##50fa7b#,bg=##ff79c6]{GL}");
        assert_eq!(count(&line, &join), 1);
        // Empty text: no block and no join.
        data.blocks = vec![block(BarWord::Plugin, "", PINK)];
        assert!(!has(&bar_line(&data), b"ff79c6"));
    }

    #[test]
    fn a_narrow_client_uses_the_narrow_words() {
        let (bar, narrow) = (&b"sessions windows"[..], Some(&b"sessions"[..]));
        assert_eq!(word_list(bar, narrow, 100, None), b"sessions");
        assert_eq!(word_list(bar, narrow, 150, None), bar);
        assert_eq!(word_list(bar, narrow, 140, None), bar);
        assert_eq!(word_list(bar, None, 100, None), bar);
        assert_eq!(word_list(bar, Some(b""), 100, None), bar);
        assert_eq!(word_list(bar, narrow, 100, Some(b"80")), bar);
        assert_eq!(word_list(bar, narrow, 79, Some(b"80")), b"sessions");
        // A width that is not a number is the default.
        assert_eq!(word_list(bar, narrow, 100, Some(b"wide")), b"sessions");
    }
}
