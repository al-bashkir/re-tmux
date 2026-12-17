#!/bin/sh

# A popup that is not the width of the terminal and whose program scrolls it
# by one line after it was drawn, on a terminal that cannot scroll a part of a
# line: the whole popup is drawn again, so the lines that the program did not
# write again move up (with a border and without), and the text around the
# popup keeps its place.

PATH=/bin:/usr/bin
TERM=screen

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
TMUX="$TEST_TMUX -f/dev/null -Ltest"
TMUX2="${OUTER_TMUX:-$TEST_TMUX} -f/dev/null -Ltest2"
$TMUX kill-server 2>/dev/null
$TMUX2 kill-server 2>/dev/null

fail() { echo "$1"; $TMUX2 kill-server 2>/dev/null; $TMUX kill-server 2>/dev/null; exit 1; }

# Wait (at most 5 s) until a row of the outer terminal has a text.
wait_row() {
	n=0
	while [ $n -lt 50 ]; do
		[ "$($TMUX2 capture-pane -p | sed -n "$1p")" = "$2" ] && return 0
		sleep 0.1
		n=$((n+1))
	done
	return 1
}

# A row of the outer terminal without a border: the text of the popup (20
# columns) between the text of the window, and the number of the line.
plain() { printf '==========%-20s======================== %s' "$1" "$2"; }
# The same with a border (18 columns inside).
boxed() { printf '==========│%-18s│======================== %s' "$1" "$2"; }

# The program writes three lines, waits until the popup is drawn, and writes
# two lines more: the popup scrolls two times.
prog='echo a; echo b; echo c; sleep 1; echo d; echo e; sleep 100'

$TMUX new -d -x60 -y12 "sh -c 'i=0; while [ \$i -lt 11 ]; do
	echo ====================================================== \$i; i=\$((i+1)); done; sleep 100'" || exit 1
$TMUX set -g status off
$TMUX2 new -d -x60 -y12 "env TERM=screen $TMUX -u attach" || exit 1
sleep 1

# No border: the popup is the columns 10 to 29 of the rows 2 to 5.
$TMUX display-popup -B -x10 -y5 -w20 -h4 -E "$prog" >/dev/null 2>&1 &
wait_row 2 "$(plain c 1)" || fail "row 2, no border: $($TMUX2 capture-pane -p | sed -n 2p)"
want=$(printf '%s\n' '====================================================== 0' \
	"$(plain c 1)" "$(plain d 2)" "$(plain e 3)" "$(plain '' 4)" \
	'====================================================== 5')
got=$($TMUX2 capture-pane -p | sed -n 1,6p)
[ "$got" = "$want" ] || fail "no border: [$got]"
$TMUX display-popup -C
sleep 0.5

# A border: the popup is the columns 10 to 29 of the rows 2 to 7.
$TMUX display-popup -b single -x10 -y7 -w20 -h6 -E "$prog" >/dev/null 2>&1 &
wait_row 3 "$(boxed c 2)" || fail "row 3, border: $($TMUX2 capture-pane -p | sed -n 3p)"
want=$(printf '%s\n' '====================================================== 0' \
	'==========┌──────────────────┐======================== 1' \
	"$(boxed c 2)" "$(boxed d 3)" "$(boxed e 4)" "$(boxed '' 5)" \
	'==========└──────────────────┘======================== 6' \
	'====================================================== 7')
got=$($TMUX2 capture-pane -p | sed -n 1,8p)
[ "$got" = "$want" ] || fail "border: [$got]"

$TMUX2 kill-server 2>/dev/null
$TMUX kill-server 2>/dev/null
exit 0
