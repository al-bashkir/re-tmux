#!/bin/sh

# wait-for -E with a name that is not an event: the error shows the bytes of
# the name, also those that are not valid UTF-8 (\200 and \351).

PATH=/bin:/usr/bin
TERM=screen
LC_ALL=C.UTF-8
export LC_ALL

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
OUT=$(mktemp -d) || exit 1
TMUX_TMPDIR="$OUT"
export TMUX_TMPDIR
TMUX="$TEST_TMUX -Ltest -f/dev/null"
. ./regress-common.inc

fail()
{
	echo "$*" >&2
	stop_server $TMUX
	rm -rf "$OUT"
	exit 1
}

cleanup()
{
	stop_server $TMUX
	rm -rf "$OUT"
}
trap cleanup EXIT

$TMUX new-session -d -s s1 -x 80 -y 24 sleep 100 || fail "new-session failed"

for byte in '\200' '\351'; do
	bad=$(printf "x${byte}y")
	got=$($TMUX wait-for -E "$bad" 2>&1) && fail "wait-for -E $byte: no error"
	[ "$got" = "invalid event: $bad" ] ||
		fail "wait-for -E $byte: got '$got', want 'invalid event: $bad'"
	got=$($TMUX wait-for -E -l "$bad" 2>&1) && fail "wait-for -E -l $byte: no error"
	[ "$got" = "invalid event: $bad" ] ||
		fail "wait-for -E -l $byte: got '$got', want 'invalid event: $bad'"
done

# A name that is an event is not an error: a user event, and a hook.
$TMUX wait-for -E -l '@e' || fail "wait-for -E -l @e failed"
$TMUX wait-for -E -l window-linked || fail "wait-for -E -l window-linked failed"

exit 0
