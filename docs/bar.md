# The status bar (retmux only)

retmux can draw its own status bar. You list the segments you want, in the
order you want, and retmux draws them with colours and optional Powerline
joins. tmux 3.8 does not have this feature. If `@bar` is not set, the status
line is the one of tmux, byte for byte.

The bar has five segments of the tmux state: the sessions, the windows, the
panes, and the `status-left` and `status-right` of tmux. It also has 15 data
segments: battery, CPU, RAM, the clock and others. The look and the segments
are inspired by the Dracula theme for tmux (https://draculatheme.com/tmux).
retmux reads the data itself, and the data segments start no process (two
cases are the exception, see "battery" and "network-vpn"). The bar also has 18
tool segments: git, the weather, the track of a player and others. retmux runs
a tool in the background and shows its result (see "Tool segments"). You can
also add command segments: retmux runs your commands in the background and
shows their output (see "Your own segments"). Smart window names come later.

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
and `fill`, the 15 data words: `battery`, `cpu-usage`, `ram-usage`, `time`,
`uptime`, `cpu-arch`, `tmux-ram-usage`, `sys-temp`, `network-bandwidth`,
`network-vpn`, `cwd`, `attached-clients`, `synchronize-panes`, `ssh-session`
and `continuum` (see "Data segments"), and the 18 tool words: `git`, `hg`,
`fossil`, `terraform`, `kubernetes-context`, `krbtgt`, `network`,
`network-ping`, `network-public-ip`, `weather`, `gpu-usage`, `gpu-ram-usage`,
`gpu-power-draw`, `mpc`, `playerctl`, `spotify-tui`, `spr` and `mac-player`
(see "Tool segments"). A word that has the option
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
that has a client (a client attached to it, any client) is "active". The
sessions are in the order of their names, as `list-sessions` shows them and as
`switch-client -n` and `-p` go: byte order, so `K` comes before `dev`.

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
no process. There are two exceptions. On macOS, `battery` runs `pmset`. And
`network-vpn` runs `tailscale status` when the interface has no address. These
two run the tool as a tool segment does (see "Tool segments").

```text
set -g @bar "sessions windows fill battery cpu-usage ram-usage time"
```

The rules for all data segments:

- A segment that has no text draws nothing. It has no block and no join glyph.
  This happens when a source is missing (for example a machine with no
  temperature sensor) or when the text of the segment is empty by its options.
- `@bar-<word>-style` is the style of the segment (for example
  `@bar-battery-style`). It is a tmux style and it can have a format. The
  defaults are in the table below. The table also has the tool words (see
  "Tool segments").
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
| `battery`, `gpu-usage` | `bg=#ff79c6,fg=#282a36` |
| `cpu-usage`, `weather` | `bg=#ffb86c,fg=#282a36` |
| `ram-usage`, `tmux-ram-usage`, `network-bandwidth`, `network-vpn`, `attached-clients`, `synchronize-panes`, `continuum`, `kubernetes-context`, `krbtgt`, `network`, `network-ping`, `network-public-ip`, `gpu-ram-usage` | `bg=#8be9fd,fg=#282a36` |
| `time` | `bg=#6272a4,fg=#f8f8f2` |
| `sys-temp`, `ssh-session`, `git`, `hg`, `fossil`, `gpu-power-draw`, `mpc`, `playerctl`, `spotify-tui`, `spr` | `bg=#50fa7b,fg=#282a36` |
| `terraform` | `bg=#bd93f9,fg=#282a36` |
| `mac-player` | `bg=#b166cc,fg=#282a36` |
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

On macOS the data comes from `pmset -g batt`. It runs as a job in the
background, as a tool segment does (see "Tool segments"), every 5 seconds (it
has no interval option). Each line with
`InternalBattery` gives a percent and a state (`charging`, `discharging`,
`charged`, `finishing charge` or `AC attached`). Until the first result, and
when `pmset` fails or shows no such line, the text is the no-battery label.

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
interface does not exist or has no IPv4 address, the segment looks at Tailscale
(see below). If Tailscale shows no text either, the segment draws nothing.

- `@bar-network-vpn-interface`: the interface. The default is `tun0`.
- `@bar-network-vpn-verbose`: a switch. The default is false.
- `@bar-network-vpn-label`: the label. The default is `VPN-ON`, and with the
  verbose switch it is `󰌘 ` (a Nerd Font symbol and a space). The bar puts no
  space between the label and the address.
- `@bar-network-vpn-interval`: the seconds between two runs of Tailscale. The
  default is 5.

The addresses come from `getifaddrs`.

Tailscale uses no interface that you can name, so when the interface above has
no address, a job runs `tailscale status` (see "Tool segments"). The word
shows text only when Tailscale uses an exit node: the line of `tailscale status`
with `; exit node` in it (a node that only offers an exit node has no such
text). The text is `Tailscale`, or `@bar-network-vpn-label` if you set it. With
the verbose switch it is the label (`󰌘 ` if you set none) and the name of the
exit node: `󰌘 exit-1`. When `tailscale` is not installed, or the run fails, or
no exit node is in use, the segment draws nothing. This works on Linux and on
macOS.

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

## Tool segments

A tool segment is a block, like a data segment: one space, a text, and one
space, in the style of the segment. The text comes from a tool (git, kubectl,
curl and others) that retmux runs in the background. You put the word in `@bar`
and set no command:

```text
set -g @bar "sessions windows fill git kubernetes-context weather time"
```

The rules for all tool segments:

- The rules of the data segments hold (see "Data segments"): a segment that has
  no text draws nothing, `@bar-<word>-style` is the style (the defaults are in
  the table of the data segments), the other options are named
  `@bar-<word>-<name>`, a switch is true for `true`, `on`, `yes` and `1`, and a
  number is 0 when its value is not a number. A command segment of the same
  name wins over a tool word (see "Your own segments").
- A tool runs as a job of the server with `/bin/sh`. It has no input and no
  terminal. The environment is the global environment of the server, and the
  directory is the directory of the session. The bar never waits for a tool.
- retmux does not expand the command as a tmux format. Each value that goes into
  a command (a directory, a host, a format) is quoted, so it is one word for the
  shell and runs nothing, also when it has a quote, a space or a `#`.
- `git`, `hg`, `fossil` and `terraform` look at the directory of the active pane
  of the window of the client (the path that `#{pane_current_path}` gives). If
  that is empty, the word shows nothing. The other words do not use it.
- retmux keeps the exit code of the shell, and the output of the command (stdout
  and stderr together), up to 64 KiB. It drops the rest. The text is made from
  these as each word says. The text is only text: a `#`, a `%`, a `,` or a `}`
  in it shows as that character, and a style or a command in it does not act.
  It stops at the first NUL byte and it has at most 1024 bytes (see "The text").
- A tool that is not installed (exit code 127) or that fails never shows its
  own error text. The word shows what the table below says.
- `@bar-<word>-interval` is the number of seconds between two runs. The default
  is 5, and 1200 for `weather` and `network-public-ip`. The first run starts when
  the bar first draws the word. With the interval 0, the tool runs once while its
  entry lives.
- There is no timer. A run starts only when the bar redraws (see "When the bar
  redraws") and no run goes on. So a short interval needs a short
  `status-interval`, and with `status-interval 0` the bar draws only on events,
  and the words refresh only then. When a run ends with a new result, the bars of
  the clients redraw at once.
- A run that lasts 30 seconds shows as a failed run. It is not stopped, and no
  new run starts while it goes on. So at most one process of a tool runs for an
  entry. When the run ends, its result shows.
- One entry is kept for each pair of a word and a command, for the whole server.
  Clients that have the same command share one process, one interval and one
  result. A word that puts the pane directory in its command has one entry for
  each directory.
- Before an entry has its first result (a new directory, or an option that
  changes the command), the word shows the last result of the same word. If
  there is none, it shows nothing.
- An entry that no bar used for 60 seconds is removed, as for a command segment
  (see "Clean up").

What the words show when the tool is not installed or fails:

| Word | Text |
| --- | --- |
| `git`, `hg`, `fossil` | `@bar-<word>-no-repo-message`: empty by default, so nothing |
| `terraform` | `⚙️ N/A`, and nothing with `@bar-terraform-hide` |
| `kubernetes-context` | `kubeconfig not valid`, and nothing with `@bar-kubernetes-context-hide-no-config` |
| `krbtgt` | `<principal> -` |
| `weather` | `Weather Unavailable`, and nothing with `@bar-weather-hide-errors` |
| `gpu-usage`, `gpu-ram-usage`, `gpu-power-draw` | `unknown` |
| all the other words | nothing |

### git

`git` shows the repository of the active pane: `✓ main` when it is clean,
`! 1A 2M main` when it has changes. The text is the symbol, the counts of the
changes, and the branch, in this order. A part that is empty is left out.

The job runs `git -c core.fsmonitor=false -C <dir> rev-parse --show-toplevel`
and then `GIT_ALLOW_PROTOCOL= git -c core.fsmonitor=false -C <dir>
-c protocol.allow=never <filters> --no-optional-locks status --porcelain --branch
--ignore-submodules=dirty`. A directory can come from an archive or from
another person, so the files of the repository run no code:

- `core.fsmonitor=false` stops the repository from starting a file monitor.
- `<filters>` is a `-c filter.<name>.clean=` (an empty command), and the same
  for `process` and `required`, for each filter that the repository defines: in
  `.git/config`, in a file that it includes, or in its worktree config. The job
  finds them with `git config --show-scope`, which runs nothing. The filters of
  your global and system config still run (git-lfs puts its filter there). A
  file that needs a filter of the repository can show as modified.
- `--ignore-submodules=dirty` compares only the commit of a submodule, because
  the config of a submodule can have filters too. A change inside a submodule
  that is not committed there is not counted.
- An empty `GIT_ALLOW_PROTOCOL` stops all fetches, and the config of the
  repository cannot change it: a partial clone that misses an object needs it
  to find a rename, and would fetch it with the ssh command of the repository.
  The word then shows `@bar-git-no-repo-message`.
- `--no-optional-locks` stops git from writing to the repository, so no hook
  runs.

The word also shows `@bar-git-no-repo-message` when a filter name of the
repository has a `=` (`-c` cannot carry it) and when git is older than 2.26
(it does not know `--show-scope`).

- The counts are in the order `A` (added), `M` (modified, renamed or copied),
  `U` (unmerged) and `D` (deleted). A count shows only when it is above 0. The
  two status letters of a file decide: `U` if one of them is `U` or the pair is
  `AA` or `DD`; else `A` if the first is `A`; else `D` if one of them is `D`;
  else `M` if one of them is `M`, `R` or `C`. A file counts once (`MM` is one
  `M`). An untracked file (`??`) counts nothing, but it makes the repository
  dirty: `! main`.
- With a detached head the branch is `HEAD`. With no commit yet it is the name
  of the new branch.
- A directory that is not a repository shows `@bar-git-no-repo-message`.

The options:

- `@bar-git-disable-status`: a switch. When it is true, there are no counts. The
  symbol still tells clean or dirty. The default is false.
- `@bar-git-current-symbol`: the symbol of a clean repository. The default is
  `✓`. Only the first word of the value counts. An empty value gives no symbol.
- `@bar-git-diff-symbol`: the symbol of a repository with changes. The default is
  `!`. The same rules hold.
- `@bar-git-no-repo-message`: the text for a directory that is not a repository.
  The default is empty (no block).
- `@bar-git-no-untracked-files`: a switch. When it is true, git runs with `-uno`,
  so untracked files do not count and do not make the repository dirty. The
  default is false.
- `@bar-git-show-remote-status`: a switch. When it is true, the text has the
  upstream after the branch, and ` +N` when the branch is N commits ahead and
  ` -M` when it is M behind: `✓ main...origin/main +2 -1`. With no upstream
  there is nothing to add. The default is false.
- `@bar-git-show-repo-name`: a switch. When it is true, the name of the
  repository directory and ` | ` come first: `proj | ✓ main`. The default is
  false.
- `@bar-git-truncate-length`: the most characters of the branch name. The
  default is empty (no cut). 0, and a value that is not a number, also mean no
  cut.
- `@bar-git-interval`: see the rules above. The default is 5.

### hg

`hg` shows a Mercurial repository like `git` does: `! 1A 1M default`. The job
runs `hg --cwd <dir> branch` and `hg --cwd <dir> status -admru`, both with
`HGRCSKIPREPO=1`: hg does not read the `.hg/hgrc` of the repository, so its
hooks, aliases and extensions do not run. A repository that needs an extension
that only its own `.hg/hgrc` turns on shows `@bar-hg-no-repo-message`. hg before
5.3 does not know `HGRCSKIPREPO`, so the job first runs `hg --cwd / version -q`
(out of any repository) and, for an older hg, runs nothing more: the word shows
`@bar-hg-no-repo-message`. With
`--cwd` the word also works in a subdirectory of the repository. The branch is
the first line, and each other line is a change.

- The counts are in the order `A` (added), `M` (modified), `D` (a file that is
  missing, `!` in the output of hg), `R` (removed) and `?` (not tracked, shown as
  `1?`). Each line is a change, so the repository is dirty.
- `-u` is not in the command when `@bar-hg-no-untracked-files` is true.

The options are those of `git` with the prefix `@bar-hg-`, except
`show-remote-status` and `show-repo-name`, which `hg` does not have:
`disable-status`, `current-symbol`, `diff-symbol`, `no-repo-message`,
`no-untracked-files`, `truncate-length` and `interval`. The defaults are the
same as for `git`.

### fossil

`fossil` shows a Fossil checkout like `git` does: `! 1A 1M 1U 1D trunk`. The job
runs `cd <dir> && fossil branch current && fossil changes --differ`. Fossil
finds the checkout in the directory or in a directory above it.

- The counts are in the order `A` (`ADDED`), `M` (`EDITED` and `RENAMED`), `U`
  (`CONFLICT`) and `D` (`DELETED` and `MISSING`).
- A file that is not in the checkout (`EXTRA`) makes the repository dirty but
  counts nothing. With `@bar-fossil-no-untracked-files` it is ignored.
- There is no remote status.

The options are those of `hg` with the prefix `@bar-fossil-`: `disable-status`,
`current-symbol`, `diff-symbol`, `no-repo-message`, `no-untracked-files`,
`truncate-length` and `interval`.

### terraform

The text is the Terraform workspace of the directory: `⚙️ prod`. The icon is
U+2699 and U+FE0F. No `terraform` process runs. The job reads the workspace: the
variable `TF_WORKSPACE` of the environment of the server, else the first line of
`.terraform/environment`, else `default`. A directory with no `.terraform`
directory has no workspace: the text is `⚙️ N/A`.

- `@bar-terraform-label`: a text between the icon and the workspace:
  `⚙️ TF prod`. The default is empty.
- `@bar-terraform-hide`: a switch. When it is true, a directory with no
  `.terraform` shows nothing, and not `N/A`. The default is false.
- `@bar-terraform-interval`: the default is 5.

### kubernetes-context

The text is `user@cluster:namespace` of the current context of `kubectl`:
`alice@prod-cluster:default`. One `kubectl config view --minify` gives the
context, the user, the cluster and the namespace. The `user@` part is left out
when the user is empty, and the `:namespace` part is left out when the namespace
is empty. A failed run, or four empty values, gives `kubeconfig not valid`.

`kubectl` runs with the global environment of the server, so a `KUBECONFIG` that
you export in the shell of a pane is not seen (see "Limits").

- `@bar-kubernetes-context-eks-hide-arn`: a switch. An EKS cluster name that is
  an ARN (`arn:aws:eks:<region>:<account>:cluster/<name>`, also the partitions
  `aws-...-gov`) shows as `<name>`. Any other cluster text stays as it is. The
  default is false.
- `@bar-kubernetes-context-eks-extract-account`: a switch. The same ARN shows as
  `<account>/<name>`. The default is false.
- `@bar-kubernetes-context-hide-user`: a switch. The `user@` part is left out.
  The default is false.
- `@bar-kubernetes-context-show-only-context`: a switch. The text is the name of
  the context, and nothing else. The default is false.
- `@bar-kubernetes-context-hide-no-config`: a switch. A failed run shows nothing,
  and not `kubeconfig not valid`. The default is false.
- `@bar-kubernetes-context-label`: a text before the other text, with a space
  between: `K8s alice@prod-cluster:default`. It is also before
  `kubeconfig not valid`. The default is empty.
- `@bar-kubernetes-context-interval`: the default is 5.

### krbtgt

The text is a Kerberos principal and the time when its ticket-granting ticket
ends: `alice@ 19:00:00`. The job runs `klist -l`, takes the first cache whose
name starts with the principal, and runs `klist` for it. The time is the
expiry time of the `krbtgt/` line. With no cache, no ticket or a failed
`klist`, the text is `alice@ -`.

- `@bar-krbtgt-principal`: the principal. The default is empty, and then the
  word shows nothing. A principal with no `@` gets an `@` at the end (`alice`
  gives `alice@`), and the text shows it so. A principal with an `@` is used as
  it is (`alice@EX.COM`).
- `@bar-krbtgt-label`: a text before the other text, with a space between:
  `KRB alice@ 19:00:00`. The default is empty.
- `@bar-krbtgt-interval`: the default is 5.

### network

The text is the name of the Wi-Fi network, or `Ethernet`, or `Offline`. The job
sends one ping to each host in turn (at most 1 second each). The first host that
answers means the machine is online. Then the job asks for the Wi-Fi name: `iw
dev` on Linux, `netsh.exe wlan show interfaces` on WSL, and
`ipconfig getsummary` of the Wi-Fi device on macOS. If no host answers, the text
is the offline label. If there is no Wi-Fi name, the text is the ethernet label.

- `@bar-network-hosts`: the hosts to ping, separated by white space. The default
  is `google.com github.com example.com`.
- `@bar-network-wifi-label`: a text before the Wi-Fi name. The bar adds no space.
  The default is empty.
- `@bar-network-ethernet-label`: the text for a machine that is online and has no
  Wi-Fi name. The default is `Ethernet`.
- `@bar-network-offline-label`: the text for a machine that is offline. The
  default is `Offline`.
- `@bar-network-interval`: the default is 5.

### network-ping

The text is the average round trip time of one ping, as `ping` prints it, and
` ms`: `12.345 ms`. The job runs `ping -c 1 -w 2 <server>` (on macOS `-t 2`). A
ping that fails shows nothing.

- `@bar-network-ping-server`: the host. The default is `google.com`.
- `@bar-network-ping-interval`: the default is 5.

### network-public-ip

The text is the label and the public address: `IP203.0.113.7`. There is no
space between them. The job runs `curl -sS --max-time 10 https://ifconfig.me`.
The word shows the answer only when it is one word of hex digits, `.` and `:`
that has at most 45 bytes. Any other answer (a page of HTML, an error), and a
failed run, show nothing.

- `@bar-network-public-ip-label`: the label. The default is `IP`.
- `@bar-network-public-ip-interval`: the default is 1200.

### weather

The text is an icon, the temperature and the place: `☁ 63°F Houston, Texas`. The
job runs `curl -sSL --max-time 10 -w '\n%{http_code}' 'https://wttr.in/<location>?format=%C:%t:%l&u'`
(`m` in place of `u` for degrees Celsius). The location is percent-encoded.

- The icon follows the condition: `❄` if it has `snow`, `☂` if it has `rain` or
  `shower`, `☁` if it has `overcast` or `cloud`, no icon if it is `na`, and `☀`
  for any other. The `+` of the temperature is left out. A place of three parts
  (`Houston, Texas, United States`) shows its first two.
- The answer 404 gives `Unknown Location`. Any other failure gives
  `Weather Unavailable`.

The options:

- `@bar-weather-fahrenheit`: a switch. When it is false, the temperature is in
  Celsius. The default is true.
- `@bar-weather-show-location`: a switch. When it is false, the text has no
  place. The default is true.
- `@bar-weather-location`: the place. The default is empty, and then wttr.in
  picks a place.
- `@bar-weather-hide-errors`: a switch. The two errors above show nothing. The
  default is false.
- `@bar-weather-interval`: the default is 1200.

### gpu-usage, gpu-ram-usage and gpu-power-draw

These three words show the load of the GPU, the memory of the GPU and its power.
The text is a label and a body, with a space between them: `GPU |23%|`.

The source on Linux is the first that works:

- NVIDIA: a job runs `nvidia-smi --query-gpu=...`. The body has one part for each
  card, and the parts are between `|` signs.
- AMD: retmux reads `/sys/class/drm/card*/device` itself and starts no process.
  It uses the cards that have `gpu_busy_percent`, in the order of their names.
  The body has one part for each card, and a `|` is between two parts.

The word asks `nvidia-smi` first. If `nvidia-smi` is not installed, the word uses
the AMD cards. If it is installed and fails, or no source has a value, the body is
`unknown`.

- `@bar-gpu-force`: `nvidia` or `amd` (any case) picks the source. Forced
  `nvidia` with no `nvidia-smi` gives `unknown`, with no AMD fallback. The
  default is empty.

`gpu-usage` (the label is `GPU`): the body of NVIDIA is `|23%|45%|`. The body of
AMD is `42%|17%`. On macOS the body is the first `Device Utilization %` of
`ioreg -r -d 1 -w 0 -c IOAccelerator`: `37%`. If `ioreg` has no such value, the
body is `unknown`.

- `@bar-gpu-usage-label`: the label. An empty value gives no label.
- `@bar-gpu-usage-interval`: the default is 5.

`gpu-ram-usage` (the label is `VRAM`): the body of NVIDIA is `|3GB/8GB|`. The
body of AMD is `1.2GB/8.0GB`, with the sizes in the form of `numfmt --to=iec` and
a `B` (below 10 one decimal, else a whole number, both rounded up). On macOS the
body is `unknown`.

- `@bar-gpu-ram-usage-label`: the label.
- `@bar-gpu-ram-usage-percent`: a switch. For NVIDIA, the body is `|37%|` (the
  used memory in percent of the total, with no decimals). The default is false.
- `@bar-gpu-ram-usage-used-accuracy` and `@bar-gpu-ram-usage-total-accuracy`: for
  NVIDIA, the form of the used memory and of the total in GB. `d` (the default)
  is a whole number, with no rounding. `.0f`, `.1f`, `.2f` and `.3f` give that
  number of decimals: `|3.0GB/8.0GB|` for `.1f`. Any other value is `d`.
- `@bar-gpu-ram-usage-interval`: the default is 5.

`gpu-power-draw` (the label is `GPU`): the body of NVIDIA is `|95W/250W|` (the
power and the limit, with no decimals). The body of AMD is `45/250W` (the
average power and its cap, from `power1_average` and `power1_cap_max` of the
`hwmon` device). On macOS the body is `unknown`.

- `@bar-gpu-power-draw-label`: the label.
- `@bar-gpu-power-draw-percent`: a switch. For NVIDIA, the body is `|38%|` (the
  power in percent of the limit). The default is false.
- `@bar-gpu-power-draw-interval`: the default is 5.

The percent and accuracy options do not change the text of AMD.

### mpc

The text is the song that `mpc` shows. The job runs `mpc current -f <format>`.
The word shows the output with each run of white space made one space.

- `@bar-mpc-format`: the format of `mpc`. The default is `%title% - %artist%`.
- `@bar-mpc-interval`: the default is 5.

### playerctl

The text is the first line of `playerctl metadata --format <format>`, cut to a
number of characters. The default text is
`Now playing: Artist - Album - Title`. The title does not scroll.

- `@bar-playerctl-format`: the format of `playerctl`. The default is
  `Now playing: {{ artist }} - {{ album }} - {{ title }}`.
- `@bar-playerctl-length`: the most characters of the text. The default is 25.
  0, and a value that is not a number, mean no limit.
- `@bar-playerctl-interval`: the default is 5.

### spotify-tui

The text is the first line of `spt playback -f <format>`. The job first runs
`spt list --devices`, and it runs the second command only when there is a device
(the answer is not `No devices available`).

- `@bar-spotify-tui-format`: the format of `spt`. The default is
  `%f %s %t - %a`.
- `@bar-spotify-tui-max-len`: the most characters of the text. The default is 0,
  that is no limit. A value that is not a number is also no limit.
- `@bar-spotify-tui-interval`: the default is 5.

### spr

The text is the icon of the state and `<artists> - <title>` of the track:
`♪ Artist - Song`. The job runs `spotify_player get key playback` and passes it
to `jq`, so both tools must be installed. The icon is the play icon while the
track plays and the pause icon when it does not. When the player does not run,
the text is `spotify not running`. If the output has any other form (an error
text of `spotify_player`), the word shows nothing.

- `@bar-spr-length`: the most characters of `<artists> - <title>`. A longer text
  is cut and `...` follows it. The default is 25. 0, and a value that is not a
  number, mean no limit.
- `@bar-spr-play-icon`: the default is `♪ ` (with a space).
- `@bar-spr-pause-icon`: the default is `❚❚ ` (with a space). The bar adds no
  space after an icon: put it in the value.
- `@bar-spr-interval`: the default is 5.

### mac-player

This word works on macOS only. On other systems it has no command and no text.
The job finds the first of the Spotify app and the Music app that runs
(`pgrep -x Spotify`, else `pgrep -x Music`). Then a short AppleScript, one for
each app, gives the state, the artist and the title of the track. The word does
not read the tabs of a browser. The first time, macOS can ask you to allow the
control of the app.

The text is the icon, a space, and `<artist> - <title>` (cut as for `spr`):
`♪ Artist - Song`. A paused player gives the pause icon, a player that is stopped
gives `stopped`, and no player gives `not running`.

- `@bar-mac-player-length`: the most characters of `<artist> - <title>`. The
  default is 25. 0, and a value that is not a number, mean no limit.
- `@bar-mac-player-play-icon`: the default is `♪`. The bar adds a space after
  the icon. An empty icon gives the bare text.
- `@bar-mac-player-pause-icon`: the default is `❚❚ `.
- `@bar-mac-player-interval`: the default is 5.

## Your own segments

A command segment runs a command of yours and shows what it prints. Use it
for what the data segments and the tool segments do not give: a count of mail,
the state of a tool of your own. You write the command in an option, and you put the name in `@bar`:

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

The hourly clean up of the server also does this, when the server had no input
and no output for a second. So the commands stop when
`@bar` is unset, when `status` is off, or when no client is attached. The
test of the clean up uses the variable `RETMUX_TEST_BAR_TIDY` (see
[tests](tests.md)).

### Ready segments

The words `git`, `kubernetes-context` and `weather` are built in (see "Tool
segments"), so you need no command for them. A command segment of the same name
wins over the built-in word. These lines show how, with the command form: a git
branch, the kubectl context and the weather. The git and kubectl commands show
only the name, with no status marks:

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

- Only the segments `sessions`, `windows`, `panes`, the data segments, the tool
  segments and the command segments have a background. A glyph joins the
  backgrounds of the two segments that it sits
  between (the `bg=` of their styles). A segment that draws nothing has no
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

The tool segments have their own interval for each word, and they also start a
run only when the bar redraws (see "Tool segments").

## Limits

- Two sessions with different values of `@bar-network-bandwidth-interface`
  reset each other: the speed shows `0.00 B/s` at each change.
- The ssh config is read only as far as `Host` names without a pattern.
  `Include` lines and `Host` lines with `*` or `?` are not followed.
- On macOS, `sys-temp`, `tmux-ram-usage` and `network-bandwidth` draw nothing
  yet. These work on macOS: `battery`, `cpu-usage`, load, `ram-usage`, `uptime`,
  `cpu-arch`, `time`, `network-vpn`, and the words of one client (`cwd`,
  `attached-clients`, `synchronize-panes`, `ssh-session` and `continuum`).
- The `time` segment does not change `clock-mode-style`.
- The macOS paths are not tested on a Mac. This is the `battery` word (`pmset`),
  `gpu-usage` (`ioreg`), `mac-player`, and the Wi-Fi name and the ping of
  `network` and `network-ping`. The parts that read their output are tested with
  sample text on Linux, but the commands have never run on a Mac.
- There is no `sudo` in any tool word. So on macOS `gpu-ram-usage` and
  `gpu-power-draw` show `unknown`, because the macOS tool for these values
  (`powermetrics`) needs `sudo`.
- A tool segment makes no key binding. Bind the keys of a player yourself with
  `bind-key` and `run-shell`, for example
  `bind-key F9 run-shell 'playerctl play-pause'`.
- A title of a player does not scroll: `playerctl`, `spotify-tui`, `spr` and
  `mac-player` cut a long text.
- A run of a tool that never ends is not stopped (see "Tool segments"). When its
  entry is removed (see "Clean up"), retmux sends SIGTERM to the shell of the
  job only. A tool that the shell started can stay in the system.
- `git`, `hg`, `fossil` and `terraform` run their tool in each pane directory,
  at each interval. `git` and `hg` keep the files of a repository from running
  code (see `git` and `hg`); your global config of git and hg still applies.
  `terraform` only reads a file. `fossil` runs as it is: its settings were not
  checked for commands that `fossil changes` runs.
- The words `network`, `network-ping`, `network-public-ip` and `weather` use the
  network, and only when they are in `@bar`. `network` and `network-ping` send a
  ping to the hosts that you name. `network-public-ip` asks ifconfig.me, and
  `weather` asks wttr.in, with the place that you set. These two services see
  the address of the machine.
- A tool segment runs its tool with the global environment of the server, as
  `#()` does. A variable that you export in the shell of a pane (`KUBECONFIG`,
  `KRB5CCNAME`, or the setting of a per-shell tool such as kubie or kubeswitch)
  is not seen. `kubectl config use-context` is seen, because it changes the
  file. `set-environment -g` is seen too.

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

Smart window names are planned. They are not in retmux yet.
