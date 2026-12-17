#!/bin/sh

# attach-session: errors without a client terminal ("no sessions", a bad
# session or window, "open terminal failed"), -c sets the working directory
# of the session (a format) also when the terminal does not open, -r makes a
# client read-only, -f sets client flags, -d detaches the other clients of the
# session, -E does not update the environment of the session, and a client
# in a pane of the server is nested and gets the warning.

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

# err ARGS...: the error text of a command that must fail.
err()
{
	out=$($TMUX "$@" 2>&1) && fail "$*: no error"
	echo "$out"
}

# want WHAT GOT WANT
want() { [ "$2" = "$3" ] || fail "$1: got '$2', want '$3'"; }

# clients N: wait (at most 5 s) until there are N clients.
clients()
{
	n=0
	until [ "$($TMUX list-clients 2>/dev/null | wc -l)" -eq "$1" ]; do
		n=$((n + 1))
		[ $n -le 50 ] || fail "not $1 clients attached"
		sleep 0.1
	done
}

# list: the clients with their flags, session and the path of the session.
list()
{
	$TMUX list-clients -F '#{client_flags}|#{client_readonly}|#{session_name}|#{session_path}' | tr '\n' ' '
}

# outer NAME ARGS...: a client with these arguments of attach-session, in a
# window of the outer server (it has a terminal there).
outer()
{
	name=$1
	shift
	$TMUX2 new-window -d -n "$name" "env $ENVIRON TERM=xterm-256color $TMUX attach $*; sleep 100" ||
		fail "outer window $name failed"
}

# Without a session: there are no sessions and the server stays.
$TMUX start-server \; set -g exit-empty off || fail "start-server failed"
want "no sessions" "$(err attach)" "no sessions"
want "no sessions, target" "$(err attach -t nosuch)" "no sessions"

$TMUX new-session -d -s s -x 80 -y 24 sleep 100 || fail "new-session failed"
$TMUX new-session -d -s s2 -x 80 -y 24 sleep 100 || fail "new-session failed"
want "bad session" "$(err attach -t nosuch)" "can't find session: nosuch"
want "bad window" "$(err attach -t s:99)" "can't find window: 99"
want "bad pane" "$(err attach -t s:0.9)" "can't find pane: 9"
want "argument" "$(err attach -t s2 extra)" "command attach-session: too many arguments (need at most 0)"
want "bad flag" "$(err attach -z)" "command attach-session: unknown flag -z"
want "no terminal" "$(err attach -t s)" "open terminal failed: not a terminal"
want "no terminal -d" "$(err attach -d -t s)" "open terminal failed: not a terminal"
want "no terminal -r" "$(err attach -r -E -t s)" "open terminal failed: not a terminal"

# -c: the path of the session changes before the terminal is opened, and it
# is a format.
$TMUX set -g default-command sh || fail "set failed"
$TMUX new-session -d -s p -c / sleep 100 || fail "new-session -c failed"
want "start path" "$($TMUX display-message -p -t p: '#{session_path}')" /
want "-c" "$(err attach -c /tmp -t p)" "open terminal failed: not a terminal"
want "-c path" "$($TMUX display-message -p -t p: '#{session_path}')" /tmp
want "-c format" "$(err attach -c '/tmp/#{session_name}' -t p)" "open terminal failed: not a terminal"
want "-c format path" "$($TMUX display-message -p -t p: '#{session_path}')" /tmp/p
$TMUX kill-session -t p || fail "kill-session failed"
$TMUX set -gu default-command || fail "set failed"

# Clients with a terminal, in windows of the outer server.
$TMUX set -g update-environment FOO || fail "set update-environment failed"
$TMUX2 new-session -d -s o -x 80 -y 24 sleep 100 || fail "outer new-session failed"

ENVIRON=FOO=one
outer a -t s
clients 1
want "client" "$(list)" "attached,focused,UTF-8|0|s|$($TMUX display-message -p -t s: '#{session_path}') "
want "environment" "$($TMUX show-environment -t s FOO)" FOO=one

# -E: the environment of the session stays; without it the value is updated.
ENVIRON=FOO=two
outer b -E -t s2
clients 2
want "-E" "$($TMUX show-environment -t s2 FOO 2>&1)" "unknown variable: FOO"
ENVIRON=FOO=three
outer c -t s2
clients 3
want "no -E" "$($TMUX show-environment -t s2 FOO)" FOO=three

# -d detaches the other clients of the session, -r makes the client read-only
# (and it ignores the size), and -c changes the path of the session.
ENVIRON=FOO=four
outer d -d -r -c /var -t s2
clients 2
want "-d -r -c" "$(list)" "attached,focused,UTF-8|0|s|$($TMUX display-message -p -t s: '#{session_path}') attached,focused,ignore-size,read-only,UTF-8|1|s2|/var "

# -f sets flags of the client.
outer e -f ignore-size -t s
clients 3
want "-f" "$($TMUX list-clients -F '#{client_flags}|#{session_name}' | tail -n 1)" "attached,focused,ignore-size,UTF-8|s"

# A client in a pane of the server is nested, and gets the warning.
$TMUX new-window -d -t s: -n nested "$TMUX attach -t s2 2>&1; sleep 100" || fail "new-window failed"
n=0
until $TMUX capture-pane -p -t s:nested | grep -q 'sessions should be nested with care, unset \$TMUX to force'; do
	n=$((n + 1))
	[ $n -le 50 ] || fail "no warning in the pane: '$($TMUX capture-pane -p -t s:nested)'"
	sleep 0.1
done
clients 3

exit 0
