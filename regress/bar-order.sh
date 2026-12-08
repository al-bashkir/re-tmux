#!/bin/sh

# Fails on tmux 3.8 on purpose: retmux feature, tmux 3.8 has no @bar status bar.
#
# The words of @bar are drawn in the order they are written, and the word fill is the free space:
# words before the first fill are at the left, words after the last fill at the right, words
# between two fills in the centre. status-left and status-right are the options of tmux, drawn as
# tmux draws them (a format, with strftime, cut to status-left-length and status-right-length,
# with the style status-left-style, and a #[fg=...] in the text works).

PATH=/bin:/usr/bin
TERM=screen

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
TMUX="$TEST_TMUX -f/dev/null -Ltest"
TMUX2="${OUTER_TMUX:-$TEST_TMUX} -f/dev/null -Ltest2"
. ./regress-common.inc

cleanup() {
	stop_server $TMUX2
	stop_server $TMUX
}
fail() { echo "$1"; echo "$($TMUX2 capture-pane -ep -t0 2>&1 | tr '\033' E)"; cleanup; exit 1; }

# wait_until MESSAGE COMMAND: wait (at most about 15 s) until the command succeeds.
wait_until() {
	n=0
	while ! eval "$2"; do
		n=$((n + 1))
		[ $n -le 300 ] || fail "$1"
		sleep 0.05
	done
}

E=$(printf '\033')
# row N: the row N of the screen counted from the bottom (1 is the last one), without the codes
# and the spaces at the end. styled_row N: the same with the codes.
row() { $TMUX2 capture-pane -p -t0 | tail -n "$1" | head -n 1 | sed 's/ *$//'; }
styled_row() { $TMUX2 capture-pane -ep -t0 | tail -n "$1" | head -n 1; }
# wait_row MESSAGE TEXT: wait until the bar (the last row) is TEXT.
wait_row() {
	want=$2
	wait_until "$1" '[ "$(row 1)" = "$want" ]'
}
# before TEXT: the codes of the last row up to the first TEXT.
before() { styled_row 1 | sed "s/$1.*//"; }
# last_codes TEXT: the sequences of codes that apply to the first TEXT of the last row (those after the last reset).
last_codes() { before "$1" | sed "s/.*${E}\[0m//" | grep -o "${E}\[[0-9;]*m"; }
# has_code TEXT CODE: the last sequence before TEXT has the code (as 1 or 38;5;196).
has_code() { last_codes "$1" | grep -q "[[;]$2[;m]"; }
# col TEXT: the column (from 1) where TEXT is in the bar; 0 when it is not there.
col() { row 1 | awk -v t="$1" '{ print index($0, t) }'; }

stop_server $TMUX2
stop_server $TMUX

$TMUX new -d -x80 -y24 -s main -n nvim cat || fail "new failed"
$TMUX new-window -d -n zsh cat || fail "new-window failed"
$TMUX select-window -t main:1 || fail "select-window failed"
$TMUX set -sa terminal-features ',xterm-256color:RGB' || fail "set failed"
$TMUX set -s escape-time 0 || fail "set failed"
$TMUX set -g status-left LEFT || fail "set failed"
$TMUX set -g status-right RIGHT || fail "set failed"
$TMUX2 new -d -x80 -y24 "env TERM=xterm-256color LC_ALL=C.UTF-8 $TMUX -u attach -t main" ||
	fail "new failed"
wait_until "the client did not attach" '[ -n "$($TMUX list-clients 2>/dev/null)" ]'

# The words in the order they are written, all at the left.
$TMUX set -g @bar "status-right sessions windows" || fail "set failed"
wait_row "RIGHT is not at column 0 before the sessions and the tabs" "RIGHT main  0 nvim-  1 zsh*"
$TMUX set -g @bar "status-left windows sessions" || fail "set failed"
wait_row "LEFT is not at column 0 before the tabs and the sessions" "LEFT 0 nvim-  1 zsh*  main"
$TMUX set -g @bar "windows status-left status-right" || fail "set failed"
wait_row "the sides are not after the tabs" " 0 nvim-  1 zsh* LEFTRIGHT"

# fill: the free space. One fill puts the words after it at the right edge.
$TMUX set -g @bar "sessions windows fill status-right" || fail "set failed"
wait_until "RIGHT is not at the right edge" 'row 1 | grep -q "RIGHT$"'
[ "$(row 1 | wc -m)" = 81 ] || fail "RIGHT is not in the last column"
row 1 | grep -q "^ main  0 nvim-  1 zsh\* " || fail "the sessions and the tabs are not at the left"

# Two fills: the words between them are in the centre.
$TMUX set -g @bar "sessions fill windows fill status-right" || fail "set failed"
wait_until "RIGHT is not at the right edge (centre)" 'row 1 | grep -q "RIGHT$"'
row 1 | grep -q "^ main " || fail "the sessions are not at the left"
tabs=$(col "0 nvim")
right=$(col RIGHT)
[ "$tabs" -gt 7 ] || fail "the tabs are not after the sessions (column $tabs)"
[ $((tabs + 19)) -lt "$right" ] || fail "the tabs are not before RIGHT (column $tabs, RIGHT $right)"

# The text of status-left is cut to status-left-length, as tmux does.
$TMUX set -g status-left LEFTLEFTLEFT || fail "set failed"
$TMUX set -g status-left-length 4 || fail "set failed"
$TMUX set -g @bar "status-left sessions" || fail "set failed"
wait_row "status-left is not cut to 4" "LEFT main"
$TMUX set -g status-left-length 10 || fail "set failed"
wait_row "status-left is not cut to 10" "LEFTLEFTLE main"
$TMUX set -g status-left LEFT || fail "set failed"

# The text of status-right is a format with its own styles; its colour is that of the text.
$TMUX set -g status-right '#[fg=colour196]RIGHT' || fail "set failed"
$TMUX set -g @bar "sessions fill status-right" || fail "set failed"
wait_until "RIGHT is not at the right edge (colour)" 'row 1 | grep -q "RIGHT$"'
has_code RIGHT "38;5;196" || fail "RIGHT is not red"
# The style of the side: status-left-style and status-right-style.
$TMUX set -g status-right RIGHT || fail "set failed"
$TMUX set -g status-right-style bg=colour33 || fail "set failed"
wait_until "RIGHT has no blue background" 'has_code RIGHT "48;5;33"'
$TMUX set -gu status-right-style || fail "set failed"
wait_until "the style of RIGHT is not back" '! has_code RIGHT "48;5;33"'

# strftime works in the text of the sides: %H is the hour.
$TMUX set -g status-right 'h%H:' || fail "set failed"
wait_until "%H is not the hour" 'row 1 | grep -q "h[0-9][0-9]:$"'
# The words that follow the side have the colours of the bar again.
$TMUX set -g status-left '#[fg=colour196,bg=colour33]LEFT' || fail "set failed"
$TMUX set -g @bar "status-left sessions" || fail "set failed"
wait_row "the sessions do not follow status-left" "LEFT main"
has_code main 48';'2';'80';'250';'123 || fail "main has no green background after status-left"
styled_row 1 | sed "s/.*LEFT//; s/main.*//" | grep -q "48;5;33" && fail "the colour of status-left runs on"

# The bar is off again: the line of tmux.
$TMUX set -gu @bar || fail "set failed"
$TMUX set -g status-left '[#{session_name}] ' || fail "set failed"
wait_until "the line of tmux is not back" 'row 1 | grep -q "^\[main\]"'

cleanup
exit 0
