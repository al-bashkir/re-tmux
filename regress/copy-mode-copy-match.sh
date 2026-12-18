#!/bin/sh

# copy-selection with no selection copies the search match at the cursor, and
# nothing else: the buffer has the bytes of the match and no byte after them.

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

$TMUX new-session -d -s a -x 40 -y 5 "printf 'one hello two\nfoo barbaz qux\n'; cat" ||
	fail "new-session failed"
# The mode follows EDITOR and VISUAL unless the option is set.
$TMUX set-window-option -g mode-keys vi || fail "set-window-option failed"

# Wait until the text is in the pane (at most 5 s).
n=0
while [ "$($TMUX capture-pane -p -t a | sed -n 2p | sed 's/ *$//')" != "foo barbaz qux" ]; do
	n=$((n + 1))
	[ $n -le 50 ] || fail "the text did not arrive"
	sleep 0.1
done

# check WORD: search for WORD, copy the match with no selection; the buffer
# must have the bytes of WORD (a few lengths, so that a byte read after the
# end of the match shows in at least one of them).
check()
{
	$TMUX copy-mode -t a || fail "$1: copy-mode failed"
	$TMUX send-keys -t a -X top-line || fail "$1: top-line failed"
	$TMUX send-keys -t a -X start-of-line || fail "$1: start-of-line failed"
	$TMUX send-keys -t a -X search-forward "$1" || fail "$1: search failed"
	$TMUX send-keys -t a -X copy-selection || fail "$1: copy-selection failed"
	$TMUX send-keys -t a -X cancel || fail "$1: cancel failed"
	want=$(printf %s "$1" | od -An -tx1)
	got=$($TMUX show-buffer | od -An -tx1)
	[ "$got" = "$want" ] || fail "$1: the buffer is [$got], want [$want]"
	$TMUX delete-buffer || fail "$1: delete-buffer failed"
}

for w in hello two foo barbaz qux ba bar a; do
	check "$w"
done

stop_server $TMUX || fail "the server does not stop"
exit 0
