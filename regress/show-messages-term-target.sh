#!/bin/sh

. ./regress-common.inc

# show-messages -T describes the terminal of each client; with -t it describes
# the terminal of that client only, and a client that does not exist gives the
# terminals of all the clients. -T and -J together print the terminals, an
# empty line and the jobs.

PATH=/bin:/usr/bin
TERM=screen

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
TMUX="$TEST_TMUX -f/dev/null -Ltest"
TMUX2="${OUTER_TMUX:-$TEST_TMUX} -f/dev/null -Ltest2"

stop() { stop_server $TMUX2; stop_server $TMUX; }
stop

fail() { echo "$1"; stop; exit 1; }

$TMUX new -d -x80 -y24 cat || exit 1
$TMUX2 new -d -x80 -y24 "env TERM=screen $TMUX attach" || exit 1
$TMUX2 new-window -d "env TERM=screen $TMUX attach" || exit 1
n=0
while [ "$($TMUX list-clients 2>/dev/null | wc -l)" -ne 2 ]; do
	n=$((n + 1))
	[ $n -gt 100 ] && fail "no two clients"
	sleep 0.1
done

# terminals ARGS...: the number of "Terminal N:" lines of show-messages ARGS.
terminals() { $TMUX show-messages "$@" 2>&1 | grep -c '^Terminal [0-9]*: '; }

[ "$(terminals -T)" = 2 ] || fail "-T: $(terminals -T) terminals, not 2"

first=$($TMUX list-clients -F '#{client_name}' | sort | head -1)
[ "$(terminals -T -t "$first")" = 1 ] || fail "-T -t: $(terminals -T -t "$first") terminals, not 1"
$TMUX show-messages -T -t "$first" | grep -q " for $first," ||
	fail "-T -t: the terminal is not the one of $first"
[ "$(terminals -T -t nosuchclient)" = 2 ] || fail "-T -t nosuchclient: not 2 terminals"

# The terminals, then an empty line and the jobs. A job is run by run-shell -b.
$TMUX run-shell -b 'sleep 30' || fail "run-shell failed"
$TMUX show-messages -T -J 2>&1 | grep -B1 '^Job 0: ' | head -1 | grep -q '^$' ||
	fail "-T -J: the line before the job is not empty"

stop
exit 0
