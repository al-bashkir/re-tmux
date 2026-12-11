#!/bin/sh

# The ground timer of the parser of the view mode of a pane (the output of
# run-shell -t): a string that has no end (an OSC with no BEL or ST) holds the
# parser for 5 seconds. Text that is added in that time is part of the string,
# so it does not show. After the 5 seconds the parser is at the ground state
# again, and the text that is added later shows in the view mode.

. ./regress-common.inc

PATH=/bin:/usr/bin
TERM=screen

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
TMUX="$TEST_TMUX -f/dev/null -Ltest"

cleanup()
{
	stop_server $TMUX
}
trap cleanup 0 1 15

fail()
{
	echo "$*" >&2
	exit 1
}

stop_server $TMUX
$TMUX new-session -d -x 80 -y 24 -s main cat || fail "new-session failed"

# The first line starts a string and does not end it. EARLY is added at once, so
# it is in the string.
$TMUX run-shell -t main:0.0 "printf '\\033]0;lost'" || fail "run-shell 1 failed"
$TMUX run-shell -t main:0.0 "printf EARLY" || fail "run-shell 2 failed"

# Wait for the timer, then add LATE.
n=0
while true; do
	sleep 0.5
	n=$((n + 1))
	$TMUX run-shell -t main:0.0 "printf LATE" || fail "run-shell 3 failed"
	sleep 0.3
	$TMUX capture-pane -M -p -t main:0.0 | grep -aq LATE && break
	[ $n -lt 30 ] || fail "LATE did not show in the view mode"
done
$TMUX capture-pane -M -p -t main:0.0 | grep -aq EARLY &&
	fail "EARLY shows: it was in the string"
exit 0
