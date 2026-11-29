#!/bin/sh

# A new session group made with new-session -t NAME has one member. The
# new session must keep its window and the server must survive.

PATH=/bin:/usr/bin
TERM=screen

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
TMUX="$TEST_TMUX -Ltest"
$TMUX kill-server 2>/dev/null

$TMUX -f/dev/null new -d -s a || exit 1
$TMUX new -d -s b -t somegroup || exit 1
[ "$($TMUX lsw -t b -F '#{window_index}')" = "0" ] || exit 1
[ "$($TMUX display -p -t b '#{session_group}')" = "somegroup" ] || exit 1

$TMUX kill-server 2>/dev/null
exit 0
