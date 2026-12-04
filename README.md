<section class="warning">

> [!WARNING]
> This project is alpha quality. Most of the code is still unsafe Rust,
> ported from C. Don't use it for work you can't lose.
>
> THE SOFTWARE IS PROVIDED "AS IS" AND THE AUTHOR DISCLAIMS ALL WARRANTIES
> WITH REGARD TO THIS SOFTWARE INCLUDING ALL IMPLIED WARRANTIES OF
> MERCHANTABILITY AND FITNESS. IN NO EVENT SHALL THE AUTHOR BE LIABLE FOR
> ANY SPECIAL, DIRECT, INDIRECT, OR CONSEQUENTIAL DAMAGES OR ANY DAMAGES
> WHATSOEVER RESULTING FROM LOSS OF MIND, USE, DATA OR PROFITS, WHETHER
> IN AN ACTION OF CONTRACT, NEGLIGENCE OR OTHER TORTIOUS ACTION, ARISING
> OUT OF OR IN CONNECTION WITH THE USE OR PERFORMANCE OF THIS SOFTWARE.

</section>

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
- A few differences from tmux 3.8 are on purpose (for example extra checks for
  read-only clients). The
  [comparison report](docs/retmux-vs-tmux-report.html) lists them, and the
  results of the test suites.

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
