# Tests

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

## RETMUX_TEST_SYSROOT

This environment variable is for tests only. The server reads it once, when it
starts. Its value is a directory that retmux puts in front of the Linux paths
under `/proc` and `/sys` that the data segments of the status bar read
(`/proc/stat`, `/proc/meminfo`, `/sys/class/power_supply` and so on). With it a
regress script gives fixed battery, CPU, memory, uptime, temperature and network
values. It does not apply to `tmux-ram-usage` (that segment always reads the
real `/proc`), to `network-vpn` (it asks the system for the addresses), or to
the words of one client (`cwd`, `attached-clients`, `synchronize-panes`,
`ssh-session`, `continuum`). If it is not set, retmux uses the real paths. See `regress/bar-data.sh`.

## RETMUX_TEST_BAR_TIDY

This environment variable is for tests only. The server reads it once, when it
starts. Its value is a number of seconds. It replaces the 60 seconds after which
retmux removes a command segment of the status bar that no bar showed, and
stops its process (see "Your own segments" in [bar.md](bar.md)). With it a
regress script does not wait for a minute. A value that is not a number is
ignored. If it is not set, retmux uses 60 seconds. See `regress/bar-plugin.sh`.
