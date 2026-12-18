#!/bin/sh

# #{buffer_full} has the bytes of the buffer as they are, also when they are not
# valid UTF-8 (the bytes \200 and \351), as tmux 3.8 does.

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

$TMUX new-session -d -s u cat || fail "new-session failed"

for byte in '\200' '\351'; do
	bad=$(printf "a${byte}b")
	$TMUX set-buffer -b x "$bad" || fail "set-buffer failed"
	got=$($TMUX list-buffers -F '[#{buffer_full}]' | od -An -v -tx1 | tr -d ' \n')
	want=$(printf '[%s]\n' "$bad" | od -An -v -tx1 | tr -d ' \n')
	[ "$got" = "$want" ] || fail "$byte: got '$got', want '$want'"
	$TMUX delete-buffer -b x || fail "delete-buffer failed"
done

stop_server $TMUX || fail "the server does not stop"
