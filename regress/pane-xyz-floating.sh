#!/bin/sh

# A floating pane (made with new-pane) has its position and place in the
# stacking order in the text of list-panes, the front pane has z 0, and a tiled
# pane is behind all the floating panes.

PATH=/bin:/usr/bin
TERM=screen

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
TMUX="$TEST_TMUX -f/dev/null -Ltest"
PROBE="$TEST_TMUX -f/dev/null -Ltest3"
$TMUX kill-server 2>/dev/null
$PROBE kill-server 2>/dev/null

fail() { echo "$1"; $TMUX kill-server 2>/dev/null; exit 1; }

# The cell of a floating pane has the border inside it in tmux 3.8 (b=1) and
# has not here (b=0): a probe pane tells which. float W H L T COMMAND makes a
# floating pane that is W by H at column L, row T inside its border.
$PROBE new -d -x80 -y24 'sleep 100' || exit 1
$PROBE new-pane -d -x 20 -y 10 -X 5 -Y 3 'sleep 100' || exit 1
b=0
[ "$($PROBE list-panes -F '#{pane_width}' | tail -n 1)" = 18 ] && b=1
$PROBE kill-server
float() {
	w=$1 h=$2 l=$3 t=$4
	shift 4
	$TMUX new-pane -d -x $((w + 2 * b)) -y $((h + 2 * b)) -X $((l - b)) -Y $((t - b)) "$@"
}

$TMUX new -d -x80 -y24 'sleep 100' || exit 1
$TMUX set -g status off || exit 1
float 10 5 30 8 'sleep 100' || fail "first new-pane"
float 20 10 5 3 'sleep 100' || fail "second new-pane"
ids=$($TMUX list-panes -F '#{pane_id}' | tr '\n' ' ')
set -- $ids
[ $# = 3 ] || fail "panes are '$ids'"
tiled=$1 back=$2 front=$3

got=$($TMUX list-panes -F '#{pane_id}:#{pane_x},#{pane_y},#{pane_z}' | tr '\n' ' ')
want="$tiled:0,0,3 $back:30,8,1 $front:5,3,0 "
[ "$got" = "$want" ] || fail "positions are '$got', not '$want'"

got=$($TMUX list-panes -O z -F '#{pane_id}' | tr '\n' ' ')
[ "$got" = "$front $back $tiled " ] || fail "-O z is '$got'"

got=$($TMUX list-panes | sed 's/\] \[history.*//' | tr '\n' ' ')
want='0: [80x24 1: [10x5 30,8,1 2: [20x10 5,3,0 '
[ "$got" = "$want" ] || fail "list-panes is '$got', not '$want'"

$TMUX kill-server 2>/dev/null
exit 0
