#!/bin/sh

# A tiled pane that clears its screen while a floating pane covers a part of it
# must not clear the floating pane too: the clear is done on the visible cells
# only (tmux 3.7 layout strings with a group of floating cells in angle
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

GO=$(mktemp -u)
trap "rm -f $GO" 0 1 15

# check MODE SEQUENCE: the tiled pane (pane 0) fills the window with A (79 on
# each line), the floating pane (pane 1) is 20x10 at column 5, row 3 and shows
# F on 9 lines. Then pane 0 moves the cursor to row 8, column 10 (1-based) and
# writes SEQUENCE; MODE is what it clears: ed0 (cursor to end), ed1 (start to
# cursor) or ed2 (all).
check() {
	mode=$1
	rm -f $GO
	row=$(printf '%079d' 0 | tr 0 A)
	$TMUX kill-server 2>/dev/null
	$TMUX2 kill-server 2>/dev/null
	$TMUX new -d -x80 -y24 -s main sh -c 'i=0; while [ $i -lt 23 ]; do printf "%s\r\n" "$1"; i=$((i+1)); done; printf "%s" "$1"; while [ ! -f "$2" ]; do sleep 0.1; done; printf "$3"; sleep 100' sh "$row" $GO "$2" || exit 1
	$TMUX set -g status off || exit 1
	$TMUX split-window -d "yes FFFFFFFFFFFFFFFFFFFF | head -n 9; sleep 100" || exit 1
	$TMUX select-layout "$(layout '80x24,0,0,0<20x10,5,3,1>')" || fail "floating layout refused"
	$TMUX select-pane -t 0
	$TMUX2 new -d -x80 -y24 -s a "env TERM=xterm-256color $TMUX attach" || exit 1
	sleep 1
	touch $GO
	sleep 1.5

	# The box of the floating pane (rows 2 to 13) has a 3 byte border character
	# on each side (awk counts bytes): the rows 3 to 12 are 4 bytes of the tiled
	# pane, the border, the 20 cells of the pane, the border and the rest; the
	# rows 2 and 13 are the border line (22 characters) between the two parts.
	$TMUX2 capture-pane -p -t a >$GO.out
	bad=$(awk -v mode=$mode '
	function cleared(r, c) {
		if (mode == "ed2") return 1
		if (mode == "ed0") return r > 7 || (r == 7 && c >= 9)
		return r < 7 || (r == 7 && c <= 9)
	}
	function expect(r, c0, c1,    s, c) {
		s = ""
		for (c = c0; c <= c1; c++)
			s = s (cleared(r, c) || c == 79 ? " " : "A")
		return s
	}
	function trim(s) { sub(/ +$/, "", s); return s }
	{
		r = NR - 1
		if (r < 2 || r > 13) {
			if (trim($0) != trim(expect(r, 0, 79))) { print "row " r ": " $0; n++ }
			next
		}
		left = substr($0, 1, 4)
		if (left != expect(r, 0, 3)) { print "row " r " left: " left; n++ }
		if (r >= 3 && r <= 11 && substr($0, 8, 20) != "FFFFFFFFFFFFFFFFFFFF") { print "row " r " floating: " $0; n++ }
		start = (r == 2 || r == 13) ? 71 : 31
		if (substr($0, start) != trim(expect(r, 26, 79))) { print "row " r " right: " substr($0, start); n++ }
	}
	END { print n + 0 }' $GO.out | tail -n 1)
	rm -f $GO.out
	[ "$bad" = 0 ] || { $TMUX2 capture-pane -p -t a; fail "$mode: $bad rows are wrong"; }
}

check ed0 '\033[8;10H\033[J'
check ed1 '\033[8;10H\033[1J'
check ed2 '\033[8;10H\033[2J'

$TMUX kill-server 2>/dev/null
$TMUX2 kill-server 2>/dev/null
exit 0
