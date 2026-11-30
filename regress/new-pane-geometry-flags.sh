#!/bin/sh

# new-pane takes -x width, -y height, -X x-position and -Y y-position (and -L)
# for a floating pane. Before tmux 3.8 floating panes are turned off, so the
# flags are read and the pane is made as a normal one; the script checks only
# that the flags are accepted and a pane is made. split-window does not take
# them.

PATH=/bin:/usr/bin
TERM=screen

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
TMUX="$TEST_TMUX -f/dev/null -Ltest"
$TMUX kill-server 2>/dev/null

fail() { echo "$1"; $TMUX kill-server 2>/dev/null; exit 1; }

$TMUX new -d -x80 -y24 'sleep 100' || exit 1
$TMUX set -g status off || exit 1

$TMUX new-pane -d -x 20 -y 5 -X 3 -Y 2 'sleep 100' || fail "new-pane -x -y -X -Y"
[ "$($TMUX list-panes | wc -l)" = 2 ] || fail "no pane for -x -y -X -Y"
$TMUX new-pane -d -x 50% -y 50% -L 'sleep 100' || fail "new-pane -x 50% -y 50% -L"
[ "$($TMUX list-panes | wc -l)" = 3 ] || fail "no pane for -x 50% -y 50% -L"

$TMUX split-window -d -x 20 'sleep 100' 2>/dev/null && fail "split-window -x"

$TMUX kill-server 2>/dev/null
exit 0
