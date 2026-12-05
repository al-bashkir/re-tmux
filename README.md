# Rust Enchanted Tmux

retmux (Rust Enchanted Tmux) is a Rust port of [tmux](https://github.com/tmux/tmux).

retmux is a hard fork of
[richardscollin/tmux-rs](https://github.com/richardscollin/tmux-rs). It is
an independent project: it has its own name, binary (`retmux`), socket
directory and version format. The original code and its history stay, under
the ISC licence (see `COPYING`), with thanks to Collin Richards.

## Why this project exists

retmux exists because its author wanted the features of tmux 3.8 in the Rust
port, and the upstream project stops at tmux 3.5a. It was written mainly for
personal use. The code is public in case it is useful to someone else too.

## Status

retmux has the features of tmux 3.8: every tmux commit up to tag `3.8` is
ported. The target is the behaviour of C tmux 3.8, so your tmux 3.8
configuration, scripts and plugins work.

- `retmux -V` prints `tmux 3.8` and `#{version}` is `3.8`, because plugins
  check the tmux version. `#{retmux_version}` gives the retmux version.
- The client and server use the tmux 3.8 protocol: a tmux 3.8 client can talk
  to a retmux server, and the other way round.
- By default the socket is in `/tmp/retmux-UID/`, so retmux does not use
  the server of a C tmux that runs on the same machine.
- A few differences from tmux 3.8 are on purpose. For example, read-only
  clients have extra checks: a read-only control client can run only read-only
  commands, a key binding that names another client cannot send keys for a
  read-only client, and a key from a read-only client does not close a pane
  that `remain-on-exit key` keeps
  ([tmux/tmux#5958](https://github.com/tmux/tmux/issues/5958)). The
  [comparison report](docs/retmux-vs-tmux-report.html) lists them, and the
  results of the test suites.

## retmux.conf (retmux only)

Without `-f`, retmux reads the tmux configuration files and then these files,
if they exist: `/etc/retmux.conf`, `~/.retmux.conf`,
`$XDG_CONFIG_HOME/retmux/retmux.conf` and `~/.config/retmux/retmux.conf`. They
use the tmux command language. Put retmux-only settings and commands there,
so that your `tmux.conf` stays good for tmux 3.8. A setting in `retmux.conf`
wins over the same setting in `tmux.conf`. With `-f`, retmux reads only the
files that `-f` gives. `#{config_files}` lists only the tmux files, as in
tmux 3.8.

## Agents (retmux only)

retmux can show the AI coding agents that run in its panes, as
[herdr](https://github.com/ogulcancelik/herdr) does. tmux 3.8 does not have
this feature. If no pane runs an agent and the sidebar is hidden, retmux does
what tmux 3.8 does. Only `display-message -a` lists two more formats.

- **The sidebar.** `prefix a` (the command `toggle-agents`) shows a column on
  the left. It lists the agents of all sessions, windows and panes of the
  server. Each agent has two rows. The first has a coloured icon, the name of
  the session in bold, the name of the agent dimmed, and its state at the
  right. The second has the name of the window, and where the agent works:
  the git branch of its working directory if that is in a git work tree, else
  the directory in a short form. In the short form `~` is the home directory
  and each directory but the last is its first letter, for example
  `~/P/W/j/workDir`. retmux reads the branch from `.git/HEAD` once a second,
  with no git program. A text that does not fit gets an ellipsis (`…`): the
  end of a name or a branch, the start of a path. The windows are narrower
  while the sidebar shows. The status line keeps the full width.
- **Icons.** The icon is a dot (`●`) for each state, and its colour tells the
  state. `set -g @agents-icons nerd` gives each state its own icon from a
  [Nerd Font](https://www.nerdfonts.com/): a spinner (working), an
  exclamation mark in a circle (blocked), a check mark in a circle (done) and
  an empty circle (idle). The terminal must use a Nerd Font. Any other value
  of `@agents-icons` is `dot`. `@agents-icon-working`, `-blocked`, `-done`
  and `-idle` replace the icon of one state with a text of at most two cells.
- **Open by itself.** `set -g @agents-sidebar MODE` (a session or a global
  option) lets the sidebar open without a key. `manual` is the default, and
  the value for any other word: only you open and close it. `start` opens it
  when a client starts (it gets its first session); you can close it.
  `always` keeps it open, and `agents` keeps it open while at least one agent
  exists on the server, and closes it when the last one goes (unless you
  opened it by hand). While it is kept open, `prefix a` and `q` only move the
  focus: they never close it. A sidebar that opens by itself does not get the
  focus: the keys stay with the pane, and `prefix a` gives it the focus. A
  change of the option takes effect within a second while an agent runs, and
  else at the next attach, session change, `prefix a` or agent.
- **Keys.** When you open the sidebar with `prefix a`, it has the focus.
  `Up`/`k` and `Down`/`j` move the selection. `Enter` goes to the selected
  agent (`switch-client`), `Escape` gives the focus back to the pane, and `q`
  closes the sidebar (unless it is kept open). Another key ends the focus and
  goes to the pane. The prefix and the key bindings work as usual. `prefix a`
  closes a focused sidebar (unless it is kept open), and it gives the focus to
  a sidebar that does not have it. If `mouse` is on, a click on an agent goes
  to it, and the wheel moves the selection. `@agents-width` sets the most
  columns of the sidebar (default 30, at most a third of the terminal).
- **Mark and colours.** The agent of the pane that you are in has a mark, as
  in herdr: its rows have the colours of `message-style` (the colours that
  your theme gives to messages), or of `@agents-current-style` if you set it
  (a style, for example `bg=#6272a4`). The sidebar does not need the focus
  for this. A pane that runs no agent marks no row. The icons have the tmux
  theme colours `themeyellow` (working), `themered` (blocked), `themegreen`
  (done) and `themelightgrey` (idle); `@agents-colour-working`, `-blocked`,
  `-done` and `-idle` change them. The border of the sidebar has the colours
  of `pane-border-style`.
- **Go to the next agent.** `next-agent` and `previous-agent` go to the next
  or the previous agent in the order of the sidebar, and wrap around at the
  end. With `-a`, they go only to agents that are `blocked` or `done`. They
  have no default key: bind them in `retmux.conf`, for example
  `bind N next-agent` and `bind P previous-agent`.
- **States.** `working`: the agent shows a sign of work. `blocked`: it needs
  input. `done`: it stopped while you did not look at it. `idle`: it stopped,
  and you saw it. `#{pane_agent_state}` gives the state of a pane (empty if
  the pane does not run an agent). `#{window_agent_state}` gives the most
  urgent state of the agents of a window (`blocked`, then `done`, `working`,
  `idle`), for example for the window list. A status line that shows them
  changes at once when an agent changes.
- **Notifications.** When an agent in a window that no client shows becomes
  `done` or `blocked`, retmux tells you in the ways that `@agents-notify`
  gives (words, separated by spaces or commas; default `terminal`):
  - `terminal`: a desktop notification through the terminal of each client:
    OSC 9 for Ghostty, iTerm2 and WezTerm, OSC 99 for kitty, OSC 777 for
    foot. retmux finds the terminal from `TERM_PROGRAM`, `LC_TERMINAL` and
    `KITTY_WINDOW_ID` of the client, then from the version reply of the
    terminal (this also works over ssh), then from `TERM`. Other terminals,
    and a client inside another tmux, get no notification: use `message` or
    a hook there. foot shows no notification while its window has the
    focus. To see notices while you work in foot, set
    `inhibit-when-focused=no` in the `[desktop-notifications]` section of
    `foot.ini`.
  - `message`: a message in the status line, such as
    `agent claude in main:1.0 is done`.
  - `system`: a desktop notification that the server shows by itself
    (`notify-send` on Linux, `osascript` on macOS), once for each notice, not
    once for each client. It also works when no client is attached and while
    the terminal window has the focus. retmux reads `system` from the global
    option only (`set -g @agents-notify ...`); `terminal` and `message` can
    differ for each client. On a remote server, the notification shows on the
    server. omp also runs `notify-send` by itself: turn this off in omp, or
    start omp with `PI_NO_DESKTOP_NOTIFY=1`, to get only the retmux
    notification.
  - The user hooks `@agent-done` and `@agent-blocked` run on each notice,
    whatever `@agents-notify` is. They run for the pane of the agent, with
    the formats `hook_agent_name`, `hook_agent_state`, `hook_pane`,
    `hook_window`, `hook_window_index`, `hook_session` and
    `hook_session_name`. `wait-for -E @agent-done` waits for the next one.
- **Programs that report their state.** A program can say its own state with
  the Program Status protocol (OSC 7501): `state=` with `working`, `blocked`,
  `done`, `error`, `idle` or `clear`, and `app=NAME`. omp and Antigravity do
  this. A pane that gets such a report is an agent pane with that state,
  whatever the name of its program is. The signs on the screen and the bell
  do not change a reported state. `state=clear` gives the pane back to the
  guess. A program can ask `OSC 7501 ; ?`: retmux gives the same sequence
  back, so the program knows that it must report (Antigravity asks at the
  start, and reports only after the reply). The record of a program goes when
  the program ends and the shell is in front of the terminal again. A `done`
  state that you have not seen stays until you look at the pane. retmux
  ignores a report with an `id` (a child record), and it ignores `kind`,
  `progress`, `title` and `msg` for now.
- **How retmux finds agents.** A pane is an agent pane if its foreground job
  runs a known agent: the agents that herdr knows (for example `claude`,
  `codex`, `gemini`, `opencode`, `agy` for Antigravity, `omp` for Oh My Pi,
  `pi`, `cursor-agent`, `copilot`, `amp`, `qwen`), and `aider`, `goose` and
  `crush`. `@agents-names` adds names. retmux also finds an agent that runs
  under `node`, `bun`, `python` or a shell, or that a launcher script starts.
  On Linux it reads `/proc` (at most 32 processes of the job); on macOS it
  uses `libproc` and `sysctl`. The state comes from signs that an agent shows
  on the screen, not from the pane output: output alone does not change the
  state, because clocks, countdowns and redraws write output while an agent
  does nothing. retmux looks for the signs once a second. A spinner at the
  start of the pane title, an OSC 9;4 progress bar, or text such as
  `esc to interrupt` or `Working...` at the bottom of the screen make the
  state `working`. A permission dialog at the bottom of the screen, or a bell,
  make it `blocked`. When the signs of work have been gone for 3 seconds, the
  state is `done`, or `idle` if a client shows the pane. An agent that shows
  none of these signs stays `idle`. This is a guess. For exact states, an
  agent can report its true state from its hooks:
  `retmux set-agent-state -t "$TMUX_PANE" STATE`, with the state
  `working`, `blocked`, `done` or `idle`. `none` stops the reports, so retmux
  guesses again. Always give `-t "$TMUX_PANE"`. Without it, the command acts
  on the active pane of the current window, as tmux commands do.

An example `~/.config/retmux/retmux.conf`:

```text
set -g @agents-width 36                 # the most columns of the sidebar
set -g @agents-sidebar agents           # open the sidebar while an agent runs
set -g @agents-icons nerd                # Nerd Font icons, or @agents-icon-STATE text
set -g @agents-names 'my-agent'         # more program names of agents
set -g @agents-notify system            # notify-send from the server
set -g @agents-current-style 'bg=#6272a4,fg=#f8f8f2'  # the mark of the current agent
set -g @agents-colour-done brightgreen  # also -working, -blocked, -idle
set -g window-status-format '#I:#W#{?window_agent_state, [#{window_agent_state}],}'
bind N next-agent
bind P previous-agent
set-hook -g @agent-done 'run-shell -b "echo #{q:hook_agent_name} done >> ~/agents.log"'
```

For Claude Code, add these hooks to `~/.claude/settings.json`:

```json
{
  "hooks": {
    "UserPromptSubmit": [{"hooks": [{"type": "command", "command": "[ -z \"$TMUX_PANE\" ] || retmux set-agent-state -t \"$TMUX_PANE\" working"}]}],
    "PreToolUse": [{"hooks": [{"type": "command", "command": "[ -z \"$TMUX_PANE\" ] || retmux set-agent-state -t \"$TMUX_PANE\" working"}]}],
    "Notification": [{"hooks": [{"type": "command", "command": "[ -z \"$TMUX_PANE\" ] || retmux set-agent-state -t \"$TMUX_PANE\" blocked"}]}],
    "Stop": [{"hooks": [{"type": "command", "command": "[ -z \"$TMUX_PANE\" ] || retmux set-agent-state -t \"$TMUX_PANE\" done"}]}]
  }
}
```

## Installation

### Linux

Like `tmux`, it requires `libevent2` and terminfo database (usually packaged with ncurses).

```sh
sudo apt-get install libncurses libevent-dev
cargo install --git https://github.com/al-bashkir/re-tmux retmux
retmux
```

### macOS

```sh
brew install libevent ncurses
cargo install --git https://github.com/al-bashkir/re-tmux retmux
retmux
```

### From source

To build a local copy of the code you need Rust 1.100 or later:

```sh
cargo install --path .
```

The link step needs `libevent_core.so`. If your system has only the versioned
library (for example `libevent_core-2.1.so.7`, without the `-devel` package),
give the linker a directory with a link to it:

```sh
mkdir -p ~/.cache/libevent-link
ln -sf /usr/lib64/libevent_core-2.1.so.7 ~/.cache/libevent-link/libevent_core.so
RUSTFLAGS="-L $HOME/.cache/libevent-link" cargo build --release
```

## Tests

```sh
cargo test                  # unit tests
cargo build                 # debug build, used by the regress scripts
cd regress
TEST_TMUX=$PWD/../target/debug/retmux sh new-session-size.sh   # one script
make                        # all scripts, one after the other
```

Each regress script starts its own server on the socket `-Ltest`. Do not run
two scripts at the same time: they stop each other's servers. Run a script
with `TEST_TMUX=/usr/bin/tmux` to see what C tmux does.

## Authors

- Collin Richards: started the project and wrote the port of tmux 3.5a.
- Pavel Aksenov: port of tmux 3.6, 3.7 and 3.8.
- Other contributors: see `git log`.

tmux itself is written by Nicholas Marriott and the tmux contributors.

See [AGENTS.md](AGENTS.md) for the rules of this code base, for people and for
coding agents.
