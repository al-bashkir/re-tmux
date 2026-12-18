#!/bin/sh

# #{config_files} has the bytes of the names of the config files as they are,
# also when a name is not valid UTF-8 (the bytes \200 and \351), as tmux 3.8
# does.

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
	bad=$(printf "c${byte}d")
	printf 'set -g @loaded yes\n' >"$OUT/$bad.conf" || fail "cannot write the file"
	TMUX="$TEST_TMUX -Ltest -f $OUT/$bad.conf"
	$TMUX new-session -d -s u cat || fail "new-session failed"
	got=$($TMUX display-message -p '[#{config_files}]' | od -An -v -tx1 | tr -d ' \n')
	want=$(printf '[%s/%s.conf]\n' "$OUT" "$bad" | od -An -v -tx1 | tr -d ' \n')
	[ "$got" = "$want" ] || fail "$byte: got '$got', want '$want'"
	stop_server $TMUX || fail "the server does not stop"
done
