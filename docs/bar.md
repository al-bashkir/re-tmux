# The status bar (retmux only)

retmux can draw its own status bar. You list the segments you want, in the
order you want, and retmux draws them with colours and optional Powerline
joins. tmux 3.8 does not have this feature. If `@bar` is not set, the status
line is the one of tmux, byte for byte.

The bar has five segments of the tmux state: the sessions, the windows, the
panes, and the `status-left` and `status-right` of tmux. It also has 15 data
segments: battery, CPU, RAM, the clock and others. The look and the segments
are inspired by the Dracula theme for tmux (https://draculatheme.com/tmux).
retmux reads the data itself, and the data segments start no process. You can also add command segments: retmux runs your
commands in the background and shows their output (see "Your own segments").
Segments that need a tool or the network (git, weather and so on) as built-in
words, and smart window names come later.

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
and `fill`, and the 15 data words: `battery`, `cpu-usage`, `ram-usage`, `time`,
`uptime`, `cpu-arch`, `tmux-ram-usage`, `sys-temp`, `network-bandwidth`,
`network-vpn`, `cwd`, `attached-clients`, `synchronize-panes`, `ssh-session`
and `continuum` (see "Data segments"). A word that has the option
`@bar-plugin-<word>-command` is a command segment, also when it has one of the
names above, except `fill`, `sessions`, `windows`, `panes`, `status-left` and
`status-right` (see "Your own segments"). `fill` is the free space of the bar.
It splits the words into groups:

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
format. When an option is unset, its default (below) applies. Any `#rrggbb`
colour, colour name, `colourN` or theme colour works.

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
Powerline glyph on either side of them. Their text can draw its own joins.

## Data segments

A data segment is a block: one space, a text, and one space, in the style of the
segment. retmux reads the data from `/proc`, `/sys` and system calls. It starts
no process.

```text
set -g @bar "sessions windows fill battery cpu-usage ram-usage time"
```

The rules for all data segments:

- A segment that has no text draws nothing. It has no block and no join glyph.
  This happens when a source is missing (for example a machine with no
  temperature sensor) or when the text of the segment is empty by its options.
- `@bar-<word>-style` is the style of the segment (for example
  `@bar-battery-style`). It is a tmux style and it can have a format. The
  defaults are in the table below.
- The other options are named `@bar-<word>-<name>`. The labels and the other
  texts are drawn as you write them: a `#`, a `%`, a `,` or a `}` in them shows
  as that character. The one exception is `@bar-time-format`, which is a
  format on purpose.
- An option that is a switch is true for the values `true`, `on`, `yes` and `1`.
  Any other value is false. An option that is a number is 0 when its value is
  not a number.
- All these options are session options, as the other `@bar-*` options are.
- A segment that you list twice is drawn twice.

| Word | Default style |
| --- | --- |
| `battery` | `bg=#ff79c6,fg=#282a36` |
| `cpu-usage` | `bg=#ffb86c,fg=#282a36` |
| `ram-usage`, `tmux-ram-usage`, `network-bandwidth`, `network-vpn`, `attached-clients`, `synchronize-panes`, `continuum` | `bg=#8be9fd,fg=#282a36` |
| `time` | `bg=#6272a4,fg=#f8f8f2` |
| `sys-temp`, `ssh-session` | `bg=#50fa7b,fg=#282a36` |
| `cwd` | `bg=#282a36,fg=#f8f8f2` |
| `uptime`, `cpu-arch` | `default` (the colours of the bar) |

### battery

The text is the label and the charge: `♥87%`. With more than one battery, the
texts are joined by the separator: `♥87%; ♥40%`. With no battery, the text is
`AC`.

- `@bar-battery-label`: the text before each percent. The default is `♥`. The
  value `false` gives no label.
- `@bar-battery-no-battery-label`: the text when there is no battery. The
  default is `AC`.
- `@bar-battery-show-status`: a switch. When it is true, an icon of the status
  (charging, discharging, full, not charging) and a space come between the
  label and the percent. The icon is a Nerd Font symbol and it
  follows the charge in steps of 10 percent.
- `@bar-battery-separator`: the text between two batteries. The default is
  `; `.

The data comes from each directory of `/sys/class/power_supply` that has a
file `capacity` (in the order of the names), and from its file `status`.

### cpu-usage

The text is the label and the use of the CPU: `CPU  25%`. The number is
centred in 5 columns. It has one decimal, and `.0` is dropped
(`12.5%`, `12%`). A value under 0.005 is `0%`. With the load switch on, the text
is the three load averages with two decimals: `CPU 0.52 0.58 0.59`.

- `@bar-cpu-usage-label`: the label. The default is `CPU`.
- `@bar-cpu-usage-display-load`: a switch. The default is false.

The use is the share of the ticks that were not idle (the idle and the iowait
ticks count as idle) between two reads of the first line of `/proc/stat`. The
first value is the use since boot. A counter that goes back gives `0%`. The
load comes from `/proc/loadavg`.

### ram-usage

The text is the label, the used memory and the total memory: `RAM 6.1GB/15GB`.
The sizes have the form of `free -h` (procps) with the `i` turned to `B`: the
units are `B`, `KB`, `MB`, `GB`, `TB` and `PB` in steps of 1024, and a value
under 10 has one decimal. The used memory is `MemTotal` minus `MemAvailable` of
`/proc/meminfo`.

- `@bar-ram-usage-label`: the label. The default is `RAM`.

### time

The text is a `strftime` format. It is a format on purpose, so `#{...}` and `%` sequences work in `@bar-time-format`. The format
that the bar builds depends on two switches:

| Day first | 24 hours | Format |
| --- | --- | --- |
| true | true | `%a %d/%m %R` |
| false | true | `%R` |
| true | false | `%a %d/%m %I:%M %p` |
| false | false | `%a %m/%d %I:%M %p` |

A space and the zone name follow the format, and a space ends it. The zone name
is `@bar-time-set-timezone` if that is set. Otherwise it is `%Z` (the zone of
the system) when the show-timezone switch is true, and nothing when it is false.
retmux starts no `date` process for it.

- `@bar-time-format`: a format of your own. The bar uses it as it is, with no
  zone name. The default is empty.
- `@bar-time-military`: a switch for the 24 hour clock. The default is false.
- `@bar-time-day-month`: a switch for the day before the month. The default is
  false.
- `@bar-time-show-timezone`: a switch. The default is true.
- `@bar-time-set-timezone`: a text that replaces the zone name. It is only a
  text. It does not change the time. The default is empty.

The `time` segment does not change `clock-mode-style`.

### uptime

The text is the label and the first item of the uptime of procps: `UP 5 days`,
`UP 1 day`, `UP 2:15` or `UP 45 min`.

- `@bar-uptime-label`: the label. The default is `UP`.

The data comes from `/proc/uptime`. On macOS it comes from `kern.boottime`.

### cpu-arch

The text is the label and the machine name of `uname`: `ARCH x86_64`.

- `@bar-cpu-arch-label`: the label. The default is `ARCH`.

### tmux-ram-usage

The text is the label and the resident memory of the tmux server and of all
the processes below it: `MEM 1GB`. The size is in whole GB if that is not 0
after the rounding, else in whole MB if that is not 0, else in kB (`MEM 391MB`,
`MEM 400kB`). The rounding is that of `printf "%.0f"`, so 600 MB is `1GB`.

- `@bar-tmux-ram-usage-label`: the label. The default is `MEM`.

The server finds its child processes through `/proc/<pid>/task/<tid>/children`,
from its own process. It does not scan all of `/proc`, and it counts at most
4096 processes. It reads the sample again only when the sample is older than
5 seconds.

### sys-temp

The text is the temperature with one decimal and no label: `45.0°C`. On a
Raspberry Pi the unit is `'C` (`52.0'C`).

The data comes from the first of these sources that has a value:

- On a Raspberry Pi (`/proc/device-tree/model` has `Raspberry`):
  `/sys/class/thermal/thermal_zone0/temp`.
- The `temp1_input` of the `hwmon` device `k10temp` (the AMD sensor).
- The `temp1_input` of the `hwmon` device `coretemp` (Intel).
- `/sys/class/thermal/thermal_zone0/temp`.

With no source the segment draws nothing.

### network-bandwidth

The text is the speed of download and of upload: `↓   1.23 kB/s • ↑   0.00 B/s`.
Each speed has two decimals and the largest unit of `B/s`, `kB/s`, `MB/s` and
`GB/s` that is not above it. With the show-interface switch on, the text
starts with the name of the interface in brackets: `[wlan0] ↓ ...`.

- `@bar-network-bandwidth-interface`: the name of the interface. The default is
  empty. Then the interface of the default route is used (the line of
  `/proc/net/route` with the destination `00000000` and the lowest metric).
- `@bar-network-bandwidth-show-interface`: a switch. The default is false.

The speed is the change of `rx_bytes` and `tx_bytes` in
`/sys/class/net/<interface>/statistics` divided by the real time between two
reads. The first value is `0.00 B/s`. A counter that goes back (an interface
that was reset) gives 0. An interface that does not exist, a name with a `/` in
it, or a machine with no default route gives no text.

### network-vpn

The text is the label when the interface has an IPv4 address: `VPN-ON`. With the
verbose switch on, the text is the label and the address: `󰌘 10.8.0.2`. When the
interface does not exist or has no IPv4 address, the segment draws nothing.

- `@bar-network-vpn-interface`: the interface. The default is `tun0`.
- `@bar-network-vpn-verbose`: a switch. The default is false.
- `@bar-network-vpn-label`: the label. The default is `VPN-ON`, and with the
  verbose switch it is `󰌘 ` (a Nerd Font symbol and a space). The bar puts no
  space between the label and the address.

The addresses come from `getifaddrs`.

### cwd

The text is the current path of the active pane of the window of the client (the
path that `#{pane_current_path}` gives). The home directory is `~`, a path below
it starts with `~/`, and any other path is shown as it is: `/var/log`.

- `@bar-cwd-max-dirs`: with a number N above 0, only the last N directories
  show, after `…/`: `…/c/d`. The default is 0 (all).
- `@bar-cwd-max-chars`: with a number N above 0, only the last N characters
  show, after `…/…`: `…/…def`. It works after `max-dirs`. The default is 0
  (all).

### attached-clients

The text is the number of clients that are attached to the session of the
client, and the word: `1 client`, `2 clients`.

- `@bar-attached-clients-minimum`: with fewer clients than this number, the
  segment draws nothing. The default is 1.
- `@bar-attached-clients-singular`: the word for one client. The default is
  `client`.
- `@bar-attached-clients-plural`: the word for more than one. The default is
  `clients`.

### synchronize-panes

The text is the label and `on` or `off` for the window of the client:
`Sync off`, `Sync on`.

- `@bar-synchronize-panes-label`: the label. The default is `Sync`.
- `@bar-synchronize-panes-auto-hide`: a switch. When it is true, the text is the
  label alone while `synchronize-panes` is on, and nothing while it is off. The
  default is false.

### ssh-session

When the program in the foreground of the active pane is `ssh` (or `sshpass`
with an ssh command), the text is `user@host`: `me@box`. The host is the first
argument that is not an option. The user is the first of these that exists: the
`user@` of the host, the `-l` option, the `User` of the first `Host` block in
`~/.ssh/config` or in `/etc/ssh/ssh_config` that names the host, and the user of
the server. Otherwise the text is the `user@hostname` of this machine, with the
hostname that `hostname` shows.

- `@bar-ssh-session-show-port`: a switch. When it is true, the text of an ssh
  session ends with `:` and the port (from `-p`, else 22). The default is false.
- `@bar-ssh-session-only-when-connected`: a switch. When it is true, a pane that
  runs no ssh gives no text. The default is false.

retmux reads the two config files only while the pane runs ssh, and it reads
only the first 4096 bytes of each file.

### continuum

The text is for the plugin tmux-continuum. It works from the options of that
plugin: `@continuum-save-interval` (minutes, 15 by default, 0 is off) and
`@continuum-save-last-timestamp` (the time of the last save, in seconds since
1970). If the second option is not set, retmux uses the date of the file `last`
in the directory of tmux-resurrect: `@resurrect-dir` (where `$HOME`, `$HOSTNAME`
and `~` are replaced), else `~/.tmux/resurrect` if it exists, else
`$XDG_DATA_HOME/tmux/resurrect` (`~/.local/share/tmux/resurrect` if the
variable is not set).

The text is the first of these that applies:

- `off` if the interval is 0.
- `no save` if there is no last save.
- When the last save is more than the interval and 6 minutes old:
  `last save: 2026-12-05 10:00:00` (local time), and in the countdown mode also
  `; T+18min`.
- `saved` if the last save is `@bar-continuum-time-threshold` seconds old or
  less.
- Otherwise the text depends on the mode.

The options:

- `@bar-continuum-mode`: `countdown` (the default) shows the minutes to the
  next save, `T-13min`, and the sign is always there. `time` shows the minutes
  since the last save, `2`. `interval` shows the interval in minutes, `15`. Any
  other value (for example `alert`) shows no text, except the overdue text
  above.
- `@bar-continuum-time-threshold`: the number of seconds for `saved`. The
  default is 15.

retmux never writes an option.

## Your own segments

A command segment runs a command of yours and shows what it prints. Use it
for what the data segments do not give: a git branch, the weather, a count of
mail. You write the command in an option, and you put the name in `@bar`:

```text
set -g @bar "sessions windows fill weather time"
set -g @bar-plugin-weather-command 'curl -s "wttr.in/?format=%t"'
set -g @bar-plugin-weather-interval 600
```

A word of `@bar` is a command segment when `@bar-plugin-<name>-command` is set
to a text that is not empty. `<name>` is the word. The command segment is a
block, like a data segment: one space, the text, and one space. It has the
Powerline joins of the other blocks. A word that has no command and no
built-in meaning is skipped, as before.

A command word wins over a built-in word of the same name. With
`@bar-plugin-battery-command` set, the word `battery` shows the output of your
command and not the data of retmux. This also holds for the words that
retmux adds later, so a setup that works today keeps working. The words
`fill`, `sessions`, `windows`, `panes`, `status-left` and `status-right` are
never command words.

| Option | Meaning |
| --- | --- |
| `@bar-plugin-<name>-command` | The shell command. It is a tmux format (see "The command"). |
| `@bar-plugin-<name>-interval` | The seconds between two starts of the command. The default is 5. A value that is not a number is 0: the command runs once while its entry lives (see "Clean up"). |
| `@bar-plugin-<name>-style` | The style of the block. The default is `bg=#8be9fd,fg=#282a36`. |
| `@bar-plugin-<name>-format` | `on` lets the styles `#[...]` in the output act (see "Styles in the output"). Any other value, and the default, is off. |

All these options are session options, as the other `@bar-*` options are.

### The command

- retmux expands the command as a tmux format, so `#{session_name}` works. The
  expansion starts no `#()` job and does not read `strftime` sequences, so a `%`
  stays as you wrote it (see `%t` in the weather example).
- The shell is `/bin/sh`. The directory is the directory of the session. The
  environment is the global environment of the server. The command has no
  input and no terminal.
- retmux ignores the exit status and the stderr of the command. It does not
  stop a command that runs too long: there is no time limit. A command that
  does not start gives no text, and a line in the log of the server.
- The bar never waits for the command. The other segments draw at once.
- A run never starts while the last run of the same command still runs.

The command does not run in the directory of the pane. If it must, write that
in the command and quote the value with `#{q:...}`. Titles and paths come from
the programs in the pane, so an unquoted value can run a command of those
programs. The git command in "Ready segments" does this.

Each client expands the command with its own values, so the expanded command
can be different for each pane. The weather command has no value in it, so all
clients and all panes share one run.

### The text

The text of the segment comes from the output of the command, with the rule of
`#()`:

- While the command runs, the text is the latest full line. A CR or a LF ends
  a line. A command that prints a new line each second works: each line shows.
- When the command ends, the text is its first line. If the output has no end
  of line, the text is all of it. If the command prints lines and then ends
  with no more output, the last line stays.
- The text stops at the first NUL byte, and it has at most 1024 bytes (the cut
  is at the border of a UTF-8 character).
- A control byte is not drawn. An ESC does not start a colour: the rest of its
  code shows as text.
- While the command runs, a line that is longer than 4096 bytes is dropped.
- A text that is empty draws no block and no join glyph.
- By default the output is text. A `#`, a `%`, a `,` or a `}` in it shows as
  that character, and nothing in it runs.

Before the first output of a new command, the segment shows the last text that
was shown for the same word. If there is none, it shows nothing. So the bar
does not flicker when you switch to a pane in another directory, and the joins
do not move. After a new run starts, the old text stays until the run prints.

### Styles in the output

With `@bar-plugin-<name>-format on`, retmux expands the output as a tmux
format, and the styles `#[...]` in it act:

```text
set -g @bar-plugin-load-command 'echo "#[fg=red]$(cut -d" " -f1 /proc/loadavg)"'
set -g @bar-plugin-load-format on
```

Only the styles `#[...]` act. A `#(` in the output never runs a command. The
risk is the layout: a style such as `#[align=right]` or `#[list=on]` in the
output can break the line of the bar. Use `on` only for a command that you
trust, and not for text from the network.

### The refresh

- When the bar redraws (at the `status-interval`, see "When the bar redraws"),
  retmux starts the command if the last start is `interval` seconds old or
  older. With interval 0, retmux starts the command once and not again while
  its entry lives. A run starts only when the bar redraws, and there is no timer
  of its own, so a short interval needs a short `status-interval`.
- When a run prints a new text, the bars of the clients redraw at once, and
  not at the next `status-interval`. While a command is still running, this
  happens at most once each second. When a command ends with a new text, the bars
  redraw at once.

### Sharing

There is one entry for each pair of a word and an expanded command, for the
whole server. All clients that expand to the same command share one process, one
interval and one text. `#()` of tmux keeps one job for each client.

### Clean up

An entry that no bar used for 60 seconds is removed. If its command is still
running, retmux sends SIGTERM to the shell of the command. So a changed
command, a word that you take out of `@bar`, and a directory that you leave
stop their commands within about a minute. A command that never ends stops
in the same way.

The hourly clean up of the server also does this. So the commands stop when
`@bar` is unset, when `status` is off, or when no client is attached. The
test of the clean up uses the variable `RETMUX_TEST_BAR_TIDY` (see
[tests](tests.md)).

### Ready segments

These lines show a git branch, the kubectl context and the weather. The git and
kubectl commands show only the name, with no status marks:

```text
set -g @bar "sessions windows fill git kubernetes-context weather battery"

set -g @bar-plugin-git-command 'cd #{q:pane_current_path} && git branch --show-current'
set -g @bar-plugin-git-style 'bg=#50fa7b,fg=#282a36'

set -g @bar-plugin-kubernetes-context-command 'kubectl config current-context'
set -g @bar-plugin-kubernetes-context-interval 10
set -g @bar-plugin-kubernetes-context-style 'bg=#8be9fd,fg=#282a36'

set -g @bar-plugin-weather-style 'bg=#ffb86c,fg=#282a36'
```

The weather command and its interval are in the first example of this section
(`@bar-plugin-weather-command` and `@bar-plugin-weather-interval`).

The git command runs in the directory of the active pane, so the branch follows
the pane. Outside a git repository it prints nothing, and the bar shows no
block.

## Narrow mode

```text
set -g @bar "sessions windows fill battery cpu-usage ram-usage time"
set -g @bar-narrow "sessions fill time"
set -g @bar-narrow-width 100
```

When `@bar-narrow` is set and a client is narrower than `@bar-narrow-width`
columns, the bar of that client uses the words of `@bar-narrow` in place of
those of `@bar`. A wider client, or a client when `@bar-narrow` is unset or
empty, uses `@bar`. The default width is 140. A width that is not a number is
140. The change follows the size of the client at the next redraw. It does not
reload anything and it does not write an option.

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

- Only the segments `sessions`, `windows`, `panes` and the data segments have
  a background. A glyph joins the backgrounds of the two segments that it sits
  between (the `bg=` of their styles). A data segment that draws nothing has no
  glyph. A segment whose style has no `bg=` is drawn on the bar, so its glyphs
  use the background of `@bar-style` (the default styles of `uptime` and
  `cpu-arch` are so).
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

## When the data refreshes

The data segments refresh when the bar redraws, that is at the
`status-interval` of tmux and on the other redraws above. There is no timer of
its own. For a refresh each second, set:

```text
set -g status-interval 1
```

retmux reads a source again only when its last sample is older than 0.9
seconds (5 seconds for `tmux-ram-usage`). Two clients that draw in the same
second share one read. The use of the CPU and the network speeds are worked
out from the last two reads, so they need two redraws to show a real value:
the first CPU value is the use since boot, and the first value of
`network-bandwidth` is `0.00 B/s`. The values of one client (`cwd`,
`attached-clients`, `synchronize-panes`, `ssh-session` and `continuum`) are
worked out at each redraw and are not kept.

If no `@bar` has a data word, retmux reads nothing for these segments. With
`status off` the bar is not drawn and nothing is read.

## Limits

- Two sessions with different values of `@bar-network-bandwidth-interface`
  reset each other: the speed shows `0.00 B/s` at each change.
- The ssh config is read only as far as `Host` names without a pattern.
  `Include` lines and `Host` lines with `*` or `?` are not followed.
- On macOS, `battery` shows the no-battery label, and `sys-temp`,
  `tmux-ram-usage` and `network-bandwidth` draw nothing yet. These work on
  macOS: `cpu-usage`, load, `ram-usage`, `uptime`, `cpu-arch`, `time`,
  `network-vpn`, and the words of one client (`cwd`, `attached-clients`,
  `synchronize-panes`, `ssh-session` and `continuum`).
- The `time` segment does not change `clock-mode-style`.
- `network-vpn` has no Tailscale branch yet.

## Keep a status-right of your own

The bar does not use the window formats of tmux. To keep the `status-right` that
you have, put `status-right` in the words:

```text
set -g @bar "sessions windows fill status-right"
```

The bar draws the `status-right` option, with its text and its colours. Do not
list `status-left` if you do not want its text at the left. Set the look of the
tabs with `@bar-windows-format`, `@bar-windows-style` and the other
`@bar-windows-*` options.

The data segments (battery, CPU, RAM and the others) are words of the bar. With
them, `status-right` does not need to show that data (see "Data segments").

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

These built-in segments are planned for later parts. They need a tool or the
network. They are not in retmux yet:

- The branch and the status of a version control system (git, hg and fossil).
- The kubernetes context and the terraform workspace.
- The use of the GPU, its memory and its power.
- The track of a media player.
- The name of the network, the ping time and the public IP address.
- The weather.
- The Kerberos ticket.

Smart window names are also planned. Until then, a command segment can show the
same data.
