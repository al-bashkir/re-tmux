#!/bin/sh
# Fails on tmux 3.8 on purpose: the limit of a URI is 1024 bytes there.

# An OSC 8 hyperlink URI of up to 4096 bytes is kept; a longer one is dropped,
# and the text then has no hyperlink at all.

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
# The URI is 4096 bytes with the prefix; one more byte is too long.
PREFIX=https://example.com/?
uri() { printf '%s%s' "$PREFIX" "$(head -c "$1" /dev/zero | tr '\0' a)"; }
URI_MAX=$(uri $((4096 - ${#PREFIX})))
URI_OVER=$(uri $((4097 - ${#PREFIX})))
URI_HUGE=$(uri 10000)

do_test "4096 bytes" "$(link_sequence "$URI_MAX" kept)" "$(link_sequence "$URI_MAX" kept)"
do_test "4097 bytes" "$(link_sequence "$URI_OVER" over)" 'over\n'
do_test "10000 bytes" "$(link_sequence "$URI_HUGE" huge)" 'huge\n'

# A style takes a link of this length too, and gives it back.
$TMUX -f/dev/null new -d 'sleep 100' || exit 1
$TMUX set -g status-style "link=$URI_MAX" || { echo "style refused"; exit 1; }
[ "$($TMUX show -gv status-style)" = "link=$URI_MAX" ] ||
	{ echo "style: wrong value"; exit 1; }
$TMUX display -p '#{status-style}' >/dev/null || exit 1

exit 0
