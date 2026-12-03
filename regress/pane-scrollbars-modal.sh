#!/bin/sh

# With pane-scrollbars modal (and auto-hide) the scrollbar is drawn over the
# pane and the pane is not resized while it is in a mode (tmux c29b41e527 replaces
# the earlier modal behaviour that resized the pane). pane-scrollbars-timeout is
# the time in milliseconds before the scrollbar goes away again.

PATH=/bin:/usr/bin
TERM=screen

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
TMUX="$TEST_TMUX -Ltest"
$TMUX kill-server 2>/dev/null

fail() { echo "$1"; $TMUX kill-server 2>/dev/null; exit 1; }
geom() { $TMUX display -p -t "$1" '#{pane_width} #{pane_left}'; }

$TMUX -f/dev/null new -d -x40 -y10 cat || exit 1
[ "$($TMUX show -gwv pane-scrollbars-timeout)" = 500 ] || fail "timeout default is not 500"
$TMUX set -wg pane-scrollbars-timeout 0 || fail "timeout 0 is not valid"
$TMUX set -wg pane-scrollbars-timeout -1 2>/dev/null && fail "timeout -1 is valid"
$TMUX set -wg pane-scrollbars-timeout 500 || exit 1

for value in modal auto-hide; do
	$TMUX set -wg pane-scrollbars $value || fail "$value is not valid"
	[ "$($TMUX show -gwv pane-scrollbars)" = $value ] || fail "$value not set"
	[ "$(geom :.0)" = "40 0" ] || fail "$value: $(geom :.0)"
	$TMUX copy-mode || fail "copy-mode failed"
	[ "$(geom :.0)" = "40 0" ] || fail "$value in mode: $(geom :.0)"
	$TMUX send-keys -X cancel
	[ "$(geom :.0)" = "40 0" ] || fail "$value after mode: $(geom :.0)"
done

# A scrollbar that is always on still takes a column.
$TMUX set -wg pane-scrollbars on || fail "on is not valid"
[ "$(geom :.0)" = "39 0" ] || fail "on: $(geom :.0)"

$TMUX kill-server 2>/dev/null
exit 0
