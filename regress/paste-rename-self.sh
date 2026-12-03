#!/bin/sh

# Renaming a buffer to its own name must keep the buffer, not free it.

PATH=/bin:/usr/bin
TERM=screen

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
TMUX="$TEST_TMUX -Ltest"
$TMUX kill-server 2>/dev/null

$TMUX -f/dev/null new -d || exit 1
$TMUX set-buffer -b a hello || exit 1
$TMUX set-buffer -b a -n a || exit 1
out=$($TMUX show-buffer -b a)
$TMUX has || exit 1
$TMUX kill-server 2>/dev/null
[ "$out" = "hello" ] || { echo "got: $out"; exit 1; }
exit 0
