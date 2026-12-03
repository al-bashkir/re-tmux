#!/bin/sh

# A floating pane (made with new-pane) that reaches beyond the window (right or
# bottom edge), or that starts at the edge, must not stop the server when the
# panes write, scroll and clear: its output is cut at the window edge.

PATH=/bin:/usr/bin
TERM=screen

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
TMUX="$TEST_TMUX -f/dev/null -Ltest"
TMUX2="${OUTER_TMUX:-$TEST_TMUX} -f/dev/null -Ltest2"
$TMUX kill-server 2>/dev/null
$TMUX2 kill-server 2>/dev/null

fail() { echo "$1"; $TMUX kill-server 2>/dev/null; $TMUX2 kill-server 2>/dev/null; exit 1; }

# check WIDTH HEIGHT X Y: both panes scroll, clear, insert and delete lines and
# characters.
check() {
	GO=$(mktemp -u)
	$TMUX kill-server 2>/dev/null
	$TMUX2 kill-server 2>/dev/null
	sleep 0.3
	work='while [ ! -f "$1" ]; do sleep 0.1; done
seq 1 60
printf "\033[5;5H\033[2L\033[3M\033[4@\033[2P\033[3X\033[J\033[1J\033[H\033M\033[2T\033[2S"
printf "\346\227\245\346\227\245 ab\033[2J\033#8"
seq 1 30
sleep 100'
	$TMUX new -d -x80 -y24 -s main sh -c "$work" sh $GO || exit 1
	$TMUX set -g status off || exit 1
	$TMUX new-pane -d -x $1 -y $2 -X $3 -Y $4 sh -c "$work" sh $GO || fail "new-pane $*"
	$TMUX select-pane -t 0
	$TMUX2 new -d -x80 -y24 -s a "env TERM=xterm-256color $TMUX attach" || exit 1
	sleep 1
	touch $GO
	sleep 2
	$TMUX list-panes >/dev/null 2>&1 || fail "the server died with $*"
	rm -f $GO
	# The pane output keeps flowing: the last number is on the screen.
	$TMUX2 capture-pane -p -t a | grep -q 30 || fail "no output with $*"
}

check 20 10 70 20
check 20 10 60 14
check 40 23 10 5
check 30 10 0 0
check 4 3 79 23
check 4 3 0 0

# A pane of no cells is refused (the server stopped when it got output).
$TMUX new -d -x80 -y24 -s zero 'sleep 100' || exit 1
$TMUX new-pane -d -x 0 -y 5 'sleep 100' 2>/dev/null && fail "new-pane -x 0"
$TMUX new-pane -d -x 5 -y 0 'sleep 100' 2>/dev/null && fail "new-pane -y 0"
$TMUX new-pane -d -x 1% 'sleep 100' 2>/dev/null && fail "new-pane -x 1%"
[ "$($TMUX list-panes | wc -l)" -eq 1 ] || fail "a pane of no size was made"

$TMUX kill-server 2>/dev/null
$TMUX2 kill-server 2>/dev/null
exit 0
