#!/bin/sh

# Output a command writes just before it exits must reach the pane: the pane
# is not closed while its pty still has unread bytes (FIONREAD).

PATH=/bin:/usr/bin
TERM=screen

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
TMUX="$TEST_TMUX -Ltest"
$TMUX kill-server 2>/dev/null

$TMUX -f/dev/null \
	set -g remain-on-exit on \; \
	set -g history-limit 100000 \; \
	new -d -x80 -y24 -- seq 1 30000 || exit 1
sleep 3
last=$($TMUX capturep -pS- | grep -x '[0-9][0-9]*' | tail -1)
$TMUX kill-server 2>/dev/null

[ "$last" = 30000 ] || { echo "last line: $last"; exit 1; }
exit 0
