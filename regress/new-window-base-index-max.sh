#!/bin/sh

# base-index INT_MAX makes new-window ask for index -1 - INT_MAX, which is
# INT_MIN; negating it must not overflow.

PATH=/bin:/usr/bin
TERM=screen

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
TMUX="$TEST_TMUX -Ltest"
$TMUX kill-server 2>/dev/null

$TMUX -f/dev/null new -d -s one || exit 1
$TMUX set -g base-index 2147483647 || exit 1
$TMUX neww -d -t one
[ "$($TMUX lsw -t one -F '#{window_index}' | tr '\n' ' ')" = "0 2147483647 " ] || exit 1

$TMUX kill-server 2>/dev/null
exit 0
