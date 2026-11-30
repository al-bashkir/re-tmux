#!/bin/sh

# The format buffer_full is all the data of a buffer, buffer_sample is cut.

PATH=/bin:/usr/bin
TERM=screen

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
TMUX="$TEST_TMUX -f/dev/null -Ltest"
$TMUX kill-server 2>/dev/null

$TMUX new -d || exit 1
long=$(printf '0123456789%.0s' 1 2 3 4 5 6 7 8 9 10 11 12 13 14 15 16 17 18 19 20 21 22 23 24 25 26 27 28 29 30)
$TMUX set-buffer -b long "$long" || exit 1

got=$($TMUX list-buffers -F '#{buffer_full}')
[ "$got" = "$long" ] || { echo "full: $got"; exit 1; }
got=$($TMUX list-buffers -F '#{buffer_sample}')
[ "$got" != "$long" ] || { echo "sample not cut: $got"; exit 1; }

# Nothing without a buffer.
[ -z "$($TMUX display -p '#{buffer_full}')" ] || { echo "no buffer"; exit 1; }

$TMUX kill-server 2>/dev/null
exit 0
