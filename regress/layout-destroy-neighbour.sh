#!/bin/sh
# Fails on tmux 3.8 on purpose: the space of a closed pane goes to the next pane there.

. ./regress-common.inc

# When a tiled pane is closed, its space goes to the previous tiled cell, or to
# the next one for the first cell (layout_cell_get_neighbour). A floating pane
# in the window is never a neighbour.

PATH=/bin:/usr/bin
TERM=screen

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
TMUX="$TEST_TMUX -f/dev/null -Ltest"
$TMUX kill-server 2>/dev/null

fail() { echo "$1"; $TMUX kill-server 2>/dev/null; exit 1; }

check() {
	got=$($TMUX list-panes -F '#{pane_id}:#{pane_width}x#{pane_height}' | tr '\n' ' ')
	[ "$got" = "$1 " ] || fail "$2: got '$got', want '$1'"
}

# Three panes side by side: closing the middle one gives the space to the left.
$TMUX new -d -x80 -y24 'sleep 100' || exit 1
$TMUX set -g status off || exit 1
$TMUX split-window -h -t %0 'sleep 100' || fail "split 1"
$TMUX split-window -h -t %1 'sleep 100' || fail "split 2"
check '%0:40x24 %1:19x24 %2:19x24' "three panes"
$TMUX kill-pane -t %1 || fail "kill middle"
check '%0:60x24 %2:19x24' "middle closed"
stop_server $TMUX
sleep 1

# Closing the last one gives it to the previous one.
$TMUX new -d -x80 -y24 'sleep 100' || exit 1
$TMUX set -g status off || exit 1
$TMUX split-window -h -t %0 'sleep 100' || fail "split 3"
$TMUX split-window -h -t %1 'sleep 100' || fail "split 4"
$TMUX kill-pane -t %2 || fail "kill last"
check '%0:40x24 %1:39x24' "last closed"
stop_server $TMUX
sleep 1

# The same with a floating pane after the tiled ones: it gets no space.
$TMUX new -d -x80 -y24 'sleep 100' || exit 1
$TMUX set -g status off || exit 1
$TMUX split-window -v -t %0 'sleep 100' || fail "split 5"
$TMUX split-window -v -t %1 'sleep 100' || fail "split 6"
$TMUX new-pane -x 20 -y 5 'sleep 100' || fail "new-pane"
$TMUX kill-pane -t %1 || fail "kill middle with floating"
want=$($TMUX list-panes -F '#{pane_id}:#{pane_width}x#{pane_height}' -f '#{!=:#{pane_id},%3}' | tr '\n' ' ')
[ "$want" = '%0:80x18 %2:80x5 ' ] || fail "floating case: got '$want'"

$TMUX kill-server 2>/dev/null
exit 0
