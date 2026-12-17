#!/bin/sh

# run-shell -d waits for the fraction of a second too: a delay of 0.5 waits for
# half a second, and a delay of 1.5 for one and a half seconds, as in tmux 3.8.
# A foreground command keeps the client until the delay has passed, so the time
# that the client takes shows it.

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

# now: the time in milliseconds.
now() { echo $(($(date +%s%N) / 1000000)); }

$TMUX new-session -d -s s -x 80 -y 24 cat || fail "new-session failed"

for delay in 0.5 1.5; do
	t0=$(now)
	got=$($TMUX run-shell -d "$delay" 'echo done')
	t1=$(now)
	[ "$got" = done ] || fail "-d $delay: got '$got'"
	# 0.5 s is 500 ms and 1.5 s is 1500 ms: allow 100 ms less for the clock.
	want=$(( ${delay%.*} * 1000 + 400 ))
	[ $((t1 - t0)) -ge "$want" ] || fail "-d $delay waited only $((t1 - t0)) ms"
done

exit 0
