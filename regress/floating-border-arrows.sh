#!/bin/sh

# With pane-border-indicators "both", the arrows are drawn only on the border
# of the active floating pane when a floating pane is active, and a floating
# pane has none when a tiled pane is active.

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

# draw PANE: the screen of the client, in the outer server, with the pane
# PANE (an index) active. The two tiled panes (0 and 1) are side by side; the
# floating pane (2) is at column 25, row 5 (0-based) and is 10 by 4.
draw() {
	$TMUX new -d -x41 -y12 cat || exit 1
	$TMUX set -g status off
	$TMUX set -g pane-border-indicators both
	$TMUX split-window -d -h cat
	float 10 4 25 5 cat
	$TMUX select-pane -t "$1"
	$TMUX2 new -d -x41 -y12 "env TERM=xterm-256color LC_ALL=C.UTF-8 $TMUX attach" || exit 1
	sleep 1.5
	$TMUX2 capture-pane -p
	$TMUX kill-server 2>/dev/null
	$TMUX2 kill-server 2>/dev/null
}

# The floating pane is active: the border of the tiled panes has no arrow.
out=$(draw 2)
echo "$out" | sed -n 2p | grep -qE '→|←|↑|↓' && fail "arrow on the tiled border: $out"
echo "$out" | sed -n 5,10p | grep -q '↓' || fail "no arrow on the floating border: $out"

# A tiled pane is active: the floating pane has no arrow, the tiled border has.
out=$(draw 0)
echo "$out" | sed -n 5,10p | sed 's/^ *│//' | grep -qE '→|←|↑|↓' && fail "arrow on the floating border: $out"
echo "$out" | sed -n 2p | grep -qE '→|←' || fail "no arrow on the tiled border: $out"
exit 0
