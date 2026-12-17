#!/bin/sh

# A search string of copy mode that is made by the format of send-keys -F keeps
# the bytes of the format (the bytes \200 and \351): a byte that is not a
# character is left out of the text that is searched, so "x\200y" finds the text
# "xy", as it does without -F.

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

$TMUX new-session -d -s a -x 40 -y 5 "printf 'one axyb two\n'; cat" ||
	fail "new-session failed"
# The cursor is at the start of a match in vi mode (in emacs mode it is after it).
$TMUX set-window-option -g mode-keys vi || fail "set-window-option failed"

# Wait until the text is in the pane (at most 5 s).
n=0
while [ "$($TMUX capture-pane -p -t a | sed -n 1p | sed 's/ *$//')" != "one axyb two" ]; do
	n=$((n + 1))
	[ $n -le 50 ] || fail "the text did not arrive"
	sleep 0.1
done

# check NAME DIRECTION BYTES: search for the format BYTES from the start of
# copy mode; the cursor is at the text "xy" (x 5, y 0).
check()
{
	$TMUX copy-mode -t a || fail "$1: copy-mode failed"
	$TMUX send-keys -t a -X top-line || fail "$1: top-line failed"
	$TMUX send-keys -t a -X start-of-line || fail "$1: start-of-line failed"
	$TMUX send-keys -F -t a -X "$2" "$3" || fail "$1: search failed"
	got=$($TMUX display-message -p -t a '#{copy_cursor_x},#{copy_cursor_y}')
	[ "$got" = "5,0" ] || fail "$1: the cursor is at $got, want 5,0"
	$TMUX send-keys -t a -X cancel || fail "$1: cancel failed"
}

check "ascii" search-forward "$(printf 'xy')"
check "200" search-forward "$(printf 'x\200y')"
check "351" search-forward "$(printf 'x\351y')"
check "200 backward" search-backward "$(printf 'x\200y')"
check "351 backward" search-backward "$(printf 'x\351y')"

stop_server $TMUX || fail "the server does not stop"
exit 0
