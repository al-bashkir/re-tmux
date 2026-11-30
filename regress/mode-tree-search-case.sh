#!/bin/sh

# Searching in a mode (/ in choose-buffer or choose-tree) ignores the case
# when the search text is all lowercase, as in copy mode.

PATH=/bin:/usr/bin
TERM=screen

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
TMUX="$TEST_TMUX -f/dev/null -Ltest"
TMUX2="${OUTER_TMUX:-$TEST_TMUX} -f/dev/null -Ltest2"
$TMUX kill-server 2>/dev/null
$TMUX2 kill-server 2>/dev/null

$TMUX new -d -x80 -y24 "cat" || exit 1
$TMUX set-buffer -b one 'ALPHA' || exit 1
$TMUX set-buffer -b two 'Beta' || exit 1
$TMUX set-buffer -b three 'gamma' || exit 1
# The keys of the test reach the client of the inner server through this one.
$TMUX2 new -d -x80 -y24 "env TERM=xterm-256color $TMUX attach" || exit 1
sleep 1

# search text expected-buffer: the buffers are sorted by name (one, three, two)
# and the search starts at the first.
do_test() {
	$TMUX choose-buffer -t 0 -O name "set -g @picked '%%'" || exit 1
	sleep 0.3
	$TMUX2 send-keys '/'
	$TMUX2 send-keys -l "$1"
	$TMUX2 send-keys Enter
	sleep 0.3
	$TMUX2 send-keys Enter
	sleep 0.3
	got=$($TMUX show -gv @picked)
	$TMUX set -gu @picked
	[ "$got" = "$2" ] || { echo "search '$1': picked '$got', want '$2'"; exit 1; }
}

do_test beta two		# lowercase: the data Beta matches
do_test BETA one		# not all lowercase: no match, stays at the first
do_test Beta two
do_test gamma three
do_test GAMMA one

# The name of the buffer too.
do_test THREE one
do_test thr three

$TMUX kill-server 2>/dev/null
$TMUX2 kill-server 2>/dev/null
exit 0
