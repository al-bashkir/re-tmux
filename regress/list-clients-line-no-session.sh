#!/bin/sh

# list-clients: a client that has no session (the command client that runs
# list-clients, and a command client that waits) is not in the list of the
# clients, so #{line} of the clients that are attached does not change when it
# is older or younger than they are, also with the order reversed or set.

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

cleanup()
{
	$TMUX wait-for -S chan1 2>/dev/null || true
	$TMUX wait-for -S chan2 2>/dev/null || true
	$TMUX2 kill-server 2>/dev/null || true
	$TMUX kill-server 2>/dev/null || true
	rm -rf "$OUT"
}
trap cleanup EXIT

fail()
{
	echo "$*" >&2
	exit 1
}

# want WHAT GOT WANT
want() { [ "$2" = "$3" ] || fail "$1: got '$2', want '$3'"; }

# clients N: wait (at most 5 s) until there are N clients that are attached.
clients()
{
	n=0
	until [ "$($TMUX list-clients 2>/dev/null | wc -l)" -eq "$1" ]; do
		n=$((n + 1))
		[ $n -le 50 ] || fail "not $1 clients attached"
		sleep 0.1
	done
}

$TMUX new-session -d -s s1 -x 40 -y 10 sleep 100 || fail "new-session failed"
$TMUX new-session -d -s s2 -x 40 -y 10 sleep 100 || fail "new-session failed"

# A command client that waits is the oldest client, and it has no session.
$TMUX wait-for chan1 &
sleep 0.5
$TMUX2 new-session -d -s o -x 40 -y 10 -n a "env TERM=xterm-256color $TMUX attach -t s2; sleep 100" ||
	fail "outer new-session failed"
clients 1
$TMUX2 new-window -d -n b "env TERM=xterm-256color $TMUX attach -t s1; sleep 100" ||
	fail "outer new-window failed"
clients 2
# Another one that waits is between the attached clients.
$TMUX wait-for chan2 &
sleep 0.5
$TMUX2 new-window -d -n c "env TERM=xterm-256color $TMUX attach -t s2; sleep 100" ||
	fail "outer new-window failed"
clients 3

lines() { $TMUX list-clients "$@" -F '#{line}:#{session_name}' | tr '\n' ' '; }

want "all" "$(lines)" "0:s2 1:s1 2:s2 "
want "-t s2" "$(lines -t s2)" "0:s2 2:s2 "
want "-t s1" "$(lines -t s1)" "1:s1 "
want "-t s1 -f" "$($TMUX list-clients -t s1 -f '#{==:#{line},1}' -F '#{line}:#{session_name}')" "1:s1"
want "creation" "$(lines -O creation)" "0:s2 1:s1 2:s2 "

exit 0
