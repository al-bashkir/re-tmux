#!/bin/sh

# Selecting a floating pane that is behind another one brings it to the front,
# and the client draws it in front (tmux dd02989e, window_redraw_active_switch
# invalidates the cached scene; 95afd7549c caches the cells of the window and
# draws it from that scene). The text of the pane that was behind must show in
# the area where the two panes overlap.

PATH=/bin:/usr/bin
TERM=screen

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
TMUX="$TEST_TMUX -f/dev/null -Ltest"
TMUX2="${OUTER_TMUX:-$TEST_TMUX} -f/dev/null -Ltest2"
PROBE="$TEST_TMUX -f/dev/null -Ltest3"
$TMUX kill-server 2>/dev/null
$TMUX2 kill-server 2>/dev/null
$PROBE kill-server 2>/dev/null

fail() { echo "$1"; $TMUX kill-server 2>/dev/null; $TMUX2 kill-server 2>/dev/null; exit 1; }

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

# Pane %1 is 20x8 at column 5, row 3 and shows A. Pane %2 is made after it, so
# it is in front, 20x8 at column 15, row 5, and shows B. The first row of the
# overlap is row 6 (0-based): 1-based row 7.
$TMUX new -d -x80 -y24 -s main 'sleep 100' || exit 1
$TMUX set -g status off || exit 1
float 20 8 5 3 "yes AAAAAAAAAAAAAAAAAAAA | head -n 8; sleep 100" || fail "new-pane 1"
float 20 8 15 5 "yes BBBBBBBBBBBBBBBBBBBB | head -n 8; sleep 100" || fail "new-pane 2"
$TMUX2 new -d -x80 -y24 -s a "env TERM=xterm-256color $TMUX attach" || exit 1
sleep 1

# In front: pane B covers the right part of pane A, from its border at column 14.
want=$(printf '    \342\224\202AAAAAAAAA\342\224\202%s\342\224\202' BBBBBBBBBBBBBBBBBBBB)
line=$($TMUX2 capture-pane -p -t a | sed -n 7p)
[ "$line" = "$want" ] || { $TMUX2 capture-pane -p -t a; fail "before: row 7 is '$line', not '$want'"; }

# Select pane A: it moves to the front and covers the left part of pane B.
$TMUX select-pane -t %1 || fail "select-pane"
sleep 1
want=$(printf '    \342\224\202%s\342\224\202BBBBBBBBB\342\224\202' AAAAAAAAAAAAAAAAAAAA)
line=$($TMUX2 capture-pane -p -t a | sed -n 7p)
[ "$line" = "$want" ] || { $TMUX2 capture-pane -p -t a; fail "after: row 7 is '$line', not '$want'"; }

$TMUX kill-server 2>/dev/null
$TMUX2 kill-server 2>/dev/null
exit 0
