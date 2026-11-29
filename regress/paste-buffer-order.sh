#!/bin/sh

# The newest buffer is the top: show-buffer uses it and list-buffers
# lists it first.

PATH=/bin:/usr/bin
TERM=screen

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
TMUX="$TEST_TMUX -Ltest"
$TMUX kill-server 2>/dev/null

$TMUX -f/dev/null new -d || exit 1
$TMUX set-buffer first || exit 1
$TMUX set-buffer second || exit 1
$TMUX set-buffer -b named third || exit 1

[ "$($TMUX show-buffer)" = "second" ] || exit 1
[ "$($TMUX lsb -F '#{buffer_name}' | tr '\n' ' ')" = "named buffer1 buffer0 " ] || exit 1

$TMUX kill-server 2>/dev/null
exit 0
