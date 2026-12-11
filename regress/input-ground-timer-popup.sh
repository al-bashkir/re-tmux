#!/bin/sh

# The ground timer of the parser of a popup: a string that has no end (an OSC
# with no BEL or ST) holds the parser for 5 seconds. Text that the program
# writes in that time is part of the string, so it does not show. After the
# 5 seconds the parser is at the ground state again, and the text that follows
# shows in the popup. Read the screen of the outer server that runs the
# client.

PATH=/bin:/usr/bin
TERM=screen
LC_ALL=C.UTF-8
export PATH TERM LC_ALL

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
. ./regress-common.inc
INNER="$TEST_TMUX -Ltest -f/dev/null"
OUTER="$TEST_TMUX -Ltest2 -f/dev/null"

cleanup()
{
	stop_server $OUTER
	stop_server $INNER
}
trap cleanup 0 1 15

fail()
{
	echo "$*" >&2
	exit 1
}

stop_server $OUTER
stop_server $INNER
$INNER new-session -d -x 80 -y 24 -s t cat || fail "new-session failed"
$INNER set-option -g status off || fail "set-option failed"
$OUTER new-session -d -x 80 -y 24 -s a \
	"exec env TERM=xterm-256color $INNER -u attach-session -t t" ||
	fail "outer new-session failed"
$OUTER set-option -g status off || fail "outer set-option failed"
i=0
while [ -z "$($INNER list-clients -F '#{client_name}' 2>/dev/null)" ]; do
	i=$((i + 1))
	[ $i -lt 200 ] || fail "the client did not attach"
	sleep 0.05
done
sleep 0.3

# The program starts an OSC string, writes EARLY (inside the string), waits for
# the timer and writes LATE.
$INNER display-popup -w 40 -h 8 \
	"printf '\\033]0;lost'; sleep 1; printf EARLY; sleep 7; printf LATE; sleep 60" &

i=0
while ! $OUTER capture-pane -p -t a | grep -aq LATE; do
	i=$((i + 1))
	[ $i -lt 100 ] || fail "LATE did not show in the popup"
	sleep 0.2
done
$OUTER capture-pane -p -t a | grep -aq EARLY &&
	fail "EARLY shows: it was in the string"

$INNER display-popup -C
wait
exit 0
