#!/bin/sh

# WAYLAND_DISPLAY is in the default update-environment, so a client that
# attaches updates it in the session environment.

PATH=/bin:/usr/bin
TERM=screen

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
TMUX="$TEST_TMUX -f/dev/null -Ltest"
TMUX2="${OUTER_TMUX:-$TEST_TMUX} -f/dev/null -Ltest2"
$TMUX kill-server 2>/dev/null
$TMUX2 kill-server 2>/dev/null

fail() { echo "$1"; $TMUX kill-server 2>/dev/null; $TMUX2 kill-server 2>/dev/null; exit 1; }

$TMUX new -d -x40 -y10 || exit 1
$TMUX show -gv update-environment | grep -qx WAYLAND_DISPLAY || fail "not in update-environment"

$TMUX2 new -d -x40 -y10 "env TERM=xterm-256color WAYLAND_DISPLAY=wayland-test $TMUX attach" || exit 1
sleep 1
[ "$($TMUX show-environment WAYLAND_DISPLAY)" = "WAYLAND_DISPLAY=wayland-test" ] ||
	fail "environment: '$($TMUX show-environment WAYLAND_DISPLAY 2>&1)'"

$TMUX kill-server 2>/dev/null
$TMUX2 kill-server 2>/dev/null
exit 0
