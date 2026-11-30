#!/bin/sh

# A clock with seconds is redrawn when the second changes, not one second after
# the clock started: shortly after a change of the second the clock shows that
# second.

PATH=/bin:/usr/bin
TERM=screen

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
TMUX="$TEST_TMUX -f/dev/null -Ltest"
TMUX2="$TEST_TMUX -f/dev/null -Ltest2"
$TMUX kill-server 2>/dev/null
$TMUX2 kill-server 2>/dev/null

fail() { echo "$1"; $TMUX kill-server 2>/dev/null; $TMUX2 kill-server 2>/dev/null; exit 1; }
# The seconds the clock shows, as the client of the inner server shows them.
text() { $TMUX capturep -p | tr -s ' \n' ' ' | sed 's/^ //; s/ $//; s/.*:\([0-9][0-9]\)$/\1/'; }
# Wait until 0.2 s after the start of a second.
wait_second() {
	while :; do
		ns=$(date +%N)
		[ "$ns" -lt 150000000 ] && break
		sleep 0.05
	done
	sleep 0.1
}

$TMUX2 new -d -x20 -y3 'sleep 100' || exit 1
$TMUX2 set -g status off || exit 1
$TMUX2 set -w clock-mode-style 24-with-seconds || exit 1
$TMUX new -d -x20 -y3 "env TERM=xterm-256color $TEST_TMUX -f/dev/null -Ltest2 attach" || exit 1
sleep 1
# Start the clock in the middle of a second.
sleep 0.4
$TMUX2 clock-mode || exit 1
sleep 2.5

for i in 1 2 3 4; do
	wait_second
	want=$(date +%S)
	got=$(text)
	[ "$got" = "$want" ] || fail "sample $i: clock shows '$got', time is '$want'"
done

$TMUX kill-server 2>/dev/null
$TMUX2 kill-server 2>/dev/null
exit 0
