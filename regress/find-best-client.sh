#!/bin/sh

# A command with no client of its own (run from outside) uses the best client
# of the session: the one with the newest activity, not any client that has
# another time than the one before it in the list.

PATH=/bin:/usr/bin
TERM=screen

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
TMUX="$TEST_TMUX -f/dev/null -Ltest"
TMUX2="${OUTER_TMUX:-$TEST_TMUX} -f/dev/null -Ltest2"
$TMUX kill-server 2>/dev/null
$TMUX2 kill-server 2>/dev/null

unset TMUX_PANE
fail() { echo "$1"; $TMUX kill-server 2>/dev/null; $TMUX2 kill-server 2>/dev/null; exit 1; }
# Wait until there are $1 clients.
clients()
{
	n=0
	until [ "$($TMUX list-clients 2>/dev/null | wc -l)" -eq "$1" ]; do
		n=$((n + 1))
		[ $n -le 100 ] || fail "not $1 clients attached"
		sleep 0.1
	done
}
# Press F5 in the outer window $1: the client in it gets key activity, and the
# binding sets @k when the server has seen the key.
press()
{
	$TMUX set -gu @k
	$TMUX2 send-keys -t "$1" -l "$(printf '\033[15~')"
	n=0
	until [ -n "$($TMUX show -gqv @k)" ]; do
		n=$((n + 1))
		[ $n -le 100 ] || fail "no key in $1"
		sleep 0.1
	done
}
best() { [ "$($TMUX display-message -p '#{client_name}')" = "$1" ] || fail "$2: '$($TMUX display-message -p '#{client_name}')', expected '$1'"; }

$TMUX new -d -x81 -y21 || exit 1
$TMUX bind -n F5 set -g @k 1 || exit 1
$TMUX2 new -d -n a -x81 -y21 "env TERM=xterm-256color $TMUX attach" || exit 1
clients 1
a=$($TMUX list-clients -F '#{client_name}')
$TMUX2 new-window -d -n b "env TERM=xterm-256color $TMUX attach" || exit 1
clients 2
b=$($TMUX list-clients -F '#{client_name}' | grep -vxF "$a")
[ -n "$a" ] && [ -n "$b" ] || fail "no client names"

press a
best "$a" "key in the first client"
press b
best "$b" "key in the second client"
press a
best "$a" "key in the first client again"

$TMUX kill-server 2>/dev/null
$TMUX2 kill-server 2>/dev/null
exit 0
