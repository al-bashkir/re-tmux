#!/bin/sh

# A client that is not inside a pane uses the most recently active
# session, not the session of the newest pane.

PATH=/bin:/usr/bin
TERM=screen

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
TMUX="$TEST_TMUX -Ltest"
$TMUX kill-server 2>/dev/null

unset TMUX_PANE
$TMUX -f/dev/null new -d -s a || exit 1
sleep 1
$TMUX new -d -s b || exit 1
$TMUX neww -d -t a || exit 1
[ "$($TMUX display -p '#{session_name}')" = "b" ] || exit 1

$TMUX kill-server 2>/dev/null
exit 0
