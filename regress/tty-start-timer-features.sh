#!/bin/sh

# The start timer of a client terminal updates the terminal features only if
# the terminal has not answered any device attributes request. When it has, the
# features were updated by the answers and the timer must not write them again.

PATH=/bin:/usr/bin
TERM=screen

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
TMUX="$TEST_TMUX -Ltest"
TMUX2="${OUTER_TMUX:-$TEST_TMUX} -Ltest2"
$TMUX kill-server 2>/dev/null
$TMUX2 kill-server 2>/dev/null

OUT=$(mktemp)
trap "rm -f $OUT" 0 1 15

$TMUX -f/dev/null new -d -x40 -y10 || exit 1
# Enabling focus events is written by the features update.
$TMUX set -g focus-events on || exit 1
$TMUX2 -f/dev/null new -d -x80 -y24 "sleep 1; env TERM=xterm-256color $TMUX attach" || exit 1
# The outer tmux answers the device attributes requests of the client.
$TMUX2 pipe-pane -O "cat >$OUT" || exit 1

# The timer fires 5 seconds after the client started.
sleep 3
before=$(grep -ao '\[?1004h' "$OUT" | wc -l)
sleep 5
after=$(grep -ao '\[?1004h' "$OUT" | wc -l)

$TMUX kill-server 2>/dev/null
$TMUX2 kill-server 2>/dev/null
[ "$before" -gt 0 ] || { echo "no features update"; exit 1; }
[ "$before" -eq "$after" ] || { echo "features written again: $before then $after"; exit 1; }
exit 0
