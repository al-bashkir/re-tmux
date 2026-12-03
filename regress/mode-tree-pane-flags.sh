#!/bin/sh

# The default format of the panes in the tree mode has the flags of the pane
# (pane_flags): * for the active pane and - for the last one. The marked pane
# has no M after its command (the window has).

PATH=/bin:/usr/bin
TERM=screen

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
TMUX="$TEST_TMUX -f/dev/null -Ltest"
TMUX2="${OUTER_TMUX:-$TEST_TMUX} -f/dev/null -Ltest2"
$TMUX kill-server 2>/dev/null
$TMUX2 kill-server 2>/dev/null

fail() { echo "$1"; $TMUX kill-server 2>/dev/null; $TMUX2 kill-server 2>/dev/null; exit 1; }

$TMUX new -d -x80 -y24 -s s 'sleep 100' || exit 1
$TMUX set -g status off || exit 1
$TMUX split-window -d 'sleep 100' || exit 1
$TMUX select-pane -t 1 || exit 1
$TMUX select-pane -t 0 || exit 1
$TMUX select-pane -m -t 1 || exit 1
$TMUX2 new -d -x80 -y24 "env TERM=xterm-256color $TMUX attach" || exit 1
sleep 1
$TMUX choose-tree -t 0 || exit 1
sleep 0.5
# Expand the window to see its panes.
$TMUX2 send-keys M-+
sleep 0.5
out=$($TMUX2 capture-pane -p)

echo "$out" | grep -q '0: sleep\*:' || fail "no active pane with *: $out"
echo "$out" | grep -q '1: sleep-:' || fail "no last pane with -: $out"
echo "$out" | grep -q 'sleepM' && fail "marked pane has M: $out"

$TMUX kill-server 2>/dev/null
$TMUX2 kill-server 2>/dev/null
exit 0
