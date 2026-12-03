#!/bin/sh

# display-popup -k: any key closes the popup once the command has exited.

PATH=/bin:/usr/bin
TERM=screen

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
TMUX="$TEST_TMUX -Ltest"
TMUX2="${OUTER_TMUX:-$TEST_TMUX} -Ltest2"
$TMUX kill-server 2>/dev/null
$TMUX2 kill-server 2>/dev/null

$TMUX -f/dev/null new -d -x80 -y24 || exit 1
$TMUX2 -f/dev/null new -d -x80 -y24 "env TERM=xterm-256color $TMUX attach" || exit 1
sleep 1

# display-popup waits for the popup to close, so run it in the background.
$TMUX display-popup -k -c "$($TMUX list-clients -F '#{client_name}')" "true" &
pid=$!
sleep 1
# The command has exited and the popup stays until a key is pressed.
kill -0 $pid 2>/dev/null || { echo "popup closed before a key"; exit 1; }
$TMUX2 send-keys x
sleep 1
if kill -0 $pid 2>/dev/null; then
	echo "popup did not close on a key"
	kill $pid
	$TMUX kill-server 2>/dev/null
	$TMUX2 kill-server 2>/dev/null
	exit 1
fi

$TMUX kill-server 2>/dev/null
$TMUX2 kill-server 2>/dev/null
exit 0
