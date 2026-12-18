#!/bin/sh

# #{pane_search_string} has the bytes of the search string of copy mode as they
# are, also when they are not valid UTF-8 (the bytes \200 and \351), as tmux
# 3.8 does.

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

# check NAME BYTES: search for BYTES, then read the search string back.
check()
{
	$TMUX copy-mode -t a || fail "$1: copy-mode failed"
	$TMUX send-keys -t a -X search-forward-text "$2" || fail "$1: search failed"
	got=$($TMUX display-message -p -t a '[#{pane_search_string}]' | od -An -v -tx1 | tr -d ' \n')
	want=$(printf '[%s]\n' "$2" | od -An -v -tx1 | tr -d ' \n')
	[ "$got" = "$want" ] || fail "$1: got '$got', want '$want'"
	$TMUX send-keys -t a -X cancel || fail "$1: cancel failed"
}

check "ascii" "$(printf 'xy')"
check "200" "$(printf 'x\200y')"
check "351" "$(printf 'x\351y')"

stop_server $TMUX || fail "the server does not stop"
exit 0
