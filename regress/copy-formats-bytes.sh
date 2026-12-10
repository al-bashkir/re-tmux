#!/bin/sh

# The formats search_match, copy_cursor_word and copy_cursor_line give the text
# of the grid as bytes. A byte that is alone (80, e9) in the output of a pane is
# U+FFFD in the grid (bytes ef bf bd). The bytes f4 90 80 80 (U+110000) are
# kept in the grid as they are, although they are not valid UTF-8.

PATH=/bin:/usr/bin
TERM=screen
LC_ALL=C.UTF-8
export LC_ALL

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
. ./regress-common.inc
TMUX="$TEST_TMUX -f/dev/null -Ltest"
$TMUX kill-server 2>/dev/null

fail() { echo "$1"; $TMUX kill-server 2>/dev/null; exit 1; }

# bytes TEXT: the bytes of TEXT as a list that one line of text can compare.
bytes() { printf '%s' "$1" | od -An -c; }

# check OUTPUT WORD LINE MATCH: print the output (printf form) in a pane, put
# the cursor on the start of the line, and compare the formats with the values
# (the search of the regular expression P.*z gives the match).
check() {
	stop_server $TMUX
	$TMUX new -d -x40 -y5 "printf '$1\\n'; sleep 100" || exit 1
	n=0
	while ! $TMUX capture-pane -p | grep -q z; do
		n=$((n + 1))
		[ $n -gt 100 ] && fail "no output of the pane"
		sleep 0.1
	done
	$TMUX copy-mode || fail "copy-mode"
	$TMUX send-keys -X top-line || fail "top-line"
	$TMUX send-keys -X start-of-line || fail "start-of-line"

	got=$($TMUX display -p '#{copy_cursor_word}' | od -An -c)
	[ "$got" = "$(bytes "$2
")" ] || fail "$1: copy_cursor_word is '$got'"
	got=$($TMUX display -p '#{copy_cursor_line}' | od -An -c)
	[ "$got" = "$(bytes "$3
")" ] || fail "$1: copy_cursor_line is '$got'"

	$TMUX send-keys -X search-forward 'P.*z' || fail "search-forward"
	got=$($TMUX display -p '#{search_present}:#{search_match}' | od -An -c)
	[ "$got" = "$(bytes "1:$4
")" ] || fail "$1: search_match is '$got'"
}

check 'Pz' 'Pz' 'Pz' 'Pz'
check 'P\200y z' "$(printf 'P\357\277\275y')" "$(printf 'P\357\277\275y z')" "$(printf 'P\357\277\275y z')"
check 'P\351y z' "$(printf 'P\357\277\275y')" "$(printf 'P\357\277\275y z')" "$(printf 'P\357\277\275y z')"
check 'P\364\220\200\200y z' "$(printf 'P\364\220\200\200y')" "$(printf 'P\364\220\200\200y z')" "$(printf 'P\364\220\200\200y z')"
check 'P\364\220\200\200\364\220\200\200\351y z' "$(printf 'P\364\220\200\200\364\220\200\200\357\277\275y')" "$(printf 'P\364\220\200\200\364\220\200\200\357\277\275y z')" "$(printf 'P\364\220\200\200\364\220\200\200\357\277\275y z')"

$TMUX display -p ok >/dev/null 2>&1 || fail "the server exited"
$TMUX kill-server 2>/dev/null
exit 0
