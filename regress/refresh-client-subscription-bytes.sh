#!/bin/sh

# refresh-client -B keeps the bytes that are not valid UTF-8 in the name and in
# the format of a subscription: %subscription-changed names the subscription
# with its own bytes and has the value of the format with its own bytes, and
# -B with the same name removes the subscription.

PATH=/bin:/usr/bin
TERM=screen
LC_ALL=C.UTF-8
export LC_ALL

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
DIR=$(mktemp -d) || exit 1
TMUX_TMPDIR="$DIR"
export TMUX_TMPDIR
TMUX="$TEST_TMUX -Ltest -f/dev/null"
IN=$DIR/in
OUT=$DIR/out
PID=

cleanup()
{
	[ -n "$PID" ] && kill "$PID" 2>/dev/null
	$TMUX kill-server 2>/dev/null || true
	rm -rf "$DIR"
}
trap cleanup EXIT

fail()
{
	echo "$*" >&2
	exit 1
}

$TMUX new-session -d -s t -x 40 -y 10 sleep 100 || fail "new-session failed"
mkfifo "$IN"
: >"$OUT"
$TMUX -C attach-session -t t <"$IN" >>"$OUT" 2>&1 &
PID=$!
exec 3>"$IN"

# wait_for TEXT: wait (at most 5 s) until the output has the line TEXT. The
# bytes are compared as bytes.
wait_for()
{
	n=0
	until LC_ALL=C grep -qxF -- "$1" "$OUT"; do
		n=$((n + 1))
		[ $n -le 50 ] || fail "missing: $1: $(cat -v "$OUT")"
		sleep 0.1
	done
}

n=0
until NAME=$($TMUX list-clients -F '#{client_name}' | head -n 1) && [ -n "$NAME" ]; do
	n=$((n + 1))
	[ $n -le 50 ] || fail "no control client"
	sleep 0.1
done

for byte in '\200' '\351'; do
	bad=$(printf "x${byte}y")
	# The bytes are in the name, then in the format.
	$TMUX refresh-client -t "$NAME" -B "n$bad::#{session_name}" ||
		fail "refresh-client -B name failed"
	wait_for "%subscription-changed n$bad \$0 - - - : t"
	$TMUX refresh-client -t "$NAME" -B "v::#{session_name}$bad" ||
		fail "refresh-client -B format failed"
	wait_for "%subscription-changed v \$0 - - - : t$bad"
	# The name with the bytes removes the subscription.
	$TMUX refresh-client -t "$NAME" -B "n$bad" || fail "refresh-client -B remove failed"
	$TMUX refresh-client -t "$NAME" -B "v" || fail "refresh-client -B remove failed"
	: >"$OUT"
	sleep 2.5
	[ -s "$OUT" ] && fail "a removed subscription still notifies: $(cat -v "$OUT")"
done

exit 0
