#!/bin/sh
# Fails on tmux 3.8 on purpose: with line numbers tmux 3.8 reads the cell left of the cursor.

# The copy_cursor_hyperlink format gives the address of a hyperlink with its
# bytes as they are. A pane can print an address with the bytes f4 90 80 80
# (U+110000), which tmux 3.8 keeps in its grid but which are not valid UTF-8.
# A byte that is alone (80, e9) is in the address as the text \200 and \351.

PATH=/bin:/usr/bin
TERM=screen
LC_ALL=C.UTF-8
export LC_ALL

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
. ./regress-common.inc
TMUX="$TEST_TMUX -f/dev/null -Ltest"
$TMUX kill-server 2>/dev/null

fail() { echo "$1"; $TMUX kill-server 2>/dev/null; exit 1; }

# check ADDRESS WANT: print a link with the address (in the form of printf) in
# a pane, put the cursor on it and compare the format with WANT as bytes.
check() {
	stop_server $TMUX
	$TMUX new -d -x40 -y5 "printf 'LINK \\033]8;;$1\\033\\\\LINK\\033]8;;\\033\\\\ q\\n'; sleep 100" || exit 1
	n=0
	while ! $TMUX capture-pane -p | grep -q 'LINK LINK q'; do
		n=$((n + 1))
		[ $n -gt 100 ] && fail "no output of the pane"
		sleep 0.1
	done
	$TMUX set -g copy-mode-line-numbers "${numbers:-off}" || fail "line numbers"
	$TMUX copy-mode || fail "copy-mode"
	$TMUX send-keys -X top-line || fail "top-line"
	$TMUX send-keys -X start-of-line || fail "start-of-line"
	$TMUX send-keys -X -N 5 cursor-right || fail "cursor-right"
	got=$($TMUX display -p '[#{copy_cursor_hyperlink}]' | od -An -c)
	want=$(printf '[%s]\n' "$2" | od -An -c)
	[ "$got" = "$want" ] || fail "$1: got '$got', want '$want'"
}

check 'http://x/z' 'http://x/z'
check 'http://x/\364\220\200\200z' "$(printf 'http://x/\364\220\200\200z')"
check 'http://x/a\364\220\200\200\364\220\200\200b' "$(printf 'http://x/a\364\220\200\200\364\220\200\200b')"
check 'http://x/\200\351z' 'http://x/\200\351z'

# Line numbers move the text to the right on the screen: the address is still the
# one of the cell under the cursor. The first cell of the link is column 5.
numbers=absolute
check 'http://x/n' 'http://x/n'

$TMUX display -p ok >/dev/null 2>&1 || fail "the server exited"
$TMUX kill-server 2>/dev/null
exit 0
