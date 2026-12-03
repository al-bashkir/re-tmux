#!/bin/sh

# The cursor of a command prompt is on the prompt line when message-line is
# not 0, and the line is limited to the lines of the status.

PATH=/bin:/usr/bin
TERM=screen

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
TMUX="$TEST_TMUX -f/dev/null -Ltest"
TMUX2="$TEST_TMUX -f/dev/null -Ltest2"
$TMUX kill-server 2>/dev/null
$TMUX2 kill-server 2>/dev/null

fail() { echo "$1"; $TMUX kill-server 2>/dev/null; $TMUX2 kill-server 2>/dev/null; exit 1; }

$TMUX2 new -d -x40 -y10 'sleep 100' || exit 1
$TMUX2 set -g status 2 || exit 1
$TMUX new -d -x40 -y10 "env TERM=xterm-256color $TEST_TMUX -f/dev/null -Ltest2 attach" || exit 1
sleep 1
c=$($TMUX2 list-clients -F '#{client_name}')

# Row of the cursor of the outer pane, which is the cursor of the client.
row() { $TMUX display -p -t0:0.0 '#{cursor_y}'; }

# Check the cursor row for a status position and a message-line.
check() {
	$TMUX2 set -g status-position $1 || fail "set"
	$TMUX2 set -g message-line $2 || fail "set"
	$TMUX2 command-prompt -b -t "$c" -p 'x:' || fail "prompt"
	sleep 1
	r=$(row)
	[ "$r" = "$3" ] || fail "$1, message-line $2: cursor at row '$r', want $3"
	$TMUX send-keys -t0:0.0 Escape
	sleep 1
}

# The status has two lines. A message-line of 2 is limited to the second line.
check top 0 0
check top 1 1
check top 2 1
check bottom 0 8
check bottom 1 9
check bottom 2 9

$TMUX kill-server 2>/dev/null
$TMUX2 kill-server 2>/dev/null
exit 0
