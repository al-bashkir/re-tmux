#!/bin/sh

# source-file from a key of an attached client: the server reads the files, so
# it reads all of them also when the client is lost after the first one.

PATH=/bin:/usr/bin
TERM=screen

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
TMUX="$TEST_TMUX -f/dev/null -Ltest"
TMUX2="$TEST_TMUX -f/dev/null -Ltest2"
$TMUX kill-server 2>/dev/null
$TMUX2 kill-server 2>/dev/null

DIR=$(mktemp -d) || exit 1
SERVER=
# A server that waits for the pipe does not answer kill-server.
cleanup()
{
	exec 3>&-
	timeout 5 $TMUX kill-server 2>/dev/null ||
		{ [ -n "$SERVER" ] && kill -9 "$SERVER" 2>/dev/null; }
	$TMUX2 kill-server 2>/dev/null
	rm -f "$DIR/first" "$DIR/second"
	rmdir "$DIR"
}
trap cleanup 0
trap 'exit 1' 1 2 3 15

fail() { echo "$1"; exit 1; }

# wait_for WHAT COMMAND...: wait until the command succeeds.
wait_for()
{
	what=$1
	shift
	i=0
	until "$@"; do
		i=$((i+1))
		[ $i -gt 100 ] && fail "timeout: $what"
		sleep 0.1
	done
}
attached() { [ -n "$($TMUX list-clients -F x)" ]; }
blocked() { ! timeout 1 $TMUX display-message -p x >/dev/null 2>&1; }
answers() { timeout 1 $TMUX display-message -p x >/dev/null 2>&1; }
gone() { ! kill -0 "$PID" 2>/dev/null; }

mkfifo "$DIR/first" || exit 1
echo 'SECOND=read' >"$DIR/second"

$TMUX new-session -d 'sleep 100' || exit 1
SERVER=$($TMUX display-message -p '#{pid}')
$TMUX bind-key -n F1 source-file "$DIR/first" "$DIR/second" || exit 1
$TMUX2 new-session -d "$TMUX attach-session" || exit 1
wait_for "attach" attached
PID=$($TMUX list-clients -F '#{client_pid}')

# The server waits for the end of the first file, a pipe that is open here (and
# not in the servers, which are older).
exec 3<>"$DIR/first"
$TMUX2 send-keys F1 || exit 1
wait_for "the server reads the first file" blocked
kill -9 "$PID" || exit 1
wait_for "the client ends" gone
exec 3>&-
wait_for "the server goes on" answers

got=$($TMUX show-environment -g SECOND 2>&1)
[ "$got" = "SECOND=read" ] || fail "the second file was not read: '$got'"

exit 0
