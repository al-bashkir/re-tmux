# The status bar (retmux only)

retmux can draw its own status bar. You list the segments you want, in the
order you want, and retmux draws them with colours and optional Powerline
joins. tmux 3.8 does not have this feature. If `@bar` is not set, the status
line is the one of tmux, byte for byte.

This is the first part of the bar. It has five segments: the sessions, the
windows, the panes, and the `status-left` and `status-right` of tmux. Native
data segments (battery, CPU, RAM, the clock and the other Dracula segments),
segments that run your own command, and smart window names come later. The
bar draws without a process: it starts no command to refresh.

## Turn it on

```text
set -g @bar "sessions windows fill status-right"
```

`@bar` is a list of words separated by spaces. The bar is status line 0. It
shows the segments in the order of the words. An unknown word is skipped. If
`@bar` is unset or empty, line 0 is the line of tmux.

`@bar` and all other `@bar-*` options are session options, as the status
options of tmux are. `set -g` sets them for all sessions. `set` without `-g`
sets them for one session, and a client of another session keeps the line of
tmux. retmux reads the options each time it draws, so a change shows at once.

The rest of the status settings stay the settings of tmux: `status` (the bar
is off with `status off`), `status-position`, `status-interval`, and the
other lines of a `status 2` (or more) status line. `status-style` and
`status-format[0]` do not apply to line 0 while the bar is on, and
`status-justify` does not apply either: the words set the place.

## The words and fill

The words are `sessions`, `windows`, `panes`, `status-left`, `status-right`
and `fill`. `fill` is the free space of the bar. It splits the words into
groups:

- With no `fill`, all segments are at the left.
- With one `fill`, the words before it are at the left and the words after it
  are at the right.
- With two `fill` words, the words before the first are at the left, the words
  between them are in the centre, and the words after the second are at the
  right. A third `fill` is ignored.

A segment that you list twice is drawn twice. A bar that has only unknown
words is empty (it has the colours of `@bar-style`).

```text
set -g @bar "sessions fill windows fill status-right"
```

This puts the sessions at the left, the window list in the centre and the
`status-right` text at the right.

## Colours

Each style option is a tmux style, as `message-style` is, and it can have a
format. When an option is unset, its default (below) applies. The defaults use
the colours of the Dracula theme. Any `#rrggbb` colour, colour name, `colourN`
or theme colour works.

`@bar-style` is the style of the bar background. The default is
`bg=#44475a,fg=#f8f8f2`. It is the base of line 0, in place of `status-style`.

## Segment: sessions

`sessions` shows a space, the names of the sessions, and a space. A session
that has a client (a client attached to it, any client) is "active". The order
is the order of the session list of tmux.

- `@bar-sessions-style`: the style of the segment. The default is
  `bg=#50fa7b,fg=#282a36`.
- `@bar-sessions-prefix-style`: a style that is added on top of the segment
  style while the prefix key of the client is held. The default is
  `bg=#f1fa8c`.
- `@bar-sessions-active-style`: the style of the name of an active session.
  The default is `bold`. `none` gives no style.
- `@bar-sessions-active-format`: `plain` (the default, and the value for any
  other word) shows the name. `bracket` shows `[name]`.
- `@bar-sessions-inactive-format`: `first-char` (the default, and the value
  for any other word) shows the first character of the name of a session that
  has no client. `full` shows the whole name.
- `@bar-sessions-separator`: the text between two names. The default is one
  space. It is drawn as you write it: a `#`, a `%`, a `,` or a `}` in it
  shows as that character.

A session name with a `#`, a `,` or a `}` in it shows as it is.

## Segments: windows and panes

`windows` is the window list. It has one tab for each window, and the tabs
touch each other (there is no separator). `panes` is the same for the panes of
the current window. They have the same options with the prefix `@bar-windows-`
or `@bar-panes-`:

- `@bar-windows-style` and `@bar-panes-style`: the style of a tab. The default
  is `bg=#44475a,fg=#f8f8f2`.
- `@bar-windows-current-style` and `@bar-panes-current-style`: the style of
  the current tab. The default is `bg=#6272a4,fg=#f8f8f2`.
- `@bar-windows-format` and `@bar-windows-current-format`: the text of a tab.
  The default is `` #I #W#{?window_flags,#{window_flags},} `` (a space, the
  index, the name, the flags, a space). It is a tmux format.
- `@bar-panes-format` and `@bar-panes-current-format`: the text of a pane tab.
  The default is `` #P:[#T]#{?pane_flags,#{pane_flags}, } `` (with a space at
  each end).

