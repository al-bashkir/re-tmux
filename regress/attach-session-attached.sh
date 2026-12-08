#!/bin/sh

# attach-session run by a client that has a session already: the client moves
# to the session and its last session is the old one, without -E the
# variables of update-environment are updated and with -E they are not, -d
# detaches the other clients of the session, and -x detaches them and kills
# their terminal parent.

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

# moved SESSION LAST: wait (at most 5 s) until a client that has the last
# session LAST is in the session SESSION.
moved()
{
	n=0
	until [ "$($TMUX list-clients -F '#{session_name}' -f "#{==:#{client_last_session},$2}")" = "$1" ]; do
		n=$((n + 1))
		[ $n -le 50 ] || fail "the client did not move to $1 from $2"
		sleep 0.1
	done
}

$TMUX new-session -d -s s1 -x 80 -y 24 sleep 100 || fail "new-session failed"
$TMUX new-session -d -s s2 -x 80 -y 24 sleep 100 || fail "new-session failed"
$TMUX new-session -d -s s3 -x 80 -y 24 sleep 100 || fail "new-session failed"
$TMUX set -g update-environment FOO || fail "set update-environment failed"
$TMUX bind -n F5 attach-session -t s2 || fail "bind F5 failed"
$TMUX bind -n F6 attach-session -E -t s3 || fail "bind F6 failed"
$TMUX bind -n F7 attach-session -d -t s3 || fail "bind F7 failed"
$TMUX bind -n F8 attach-session -x -t s2 || fail "bind F8 failed"

# Two clients: "a" in s1 and "b" in s3, with different values of FOO.
$TMUX2 new-session -d -s o -x 80 -y 24 -n a "env FOO=one TERM=xterm-256color $TMUX attach -t s1; sleep 100" ||
	fail "outer new-session failed"
clients 1
$TMUX2 new-window -d -n b "env FOO=two TERM=xterm-256color $TMUX attach -t s3; sleep 100" ||
	fail "outer new-window failed"
clients 2
want "s2 before" "$($TMUX show-environment -t s2 FOO 2>&1)" "unknown variable: FOO"

# A client with a session moves to another session: the last session is the
# old one, and the environment of the new session is updated.
$TMUX2 send-keys -t o:a F5 || fail "send-keys failed"
moved s2 s1
want "F5 environment" "$($TMUX show-environment -t s2 FOO)" FOO=one

# -E: the environment of the session stays as it is (s3 has FOO=two from the
# client "b").
$TMUX2 send-keys -t o:a F6 || fail "send-keys failed"
moved s3 s2
want "F6 -E" "$($TMUX show-environment -t s3 FOO)" FOO=two

# -d: the other client of the session is detached, and the client stays. Its
# last session is the session that it has.
$TMUX2 send-keys -t o:a F7 || fail "send-keys failed"
clients 1
moved s3 s3

# -x: the other client is detached and its terminal parent is killed (its
# window closes).
$TMUX2 new-window -d -n c "env FOO=three TERM=xterm-256color $TMUX attach -t s2; sleep 100" ||
	fail "outer new-window failed"
clients 2
$TMUX2 send-keys -t o:a F5 || fail "send-keys failed"
moved s2 s3
$TMUX2 send-keys -t o:a F8 || fail "send-keys failed"
clients 1
n=0
until [ "$($TMUX2 list-windows -F '#{window_name}' | sort | tr '\n' ' ')" = "a b " ]; do
	n=$((n + 1))
	[ $n -le 50 ] || fail "the window of the client did not close: $($TMUX2 list-windows -F '#{window_name}' | tr '\n' ' ')"
	sleep 0.1
done
want "F8 -x" "$($TMUX list-clients -F '#{session_name}|#{client_last_session}')" "s2|s2"

exit 0
