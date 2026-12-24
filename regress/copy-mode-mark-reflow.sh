#!/bin/sh
# Fails on tmux 3.8 on purpose: 3.8 keeps the position of the mark, not its character, after a reflow.

# copy-mode: the mark stays on the same character when a new width reflows the
# copy, also after a refresh that made the history shorter.

PATH=/bin:/usr/bin
TERM=screen

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
TMUX="$TEST_TMUX -f/dev/null -Ltest"
$TMUX kill-server 2>/dev/null
trap '$TMUX kill-server 2>/dev/null' EXIT

. ./regress-common.inc

check() {
	got=$($TMUX display-message -p \
	    '#{copy_cursor_x},#{copy_cursor_y}/#{scroll_position} [#{copy_cursor_line}]')
	[ "$got" = "$2" ] || { echo "$1: got $got, expected $2" >&2; exit 1; }
}

# mark WIDTH WANT: resize the window, jump to the mark and jump back.
mark() {
	$TMUX resize-window -x "$1" || exit 1
	$TMUX send -X jump-to-mark || exit 1
	check "mark at width $1" "$2"
	$TMUX send -X jump-to-mark || exit 1
}

input() {
	printf '%b' "$1" | $TMUX display-message -I
}

$TMUX new-session -d -x 20 -y 6 \
    "printf 'one\ntwo\nAAAAAAAAAAbbbbbbbbbbCCCCCmark tail\nfour\nfive\nsix\nseven\neight\nnine'; exec sleep 100" || exit 1
$TMUX set -g status off \; set -g window-size manual || exit 1
wait_for_text nine $TMUX capture-pane -p || exit 1

$TMUX copy-mode \; send -X search-backward mark \; send -X set-mark \; \
    send -X history-bottom || exit 1
mark 10 '5,4/6 [CCCCCmark]'
mark 7 '4,5/7 [CCCCmar]'
mark 33 '25,2/4 [AAAAAAAAAAbbbbbbbbbbCCCCCmark tai]'
mark 4 '1,5/10 [Cmar]'
mark 20 '5,3/4 [CCCCCmark tail]'

# The mark is below the end of the copy after a refresh.
$TMUX send -X cancel \; new-window '' \; resize-window -x 20 -y 6 || exit 1
input 'a\r\nb\r\nc\r\nd\r\ne\r\nf\r\ng\r\nh\r\nAAAAAAAAAAbbbbbbbbbbCCCCCmark tail\r\nj'
$TMUX copy-mode \; send -X history-bottom \; send -X end-of-line \; \
    send -X set-mark \; send -X history-top || exit 1
input '\033[3J'
$TMUX send -X refresh-from-pane || exit 1
$TMUX resize-window -x 9 || exit 1
check resized '0,0/7 [a]'
$TMUX send -X jump-to-mark || exit 1
check 'mark at width 9' '1,5/0 [j]'
mark 30 '0,0/5 [a]'
exit 0
