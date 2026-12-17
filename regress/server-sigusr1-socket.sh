#!/bin/sh

# SIGUSR1 makes the server create its socket again: after a user removes the socket file, no
# client can connect, and after SIGUSR1 the same server (same pid, same session) answers on the new
# socket again. The socket is the same kind of file as before (a socket, only the owner can use it).

. ./regress-common.inc

PATH=/bin:/usr/bin
TERM=screen

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
DIR=$(mktemp -d) || exit 1
SOCK="$DIR/sock"
TMUX="$TEST_TMUX -f/dev/null -S $SOCK"

cleanup()
{
	stop_server $TMUX
	rm -rf "$DIR"
}
trap cleanup 0 1 15

fail()
{
	echo "$*" >&2
	exit 1
}

stop_server $TMUX
$TMUX new-session -d -s keep 'sleep 100' || fail "new-session failed"
pid=$($TMUX display-message -p '#{pid}')
[ -n "$pid" ] || fail "no pid"
[ -S "$SOCK" ] || fail "no socket"

rm -f "$SOCK"
$TMUX has-session 2>/dev/null && fail "a client connected with no socket file"

kill -USR1 "$pid" || fail "kill failed"
n=0
while [ ! -S "$SOCK" ]; do
	n=$((n + 1))
	[ $n -gt 100 ] && fail "no new socket"
	sleep 0.1
done

[ "$($TMUX display-message -p '#{pid} #{session_name}')" = "$pid keep" ] || fail "the server on the new socket is not the same"
[ "$(ls -l "$SOCK" | cut -c1-10)" = "srw-------" ] || fail "the mode of the new socket is $(ls -l "$SOCK" | cut -c1-10)"
exit 0
