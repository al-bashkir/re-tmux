#!/bin/sh

. ./regress-common.inc

# The terminal feature "progressbar" lets the client pass the OSC 9;4 progress
# bar of the active pane to the outside terminal. Without the feature nothing
# is passed on. The outer server sees the sequence as its own pane's progress.

PATH=/bin:/usr/bin
TERM=screen

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
TMUX="$TEST_TMUX -Ltest"
TMUX2="${OUTER_TMUX:-$TEST_TMUX} -Ltest2"
$TMUX kill-server 2>/dev/null
$TMUX2 kill-server 2>/dev/null

fail() { echo "$1"; $TMUX kill-server 2>/dev/null; $TMUX2 kill-server 2>/dev/null; exit 1; }

# The feature exists and sets the capability.
$TMUX -f/dev/null new -d -x40 -y10 -- sh -c "printf '\\033]9;4;1;42\\033\\\\'; sleep 100" || exit 1
$TMUX set -s terminal-features 'xterm-256color:progressbar' || exit 1
$TMUX2 -f/dev/null new -d -x40 -y10 "env TERM=xterm-256color $TMUX -u attach" || exit 1
sleep 1
state=$($TMUX2 display -p '#{pane_pb_state} #{pane_pb_progress}')
[ "$state" = "normal 42" ] || fail "with feature: $state"

# The bar follows the active pane when it changes.
$TMUX split-window -- sh -c "printf '\\033]9;4;2;7\\033\\\\'; sleep 100" || exit 1
sleep 1
state=$($TMUX2 display -p '#{pane_pb_state} #{pane_pb_progress}')
[ "$state" = "error 7" ] || fail "after split: $state"
$TMUX select-pane -t:.0 || exit 1
sleep 1
state=$($TMUX2 display -p '#{pane_pb_state} #{pane_pb_progress}')
[ "$state" = "normal 42" ] || fail "after select-pane: $state"

# Without the feature the outside terminal gets nothing.
stop_server $TMUX2
stop_server $TMUX
$TMUX -f/dev/null new -d -x40 -y10 -- sh -c "printf '\\033]9;4;1;42\\033\\\\'; sleep 100" || exit 1
$TMUX2 -f/dev/null new -d -x40 -y10 "env TERM=xterm-256color $TMUX -u attach" || exit 1
sleep 1
state=$($TMUX2 display -p '#{pane_pb_state}')
[ "$state" = "hidden" ] || fail "without feature: $state"

$TMUX kill-server 2>/dev/null
$TMUX2 kill-server 2>/dev/null
exit 0
