#!/bin/sh

# With pane-border-status top or bottom, the tiled panes at the top or bottom
# of the window keep their status line when a floating pane exists: the
# floating pane (a child of the root layout, after the tiled panes) is not the
# bottom cell.

PATH=/bin:/usr/bin
TERM=screen

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
TMUX="$TEST_TMUX -f/dev/null -Ltest"
$TMUX kill-server 2>/dev/null

fail() { echo "$1"; $TMUX kill-server 2>/dev/null; exit 1; }

$TMUX new -d -x80 -y24 'sleep 100' || exit 1
$TMUX set -g status off || exit 1
$TMUX split-window -d 'sleep 100' || exit 1

heights() { $TMUX list-panes -F '#{pane_height}' | head -n 2 | tr '\n' ' '; }

for pos in top bottom; do
	$TMUX set -g pane-border-status $pos || fail "set $pos"
	before=$(heights)
	id=$($TMUX new-pane -d -P -F '#{pane_id}' -x 20 -y 6 -X 10 -Y 5 'sleep 100') || fail "new-pane"
	[ "$(heights)" = "$before" ] || fail "$pos: the tiled panes changed from '$before' to '$(heights)'"
	$TMUX kill-pane -t "$id" || fail "kill-pane"
	[ "$(heights)" = "$before" ] || fail "$pos: after kill-pane '$(heights)'"
done

$TMUX kill-server 2>/dev/null
exit 0
