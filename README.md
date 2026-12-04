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

## Agents (retmux only)

retmux can show the AI coding agents that run in its panes, as
[herdr](https://github.com/ogulcancelik/herdr) does. tmux 3.8 does not have
this feature. If no pane runs an agent and the sidebar is hidden, retmux does
what tmux 3.8 does.

- **The sidebar.** `prefix a` (the command `toggle-agents`) shows a column on
  the left. It lists the agents of all sessions, windows and panes of the
  server. Each agent has a coloured dot, its name, its state, and its place
  (`session:window.pane`). The windows are narrower while the sidebar shows.
  The status line keeps the full width.
- **Keys.** When the sidebar opens, it has the focus. `Up`/`k` and `Down`/`j`
  move the selection. `Enter` goes to the selected agent (`switch-client`),
  `Escape` gives the focus back to the pane, and `q` closes the sidebar.
  Another key ends the focus and goes to the pane. The prefix and the key
  bindings work as usual. `prefix a` closes a focused sidebar, and it gives
  the focus to a sidebar that does not have it. If `mouse` is on, a click on
  an agent goes to it, and the wheel moves the selection.
- **States.** `working`: the agent writes output now. `blocked`: it needs
  input. `done`: it stopped while you did not look at it. `idle`: it stopped,
  and you saw it. The format `#{pane_agent_state}` gives the state of a pane
  (empty if the pane does not run an agent), for example for the status line.
- **Notifications.** When an agent in a window that you do not see becomes
  `done` or `blocked`, each client shows a message such as
  `agent claude in main:1.0 is done`.
- **How retmux finds agents.** A pane is an agent pane if the name of its
  foreground program is `claude`, `codex`, `gemini`, `opencode`, `aider`,
  `cursor-agent`, `copilot`, `goose`, `amp`, `crush` or `qwen` (Linux only:
  retmux reads `/proc`). The state comes from the pane output: output makes
  it `working`, 3 seconds without output make it `done` or `idle`, and a
  bell makes it `blocked`. This is a guess. An agent can report its true
  state: `retmux set-agent-state -t "$TMUX_PANE" STATE`, with the state
  `working`, `blocked`, `done` or `idle`. `none` stops the reports, so retmux
  guesses again. Always give `-t "$TMUX_PANE"`. Without it, the command acts
  on the active pane of the current window, as tmux commands do.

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
