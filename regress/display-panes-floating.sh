#!/bin/sh

# display-panes draws only the visible cells of the pane size text: the part
# under a floating pane is left alone and each visible cell shows its own
# character (tmux 3.7 layout strings with a group of floating cells in angle
# brackets).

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

# The tiled pane (80x24) shows its size, 80x24, in the top right corner, at the
# columns 76 to 80 (1-based). The floating pane is 14x3 at column 63, row 1
# (1-based): with its borders it covers the columns 62 to 77, so the cells of
# "80" are hidden and "x24" is the visible part.
$TMUX new -d -x80 -y24 -s main 'sleep 100' || exit 1
$TMUX set -g status off || exit 1
$TMUX split-window -d "sleep 100" || exit 1
$TMUX select-layout "$(layout '80x24,0,0,0<14x3,62,0,1>')" || fail "floating layout refused"
$TMUX2 new -d -x80 -y24 -s a "env TERM=xterm-256color $TMUX attach" || exit 1
sleep 1
$TMUX display-panes -b -d 0 || fail "display-panes"
sleep 1

line=$($TMUX2 capture-pane -p -t a | sed -n 1p)
want="$(printf '%61s\342\224\202%14s\342\224\202x24' '' '')"
[ "$line" = "$want" ] || { $TMUX2 capture-pane -p -t a; fail "row 1 is '$line', not '$want'"; }

$TMUX kill-server 2>/dev/null
$TMUX2 kill-server 2>/dev/null
exit 0
