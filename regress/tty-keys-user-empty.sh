#!/bin/sh

# An empty string in user-keys is no key: the server goes on, the client that
# has a terminal stays attached, and the other user keys work. The first
# server runs a client of the second one in a pane, so the second server has a
# client with a terminal when the option is set.

PATH=/bin:/usr/bin
TERM=screen

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
TMUX="$TEST_TMUX -Ltest"
$TMUX kill-server 2>/dev/null
TMUX2="$TEST_TMUX -Ltest2"
$TMUX2 kill-server 2>/dev/null

fail() {
	echo "$1"
	$TMUX kill-server 2>/dev/null
	$TMUX2 kill-server 2>/dev/null
	exit 1
}

$TMUX2 -f/dev/null new -d || exit 1
$TMUX -f/dev/null new -d "$TMUX2 attach" || exit 1

# Wait for the client of the second server.
i=0
while [ -z "$($TMUX2 list-clients 2>/dev/null)" ]; do
	i=$((i + 1))
	[ $i -gt 100 ] && fail "no client"
	sleep 0.1
done

$TMUX2 set -s 'user-keys[0]' '' || fail "set an empty user key"
$TMUX2 set -s 'user-keys[1]' 'xyz' || fail "set a user key"
$TMUX2 set -s 'user-keys[2]' '' || fail "set a second empty user key"
$TMUX2 bind -n User1 set -g @hit yes || fail "bind"

# The server is there and the client is attached.
[ -n "$($TMUX2 list-clients 2>/dev/null)" ] || fail "server or client gone"

# The key of the user key that is not empty works.
$TMUX send-keys xyz
i=0
while [ "$($TMUX2 show -gv @hit 2>/dev/null)" != yes ]; do
	i=$((i + 1))
	[ $i -gt 100 ] && fail "User1 not seen"
	sleep 0.1
done

$TMUX kill-server 2>/dev/null
$TMUX2 kill-server 2>/dev/null
exit 0
