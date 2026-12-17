#!/bin/sh

# Insert line and delete line inside a scroll region move the lines of the
# region. tmux 3.8 then clears the wrapped flag of the line before the cleared
# range (grid_clear with a count of lines that wraps in u_int does not clear a
# line, but grid_clear_lines still clears the flag). So a wrapped line that the
# move brings next to the cleared range is not joined to the line below it.

PATH=/bin:/usr/bin
TERM=screen

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
TMUX="$TEST_TMUX -f/dev/null -Ltest"
$TMUX kill-server 2>/dev/null
DIR=$(mktemp -d) || exit 1

fail() { echo "$1"; $TMUX kill-server 2>/dev/null; rm -rf "$DIR"; exit 1; }

# run_case NAME OUTPUT WANT: a pane of 10x6 prints OUTPUT, and capture-pane -pJ
# gives WANT ("|" ends each line).
run_case() {
	$TMUX new -d -x10 -y6 "printf '$2'; touch $DIR/$1; sleep 100" || fail "$1: new"
	n=0
	while [ ! -e "$DIR/$1" ]; do
		n=$((n + 1))
		[ $n -gt 100 ] && fail "$1: no output of the pane"
		sleep 0.1
	done
	n=0
	while ! $TMUX capture-pane -p | grep -q .; do
		n=$((n + 1))
		[ $n -gt 100 ] && fail "$1: empty pane"
		sleep 0.1
	done
	sleep 0.3
	got=$($TMUX capture-pane -pJ | sed 's/$/|/')
	$TMUX display -p ok >/dev/null 2>&1 || fail "$1: the server exited"
	[ "$got" = "$3" ] || fail "$1: got '$got', want '$3'"
	$TMUX kill-server 2>/dev/null
	# The server has exited when its socket does not answer.
	n=0
	while $TMUX display -p ok >/dev/null 2>&1; do
		n=$((n + 1))
		[ $n -gt 100 ] && fail "$1: the server did not exit"
		sleep 0.1
	done
}

# Insert line at the top of the region 1-5: the wrapped line CCCCCCCCCC/CC
# moves down by one line and its flag is cleared.
run_case il 'A\r\nB\r\nCCCCCCCCCCCC\r\nD\033[1;5r\033[L' '|
A|
B|
CCCCCCCCCC|
CC|
|'

# Delete line at the top of the region 1-5: EEEEEEEEEE/EE moves up and its flag
# is cleared, and the last line of the region is empty.
run_case dl 'A\r\nB\r\nC\r\nD\r\nEEEEEEEEEEEE\033[1;5r\033[M' 'B|
C|
D|
EEEEEEEEEE|
|
EE|'

rm -rf "$DIR"
exit 0
