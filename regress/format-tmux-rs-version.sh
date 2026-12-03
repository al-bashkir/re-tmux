#!/bin/sh

# -V and #{version} give the tmux version tmux-rs matches (3.8), so
# #{tmux_rs_version} gives the tmux-rs build version (the crate version), for
# bug reports. This format is a tmux-rs extra: tmux 3.8 has no such format.

PATH=/bin:/usr/bin
TERM=screen

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
TMUX="$TEST_TMUX -f/dev/null -Ltest"
$TMUX kill-server 2>/dev/null

want=$(sed -n 's/^version *= *"\(.*\)"/\1/p' ../Cargo.toml | head -n 1)
[ -n "$want" ] || { echo "no version in Cargo.toml"; exit 1; }

$TMUX new -d 'sleep 100' || exit 1
got=$($TMUX display -p '#{tmux_rs_version}')
$TMUX kill-server 2>/dev/null
[ "$got" = "$want" ] || { echo "#{tmux_rs_version}: got '$got', want '$want'"; exit 1; }
exit 0
