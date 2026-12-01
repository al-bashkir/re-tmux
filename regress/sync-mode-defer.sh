#!/bin/sh

# While a pane has synchronized output on (CSI ? 2026 h) the client must not
# see any update from it: not only the text and the scrolling but also the
# clears, the insert and delete of characters and lines, and the reverse index
# (tmux 11b6e7844a, GitHub issue 4983). The pane is redrawn when the mode ends.

PATH=/bin:/usr/bin
TERM=screen

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
TMUX="$TEST_TMUX -f/dev/null -Ltest"
TMUX2="${OUTER_TMUX:-$TEST_TMUX} -f/dev/null -Ltest2"
$TMUX kill-server 2>/dev/null
$TMUX2 kill-server 2>/dev/null

GO=$(mktemp -u)
trap "rm -f $GO $GO.out" 0 1 15

fail() { echo "$1"; $TMUX kill-server 2>/dev/null; $TMUX2 kill-server 2>/dev/null; exit 1; }

# chk SEQUENCE: the pane shows two lines, starts the synchronized mode and
# writes SEQUENCE. The outer screen must keep the two lines until the mode ends.
chk() {
	rm -f $GO
	$TMUX kill-server 2>/dev/null
	$TMUX2 kill-server 2>/dev/null
	$TMUX new -d -x40 -y10 sh -c 'printf "ABCDEFGH\r\n12345678"; while [ ! -f "$1" ]; do sleep 0.1; done; printf "\033[?2026h$2"; sleep 100' sh $GO "$1" || exit 1
	$TMUX set -g status off || exit 1
	$TMUX2 new -d -x40 -y10 -s a "env TERM=xterm-256color $TMUX attach" || exit 1
	sleep 1
	touch $GO
	sleep 0.4
	$TMUX2 capture-pane -p -t a >$GO.out
	[ "$(sed -n 1p $GO.out)" = ABCDEFGH ] || fail "$1: row 1 is '$(sed -n 1p $GO.out)'"
	[ "$(sed -n 2p $GO.out)" = 12345678 ] || fail "$1: row 2 is '$(sed -n 2p $GO.out)'"
	[ "$(sed -n 3p $GO.out)" = "" ] || fail "$1: row 3 is '$(sed -n 3p $GO.out)'"
}

chk '\033[2;3H\033[J'
chk '\033[2;3H\033[1J'
chk '\033[2J'
chk '\033[1;3H\033[3@'
chk '\033[1;3H\033[2P'
chk '\033[1;3H\033[2X'
chk '\033[1;1H\033[L'
chk '\033[1;1H\033[M'
chk '\033[1;1H\033M'
chk '\033[T'
chk '\033[4h\033[1;1Hxy'

$TMUX kill-server 2>/dev/null
$TMUX2 kill-server 2>/dev/null
exit 0
