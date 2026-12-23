#!/bin/sh
# Fails on tmux 3.8 on purpose: @ and {current} are not a window there.

# @ and {current} as the window part of a target are the current window. Alone,
# they are the active pane of the client.

PATH=/bin:/usr/bin
TERM=screen

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
TMUX="$TEST_TMUX -LtestA$$ -f/dev/null"
trap '$TMUX kill-server 2>/dev/null' EXIT

check()
{
	got=$($TMUX list-panes -t "$1" -F '#{session_name}:#{window_index}' 2>&1)
	[ "$got" = "$2" ] || { echo "$1: got '$got', want '$2'" >&2; exit 1; }
}

$TMUX new-session -d -s a cat || exit 1
$TMUX new-window -t a:1 cat || exit 1
$TMUX new-window -d -t a:2 cat || exit 1

check a:@ a:1
check 'a:{current}' a:1
check a:@.0 a:1
# A window ID still works.
check @2 a:2
check a:@0 a:0

exit 0
