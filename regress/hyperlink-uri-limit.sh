#!/bin/sh

# An OSC 8 hyperlink URI of up to 1024 bytes is kept; a longer one is dropped,
# and the text then has no hyperlink at all (tmux 95719e342d).

PATH=/bin:/usr/bin
TERM=screen

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
TMUX="$TEST_TMUX -LtestA$$ -f/dev/null"
TMP=$(mktemp)
TMP2=$(mktemp)
trap "rm -f $TMP $TMP2; $TMUX kill-server 2>/dev/null" 0 1 15
$TMUX kill-server 2>/dev/null

# do_test name sequence-printed-by-the-pane expected-capture
do_test() {
	$TMUX -f/dev/null new -d "
	printf '$2'
	$TMUX capturep -peS0 -E1 >$TMP"
	printf "$3\n" >$TMP2
	sleep 1
	cmp -s $TMP $TMP2 || { echo "$1: wrong capture"; exit 1; }
}

link_sequence() {
	printf '\\033]8;;%s\\033\\\\%s\\033]8;;\\033\\\\\\n' "$1" "$2"
}
# The URI is 1024 bytes with the prefix; one more byte is too long.
PREFIX=https://example.com/?
uri() { printf '%s%s' "$PREFIX" "$(head -c "$1" /dev/zero | tr '\0' a)"; }
URI_MAX=$(uri $((1024 - ${#PREFIX})))
URI_OVER=$(uri $((1025 - ${#PREFIX})))
URI_HUGE=$(uri 5000)

do_test "1024 bytes" "$(link_sequence "$URI_MAX" kept)" "$(link_sequence "$URI_MAX" kept)"
do_test "1025 bytes" "$(link_sequence "$URI_OVER" over)" 'over\n'
do_test "5000 bytes" "$(link_sequence "$URI_HUGE" huge)" 'huge\n'

exit 0
