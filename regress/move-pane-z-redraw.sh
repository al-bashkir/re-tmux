#!/bin/sh

# move-pane -P front brings a floating pane in front of the others, and the
# client draws it in front (tmux 377a8101 invalidates the cached redraw scene
# of 95afd7549c when the Z order changes).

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

want=$(printf '    \342\224\202AAAAAAAAA\342\224\202%s\342\224\202' BBBBBBBBBBBBBBBBBBBB)
line=$($TMUX2 capture-pane -p -t a | sed -n 7p)
[ "$line" = "$want" ] || { $TMUX2 capture-pane -p -t a; fail "before: row 7 is '$line', not '$want'"; }

# Move pane A to the front without selecting it.
$TMUX move-pane -t %1 -P front || fail "move-pane -P front"
sleep 1
want=$(printf '    \342\224\202%s\342\224\202BBBBBBBBB\342\224\202' AAAAAAAAAAAAAAAAAAAA)
line=$($TMUX2 capture-pane -p -t a | sed -n 7p)
[ "$line" = "$want" ] || { $TMUX2 capture-pane -p -t a; fail "front: row 7 is '$line', not '$want'"; }

# And to the back again.
$TMUX move-pane -t %1 -P back || fail "move-pane -P back"
sleep 1
want=$(printf '    \342\224\202AAAAAAAAA\342\224\202%s\342\224\202' BBBBBBBBBBBBBBBBBBBB)
line=$($TMUX2 capture-pane -p -t a | sed -n 7p)
[ "$line" = "$want" ] || { $TMUX2 capture-pane -p -t a; fail "back: row 7 is '$line', not '$want'"; }

$TMUX kill-server 2>/dev/null
$TMUX2 kill-server 2>/dev/null
exit 0
