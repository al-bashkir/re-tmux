#!/bin/sh

# -V and #{version} give the tmux version retmux matches (3.8), so
# #{retmux_version} gives the retmux build version (the crate version), for
# bug reports. Fails on tmux 3.8 on purpose: the format is a retmux extra.

PATH=/bin:/usr/bin
TERM=screen

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
TMUX="$TEST_TMUX -f/dev/null -Ltest"
$TMUX kill-server 2>/dev/null

$TMUX new -d 'sleep 100' || exit 1
got=$($TMUX display -p '#{retmux_version}')
$TMUX kill-server 2>/dev/null

case "$got" in
[0-9]*.[0-9]*.[0-9]*) ;;
*) echo "#{retmux_version}: got '$got', want a version"; exit 1 ;;
esac
# In the source tree, it is the version in Cargo.toml.
if [ -f ../Cargo.toml ]; then
	want=$(sed -n 's/^version *= *"\(.*\)"/\1/p' ../Cargo.toml | head -n 1)
	[ "$got" = "$want" ] || { echo "#{retmux_version}: got '$got', want '$want'"; exit 1; }
fi
exit 0
