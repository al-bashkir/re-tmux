#!/bin/sh

# A clipboard query that gets no reply blocks the next query until its timer
# runs out (5 seconds). Then the client sends a query again.

PATH=/bin:/usr/bin
TERM=screen

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
OUT=$(mktemp -d) || exit 1
TMUX_TMPDIR="$OUT"
export TMUX_TMPDIR
TMUX="$TEST_TMUX -f/dev/null -Ltest"
TMUX2="$TEST_TMUX -f/dev/null -Ltest2"

cleanup()
{
	$TMUX kill-server 2>/dev/null
	$TMUX2 kill-server 2>/dev/null
	rm -rf "$OUT"
}
trap cleanup EXIT

fail()
{
	echo "$*" >&2
	exit 1
}

# queries WHAT WANT: wait (at most 5 s) until the client has sent WANT queries
# to its terminal.
queries()
{
	n=0
	until [ "$(count)" = "$2" ]; do
		n=$((n + 1))
		[ $n -le 50 ] || fail "$1: got '$(count)' queries, want '$2'"
		sleep 0.1
	done
}

# count: the number of queries in the output (not of lines: it has no newline).
count()
{
	grep -ao ']52;;?' "$OUT/raw" 2>/dev/null | wc -l | tr -d ' '
}

$TMUX2 new -d -x40 -y10 'sleep 100' || fail "new-session failed"
$TMUX new -d -x40 -y10 "env TERM=xterm-256color $TEST_TMUX -f/dev/null -Ltest2 attach" ||
	fail "outer new-session failed"
$TMUX pipe-pane -O "cat >$OUT/raw" || fail "pipe-pane failed"
sleep 1
c=$($TMUX2 list-clients -F '#{client_name}')

$TMUX2 refresh-client -l -t "$c" || fail "refresh-client failed"
queries "first query" 1

# The query is waiting: another one is not sent.
$TMUX2 refresh-client -l -t "$c" || fail "refresh-client failed"
sleep 1
queries "second query inside the timeout" 1

# The timer runs 5 seconds after the query.
sleep 5
$TMUX2 refresh-client -l -t "$c" || fail "refresh-client failed"
queries "query after the timeout" 2

exit 0
