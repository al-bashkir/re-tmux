#!/bin/sh

# choose-tree kills the window (or the pane) that it is in: x y on its own
# line, and X y with its own window tagged before another window. The server
# must stay alive. Fails on tmux 3.8 on purpose: C frees the prompt, the mode
# data and the tree data inside the prompt callback and then uses them, so the
# server stops.

PATH=/bin:/usr/bin
TERM=screen
# Fill freed memory, so that a read after free is not silent.
MALLOC_PERTURB_=165
export MALLOC_PERTURB_

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
TMUX="$TEST_TMUX -f/dev/null -Ltest"
TMUX2="${OUTER_TMUX:-$TEST_TMUX} -f/dev/null -Ltest2"
$TMUX kill-server 2>/dev/null
$TMUX2 kill-server 2>/dev/null

fail() { echo "$1"; $TMUX kill-server 2>/dev/null; $TMUX2 kill-server 2>/dev/null; exit 1; }
alive() { $TMUX display -p alive >/dev/null 2>&1 || fail "server stopped: $1"; }

start() {
	$TMUX kill-server 2>/dev/null
	$TMUX2 kill-server 2>/dev/null
	$TMUX new -d -x80 -y24 -s s cat || exit 1
	$TMUX neww -d cat || exit 1
	$TMUX neww -d cat || exit 1
	$TMUX set -s escape-time 0 || exit 1
	$TMUX2 new -d -x80 -y25 "env TERM=xterm-256color $TMUX attach -t s:0" || exit 1
	sleep 1
}

# x y on the line of its own window: window 0 goes, the other two stay.
start
$TMUX choose-tree -t s:0.0 -w || exit 1
sleep 0.5
$TMUX2 send-keys x
sleep 0.5
$TMUX2 send-keys y
sleep 1
alive "x y on the own window"
[ "$($TMUX list-windows -t s -F '#{window_index}' | tr '\n' ' ')" = "1 2 " ] || fail "windows after x y: $($TMUX list-windows -t s -F '#{window_index}' | tr '\n' ' ')"

# The same for the pane of the tree when the window has two panes.
start
$TMUX splitw -d -t s:0 cat || exit 1
$TMUX choose-tree -t s:0.0 || exit 1
sleep 0.5
$TMUX2 send-keys x
sleep 0.5
$TMUX2 send-keys y
sleep 1
alive "x y on the own pane"
[ "$($TMUX list-panes -t s:0 -F '#{pane_id}' | tr '\n' ' ')" = "%3 " ] || fail "panes after x y: $($TMUX list-panes -t s:0 -F '#{pane_id}' | tr '\n' ' ')"

# The own window and another one tagged, X y: both windows go.
start
$TMUX choose-tree -t s:0.0 -w || exit 1
sleep 0.5
$TMUX2 send-keys t
sleep 0.2
$TMUX2 send-keys t
sleep 0.2
$TMUX2 send-keys X
sleep 0.5
$TMUX2 send-keys y
sleep 1
alive "X y on the own window"
n=$($TMUX list-windows -t s 2>&1 | wc -l)
[ "$n" -le 2 ] || fail "$n windows after X y"

$TMUX kill-server 2>/dev/null
$TMUX2 kill-server 2>/dev/null
[ -z "$(ls server-panic-*.txt 2>/dev/null)" ] || fail "a panic"
exit 0