The bar does not read `window-status-format`, `window-status-current-format`,
`window-status-style`, `window-status-current-style`,
`window-status-separator` or the `window-pane-status-*` options of tmux. The options
`window-status-last-style`, `window-status-bell-style` and
`window-status-activity-style` still apply on top of the tab style of a
window, because they mark events.

If you list `windows` and `panes`, only the first one is the list that scrolls
with the markers. When the tabs are wider than the client, the list shows `<`
and `>` markers and keeps the current tab in view.

## Segments: status-left and status-right

`status-left` and `status-right` draw the tmux options of the same name, as the
status line of tmux draws them: the text is a format (it also has `strftime`
sequences), it is cut to `status-left-length` or `status-right-length`, and it
has the style `status-left-style` or `status-right-style`. A `#[fg=...]` in
the text works. The bar does not draw its own colours for them, and it puts no
Powerline glyph on either side of them. Their text can draw its own joins, as
the Dracula text does.

## Powerline joins

```text
set -g @bar-powerline on
```

With `@bar-powerline on`, the bar draws a join glyph where two segments touch
and their backgrounds are different. Any other value, and the default, gives
no glyphs. The glyphs are Powerline symbols, so the terminal needs a
[Powerline or Nerd Font](https://www.nerdfonts.com/).

- `@bar-separator-left`: the glyph for the left and the centre group. The
  default is U+E0B0. It points to the right.
- `@bar-separator-right`: the glyph for the right group. The default is
  U+E0B2. It points to the left.

The glyph is drawn as you write it, so you can use plain text such as `>`.

The rules:

- Only the segments `sessions`, `windows` and `panes` have a background. A
  glyph joins the backgrounds of the two segments that it sits between (the
  `bg=` of their styles).
- In the left and the centre group, the glyph has the colour of the segment
  before it, on the background of the segment after it. In the right group, it
  has the colour of the segment after it, on the background of the segment
  before it.
- Where a group meets the free space, the neighbour is the background of
  `@bar-style`. The end of the left group, both ends of the centre group and
  the start of the right group get a glyph, unless the backgrounds are the
  same.
- There is no glyph at the edge of the screen: not at the start of the left
  group and not at the end of the right group.
- Two backgrounds that are the same give no glyph. With the default colours,
  `windows` and `panes` touch without a glyph.
- The current tab of `windows` or `panes` has a glyph on each side, against
  the other tabs, if the two backgrounds are different.
- Next to `status-left` or `status-right` there is no glyph, on either side.

## Clicks

With `set -g mouse on`, the default binding of tmux for a click on the status
line (`MouseDown1Status`) works on the bar as on the line of tmux. A click on a
session name switches the client to that session. A click on a window tab
selects the window, and a click on a pane tab selects the pane. The text of
`status-left` and `status-right` is a click range `left` or `right`, as in
tmux. You can bind the other mouse keys on these ranges as usual.

## When the bar redraws

retmux draws the bar each time it draws the status line: at the
`status-interval`, when you press the prefix key, and after any `set` command.
It also redraws the bar of every client that has a bar when a session is
created, closed or renamed, when a client changes its session, and when a
client attaches or detaches. So a new session shows without a key press, and
the mark of an active session follows the clients.

## Keep the right side of Dracula

The bar does not use the left icon or the window formats of the Dracula theme.
To keep its right side, put `status-right` in the words:

```text
set -g @bar "sessions windows fill status-right"
```

The bar draws the `status-right` option, with the text and the colours that
Dracula set. Do not list `status-left` if you do not want the icon of Dracula
at the left. Set the look of the tabs with `@bar-windows-format`,
`@bar-windows-style` and the other `@bar-windows-*` options.

## Example

An example `~/.config/retmux/retmux.conf` (see [retmux.conf](retmux-conf.md)):

```text
set -g @bar "sessions windows fill status-right"
set -g @bar-powerline on
set -g @bar-sessions-active-format bracket
set -g mouse on
```

With this, the sessions are at the left in green with the active one in
brackets, the window tabs follow, and the text of `status-right` is at the
right. Powerline arrows join the segments. The terminal needs a Powerline or
Nerd Font. For a bar without special glyphs, leave `@bar-powerline` unset.

## What comes later

This is the first part of the bar. Native data segments (battery, CPU, RAM, the
clock and the other Dracula segments), segments that run a user command, and
smart window names are planned for later parts. They are not in retmux yet.
