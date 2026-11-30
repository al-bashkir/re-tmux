#!/bin/sh

# A floating pane that is not at column 0 and is covered by another floating
# pane in front of it: its text is written only where the front pane is not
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

# The first floating cell (20x10 at column 5, row 3) goes to the pane that was
# split last, the pane that shows B on 10 lines; it is in front. The second one
# (20x10 at column 15, row 5) goes to the pane that writes 20 a on its row 4
# (1-based), which is the screen row 9 (1-based). The front pane covers the
# columns 4 to 25 (0-based) with its border, so 9 a are visible (columns 26 to
# 34), then the right border of the pane at column 15.
ROW=$(printf '%020d' 0 | tr 0 a)
$TMUX new -d -x80 -y24 -s main "sleep 100" || exit 1
$TMUX set -g status off || exit 1
$TMUX split-window -d sh -c 'while [ ! -f "$1" ]; do sleep 0.1; done; printf "\033[4;1H%s" "$2"; sleep 100' sh $GO $ROW || exit 1
$TMUX split-window -d "yes BBBBBBBBBBBBBBBBBBBB | head -n 10; sleep 100" || exit 1
$TMUX select-layout "$(layout '80x24,0,0,0<20x10,5,3,1,20x10,15,5,2>')" || fail "floating layout refused"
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
