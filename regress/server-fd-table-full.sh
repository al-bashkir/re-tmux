#!/bin/sh

# A server whose table of file descriptors is full cannot accept a new client. When the clients
# that fill the table end, the server reads their end of stream, closes them and then accepts the
# new client, which gets its answer. The server must not wait for the table to have free room
# before it reads from a client: the read of a client that is gone would never end, and the server
# would use all of a CPU for nothing.
#
# The server has a limit of 20 descriptors. Linux only (the count of descriptors is the list in
# /proc/PID/fd).

. ./regress-common.inc

PATH=/bin:/usr/bin
TERM=screen

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
DIR=$(cd "$(mktemp -d)" && pwd -P) || exit 1
TMUX="$TEST_TMUX -f/dev/null -S $DIR/sock"
SP= WAITERS= PROBE=

# Stop the server by its process ID: a server that does not answer cannot be stopped by a command.
cleanup()
{
	[ -z "$WAITERS" ] || kill $WAITERS 2>/dev/null
	[ -z "$PROBE" ] || kill $PROBE 2>/dev/null
	if [ -n "$SP" ]; then
		kill "$SP" 2>/dev/null
		n=0
		while kill -0 "$SP" 2>/dev/null && [ $n -lt 200 ]; do
			sleep 0.05
			n=$((n + 1))
		done
		kill -9 "$SP" 2>/dev/null
	fi
	cd /
	rm -rf "$DIR"
}
trap cleanup 0 1 15

fail()
{
	echo "$*" >&2
	exit 1
}

[ -d /proc/self/fd ] || { echo "no /proc, skipped"; exit 0; }

stop_server $TMUX
( ulimit -n 20 && exec $TMUX new-session -d -x20 -y5 'sleep 600' ) || fail "new-session failed"
SP=$($TMUX display-message -p '#{pid}')
[ -n "$SP" ] || fail "no server pid"

nfds() { ls "/proc/$SP/fd" 2>/dev/null | wc -l; }

# Start clients that wait for a signal that never comes, until the server holds 20 descriptors.
count=0
while [ "$(nfds)" -lt 20 ]; do
	[ $count -lt 30 ] || fail "the table of the server did not fill (has $(nfds))"
	before=$(nfds)
	$TMUX wait-for never &
	WAITERS="$WAITERS $!"
	count=$((count + 1))
	n=0
	while [ "$(nfds)" -le "$before" ] && [ $n -lt 100 ]; do
		sleep 0.05
		n=$((n + 1))
	done
done

# A client that comes now waits: the server has no descriptor for it.
$TMUX display-message -p ok >"$DIR/out" 2>&1 &
PROBE=$!
sleep 0.5
[ ! -s "$DIR/out" ] || fail "the new client got an answer before the table had room: $(cat "$DIR/out")"

# The clients that fill the table end. The new client gets its answer.
kill $WAITERS
wait $WAITERS 2>/dev/null
WAITERS=
n=0
while [ ! -s "$DIR/out" ] && [ $n -lt 200 ]; do
	sleep 0.05
	n=$((n + 1))
done
[ "$(cat "$DIR/out")" = "ok" ] || fail "the new client got [$(cat "$DIR/out")], not ok"
wait $PROBE
PROBE=

# The server still answers, and the descriptors of the ended clients are closed.
[ "$($TMUX display-message -p again)" = "again" ] || fail "the server does not answer"
n=0
while [ "$(nfds)" -gt 12 ] && [ $n -lt 100 ]; do
	sleep 0.05
	n=$((n + 1))
done
[ "$(nfds)" -le 12 ] || fail "the server still holds $(nfds) descriptors"
exit 0
