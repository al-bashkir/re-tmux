#!/bin/sh

# A terminal with 8-bit capabilities (TERM=xterm-8bit: the cursor move and the
# clear string start with the byte 0x9b) gets them as they are: the server
# writes the 0x9b bytes to the terminal, as tmux 3.8 does. The bytes are not
# valid UTF-8, and the capability is not changed to the text %s-invalid-utf8.

PATH=/bin:/usr/bin
TERM=screen
LC_ALL=C.UTF-8
export LC_ALL

. ./regress-common.inc

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
OUT=$(cd "$(mktemp -d)" && pwd -P) || exit 1
TMUX_TMPDIR="$OUT"
export TMUX_TMPDIR
TMUX="$TEST_TMUX -Ltest -f/dev/null"
TMUX2="${OUTER_TMUX:-$TEST_TMUX} -Ltest2 -f/dev/null"

cleanup()
{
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

$TMUX new-session -d -s s -x 80 -y 24 'echo hello; exec sleep 100' ||
	fail "new-session failed"
$TMUX2 new-session -d -s o -x 80 -y 24 sleep 100 || fail "outer new-session failed"

# The client waits for the file go, so the output of the server is all in cap.
: >"$OUT/cap"
$TMUX2 new-window -d -n w "while [ ! -f $OUT/go ]; do sleep 0.1; done; env TERM=xterm-8bit $TMUX attach-session -t s" ||
	fail "outer window failed"
$TMUX2 pipe-pane -t o:w "cat >>$OUT/cap" || fail "pipe-pane failed"
touch "$OUT/go"

n=0
until [ "$($TMUX list-clients -F x 2>/dev/null)" = x ]; do
	n=$((n + 1))
	[ $n -le 50 ] || fail "the client did not attach"
	sleep 0.1
done

# Wait for the text of the pane in the output, then count the bytes.
n=0
until grep -q hello "$OUT/cap"; do
	n=$((n + 1))
	[ $n -le 50 ] || fail "the server did not draw: $(od -c <"$OUT/cap" | head -6)"
	sleep 0.1
done

if grep -q 'invalid-utf8' "$OUT/cap"; then
	fail "the output has the text of an 8-bit capability: $(od -c <"$OUT/cap" | head -6)"
fi
od -An -v -tx1 "$OUT/cap" | tr -s ' \n' '\n\n' | grep -c '^9b$' >"$OUT/count"
[ "$(cat "$OUT/count")" -gt 10 ] || fail "too few 0x9b bytes: $(cat "$OUT/count")"

$TMUX detach-client -s s 2>/dev/null
stop_server $TMUX || fail "the server does not stop"
exit 0
