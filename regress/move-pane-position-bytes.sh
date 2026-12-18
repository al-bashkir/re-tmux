#!/bin/sh

# The error of move-pane -P for a position that is not known shows the value
# with its bytes as they are, also when they are not valid UTF-8 (the client is
# UTF-8 capable, so the bytes go out as they are), as tmux 3.8 does.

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

# refused WANT VALUE: move-pane -P must fail with the exact error, in bytes.
refused()
{
	want=$(printf '%s\n' "$1" | od -An -c)
	out=$($TMUX move-pane -t t:0.1 -P "$2" 2>&1 | od -An -c)
	[ "$out" = "$want" ] || fail "move-pane -P '$2': got '$out', want '$want'"
	if $TMUX move-pane -t t:0.1 -P "$2" >/dev/null 2>&1; then
		fail "move-pane -P '$2' did not fail"
	fi
}

$TMUX new-session -d -x 80 -y 24 -s t sleep 100 || fail "new-session failed"
$TMUX new-pane -d -t t:0 sleep 100 || fail "new-pane failed"

refused 'unknown position: xy' 'xy'
refused "$(printf 'unknown position: x\377y')" "$(printf 'x\377y')"

exit 0
