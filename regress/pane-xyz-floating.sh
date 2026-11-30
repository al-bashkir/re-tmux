#!/bin/sh

# A floating pane has its position and place in the stacking order in the text
# of list-panes, the front pane has z 0, and a tiled pane is behind all the
# floating panes (tmux 3.7 layout strings with a group of floating cells in
# angle brackets).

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
$TMUX select-layout "$(layout '80x24,0,0,0<20x10,5,3,1,10x5,30,8,2>')" || fail "floating layout refused"

got=$($TMUX list-panes -F '#{pane_id}:#{pane_x},#{pane_y},#{pane_z}' | tr '\n' ' ')
want='%0:0,0,3 %2:5,3,0 %1:30,8,1 '
[ "$got" = "$want" ] || fail "positions are '$got', not '$want'"

got=$($TMUX list-panes -O z -F '#{pane_id}' | tr '\n' ' ')
[ "$got" = '%2 %1 %0 ' ] || fail "-O z is '$got'"

got=$($TMUX list-panes | sed 's/\] \[history.*//' | tr '\n' ' ')
want='0: [80x24 1: [20x10 5,3,0 2: [10x5 30,8,1 '
[ "$got" = "$want" ] || fail "list-panes is '$got', not '$want'"

$TMUX kill-server 2>/dev/null
exit 0
