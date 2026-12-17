#!/bin/sh

# The verbose log of a format (display-message -v) has the bytes of the text
# that it shows, also when they are not valid UTF-8 (here 0x80 and 0xe9), as
# tmux 3.8 does. It has no marker in their place.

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

cleanup()
{
	$TMUX kill-server 2>/dev/null || true
	rm -rf "$OUT"
}
trap cleanup EXIT

fail()
{
	echo "$*" >&2
	exit 1
}

$TMUX new-session -d -s a -x 40 -y 5 cat || fail "new-session failed"

bad=$(printf 'a\200b\351')
$TMUX display-message -v -p "x#{?1,$bad,y}z" >"$OUT/out" || fail "display-message failed"

# has LINE: the output has the line, byte for byte.
has()
{
	LC_ALL=C grep -qFx -- "$1" "$OUT/out" ||
		fail "no line '$1' in: $(od -c <"$OUT/out" | head -20)"
}

has "# expanding format: x#{?1,$bad,y}z"
has "# found #{}: ?1,$bad,y"
has "# no condition matched in '1,$bad,y'; using last arg"
has "# replaced '?1,$bad,y' with 'y'"
LC_ALL=C grep -qF -- "invalid-utf8" "$OUT/out" && fail "the log has a marker"

$TMUX display-message -p alive >/dev/null 2>&1 || fail "the server exited"
exit 0
