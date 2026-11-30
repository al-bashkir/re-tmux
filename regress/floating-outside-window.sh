#!/bin/sh

# A floating pane that reaches beyond the window (right or bottom edge), or that
# starts at the edge, must not stop the server when the panes write, scroll and
# clear: its output is cut at the window edge (tmux 3.7 layout strings with a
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

# check LAYOUT: both panes scroll, clear, insert and delete lines and characters.
check() {
	GO=$(mktemp -u)
	$TMUX kill-server 2>/dev/null
	$TMUX2 kill-server 2>/dev/null
	work='while [ ! -f "$1" ]; do sleep 0.1; done
seq 1 60
printf "\033[5;5H\033[2L\033[3M\033[4@\033[2P\033[3X\033[J\033[1J\033[H\033M\033[2T\033[2S"
printf "\346\227\245\346\227\245 ab\033[2J\033#8"
seq 1 30
sleep 100'
	$TMUX new -d -x80 -y24 -s main sh -c "$work" sh $GO || exit 1
	$TMUX set -g status off || exit 1
	$TMUX split-window -d sh -c "$work" sh $GO || exit 1
	$TMUX select-layout "$(layout "$1")" || fail "layout $1 refused"
	$TMUX select-pane -t 0
	$TMUX2 new -d -x80 -y24 -s a "env TERM=xterm-256color $TMUX attach" || exit 1
	sleep 1
	touch $GO
	sleep 2
	$TMUX list-panes >/dev/null 2>&1 || fail "the server died with layout $1"
	rm -f $GO
	# The pane output keeps flowing: the last number is on the screen.
	$TMUX2 capture-pane -p -t a | grep -q 30 || fail "no output with layout $1"
}

check '80x24,0,0,0<20x10,70,20,1>'
check '80x24,0,0,0<20x10,60,14,1>'
check '80x24,0,0,0<40x30,10,5,1>'
check '80x24,0,0,0<30x10,0,0,1>'

$TMUX kill-server 2>/dev/null
$TMUX2 kill-server 2>/dev/null
exit 0
