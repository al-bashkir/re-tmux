#!/bin/sh

# display-panes writes the size of a tiled pane in the visible cells only: a
# floating pane (made with new-pane) hides a part of the text.

PATH=/bin:/usr/bin
TERM=screen

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
TMUX="$TEST_TMUX -f/dev/null -Ltest"
TMUX2="${OUTER_TMUX:-$TEST_TMUX} -f/dev/null -Ltest2"
$TMUX kill-server 2>/dev/null
$TMUX2 kill-server 2>/dev/null

fail() { echo "$1"; $TMUX kill-server 2>/dev/null; $TMUX2 kill-server 2>/dev/null; exit 1; }

# The tiled pane (80x24) shows its size, 80x24, in the top right corner, at the
# columns 76 to 80 (1-based). The floating pane is 14x3 at column 63, row 1
# (1-based): with its borders it covers the columns 62 to 77, so the cells of
# "80" are hidden and "x24" is the visible part. (The cell of a floating pane
# has no border inside it here; in tmux 3.8 it has, and display-panes is a
# mode there, so the script is for this build only.)
$TMUX new -d -x80 -y24 -s main 'sleep 100' || exit 1
$TMUX set -g status off || exit 1
# -x and -y are the size with the border and -X -Y the position of the border:
# a pane of 14x3 at column 62 (0-based) and row 0 is 16x5 at 61, -1.
$TMUX new-pane -d -x 16 -y 5 -X 61 -Y -1 "sleep 100" || fail "new-pane"
$TMUX2 new -d -x80 -y24 -s a "env TERM=xterm-256color $TMUX attach" || exit 1
sleep 1
$TMUX display-panes -b -d 0 || fail "display-panes"
sleep 1

line=$($TMUX2 capture-pane -p -t a | sed -n 1p)
want="$(printf '%61s\342\224\202%14s\342\224\202x24' '' '')"
[ "$line" = "$want" ] || { $TMUX2 capture-pane -p -t a; fail "row 1 is '$line', not '$want'"; }

$TMUX kill-server 2>/dev/null
$TMUX2 kill-server 2>/dev/null
exit 0
