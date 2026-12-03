#!/bin/sh

# A new floating pane is drawn at once on a client that shows the window, with
# its border, even if the pane writes nothing.

PATH=/bin:/usr/bin
TERM=screen

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
TMUX="$TEST_TMUX -f/dev/null -Ltest"
TMUX2="${OUTER_TMUX:-$TEST_TMUX} -f/dev/null -Ltest2"
$TMUX kill-server 2>/dev/null
$TMUX2 kill-server 2>/dev/null

fail() { echo "$1"; $TMUX kill-server 2>/dev/null; $TMUX2 kill-server 2>/dev/null; exit 1; }

$TMUX new -d -x40 -y10 'sleep 100' || exit 1
$TMUX set -g status off || exit 1
$TMUX2 new -d -x40 -y10 "env TERM=xterm-256color $TMUX attach" || exit 1
sleep 1
$TMUX2 capture-pane -p | grep -q '┌' && fail "a border before the new pane"

$TMUX new-pane -d -x 10 -y 3 -X 5 -Y 4 'sleep 100' || fail "new-pane"
sleep 1
$TMUX2 capture-pane -p | grep -q '┌' || { $TMUX2 capture-pane -p; fail "no border of the new pane"; }

$TMUX kill-server 2>/dev/null
$TMUX2 kill-server 2>/dev/null
exit 0
