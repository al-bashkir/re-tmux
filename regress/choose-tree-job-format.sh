#!/bin/sh

# The format of choose-tree is expanded for each pane, window and session with
# the pane in the format tree, so a #() job that is the same for each line is
# run for each line, not once for all of them.

PATH=/bin:/usr/bin
TERM=screen

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
TMUX="$TEST_TMUX -f/dev/null -Ltest"
TMUX2="${OUTER_TMUX:-$TEST_TMUX} -f/dev/null -Ltest2"
$TMUX kill-server 2>/dev/null
$TMUX2 kill-server 2>/dev/null

fail() { echo "$1"; $TMUX kill-server 2>/dev/null; $TMUX2 kill-server 2>/dev/null; exit 1; }

$TMUX new -d -x80 -y24 cat || exit 1
$TMUX set -g status off || exit 1
$TMUX neww -d cat || exit 1
$TMUX2 new -d -x80 -y24 "env TERM=xterm-256color $TMUX attach" || exit 1
sleep 1

# The text is the nanoseconds of the time, between brackets. The first build of
# the tree starts the jobs, the next one (r reverses the sort) shows the output.
$TMUX choose-tree -w -N -F '[#(date +%N)]' || exit 1
sleep 1
$TMUX2 send-keys r
sleep 1
$TMUX2 send-keys r
sleep 1
w0=$($TMUX2 capture-pane -p | grep ' 0: \[' | tail -1 | grep -o '\[[0-9]*\]')
w1=$($TMUX2 capture-pane -p | grep ' 1: \[' | tail -1 | grep -o '\[[0-9]*\]')
[ -n "$w0" ] && [ -n "$w1" ] || fail "no value: $w0 $w1"
[ "$w0" != "$w1" ] || fail "same job for the windows: $w0 $w1"

$TMUX kill-server 2>/dev/null
$TMUX2 kill-server 2>/dev/null
exit 0
