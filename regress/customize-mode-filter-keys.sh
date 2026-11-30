#!/bin/sh

# customize-mode with a filter that does not match the key bindings (or does
# match some) ends and does not keep the server busy for ever.

PATH=/bin:/usr/bin
TERM=screen

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
TMUX="$TEST_TMUX -f/dev/null -Ltest"
$TMUX kill-server 2>/dev/null

$TMUX new -d -x80 -y24 'sleep 100' || exit 1
PID=$($TMUX display -p '#{pid}')

# A server that does not answer is stopped by its pid (kill-server would wait).
hung() {
	echo "$1"
	kill -KILL "$PID" 2>/dev/null
	exit 1
}

timeout 20 $TMUX customize-mode -f 0 || hung "customize-mode -f 0 did not end"
[ "$($TMUX display -p '#{pane_in_mode}')" = 1 ] || hung "not in customize mode"
$TMUX send-keys -X cancel 2>/dev/null
timeout 20 $TMUX customize-mode -Z -f '#{==:#{key},C-b}' || hung "customize-mode with a filter on the key did not end"
[ "$($TMUX display -p '#{pane_in_mode}')" = 1 ] || hung "not in customize mode (key filter)"

$TMUX kill-server 2>/dev/null
exit 0
