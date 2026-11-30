#!/bin/sh

# A pane that writes under floating panes (made with new-pane) when it is not
# at column 0 of the window: the visible ranges are taken in window columns, so
# a line is cut at the right cells.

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

GO=$(mktemp -u)
trap "rm -f $GO" 0 1 15

# The pane behind (20x10 at column 15, row 5) writes 20 a on its row 4
# (1-based), which is the screen row 9 (1-based). The front pane (20x10 at
# column 5, row 3, showing B on 10 lines) is made last, so it is in front.
# The front pane covers the columns 4 to 25 (0-based) with its border, so what
# is left of the pane behind is its text from column 26 to 34, then its right
# border at column 35.
ROW=$(printf '%020d' 0 | tr 0 a)
$TMUX new -d -x80 -y24 -s main "sleep 100" || exit 1
$TMUX set -g status off || exit 1
float 20 10 15 5 sh -c 'while [ ! -f "$1" ]; do sleep 0.1; done; printf "\033[4;1H%s" "$2"; sleep 100' sh $GO $ROW || fail "new-pane 1"
float 20 10 5 3 "yes BBBBBBBBBBBBBBBBBBBB | head -n 10; sleep 100" || fail "new-pane 2"
$TMUX select-pane -t 0
$TMUX2 new -d -x80 -y24 -s a "env TERM=xterm-256color $TMUX attach" || exit 1
sleep 1
touch $GO

# Look at the screen as soon as the text is there.
i=0
while [ $i -lt 50 ]; do
	$TMUX2 capture-pane -p -t a | sed -n 9p | grep -q a && break
	sleep 0.1
	i=$((i + 1))
done

# Bytes: 4 blanks, the border of the front pane (3 bytes), its 20 B, its right
# border, the 9 visible a, the right border of the pane behind.
line=$($TMUX2 capture-pane -p -t a | sed -n 9p)
want=$(printf '    \342\224\202BBBBBBBBBBBBBBBBBBBB\342\224\202aaaaaaaaa\342\224\202')
[ "$line" = "$want" ] || { $TMUX2 capture-pane -p -t a; fail "row 9 is '$line', not '$want'"; }

$TMUX kill-server 2>/dev/null
$TMUX2 kill-server 2>/dev/null
exit 0
