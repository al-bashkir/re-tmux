#!/bin/sh

# A wide character of a tiled pane that is partly under a floating pane must not
# be drawn over the floating pane: only the visible part is written, as spaces
# (tmux 3.7 layout strings with a group of floating cells in angle brackets).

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

GO=$(mktemp -u)
trap "rm -f $GO" 0 1 15

# The tiled pane (pane 0) fills the window; the floating pane (pane 1) is 20x10
# at column 5, row 3 and shows F on 9 lines. With its border it covers the
# columns 4 to 25 (0-based). Pane 0 writes a wide character on row 6 (1-based)
# at the columns 4 and 5 (the left border and the first cell of the floating
# pane) and another one at the columns 24 and 25 (the last cell and the right
# border): both are under the floating pane, so nothing of them is drawn.
$TMUX new -d -x80 -y24 -s main sh -c 'while [ ! -f "$1" ]; do sleep 0.1; done; printf "\033[6;5H\346\227\245\033[6;25H\346\227\245x"; sleep 100' sh $GO || exit 1
$TMUX set -g status off || exit 1
$TMUX split-window -d "yes FFFFFFFFFFFFFFFFFFFF | head -n 9; sleep 100" || exit 1
$TMUX select-layout "$(layout '80x24,0,0,0<20x10,5,3,1>')" || fail "floating layout refused"
$TMUX select-pane -t 0
$TMUX2 new -d -x80 -y24 -s a "env TERM=xterm-256color $TMUX attach" || exit 1
sleep 1
touch $GO

# Look at the screen as soon as the last character (x, right of the floating
# pane) is there.
i=0
while [ $i -lt 50 ]; do
	$TMUX2 capture-pane -p -t a | sed -n 6p | grep -q x && break
	sleep 0.1
	i=$((i + 1))
done

line=$($TMUX2 capture-pane -p -t a | sed -n 6p)
want=$(printf '    \342\224\202FFFFFFFFFFFFFFFFFFFF\342\224\202x')
[ "$line" = "$want" ] || { $TMUX2 capture-pane -p -t a; fail "row 6 is '$line', not '$want'"; }

$TMUX kill-server 2>/dev/null
$TMUX2 kill-server 2>/dev/null
exit 0
