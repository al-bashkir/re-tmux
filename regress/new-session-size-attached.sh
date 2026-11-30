#!/bin/sh

# new-session -x and -y set the size of the new session even when another
# client is attached to a different session.

PATH=/bin:/usr/bin
TERM=screen

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
TMUX="$TEST_TMUX -f/dev/null -Ltest"
TMUX2="${OUTER_TMUX:-$TEST_TMUX} -f/dev/null -Ltest2"
$TMUX kill-server 2>/dev/null
$TMUX2 kill-server 2>/dev/null

$TMUX new -d -x80 -y24 -s a cat || exit 1
$TMUX2 new -d -x40 -y12 "env TERM=xterm-256color $TMUX attach" || exit 1
sleep 1

$TMUX new -d -s b -x 60 -y 20 cat || exit 1
got=$($TMUX display -p -t b '#{window_width}x#{window_height}')

$TMUX kill-server 2>/dev/null
$TMUX2 kill-server 2>/dev/null
[ "$got" = "60x20" ] || { echo "got: $got"; exit 1; }
exit 0
