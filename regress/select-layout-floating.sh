#!/bin/sh

# select-layout reads a group of floating cells in angle brackets after a
# tiled cell (tmux 3.7 layout strings; tmux 3.8 has another format). A window
# needs a pane for each cell. The pane of a floating cell takes the size and
# position of its cell.

PATH=/bin:/usr/bin
TERM=screen

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
TMUX="$TEST_TMUX -f/dev/null -Ltest"
$TMUX kill-server 2>/dev/null

fail() { echo "$1"; $TMUX kill-server 2>/dev/null; exit 1; }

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

$TMUX new -d -x80 -y24 'sleep 100' || exit 1
$TMUX set -g status off || exit 1
$TMUX split-window -d 'sleep 100' || exit 1

# Two panes: one tiled cell and one floating cell.
$TMUX select-layout "$(layout '80x24,0,0,0<20x10,5,3,1>')" || fail "floating layout refused"
[ "$($TMUX display -p '#{window_panes}')" = 2 ] || fail "panes"
got=$($TMUX list-panes -F '#{pane_width}x#{pane_height} #{pane_left},#{pane_top}' | tail -1)
[ "$got" = "20x10 5,3" ] || fail "the floating pane is $got"

got=$($TMUX list-panes -F '#{pane_floating_flag}' | tr '\n' ' ')
[ "$got" = "0 1 " ] || fail "floating flags are $got"

# One cell too few for the panes.
$TMUX select-layout "$(layout '80x24,0,0,0')" 2>/dev/null && fail "one cell for two panes"

$TMUX kill-server 2>/dev/null
exit 0
