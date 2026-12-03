#!/bin/sh

# capture-pane -M captures the screen of the mode of the pane (here the view
# mode with the output of a command) instead of the pane itself.

PATH=/bin:/usr/bin
TERM=screen

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
TMUX="$TEST_TMUX -f/dev/null -Ltest"
$TMUX kill-server 2>/dev/null
TMUX2="$TEST_TMUX -f/dev/null -Ltest2"
$TMUX2 kill-server 2>/dev/null

fail() { echo "$1"; $TMUX kill-server 2>/dev/null; $TMUX2 kill-server 2>/dev/null; exit 1; }

# The inner server has a key that runs a command with output, so the output
# goes to a view mode of the pane.
$TMUX2 new -d -x40 -y5 "echo PANETEXT; sleep 100" || exit 1
$TMUX2 bind -n F1 run-shell 'echo VIEWTEXT' || exit 1
$TMUX new -d -x40 -y5 "$TMUX2 attach" || exit 1
sleep 1
$TMUX send-keys F1
sleep 1
[ "$($TMUX2 display -p '#{pane_in_mode}')" = 1 ] || fail "no view mode"

$TMUX2 capture-pane -p -M | grep -q VIEWTEXT || fail "-M: no view text"
$TMUX2 capture-pane -p -M | grep -q PANETEXT && fail "-M: pane text"
$TMUX2 capture-pane -p | grep -q PANETEXT || fail "no -M: no pane text"
$TMUX2 capture-pane -p | grep -q VIEWTEXT && fail "no -M: view text"

# Without a mode -M gives the pane.
$TMUX2 send-keys -t:0 q
$TMUX2 copy-mode -q
$TMUX2 capture-pane -p -M | grep -q PANETEXT || fail "no mode: no pane text"

$TMUX kill-server 2>/dev/null
$TMUX2 kill-server 2>/dev/null
exit 0
