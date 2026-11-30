#!/bin/sh

# new-window -a after the window at INT_MAX has no index to shuffle to; it
# must fail cleanly (as upstream master), not overflow.

PATH=/bin:/usr/bin
TERM=screen

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
TMUX="$TEST_TMUX -Ltest"
$TMUX kill-server 2>/dev/null

$TMUX -f/dev/null new -d -s a || exit 1
$TMUX neww -d -t a:2147483647 || exit 1
$TMUX neww -d -a -t a:2147483647 2>/dev/null
$TMUX has || exit 1
[ "$($TMUX lsw -t a -F '#{window_index}' | tr '\n' ' ')" = "0 2147483647 " ] || exit 1

$TMUX kill-server 2>/dev/null
exit 0
