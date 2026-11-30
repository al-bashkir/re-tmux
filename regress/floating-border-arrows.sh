#!/bin/sh

# With pane-border-indicators "both", the arrows are drawn only on the border
# of the active floating pane when a floating pane is active, and a floating
# pane has none when a tiled pane is active (tmux 3.7 layout strings with a
# group of floating cells in angle brackets).

PATH=/bin:/usr/bin
TERM=screen

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
TMUX="$TEST_TMUX -f/dev/null -Ltest"
TMUX2="${OUTER_TMUX:-$TEST_TMUX} -f/dev/null -Ltest2"
$TMUX kill-server 2>/dev/null
$TMUX2 kill-server 2>/dev/null

fail() { echo "$1"; $TMUX kill-server 2>/dev/null; $TMUX2 kill-server 2>/dev/null; exit 1; }

# layout BODY: the layout string with the checksum of the body.
layout() {
	LC_ALL=C awk -v body="$1" 'BEGIN {
		for (i = 0; i < 256; i++)
			ord[sprintf("%c", i)] = i
		csum = 0
		for (i = 1; i <= length(body); i++) {
			csum = int(csum / 2) + (csum % 2) * 32768
			csum = (csum + ord[substr(body, i, 1)]) % 65536
		}
		printf "%04x,%s", csum, body
	}'
}

# draw PANE: the screen of the client, in the outer server, with the pane
# PANE (an index) active. The two tiled panes (0 and 1) are side by side; the
# floating pane (2) is at column 25, row 6 and is 10 by 4.
draw() {
	$TMUX new -d -x41 -y12 cat || exit 1
	$TMUX set -g status off
	$TMUX set -g pane-border-indicators both
	$TMUX split-window -d -h cat
	$TMUX split-window -d cat
	$TMUX select-layout "$(layout '41x12,0,0{20x12,0,0,0<10x4,25,5,2>,20x12,21,0,1}')" ||
		fail "floating layout refused"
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
