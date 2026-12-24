#!/bin/sh
# Fails on tmux 3.8 on purpose: tmux 3.8 takes the client of the target session, not -c.
#
# The client formats of display-message -c are those of that client, also when the target session
# is not the session of the client.

PATH=/bin:/usr/bin
TERM=screen

. ./regress-common.inc
[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
TMUX="$TEST_TMUX -Ltest -f/dev/null"
TMUX2="${OUTER_TMUX:-$TEST_TMUX} -Ltest2 -f/dev/null"
stop_servers
trap '$TMUX kill-server 2>/dev/null; $TMUX2 kill-server 2>/dev/null' 0 1 15

$TMUX new-session -d -s one 'sleep 100' || exit 1
$TMUX new-session -d -s two 'sleep 100' || exit 1
$TMUX2 new-session -d "$TMUX attach -t one" || exit 1
wait_for_clients 1 $TMUX || exit 1
client=$($TMUX list-clients -F '#{client_name}')
$TMUX2 new-window -d "$TMUX attach -t two" || exit 1
wait_for_clients 2 $TMUX || exit 1

out=$($TMUX display-message -p -c "$client" -t two: '#{session_name} #{client_session} #{client_name}')
[ "$out" = "two one $client" ] || {
	echo "with -c: '$out'"
	exit 1
}
exit 0
