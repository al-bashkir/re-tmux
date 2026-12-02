#!/bin/sh

# tmux fe1b877410: a mouse drag that starts on the end of a selection moves
# that end (the nearer end, if the drag starts inside the selection), and the
# drag that starts outside the selection makes a new selection as before.

PATH=/bin:/usr/bin
TERM=screen

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
TMUX="$TEST_TMUX -f/dev/null -Ltest"
TMUX2="${OUTER_TMUX:-$TEST_TMUX} -f/dev/null -Ltest2"
$TMUX kill-server 2>/dev/null
$TMUX2 kill-server 2>/dev/null

fail() { echo "$1"; $TMUX kill-server 2>/dev/null; $TMUX2 kill-server 2>/dev/null; exit 1; }
# Send mouse events, as SGR sequences, to the client that runs in the outer server.
mouse() { $TMUX2 send-keys -t "$OUTER" -l "$(printf "$1")"; sleep 0.3; }

$TMUX new -d -x40 -y10 'i=0; while [ $i -lt 8 ]; do printf "line %02d abcdefghij\n" $i; i=$((i + 1)); done; cat' || exit 1
$TMUX set -g status off || exit 1
$TMUX set -g mouse on || exit 1
$TMUX2 new-session -d -x40 -y10 "env TERM=xterm-256color $TMUX attach" || exit 1
sleep 1
OUTER=$($TMUX2 list-panes -F '#{pane_id}' | head -1)
[ -n "$OUTER" ] || fail "no outer pane"

# Select from column 2 of row 2 to column 6 of row 4 with the keys.
select_text() {
	$TMUX copy-mode || fail "copy-mode"
	$TMUX send-keys -X history-top
	$TMUX send-keys -N2 -X cursor-down
	$TMUX send-keys -X start-of-line
	$TMUX send-keys -N2 -X cursor-right
	$TMUX send-keys -X begin-selection
	$TMUX send-keys -N2 -X cursor-down
	$TMUX send-keys -N4 -X cursor-right
}
# check name expected-buffer: a drag in the sequence $seq ends the mode and copies the selection.
chk() {
	got=$($TMUX show-buffer 2>&1 | tr '\n' '|')
	$TMUX delete-buffer 2>/dev/null
	[ "$got" = "$2" ] || fail "$1: expected [$2], got [$got]"
	[ "$($TMUX display-message -p '#{pane_in_mode}')" = 0 ] || fail "$1: still in copy mode"
}

# The mouse positions are columns and rows from 1: the selection starts at 3,3 and ends at 7,5.
select_text
mouse '\033[<0;7;5M\033[<32;7;6M\033[<32;7;7M\033[<0;7;7m'
chk "from the end down" 'ne 02 abcdefghij|line 03 abcdefghij|line 04 abcdefghij|line 05 abcdefghij|line 0'

select_text
mouse '\033[<0;3;3M\033[<32;3;2M\033[<32;3;1M\033[<0;3;1m'
chk "from the start up" 'ne 00 abcdefghij|line 01 abcdefghij|line 02 abcdefghij|line 03 abcdefghij|line 0'

select_text
mouse '\033[<0;5;4M\033[<32;6;4M\033[<32;9;4M\033[<0;9;4m'
chk "from inside" 'abcdefghij|line 0'

select_text
mouse '\033[<0;12;8M\033[<32;13;8M\033[<32;14;8M\033[<0;14;8m'
chk "from outside" 'de'

$TMUX kill-server 2>/dev/null
$TMUX2 kill-server 2>/dev/null
exit 0
