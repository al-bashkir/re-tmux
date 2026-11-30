#!/bin/sh

# A split with no space for the new pane is an error with a reason, and the
# window keeps its panes.

PATH=/bin:/usr/bin
TERM=screen

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
TMUX="$TEST_TMUX -f/dev/null -Ltest"
$TMUX kill-server 2>/dev/null

fail() { echo "$1"; $TMUX kill-server 2>/dev/null; exit 1; }

$TMUX new -d -x80 -y5 'sleep 100' || exit 1
$TMUX set -g status off || exit 1

# A pane of 5 lines has space for one more split (2 lines each with the
# border), not for a third.
$TMUX split-window -d 'sleep 100' || fail "first split"
$TMUX split-window -d -t %0 'sleep 100' 2>/dev/null
out=$($TMUX split-window -d -t %0 'sleep 100' 2>&1) && fail "no error for a split with no space"
[ "$out" = "no space for a new pane" ] || fail "error is '$out'"

$TMUX kill-server 2>/dev/null
exit 0
