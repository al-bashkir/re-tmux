# Rust Enchanted Tmux

retmux (Rust Enchanted Tmux) is a Rust port of [tmux](https://github.com/tmux/tmux).

retmux is a hard fork of
[richardscollin/tmux-rs](https://github.com/richardscollin/tmux-rs). It is
an independent project: it has its own name, binary (`retmux`), socket
directory and version format. The original code and its history stay, under
the ISC licence (see `COPYING`), with thanks to Collin Richards.

The documentation is in [docs](docs/):

- [Status](docs/status.md): what retmux shares with tmux 3.8, and where it
  differs on purpose.
- [retmux.conf](docs/retmux-conf.md): the configuration file that only retmux
  reads.
- [Agents](docs/agents.md): the sidebar of AI coding agents, their states and
  notifications.
- [Status bar](docs/bar.md): the own status bar, with segments in the order
  you choose and optional Powerline joins.
- [Save and restore](docs/persist.md): sessions, windows, panes, programs and
  agents that come back when the server starts again.
- [Tests](docs/tests.md): the unit tests and the regress scripts.
- [Comparison report](docs/retmux-vs-tmux-report.html): retmux and tmux 3.8
  side by side, with the results of the test suites.

## Why this project exists

retmux exists because its author wanted the features of tmux 3.8 in the Rust
port, and the upstream project stops at tmux 3.5a. It was written mainly for
personal use. The code is public in case it is useful to someone else too.

## Installation

### Linux

Like `tmux`, it needs `libevent2` and a terminfo database (usually packaged
with ncurses).

```sh
sudo apt-get install libncurses libevent-dev
cargo install --git https://github.com/al-bashkir/re-tmux --branch main retmux
retmux
```

### macOS

```sh
brew install libevent ncurses
cargo install --git https://github.com/al-bashkir/re-tmux --branch main retmux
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

### Completion for bash and zsh

It completes `retmux` and `tmux`: the commands and flags of the version that is
installed, and the sessions, windows, panes, buffers and options of the running
server. The release archives have the files as `completions/retmux.bash` and
`completions/_retmux`.

For bash, add this line to `~/.bashrc`:

```sh
eval "$(retmux completion bash)"
```

For zsh, write the file:

```sh
mkdir -p ~/.zsh/completions
retmux completion zsh > ~/.zsh/completions/_retmux
```

In `~/.zshrc`, add the directory before `compinit`:

```sh
fpath=(~/.zsh/completions $fpath)
autoload -Uz compinit && compinit
```

For `tmux` it replaces the completion that the shell has. The one of zsh has a
text for each flag but not all commands of tmux 3.8. To keep the old one, add
`complete -r tmux` after the line in `~/.bashrc`, or `compdef _tmux tmux` after
`compinit`.

### systemd

On Linux, retmux works with systemd as tmux 3.8 does when it is built with
`--enable-systemd`:

- A server that systemd starts by socket activation uses the socket that
  systemd gives it.
- Each new pane runs in its own scope of the user manager
  (`tmux-spawn-<uuid>.scope`), so systemd-oomd can stop one pane and not the
  whole server.

retmux does this itself: it needs no libsystemd at build time or at run time.
Without a systemd user manager, the panes stay in the cgroup of the server, as
in a build without systemd. On other systems these features do nothing. To
build without them (as `--disable-systemd`):

```sh
cargo build --release --no-default-features --features images
```

## Authors

- Collin Richards: started the project and wrote the port of tmux 3.5a.
- Pavel Aksenov: port of tmux 3.6, 3.7 and 3.8.
- Other contributors: see `git log`.

tmux itself is written by Nicholas Marriott and the tmux contributors.

See [AGENTS.md](AGENTS.md) for the rules of this code base, for people and for
coding agents.
