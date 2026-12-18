#!/bin/sh

# list-clients -t: #{line} is the place of the client in the list of all the
# clients, also when the clients of other sessions are not listed (tmux 3.8
# counts every client that it tries).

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

$TMUX new-session -d -s s1 -x 80 -y 24 sleep 100 || fail "new-session failed"
$TMUX new-session -d -s s2 -x 80 -y 24 sleep 100 || fail "new-session failed"

# The clients are, in the order of the list: s2, s1, s2.
$TMUX2 new-session -d -s o -x 80 -y 24 -n a "env TERM=xterm-256color $TMUX attach -t s2; sleep 100" ||
	fail "outer new-session failed"
clients 1
$TMUX2 new-window -d -n b "env TERM=xterm-256color $TMUX attach -t s1; sleep 100" ||
	fail "outer new-window failed"
clients 2
$TMUX2 new-window -d -n c "env TERM=xterm-256color $TMUX attach -t s2; sleep 100" ||
	fail "outer new-window failed"
clients 3

want "all" "$($TMUX list-clients -F '#{line}:#{session_name}' | tr '\n' ' ')" "0:s2 1:s1 2:s2 "
want "-t s2" "$($TMUX list-clients -t s2 -F '#{line}:#{session_name}' | tr '\n' ' ')" "0:s2 2:s2 "
want "-t s1" "$($TMUX list-clients -t s1 -F '#{line}:#{session_name}' | tr '\n' ' ')" "1:s1 "
want "-t s2 -f" "$($TMUX list-clients -t s2 -f '#{==:#{line},2}' -F '#{line}:#{session_name}' | tr '\n' ' ')" "2:s2 "

exit 0
