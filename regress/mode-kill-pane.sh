#!/bin/sh

# choose-tree, choose-client, choose-buffer and customize-mode take -k: when
# the mode exits, the pane that held it is killed. Without -k the pane stays.

PATH=/bin:/usr/bin
TERM=screen

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
TMUX="$TEST_TMUX -f/dev/null -Ltest"
TMUX2="${OUTER_TMUX:-$TEST_TMUX} -f/dev/null -Ltest2"
$TMUX kill-server 2>/dev/null
$TMUX2 kill-server 2>/dev/null

fail() { echo "$1"; $TMUX kill-server 2>/dev/null; $TMUX2 kill-server 2>/dev/null; exit 1; }

# mk: a new window with two panes; sets id to the second pane and w to the window.
mk() {
	w=$($TMUX neww -d -P -F '#{window_id}' cat) || fail "neww failed"
	id=$($TMUX splitw -d -P -F '#{pane_id}' -t "$w" cat) || fail "splitw failed"
}

$TMUX new -d -x80 -y50 cat || exit 1
$TMUX set-buffer text || exit 1
$TMUX2 new -d -x80 -y50 "env TERM=xterm-256color $TMUX attach" || exit 1
sleep 1

# Without -k the pane stays.
mk
$TMUX choose-tree -t "$id" || exit 1
$TMUX send-keys -t "$id" q
sleep 1
[ "$($TMUX list-panes -t "$w" | wc -l)" = 2 ] || fail "pane killed without -k"

for c in choose-tree choose-client choose-buffer customize-mode; do
	mk
	$TMUX $c -k -t "$id" || fail "$c -k failed"
	[ "$($TMUX display-message -p -t "$id" '#{pane_mode}')" != "" ] ||
		fail "$c -k: no mode"
	$TMUX send-keys -t "$id" q
	sleep 1
	$TMUX list-panes -t "$w" -F '#{pane_id}' | grep -q "^$id\$" &&
		fail "$c -k: pane $id not killed"
done

# Killing a pane that is in such a mode kills it once (no second kill).
mk
$TMUX choose-tree -k -t "$id" || exit 1
$TMUX kill-pane -t "$id" || fail "kill-pane of a pane in a -k mode failed"
$TMUX list-panes -t "$w" -F '#{pane_id}' | grep -q "^$id\$" && fail "pane $id not killed"
[ "$($TMUX list-panes -t "$w" | wc -l)" = 1 ] || fail "wrong pane count after kill-pane"

# The last pane of a window: the window goes with it.
w=$($TMUX neww -d -P -F '#{window_id}' cat) || exit 1
id=$($TMUX list-panes -t "$w" -F '#{pane_id}')
$TMUX choose-tree -k -t "$id" || exit 1
$TMUX send-keys -t "$id" q
sleep 1
$TMUX list-windows -F '#{window_id}' | grep -q "^$w\$" && fail "window not killed with the last pane"

$TMUX kill-server 2>/dev/null
$TMUX2 kill-server 2>/dev/null
exit 0
