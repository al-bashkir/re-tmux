#!/bin/sh

# kill-session -C does not kill the session: it clears the alert flags of
# its windows (the bell flag of the window and of its winlink), and -C wins
# over -a and -g.

PATH=/bin:/usr/bin
TERM=screen

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
OUT=$(mktemp -d) || exit 1
TMUX_TMPDIR="$OUT"
export TMUX_TMPDIR
TMUX="$TEST_TMUX -f/dev/null -Ltest"

fail()
{
	echo "$*" >&2
	$TMUX kill-server 2>/dev/null || true
	rm -rf "$OUT"
	exit 1
}

cleanup()
{
	$TMUX kill-server 2>/dev/null || true
	rm -rf "$OUT"
}
trap cleanup EXIT

# want WHAT GOT WANT
want() { [ "$2" = "$3" ] || fail "$1: got '$2', want '$3'"; }

# flags SESSION: the bell flags and the flags of the windows of the session.
flags() { $TMUX list-windows -t "$1" -F '#{window_index}:#{window_bell_flag}:#{window_flags}' | tr '\n' ' '; }

# ring SESSION: wait (at most 5 s) until the window 1 of the session has the
# bell flag.
ring()
{
	n=0
	until [ "$(flags "$1")" = "0:0:* 1:1:! " ]; do
		n=$((n + 1))
		[ $n -le 50 ] || fail "no bell in $1: $(flags "$1")"
		sleep 0.1
	done
}

$TMUX new-session -d -s s -x 80 -y 24 sleep 100 || fail "new-session failed"
$TMUX new-session -d -s keep -x 80 -y 24 sleep 100 || fail "new-session failed"
$TMUX set -g bell-action any || fail "set failed"
$TMUX set -g monitor-bell on || fail "set failed"
$TMUX new-window -d -t s: 'sleep 0.2; printf "\a"; sleep 100' || fail "new-window failed"
ring s

$TMUX kill-session -C -t s || fail "kill-session -C failed"
want "-C" "$(flags s)" "0:0:* 1:0: "
want "-C sessions" "$($TMUX list-sessions -F '#{session_name}' | sort | tr '\n' ' ')" "keep s "

# -C is tried before -a and -g.
$TMUX new-window -d -t s: 'sleep 0.2; printf "\a"; sleep 100' || fail "new-window failed"
n=0
until [ "$(flags s)" = "0:0:* 1:0: 2:1:! " ]; do
	n=$((n + 1))
	[ $n -le 50 ] || fail "no second bell: $(flags s)"
	sleep 0.1
done
$TMUX kill-session -C -a -t s || fail "kill-session -C -a failed"
$TMUX kill-session -C -g -t s || fail "kill-session -C -g failed"
want "-C -a -g" "$(flags s)" "0:0:* 1:0: 2:0: "
want "-C -a -g sessions" "$($TMUX list-sessions -F '#{session_name}' | sort | tr '\n' ' ')" "keep s "

exit 0
