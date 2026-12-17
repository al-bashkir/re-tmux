#!/bin/sh

# A server that runs with -vv writes a copy of all the output that it sends to
# its clients to the file tmux-out-PID.log in its working directory.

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

cd "$OUT" || exit 1

$TMUX -vv new -d -s s1 -x40 -y10 'echo hello; sleep 100' || fail "new-session failed"
$TMUX2 new -d -x40 -y10 "env TERM=xterm-256color $TEST_TMUX -f/dev/null -Ltest attach" ||
	fail "outer new-session failed"

# The file has the output of the client: wait (at most 5 s) until it has the text
# of the pane.
n=0
until cat tmux-out-*.log 2>/dev/null | grep -aq hello; do
	n=$((n + 1))
	[ $n -le 50 ] || fail "no output in the log: $(ls)"
	sleep 0.1
done

exit 0
