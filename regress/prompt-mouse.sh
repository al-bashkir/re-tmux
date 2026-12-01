#!/bin/sh

# A click of the first button on the prompt moves the cursor to the character
# under it, and a click on one of the inline completions takes it. This is for
# the prompt of the client (the status line) and for the prompt of a pane.

PATH=/bin:/usr/bin
TERM=screen

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
TMUX="$TEST_TMUX -f/dev/null -Ltest"
TMUX2="${OUTER_TMUX:-$TEST_TMUX} -f/dev/null -Ltest2"
$TMUX kill-server 2>/dev/null
$TMUX2 kill-server 2>/dev/null

fail() { echo "$1"; $TMUX kill-server 2>/dev/null; $TMUX2 kill-server 2>/dev/null; exit 1; }

$TMUX new -d -x60 -y10 cat || exit 1
$TMUX set -g mouse on
$TMUX set -s escape-time 0
$TMUX2 new -d -x60 -y10 "env TERM=xterm-256color $TMUX attach" || exit 1
sleep 1

# A click (press and release) at column $1 and row $2, from 1.
click() {
	$TMUX2 send-keys -l "$(printf '\033[<0;%s;%sM\033[<0;%s;%sm' "$1" "$2" "$1" "$2")"
	sleep 0.3
}

# $1: the prompt flag P for a pane prompt or nothing; $2: the row of the prompt (from 1).
run() {
	flag=$1
	row=$2

	# The cursor goes to the third character; X is typed there.
	$TMUX set -g @r none
	$TMUX command-prompt $flag -b -p '>' -I abcdef "set -g @r '%%'" || fail "command-prompt $flag"
	sleep 0.4
	# The text starts in column 3 (after "> "): the click on column 5 is on the c.
	click 5 "$row"
	$TMUX2 send-keys -l X
	$TMUX2 send-keys Enter
	sleep 0.4
	got=$($TMUX show -gqv @r)
	[ "$got" = abXcdef ] || fail "click in the text ($flag): '$got'"

	# A click past the end of the text puts the cursor at the end.
	$TMUX command-prompt $flag -b -p '>' -I abcdef "set -g @r '%%'" || fail "command-prompt $flag"
	sleep 0.4
	$TMUX2 send-keys C-a
	click 40 "$row"
	$TMUX2 send-keys -l Y
	$TMUX2 send-keys Enter
	sleep 0.4
	got=$($TMUX show -gqv @r)
	[ "$got" = abcdefY ] || fail "click past the text ($flag): '$got'"

	# Two Tab keys: the first adds the common prefix, the second shows the matches
	# after the text. A click on the first one takes it.
	$TMUX command-prompt $flag -b -p '>' -I 'show-' "set -g @r '%%'" || fail "command-prompt $flag"
	sleep 0.4
	$TMUX2 send-keys Tab
	sleep 0.3
	line=$($TMUX2 capture-pane -p | sed -n "${row}p")
	case "$line" in
	"> show- show-buffer"*) ;;
	*) fail "no completions ($flag): '$line'" ;;
	esac
	# The text "> show-" is 7 cells, the completions start with a space, the first
	# name in cell 9 (column 9 from 1).
	click 10 "$row"
	$TMUX2 send-keys Enter
	sleep 0.4
	got=$($TMUX show -gqv @r)
	[ "$got" = "show-buffer " ] || fail "click on a completion ($flag): '$got'"
}

run "" 10
# The pane has 9 rows: the prompt is on the last one.
run "-P" 9

# The prompt of a mode is on the last row of the pane too: the filter of choose-tree.
$TMUX choose-tree -w || fail "choose-tree"
sleep 0.5
$TMUX2 send-keys f
sleep 0.3
$TMUX2 send-keys -l xyz
sleep 0.3
# "(filter) " takes the columns 1 to 9: the click on column 11 is on the y.
click 11 9
$TMUX2 send-keys -l Q
sleep 0.3
line=$($TMUX2 capture-pane -p | sed -n 9p)
case "$line" in
"(filter) xQyz"*) ;;
*) fail "click in the prompt of a mode: '$line'" ;;
esac
$TMUX2 send-keys Escape
sleep 0.3
$TMUX2 send-keys q
sleep 0.3

$TMUX kill-server 2>/dev/null
$TMUX2 kill-server 2>/dev/null
exit 0
