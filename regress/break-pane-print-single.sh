#!/bin/sh

# break-pane -P prints the new pane also when the window has only one pane
# (the window is moved instead of the pane).

PATH=/bin:/usr/bin
TERM=screen

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
TMUX="$TEST_TMUX -Ltest"
$TMUX kill-server 2>/dev/null

$TMUX -f/dev/null new -d -s a || exit 1
$TMUX neww -d -t a:5 || exit 1

out=$($TMUX break-pane -d -P -F '#{session_name}:#{window_index}.#{pane_index}' -s a:0.0)
[ "$out" = "a:1.0" ] || { echo "got '$out'"; exit 1; }
[ "$($TMUX lsw -t a -F '#{window_index}' | tr '\n' ' ')" = "1 5 " ] || exit 1

$TMUX kill-server 2>/dev/null
exit 0
