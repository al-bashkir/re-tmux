#!/bin/sh

# The cells outside the window are not a border, so they are drawn with the
# default line style whatever pane-border-lines is (tmux 9d583cad5a): with
# "simple" they are still the bullet and not a ".".

PATH=/bin:/usr/bin
TERM=screen

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
TMUX="$TEST_TMUX -f/dev/null -Ltest"
TMUX2="${OUTER_TMUX:-$TEST_TMUX} -f/dev/null -Ltest2"
$TMUX kill-server 2>/dev/null
$TMUX2 kill-server 2>/dev/null

fail() { echo "$1"; $TMUX kill-server 2>/dev/null; $TMUX2 kill-server 2>/dev/null; exit 1; }

# The window is 20x5 and the client 30x8, so the rows under the window and the
# columns at its right are outside it.
$TMUX new -d -x20 -y5 cat || exit 1
$TMUX set -g status off || exit 1
$TMUX set -g window-size manual || exit 1
$TMUX resize-window -x20 -y5 || exit 1
$TMUX set -g pane-border-lines simple || exit 1
$TMUX2 new -d -x30 -y8 "env TERM=xterm-256color $TMUX attach" || exit 1
sleep 1

# The last row is all outside.
got=$($TMUX2 capture-pane -p | tail -n 1)
want=$(printf '%s' '······························')
[ "$got" = "$want" ] || fail "outside row: '$got'"

$TMUX kill-server 2>/dev/null
$TMUX2 kill-server 2>/dev/null
exit 0
