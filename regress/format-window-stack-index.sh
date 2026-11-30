#!/bin/sh

# window_stack_index is 0 for a window that is not in the last-window
# stack, such as the current window.

PATH=/bin:/usr/bin
TERM=screen

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
TMUX="$TEST_TMUX -Ltest"
$TMUX kill-server 2>/dev/null

$TMUX -f/dev/null new -d || exit 1
$TMUX neww -d || exit 1
$TMUX select-window -t:1 || exit 1
[ "$($TMUX display -p -t:1 '#{window_stack_index}')" = "0" ] || exit 1
[ "$($TMUX display -p -t:0 '#{window_stack_index}')" = "1" ] || exit 1

$TMUX kill-server 2>/dev/null
exit 0
