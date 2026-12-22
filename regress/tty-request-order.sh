#!/bin/sh

# Fails on tmux 3.8 on purpose: it asks for the primary device attributes first, not last.

# The primary DA request is the last of the requests that a client sends at its start: its reply
# says that the replies to the others do not come any more.

. ./regress-common.inc

PATH=/bin:/usr/bin
TERM=screen

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
TMUX="$TEST_TMUX -f/dev/null -Ltest"
TMUX2="$TEST_TMUX -f/dev/null -Ltest2"
DIR=$(mktemp -d) || exit 1

cleanup()
{
	stop_server $TMUX2
	stop_server $TMUX
	rm -rf "$DIR"
}
trap cleanup 0 1 15

fail()
{
	echo "$*" >&2
	exit 1
}

stop_server $TMUX2
stop_server $TMUX
$TMUX new-session -d -x20 -y6 'sleep 100' || fail "new-session failed"
$TMUX2 new-session -d -x20 -y6 'sleep 100' || fail "outer new-session failed"
$TMUX2 pipe-pane -t 0 -o "cat >>$DIR/log" || fail "pipe-pane failed"
$TMUX2 respawn-pane -k -t 0 "env TERM=xterm-256color $TMUX attach" ||
    fail "respawn-pane failed"

# OSC 11 query (ESC ] 11 ; ? ESC \) and primary DA (ESC [ c).
osc11=1b5d31313b3f1b5c
da=1b5b63
n=0
while :; do
	stream=$(od -An -v -tx1 "$DIR/log" | tr -d ' \n')
	case $stream in
	*"$osc11$da"*) break ;;
	esac
	n=$((n + 1))
	[ $n -gt 100 ] && fail "DA is not after the other requests: $stream"
	sleep 0.1
done

exit 0
