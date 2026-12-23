#!/bin/sh
# Fails on tmux 3.8 on purpose: 3.8 refuses send-keys of the command line when the client is read-only.

# A read-only client can use copy mode to look around, but not the copy
# commands. send-keys from the command line reaches the pane, also when the
# client that it names as default is read-only, but -K to that client does not.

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

# The command line client is not read-only: its keys go to the pane.
[ -z "$($TMUX send-keys x 2>&1)" ] || fail "send-keys refused"
# A key for the read-only client itself (-K) is refused.
client=$($TMUX list-clients -F '#{client_name}')
[ "$($TMUX send-keys -K -c "$client" x 2>&1)" = "client is read-only" ] ||
    fail "send-keys -K allowed"

# q leaves copy mode.
$TMUX2 send-keys q || exit 1
sleep 1
[ "$($TMUX display -p '#{pane_in_mode}')" = 0 ] || fail "still in copy mode"

$TMUX kill-server 2>/dev/null
$TMUX2 kill-server 2>/dev/null
exit 0
