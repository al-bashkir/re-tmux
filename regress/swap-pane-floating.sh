#!/bin/sh

# swap-pane refuses to swap two floating panes, and when it swaps a tiled and
# a floating pane the floating flag stays with the cell (tmux 3.7 layout
# strings with a group of floating cells in angle brackets).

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
$TMUX split-window -d 'sleep 100' || exit 1
$TMUX select-layout "$(layout '80x24,0,0,0<20x10,5,3,1,20x10,30,3,2>')" || fail "floating layout refused"

flags() { $TMUX list-panes -F '#{pane_floating_flag}' | tr '\n' ' '; }
[ "$(flags)" = "0 1 1 " ] || fail "flags before: $(flags)"

# Two floating panes.
$TMUX swap-pane -s :.1 -t :.2 2>/dev/null && fail "swapped two floating panes"

# A tiled and a floating pane: the pane that moves into the floating cell is floating.
$TMUX swap-pane -s :.0 -t :.1 || fail "swap tiled and floating"
[ "$(flags)" = "0 1 1 " ] || fail "flags after: $(flags)"
got=$($TMUX list-panes -F '#{pane_width}x#{pane_height}' | tr '\n' ' ')
[ "$got" = "80x24 20x10 20x10 " ] || fail "sizes after: $got"

$TMUX kill-server 2>/dev/null
exit 0
