#!/bin/sh

# select-layout with a nested tiled layout must not mark any pane as floating.

PATH=/bin:/usr/bin
TERM=screen

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
TMUX="$TEST_TMUX -f/dev/null -Ltest"
$TMUX kill-server 2>/dev/null

fail() { echo "$1"; $TMUX kill-server 2>/dev/null; exit 1; }

$TMUX new -d -x80 -y24 'sleep 100' || exit 1
$TMUX set -g status off || exit 1
$TMUX split-window -d 'sleep 100' || exit 1
$TMUX split-window -d -h 'sleep 100' || exit 1

for l in even-horizontal even-vertical main-vertical tiled; do
	$TMUX select-layout $l || fail "select-layout $l"
	# Take the dump back through select-layout, as a client restoring a layout.
	$TMUX select-layout "$($TMUX display -p '#{window_layout}')" || fail "restore $l"
	got=$($TMUX list-panes -F '#{pane_floating_flag}' | tr -d '\n')
	[ "$got" = 000 ] || fail "$l: floating flags $got"
done

$TMUX kill-server 2>/dev/null
exit 0
