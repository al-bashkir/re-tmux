#!/bin/sh

# A tiled pane that writes text under a floating pane (made with new-pane)
# must not draw it over the floating pane: only the cells that are visible are
# written.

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

# The tiled pane (pane 0) fills the window; the floating pane is 20x10 at
# column 5, row 3 and shows F on 9 lines. With its border it covers the
# columns 4 to 25 (0-based). Pane 0 writes 79 A on row 6 (1-based) and a Z at
# the start of row 7.
ROW=$(printf '%079d' 0 | tr 0 A)
$TMUX new -d -x80 -y24 -s main sh -c 'while [ ! -f "$1" ]; do sleep 0.1; done; printf "\033[6;1H%s\033[7;1HZ" "$2"; sleep 100' sh $GO $ROW || exit 1
$TMUX set -g status off || exit 1
float 20 10 5 3 "yes FFFFFFFFFFFFFFFFFFFF | head -n 9; sleep 100" || fail "new-pane"
$TMUX select-pane -t 0
$TMUX2 new -d -x80 -y24 -s a "env TERM=xterm-256color $TMUX attach" || exit 1
sleep 1
touch $GO

# Look at the screen as soon as the last character is there.
i=0
while [ $i -lt 50 ]; do
	$TMUX2 capture-pane -p -t a | sed -n 7p | grep -q Z && break
	sleep 0.1
	i=$((i + 1))
done

line=$($TMUX2 capture-pane -p -t a | sed -n 6p)
want=$(printf 'AAAA\342\224\202FFFFFFFFFFFFFFFFFFFF\342\224\202%s' "$(printf '%053d' 0 | tr 0 A)")
[ "$line" = "$want" ] || { $TMUX2 capture-pane -p -t a; fail "row 6 is '$line', not '$want'"; }

$TMUX kill-server 2>/dev/null
$TMUX2 kill-server 2>/dev/null
exit 0
