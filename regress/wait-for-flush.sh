#!/bin/sh

# wait-for: a wait ends when another client signals the channel (-S), also
# when the signal came first; -L waits for the lock and -U gives it to the next
# client that waits; -U of a channel that is not locked is an error. When the
# server ends (kill-server) while clients wait for a channel and for a lock,
# all of them end and the status of each is 0.

PATH=/bin:/usr/bin
TERM=screen
LC_ALL=C.UTF-8
export LC_ALL

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
OUT=$(mktemp -d) || exit 1
TMUX_TMPDIR="$OUT"
export TMUX_TMPDIR
TMUX="$TEST_TMUX -Ltest -f/dev/null"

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

# err ARGS...: the error text of a command that must fail.
err()
{
	out=$($TMUX "$@" 2>&1) && fail "$*: no error"
	echo "$out"
}

# want WHAT GOT WANT
want() { [ "$2" = "$3" ] || fail "$1: got '$2', want '$3'"; }

# waiting N TEXT: wait (at most 5 s) until the message log of the server has N
# commands TEXT (a client that waits has its command in the log).
waiting()
{
	n=0
	while :; do
		got=$($TMUX show-messages | grep -c "command: $2\$")
		[ "$got" -ge "$1" ] && return 0
		n=$((n + 1))
		[ $n -le 50 ] || fail "'$2' is in the log $got times, want $1"
		sleep 0.1
	done
}

# done_ FILE: wait (at most 5 s) until the background client that writes FILE
# has ended; its status is in the file.
done_()
{
	n=0
	until [ -s "$OUT/$1" ]; do
		n=$((n + 1))
		[ $n -le 50 ] || fail "the client of $1 did not end"
		sleep 0.1
	done
}

# notyet FILE: the background client that writes FILE has not ended.
notyet() { [ ! -s "$OUT/$1" ] || fail "the client of $1 has ended: $(cat "$OUT/$1")"; }

$TMUX new-session -d -s s -x 80 -y 24 sleep 100 || fail "new-session failed"

# Errors: a lock that is not held, and the arguments.
want "not locked" "$(err wait-for -U nolock)" "channel nolock not locked"
$TMUX wait-for -L L1 || fail "wait-for -L failed"
$TMUX wait-for -U L1 || fail "wait-for -U failed"
want "unlocked twice" "$(err wait-for -U L1)" "channel L1 not locked"
want "no channel" "$(err wait-for)" "command wait-for: too few arguments (need at least 1)"
want "arguments" "$(err wait-for -S a b)" "command wait-for: too many arguments (need at most 1)"
want "flag" "$(err wait-for -x)" "command wait-for: unknown flag -x"

# A signal before the wait: the wait ends at once.
$TMUX wait-for -S early || fail "wait-for -S failed"
timeout 5 $TMUX wait-for early || fail "wait-for after the signal did not end"

# A wait ends when the channel is signalled, and not before.
($TMUX wait-for chan; echo "$?" >"$OUT/w1") &
waiting 1 'wait-for chan'
notyet w1
$TMUX wait-for -S chan || fail "wait-for -S chan failed"
done_ w1
want "woken" "$(cat "$OUT/w1")" 0

# A lock: a second -L waits until -U, and then it has the lock.
$TMUX wait-for -L lk || fail "wait-for -L lk failed"
($TMUX wait-for -L lk; echo "$?" >"$OUT/l1") &
waiting 2 'wait-for -L lk'
notyet l1
$TMUX wait-for -U lk || fail "wait-for -U lk failed"
done_ l1
want "locked" "$(cat "$OUT/l1")" 0
$TMUX wait-for -U lk || fail "wait-for -U lk by the second client failed"
want "free" "$(err wait-for -U lk)" "channel lk not locked"

# kill-server with clients that wait for a channel (two on one channel and one
# on another) and for a lock that is held.
$TMUX wait-for -L held || fail "wait-for -L held failed"
($TMUX wait-for chanA; echo "$?" >"$OUT/a1") &
($TMUX wait-for chanA; echo "$?" >"$OUT/a2") &
($TMUX wait-for chanB; echo "$?" >"$OUT/b1") &
($TMUX wait-for -L held; echo "$?" >"$OUT/h1") &
waiting 2 'wait-for chanA'
waiting 1 'wait-for chanB'
waiting 2 'wait-for -L held'
$TMUX kill-server || fail "kill-server failed"
for f in a1 a2 b1 h1; do
	done_ $f
	want "kill-server, $f" "$(cat "$OUT/$f")" 0
done
wait

exit 0
