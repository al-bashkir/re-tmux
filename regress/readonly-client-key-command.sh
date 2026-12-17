#!/bin/sh

# A read-only client cannot run a command from a key binding: the command does not run and the
# message "Client is read-only" shows in the message log of the client. The same key from a client
# that can write runs the command.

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

# wait_for COMMAND...: wait (at most 10 s) until the command succeeds.
wait_for()
{
	n=0
	until "$@"; do
		n=$((n + 1))
		[ $n -gt 100 ] && fail "timeout: $*"
		sleep 0.1
	done
}

# refused CLIENT: how many times the message log of the client says that it is read-only.
refused()
{
	$TMUX show-messages -t "$1" | grep -c ' message: Client is read-only$'
}

# clients_are N: there are N clients.
clients_are()
{
	[ "$($TMUX list-clients -F '#{client_name}' | wc -l | tr -d ' ')" = "$1" ]
}

refused_once() { [ "$(refused "$ro")" = 1 ]; }

stop_server $TMUX2
stop_server $TMUX
$TMUX new-session -d -x40 -y10 'sleep 100' || fail "new-session failed"
$TMUX bind -n F5 run-shell "touch $DIR/ran" || fail "bind failed"

# The client of the first window of the outer server is read-only, the one of the second can write.
$TMUX2 new-session -d -x40 -y10 "env TERM=xterm-256color $TMUX attach -r" || fail "outer new-session failed"
wait_for clients_are 1
ro=$($TMUX list-clients -F '#{client_name}')
[ "$($TMUX list-clients -F '#{client_readonly}')" = 1 ] || fail "the client is not read-only"

$TMUX2 send-keys -t 0 F5 || fail "send-keys failed"
wait_for refused_once
[ ! -e "$DIR/ran" ] || fail "a read-only client ran the command of a key"

$TMUX2 new-window -d "env TERM=xterm-256color $TMUX attach" || fail "outer new-window failed"
wait_for clients_are 2
$TMUX2 send-keys -t 1 F5 || fail "second send-keys failed"
wait_for test -e "$DIR/ran"
refused_once || fail "the read-only client refused more than once"
exit 0
