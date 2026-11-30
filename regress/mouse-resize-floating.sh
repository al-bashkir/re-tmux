#!/bin/sh

# Dragging the bottom right corner of a floating pane (MouseDrag1Border,
# resize-pane -M) resizes the pane and keeps its position; the top border
# moves it. The tiled pane keeps its size. tmux 3.7 layout strings with a
# group of floating cells in angle brackets.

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
# Send events (SGR sequences) to the client that runs in the outer server.
send() { $TMUX2 send-keys -l "$(printf "$1")"; sleep 0.3; }
geometry() { $TMUX list-panes -F '#{pane_floating_flag} #{pane_width}x#{pane_height} #{pane_left},#{pane_top}' | tail -1; }

$TMUX new -d -x80 -y24 'sleep 100' || exit 1
$TMUX set -g status off || exit 1
$TMUX set -g mouse on || exit 1
$TMUX split-window -d 'sleep 100' || exit 1
$TMUX select-layout "$(layout '80x24,0,0,0<20x10,5,3,1>')" || exit 1
[ "$(geometry)" = "1 20x10 5,3" ] || fail "start: $(geometry)"
$TMUX2 new -d -x80 -y24 "env TERM=xterm-256color $TMUX attach" || exit 1
sleep 1

# The bottom right corner is at column 25, row 13 (0-based).
send '\033[<0;26;14M\033[<32;31;15M\033[<32;36;17M\033[<0;36;17m'
[ "$(geometry)" = "1 30x13 5,3" ] || fail "after corner drag: $(geometry)"
[ "$($TMUX list-panes -F '#{pane_width}x#{pane_height}' | head -1)" = "80x24" ] || fail "tiled pane changed"

# The top border (row 2) moves the pane: 3 columns right, to the row below the mouse.
send '\033[<0;12;3M\033[<32;15;5M\033[<0;15;5m'
[ "$(geometry)" = "1 30x13 8,5" ] || fail "after top border drag: $(geometry)"

$TMUX kill-server 2>/dev/null
$TMUX2 kill-server 2>/dev/null
exit 0
