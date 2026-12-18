#!/bin/sh

. ./regress-common.inc

# show-messages -T lists the terminals of the clients, the newest terminal
# first (a terminal is made when its client opens its tty). Two clients with
# two different TERM values show the order, also after the first client left
# and came back: its new terminal is the newest one.

PATH=/bin:/usr/bin
TERM=screen

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
TMUX="$TEST_TMUX -f/dev/null -Ltest"
TMUX2="${OUTER_TMUX:-$TEST_TMUX} -f/dev/null -Ltest2"

stop() { stop_server $TMUX2; stop_server $TMUX; }
stop

fail() { echo "$1"; stop; exit 1; }

# wait_clients N: wait until the server has N clients.
wait_clients() {
	n=0
	while [ "$($TMUX list-clients 2>/dev/null | wc -l)" -ne "$1" ]; do
		n=$((n + 1))
		[ $n -gt 100 ] && fail "no $1 clients"
		sleep 0.1
	done
}

# client_of TERM: the name of the client that has the TERM value.
client_of() {
	$TMUX list-clients -F '#{client_termname} #{client_name}' |
		while read -r t n; do [ "$t" = "$1" ] && echo "$n"; done
}

# heads ARGS...: the first part of each "Terminal N: ..." line of
# show-messages -T ARGS (the flags and the capabilities are not compared).
heads() { $TMUX show-messages -T "$@" 2>&1 | grep '^Terminal [0-9]*: ' | cut -d, -f1; }

$TMUX new -d -x80 -y24 cat || exit 1
$TMUX2 new -d -x80 -y24 "env TERM=screen $TMUX attach" || exit 1
wait_clients 1
$TMUX2 new-window -d "env TERM=screen-256color $TMUX attach" || exit 1
wait_clients 2

a=$(client_of screen)
b=$(client_of screen-256color)
[ -n "$a" ] && [ -n "$b" ] && [ "$a" != "$b" ] || fail "clients: '$a' '$b'"

want="Terminal 0: screen-256color for $b
Terminal 1: screen for $a"
got=$(heads)
[ "$got" = "$want" ] || fail "two clients: '$got', not '$want'"

# With -t only the terminal of that client is listed, and it is number 0.
got=$(heads -t "$a")
[ "$got" = "Terminal 0: screen for $a" ] || fail "-t a: '$got'"
got=$(heads -t "$b")
[ "$got" = "Terminal 0: screen-256color for $b" ] || fail "-t b: '$got'"

# The first client leaves and a client with its TERM comes back: the new
# terminal is the newest one.
$TMUX detach-client -t "$a" || fail "detach-client"
wait_clients 1
got=$(heads)
[ "$got" = "Terminal 0: screen-256color for $b" ] || fail "after detach: '$got'"
$TMUX2 new-window -d "env TERM=screen $TMUX attach" || exit 1
wait_clients 2
a=$(client_of screen)
[ -n "$a" ] || fail "no client with TERM=screen"
want="Terminal 0: screen for $a
Terminal 1: screen-256color for $b"
got=$(heads)
[ "$got" = "$want" ] || fail "after attach: '$got', not '$want'"

stop
exit 0
