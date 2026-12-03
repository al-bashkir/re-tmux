#!/bin/sh

# The formats pane_x, pane_y and pane_z give the position of a pane in the
# window and its place in the stacking order: a tiled pane is above no
# floating pane, so its z is 1 when no pane floats. list-panes -O z sorts by
# it. The text of list-panes has the position only for a floating pane.

PATH=/bin:/usr/bin
TERM=screen

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
TMUX="$TEST_TMUX -f/dev/null -Ltest"
$TMUX kill-server 2>/dev/null

fail() { echo "$1"; $TMUX kill-server 2>/dev/null; exit 1; }

$TMUX new -d -x80 -y24 'sleep 100' || exit 1
$TMUX set -g status off || exit 1
$TMUX split-window -d -h 'sleep 100' || exit 1
$TMUX split-window -d -v -t %1 'sleep 100' || exit 1

# %0 is on the left, %1 at the top right and %2 below it.
got=$($TMUX list-panes -F '#{pane_id}:#{pane_x},#{pane_y},#{pane_z}' | tr '\n' ' ')
want='%0:0,0,1 %1:41,0,1 %2:41,13,1 '
[ "$got" = "$want" ] || fail "positions are '$got', not '$want'"

# All have the same z, so the order is the order of the window.
got=$($TMUX list-panes -O z -F '#{pane_id}' | tr '\n' ' ')
[ "$got" = '%0 %1 %2 ' ] || fail "-O z is '$got'"

# A tiled pane has no position in the text.
got=$($TMUX list-panes | head -1)
case "$got" in
'0: [40x24] [history'*) ;;
*) fail "list-panes: '$got'" ;;
esac

$TMUX kill-server 2>/dev/null
exit 0
