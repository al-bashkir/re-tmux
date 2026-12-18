#!/bin/sh

# #{w:} gives the width of the bytes as they are, also when they are not valid
# UTF-8 (the bytes \200 and \351), as tmux 3.8 does.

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
$TMUX set -g @name abcdefgh || fail "set failed"

# want WHAT FORMAT TEXT: the format FORMAT must give TEXT, with the bytes as they are.
want()
{
	got=$($TMUX display-message -p "$2" | od -An -v -tx1 | tr -d " \n")
	text=$(printf "%s\n" "$3" | od -An -v -tx1 | tr -d " \n")
	[ "$got" = "$text" ] || fail "$1: got $got, want $text"
}

# \200 is not a start byte: it has no width. \351 starts a sequence of 3 bytes
# that does not end: it takes the next byte too.
$TMUX set -g @bad "$(printf 'x\200y')" || fail "set failed"
want "200" "#{w:@bad}" "2"
$TMUX set -g @bad "$(printf 'x\351y')" || fail "set failed"
want "351" "#{w:@bad}" "1"

stop_server $TMUX || fail "the server does not stop"
