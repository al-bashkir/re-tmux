#!/bin/sh

# display-popup -s and -S set the style of the inside and of the border of a
# popup, and when the client already has a popup they change the styles of that
# popup. The colours are read from the outer screen with the attributes.

PATH=/bin:/usr/bin
TERM=screen

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
TMUX="$TEST_TMUX -f/dev/null -Ltest"
TMUX2="${OUTER_TMUX:-$TEST_TMUX} -f/dev/null -Ltest2"
$TMUX kill-server 2>/dev/null
$TMUX2 kill-server 2>/dev/null

fail() { echo "$1"; $TMUX2 capture-pane -pe | cat -v; $TMUX kill-server 2>/dev/null; $TMUX2 kill-server 2>/dev/null; exit 1; }
ESC=$(printf '\033')
# wait_row ROW TEXT: wait (at most 5 s) until the row ROW (1-based) of the outer
# screen, with the attributes, has TEXT (a fixed string with ESC for the
# escape character).
wait_row() {
	n=0
	until $TMUX2 capture-pane -pe | sed -n "$1p" | grep -qF -- "$2"; do
		n=$((n + 1))
		[ $n -lt 50 ] || fail "row $1 has no '$2'"
		sleep 0.1
	done
}
# The popup below has the rows 8 to 12 (1-based). Row 8 is its top border, and
# row 9 has the left border and the inside.

$TMUX new -d -x80 -y24 cat || exit 1
$TMUX set -g status off || exit 1
$TMUX2 new -d -x80 -y24 "env TERM=xterm-256color LC_ALL=C.UTF-8 $TMUX -u attach" || exit 1
sleep 1

# The command waits for the popup to close.
$TMUX display-popup -x 2 -y 12 -w 20 -h 5 -T tt -s fg=red,bg=blue -S fg=green,bg=yellow 'sleep 100' &
# The border is green on yellow (32, 43), the inside red on blue (31, 44).
wait_row 8 "${ESC}[32m${ESC}[43m"
wait_row 9 "${ESC}[31m${ESC}[44m"

# The same popup, with the styles of a later command (the style that a
# command does not give is the one of the options).
c=$($TMUX list-clients -F '#{client_name}')
$TMUX display-popup -c "$c" -s bg=cyan -S fg=magenta || fail "modify"
wait_row 8 "${ESC}[35m"
wait_row 9 "${ESC}[46m"
$TMUX2 capture-pane -pe | sed -n 8p | grep -qF "${ESC}[43m" && fail "the old border colour is still there"
$TMUX2 capture-pane -pe | sed -n 9p | grep -qF "${ESC}[44m" && fail "the old inside colour is still there"

$TMUX kill-server 2>/dev/null
$TMUX2 kill-server 2>/dev/null
exit 0
