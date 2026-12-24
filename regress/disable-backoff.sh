#!/bin/sh
# Fails on tmux 3.8 on purpose: tmux 3.8 has no disable-backoff and no client_pending.

# The output for a client which does not read is discarded, unless the server
# option disable-backoff was on when the terminal of the client was opened.
# client_pending is the output which waits to be written.

PATH=/bin:/usr/bin
TERM=screen

. ./regress-common.inc

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
TMUX="$TEST_TMUX -f/dev/null -Ltest"
TMUX2="$TEST_TMUX -f/dev/null -Ltest2"
$TMUX kill-server 2>/dev/null
$TMUX2 kill-server 2>/dev/null

OUTER=
cleanup()
{
	[ -n "$OUTER" ] && kill -CONT "$OUTER" 2>/dev/null
	$TMUX2 kill-server 2>/dev/null
	$TMUX kill-server 2>/dev/null
}
trap cleanup 0
trap 'exit 1' 1 2 3 15

fail() { echo "$1"; exit 1; }

# The number of the format of the client is over a limit.
over()
{
	[ "$($TMUX list-clients -F "#{$1}")" -gt "$2" ] 2>/dev/null
}

# Let the client read a little, then stop it again: the server writes while much
# output waits. Has output been discarded?
discards()
{
	sleep 0.2
	kill -CONT "$OUTER"
	sleep 0.001
	kill -STOP "$OUTER"
	sleep 0.2
	over client_discarded 0
}

# Attach a client in a pane of another server and stop that server, so the
# client is not read. The pane of the client then writes without end.
start()
{
	$TMUX new -d -x200 -y50 'sleep 100' || exit 1
	$TMUX set -s disable-backoff $1 || exit 1
	$TMUX2 new -d -x200 -y50 "$TMUX attach" || exit 1
	wait_for_clients 1 $TMUX || fail "no client"
	OUTER=$($TMUX2 display -p '#{pid}')
	kill -STOP "$OUTER" || exit 1
	$TMUX respawn-pane -k 'i=0; while :; do i=$((i+1)); echo $i xxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxx; done' || exit 1
}

stop()
{
	kill -CONT "$OUTER" || exit 1
	OUTER=
	stop_server $TMUX2 || exit 1
	stop_server $TMUX || exit 1
}

$TMUX new -d || exit 1
[ "$($TMUX show -sv disable-backoff)" = off ] || fail "default is not off"
# There is no client.
[ "$($TMUX display -p '[#{client_pending}]')" = '[]' ] ||
	fail "client_pending without a client"
stop_server $TMUX || exit 1

start off
wait_until discards || fail "nothing was discarded"
stop

start on
wait_until over client_pending 100000 || fail "no output waits"
i=0
while [ $i -lt 5 ]; do
	discards && fail "output was discarded"
	i=$((i+1))
done
stop

exit 0
