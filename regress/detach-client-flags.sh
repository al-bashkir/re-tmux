#!/bin/sh

# detach-client: -t detaches one client, -s the clients of a session, -a all
# the clients but the target, -P also kills the terminal parent of the client,
# and -E runs a command in the place of the client. suspend-client suspends
# the client of a session.

PATH=/bin:/usr/bin
TERM=screen
LC_ALL=C.UTF-8
export LC_ALL

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
OUT=$(mktemp -d) || exit 1
TMUX_TMPDIR="$OUT"
export TMUX_TMPDIR
TMUX="$TEST_TMUX -Ltest -f/dev/null"
TMUX2="${OUTER_TMUX:-$TEST_TMUX} -Ltest2 -f/dev/null"

fail()
{
	echo "$*" >&2
	$TMUX2 kill-server 2>/dev/null || true
	$TMUX kill-server 2>/dev/null || true
	rm -rf "$OUT"
	exit 1
}

cleanup()
{
	$TMUX2 kill-server 2>/dev/null || true
	$TMUX kill-server 2>/dev/null || true
	rm -rf "$OUT"
}
trap cleanup EXIT

# want WHAT GOT WANT
want() { [ "$2" = "$3" ] || fail "$1: got '$2', want '$3'"; }

# err ARGS...: the error text of a command that must fail.
err()
{
	out=$($TMUX "$@" 2>&1) && fail "$*: no error"
	echo "$out"
}

# clients N: wait (at most 5 s) until there are N clients.
clients()
{
	n=0
	until [ "$($TMUX list-clients 2>/dev/null | wc -l)" -eq "$1" ]; do
		n=$((n + 1))
		[ $n -le 50 ] || fail "not $1 clients attached: $($TMUX list-clients -F '#{client_name}' | tr '\n' ' ')"
		sleep 0.1
	done
}

# windows N: wait (at most 5 s) until the outer server has N windows.
windows()
{
	n=0
	until [ "$($TMUX2 list-windows | wc -l)" -eq "$1" ]; do
		n=$((n + 1))
		[ $n -le 50 ] || fail "not $1 windows: $($TMUX2 list-windows -F '#{window_name}' | tr '\n' ' ')"
		sleep 0.1
	done
}

# outer NAME SESSION: a client of the session, in a window of the outer server.
outer()
{
	$TMUX2 new-window -d -n "$1" "env TERM=xterm-256color $TMUX attach -t $2; sleep 100" ||
		fail "outer window $1 failed"
}

# tty NAME: the name of the client in the window NAME of the outer server.
tty() { $TMUX2 display-message -p -t "o:$1" '#{pane_tty}'; }

$TMUX new-session -d -s s1 -x 80 -y 24 sleep 100 || fail "new-session failed"
$TMUX new-session -d -s s2 -x 80 -y 24 sleep 100 || fail "new-session failed"
$TMUX set -g exit-empty off || fail "set exit-empty failed"
$TMUX2 new-session -d -s o -x 80 -y 24 -n o sleep 100 || fail "outer new-session failed"

# -t: only the client of the target.
outer a1 s1
outer b1 s2
outer c1 s1
clients 3
$TMUX detach-client -t "$(tty b1)" || fail "detach-client -t failed"
clients 2
want "-t" "$($TMUX list-clients -F '#{session_name}' | sort | tr '\n' ' ')" "s1 s1 "

# -s: the clients of the session.
outer b2 s2
clients 3
$TMUX detach-client -s s1 || fail "detach-client -s failed"
clients 1
want "-s" "$($TMUX list-clients -F '#{session_name}')" s2

# -a: all the clients that have a session but the target.
outer a2 s1
outer c2 s1
clients 3
$TMUX detach-client -a -t "$(tty b2)" || fail "detach-client -a failed"
clients 1
want "-a" "$($TMUX list-clients -F '#{session_name}')" s2

# -E: the client runs the command in its place.
$TMUX detach-client -E "echo run >$OUT/e" -t "$(tty b2)" || fail "detach-client -E failed"
clients 0
n=0
until [ "$(cat "$OUT/e" 2>/dev/null)" = run ]; do
	n=$((n + 1))
	[ $n -le 50 ] || fail "-E did not run the command"
	sleep 0.1
done

# -s and -E: each client of the session runs the command.
outer a3 s1
outer c3 s1
clients 2
$TMUX detach-client -s s1 -E "echo run2 >>$OUT/e" || fail "detach-client -s -E failed"
clients 0
n=0
until [ "$(wc -l <"$OUT/e")" -eq 3 ]; do
	n=$((n + 1))
	[ $n -le 50 ] || fail "-s -E did not run the command twice"
	sleep 0.1
done
want "-s -E" "$(sort "$OUT/e" | tr '\n' ' ')" "run run2 run2 "

# -P: the terminal parent of the client is killed (its window closes).
outer p s1
clients 1
windows 10
$TMUX detach-client -P -t "$(tty p)" || fail "detach-client -P failed"
clients 0
windows 9

# A target that is not there is an error.
want "no client" "$(err detach-client -t nosuch)" "can't find client: nosuch"
want "no session" "$(err detach-client -s nosuch)" "no current client"

# suspend-client: the client of a session is suspended.
outer a4 s1
clients 1
c=$(tty a4)
$TMUX suspend-client -t "$c" || fail "suspend-client failed"
want "suspend" "$($TMUX display-message -p -c "$c" '#{client_flags}')" "attached,focused,suspended,UTF-8"

exit 0
