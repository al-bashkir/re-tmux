#!/bin/sh

# #{=-N:} (a trim on the right) measures the width of the bytes as they are,
# also when they are not valid UTF-8 (the bytes \200 and \351), as tmux 3.8
# does: a byte that is not a character has no width, so the trim keeps the
# same characters as #{w:} counts.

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

# want WHAT FORMAT TEXT: the format FORMAT must give TEXT, with the bytes as they are.
want()
{
	got=$($TMUX display-message -p "$2" | od -An -v -tx1 | tr -d " \n")
	text=$(printf "%s\n" "$3" | od -An -v -tx1 | tr -d " \n")
	[ "$got" = "$text" ] || fail "$1: got $got, want $text"
}

# \200 is not a start byte: it has no width and it is not kept. \351 starts a
# sequence of 3 bytes that does not end: the width does not count it, and the
# trim reads the next byte again as a letter. The width is 2, so a limit of 2
# or more keeps the whole value, with its bytes.
$TMUX set -g @bad "$(printf 'a\200b\351c')" || fail "set failed"
want "width" "#{w:@bad}" "2"
want "right 1" "#{=-1:@bad}" "bc"
want "right 2" "#{=-2:@bad}" "$(printf 'a\200b\351c')"
want "right 3" "#{=-3:@bad}" "$(printf 'a\200b\351c')"
want "left 1" "#{=1:@bad}" "a"

$TMUX set -g @bad "$(printf 'ab\303')" || fail "set failed"
want "width cut" "#{w:@bad}" "2"
want "right cut 1" "#{=-1:@bad}" "b"
want "right cut 2" "#{=-2:@bad}" "$(printf 'ab\303')"

stop_server $TMUX || fail "the server does not stop"
