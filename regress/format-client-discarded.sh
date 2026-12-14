#!/bin/sh

# #{client_discarded} counts the bytes of output that a client lost because its
# terminal did not take them. It is 0 for a client that keeps up, and it grows
# when the client is blocked: the output buffer is dropped and counted (and the
# bytes that come while the client stays blocked). The client is blocked by
# stopping the outer server, which stops reading the terminal of the client,
# while the pane writes a lot.

PATH=/bin:/usr/bin
TERM=screen

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
TMUX="$TEST_TMUX -f/dev/null -Ltest"
TMUX2="${OUTER_TMUX:-$TEST_TMUX} -f/dev/null -Ltest2"
$TMUX kill-server 2>/dev/null
$TMUX2 kill-server 2>/dev/null

outer=
fail() {
	echo "$1"
	[ -n "$outer" ] && kill -CONT "$outer" 2>/dev/null
	$TMUX kill-server 2>/dev/null
	$TMUX2 kill-server 2>/dev/null
	exit 1
}

$TMUX new -d -x80 -y24 -s main 'sleep 100' || fail "new"
$TMUX set -g status off || fail "set"
$TMUX2 new -d -x80 -y24 -s a "env TERM=xterm-256color LC_ALL=C.UTF-8 $TMUX -u attach" || fail "new outer"
n=0
while [ "$($TMUX list-clients 2>/dev/null | wc -l)" -ne 1 ]; do
	[ $n -lt 200 ] || fail "no client"
	sleep 0.05
	n=$((n + 1))
done
c=$($TMUX list-clients -F '#{client_name}')
[ -n "$c" ] || fail "no client name"
outer=$($TMUX2 display -p '#{pid}')
[ -n "$outer" ] || fail "no outer pid"

[ "$($TMUX display -p -c "$c" '#{client_discarded}')" = 0 ] || fail "discarded is not 0 at the start"

# Stop the outer server and write much to the pane, to the screen and in the history.
kill -STOP "$outer" || fail "kill -STOP"
$TMUX respawn-pane -k -t main:0.0 'seq 1 200000 | while read n; do printf "line %d abcdefghijklmnopqrstuvwxyz\\r\\n" $n; done; sleep 100' || fail "respawn-pane"
sleep 5
kill -CONT "$outer" || fail "kill -CONT"
outer=
sleep 2

d=$($TMUX display -p -c "$c" '#{client_discarded}')
case $d in
'' | *[!0-9]*) fail "client_discarded: '$d'" ;;
esac
[ "$d" -gt 0 ] || fail "client_discarded is $d, expected more than 0"

$TMUX kill-server 2>/dev/null
$TMUX2 kill-server 2>/dev/null
exit 0
