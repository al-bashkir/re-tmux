# Status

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
  commands and sets no variables, `#()` in a format of a read-only client runs
  nothing, a key binding that names another client cannot send keys for a
  read-only client, and a key from a read-only client does not close a pane
  that `remain-on-exit key` keeps
  ([tmux/tmux#5958](https://github.com/tmux/tmux/issues/5958)). The
  [comparison report](retmux-vs-tmux-report.html) lists them, and the
  results of the test suites.
