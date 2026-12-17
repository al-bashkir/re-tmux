#!/bin/sh

# #{socket_path} has the bytes of the socket path as they are, also when the
# path is not valid UTF-8 (the bytes \200 and \351), as tmux 3.8 does.

PATH=/bin:/usr/bin
TERM=screen
LC_ALL=C.UTF-8
export LC_ALL

. ./regress-common.inc

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
OUT=$(cd "$(mktemp -d)" && pwd -P) || exit 1
TMUX_TMPDIR="$OUT"
export TMUX_TMPDIR

fail()
{
	echo "$*" >&2
	[ -z "$TMUX" ] || $TMUX kill-server 2>/dev/null || true
	rm -rf "$OUT"
	exit 1
}

cleanup()
{
	[ -z "$TMUX" ] || $TMUX kill-server 2>/dev/null || true
	rm -rf "$OUT"
}
trap cleanup EXIT

for byte in '\200' '\351'; do
	bad=$(printf "s${byte}y")
	TMUX="$TEST_TMUX -S $OUT/$bad -f/dev/null"
	$TMUX new-session -d -s u cat || fail "new-session failed"
	got=$($TMUX display-message -p '[#{socket_path}]' | od -An -v -tx1 | tr -d ' \n')
	want=$(printf '[%s/%s]\n' "$OUT" "$bad" | od -An -v -tx1 | tr -d ' \n')
	[ "$got" = "$want" ] || fail "$byte: got '$got', want '$want'"
	stop_server $TMUX || fail "the server does not stop"
done
