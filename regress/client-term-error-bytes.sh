#!/bin/sh

# A client with a terminal name that its terminal database does not give
# (TERM) prints an error that has the bytes of the name, also when they are not
# valid UTF-8 (here 0x80 and 0xe9). The text before the name is not checked:
# the terminal database of retmux does not give the same text as the one of
# tmux 3.8.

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

$TMUX new-session -d -s s -x 80 -y 24 sleep 100 || fail "new-session failed"
$TMUX2 new-session -d -s o -x 80 -y 24 sleep 100 || fail "outer new-session failed"

bad=$(printf 'a\200b\351')

# check NAME ARGS...: a client with a terminal that has the bad name runs the
# arguments, and its error has the name.
check()
{
	name=$1
	shift
	rm -f "$OUT/out" "$OUT/done"
	$TMUX2 new-window -d "env 'TERM=$bad' $TMUX $* >$OUT/out 2>&1; touch $OUT/done" ||
		fail "$name: outer window failed"
	n=0
	until [ -f "$OUT/done" ]; do
		n=$((n + 1))
		[ $n -le 50 ] || fail "$name: the client did not end"
		sleep 0.1
	done
	LC_ALL=C grep -qF -- "terminal: $bad" "$OUT/out" ||
		fail "$name: '$(od -c <"$OUT/out" | head -6)'"
}

check "attach-session" attach-session -t s
check "new-session -A" new-session -A -s s

$TMUX display -p alive >/dev/null 2>&1 || fail "the server exited"
$TMUX2 kill-server 2>/dev/null || true
$TMUX kill-server 2>/dev/null || true
rm -rf "$OUT"
exit 0
