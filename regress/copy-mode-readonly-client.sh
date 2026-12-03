#!/bin/sh

# A read-only client can use copy mode to look around, but not the copy
# commands, and still not send keys to the pane.

PATH=/bin:/usr/bin
TERM=screen

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
TMUX="$TEST_TMUX -Ltest"
TMUX2="${OUTER_TMUX:-$TEST_TMUX} -Ltest2"
$TMUX kill-server 2>/dev/null
$TMUX2 kill-server 2>/dev/null

$TMUX -f/dev/null new -d -x40 -y10 "seq 1 30; sleep 100" || exit 1
$TMUX set -g mode-keys vi || exit 1
$TMUX2 -f/dev/null new -d -x40 -y10 "env TERM=xterm-256color $TMUX -u attach -r" || exit 1
sleep 1

fail() {
	echo "$1"
	$TMUX kill-server 2>/dev/null
	$TMUX2 kill-server 2>/dev/null
	exit 1
}

# Prefix [ enters copy mode.
$TMUX2 send-keys C-b '[' || exit 1
sleep 1
[ "$($TMUX display -p '#{pane_in_mode}')" = 1 ] || fail "no copy mode"

# k moves the cursor up.
y0=$($TMUX display -p '#{copy_cursor_y}')
$TMUX2 send-keys k || exit 1
sleep 1
y1=$($TMUX display -p '#{copy_cursor_y}')
[ "$y1" = "$((y0 - 1))" ] || fail "cursor did not move: $y0 $y1"

# Space (begin-selection) is a copy command and does not work.
$TMUX2 send-keys Space || exit 1
sleep 1
[ "$($TMUX display -p '#{selection_active}')" = 0 ] || fail "selection started"

# send-keys to the pane is refused for the read-only client (its -X is not).
[ "$($TMUX send-keys x 2>&1)" = "client is read-only" ] || fail "send-keys allowed"

# q leaves copy mode.
$TMUX2 send-keys q || exit 1
sleep 1
[ "$($TMUX display -p '#{pane_in_mode}')" = 0 ] || fail "still in copy mode"

$TMUX kill-server 2>/dev/null
$TMUX2 kill-server 2>/dev/null
exit 0
