#!/bin/sh

# The big digits of the clock are cells that are spaces with the colour of the
# clock as the background. They show on the screen of the client: a cell is not
# empty unless it has the same background as the cell before it.

PATH=/bin:/usr/bin
TERM=screen

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
TMUX="$TEST_TMUX -f/dev/null -Ltest"
TMUX2="${OUTER_TMUX:-$TEST_TMUX} -f/dev/null -Ltest2"
$TMUX kill-server 2>/dev/null
$TMUX2 kill-server 2>/dev/null

fail() { echo "$1"; $TMUX kill-server 2>/dev/null; $TMUX2 kill-server 2>/dev/null; exit 1; }

$TMUX new -d -x60 -y12 'sleep 100' || exit 1
$TMUX set -g status off
$TMUX set -w clock-mode-colour red
$TMUX clock-mode
$TMUX2 new -d -x60 -y12 "env TERM=xterm-256color $TMUX attach" || exit 1
sleep 1

# A digit is 5x5 cells of the colour, so there are cells with the red background
# on the screen of the client (the screen of the second server has it as the
# text attributes).
n=$($TMUX2 capture-pane -pe | grep -c '41m')
[ "$n" -ge 5 ] || fail "lines with the red background: $n"

$TMUX2 kill-server 2>/dev/null
$TMUX kill-server 2>/dev/null
exit 0
