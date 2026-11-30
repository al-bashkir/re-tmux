#!/bin/sh

# A tiled pane that scrolls while a floating pane covers a part of it must not
# scroll the floating pane too: the terminal scroll region cannot be used for a
# pane that is obscured, so screen_write redraws the visible cells instead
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

# The tiled pane (pane 0) fills the window; the floating pane (pane 1) is 20x10
# at column 5, row 3 (with its border) and shows F on 9 lines.
GO=$(mktemp -u)
trap "rm -f $GO" 0 1 15
$TMUX new -d -x80 -y24 -s main "while [ ! -f $GO ]; do sleep 0.1; done; seq 1 100; sleep 100" || exit 1
$TMUX set -g status off || exit 1
$TMUX split-window -d "yes FFFFFFFFFFFFFFFFFFFF | head -n 9; sleep 100" || exit 1
$TMUX select-layout "$(layout '80x24,0,0,0<20x10,5,3,1>')" || fail "floating layout refused"
$TMUX select-pane -t 0
$TMUX2 new -d -x80 -y24 -s a "env TERM=xterm-256color $TMUX attach" || exit 1
sleep 1

# Scroll the tiled pane.
touch $GO
sleep 2

# Rows 3 to 11 (0-based) of the screen show the floating pane in columns 5 to 24,
# after a 3 byte border character (awk counts bytes).
bad=$($TMUX2 capture-pane -p -t a | awk 'NR >= 4 && NR <= 12 && index($0, "FFFFFFFFFFFFFFFFFFFF") != 8 { n++ } END { print n + 0 }')
[ "$bad" = 0 ] || { $TMUX2 capture-pane -p -t a; fail "$bad lines of the floating pane were changed"; }

# The visible cells of the tiled pane scrolled: the last line of seq is at the bottom.
last=$($TMUX2 capture-pane -p -t a | awk 'NF { l = $0 } END { print l }')
[ "$last" = "100" ] || { $TMUX2 capture-pane -p -t a; fail "the tiled pane did not scroll (last line '$last')"; }

$TMUX kill-server 2>/dev/null
$TMUX2 kill-server 2>/dev/null
exit 0
