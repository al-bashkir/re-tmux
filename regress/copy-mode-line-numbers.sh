#!/bin/sh

# copy-mode-line-numbers shows line numbers at the left of copy mode: default
# (0 is the top visible line), absolute (the first line of history is 1),
# relative (to the cursor) and hybrid (the cursor line is absolute). The
# formats copy_position and copy_position_limit follow the numbering.
# Copy mode entered with the mouse has no line numbers.

PATH=/bin:/usr/bin
TERM=screen

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
TMUX="$TEST_TMUX -f/dev/null -Ltest"
TMUX2="${OUTER_TMUX:-$TEST_TMUX} -f/dev/null -Ltest2"
$TMUX kill-server 2>/dev/null
$TMUX2 kill-server 2>/dev/null

fail() { echo "$1"; $TMUX kill-server 2>/dev/null; $TMUX2 kill-server 2>/dev/null; exit 1; }
# The screen of the outer client, with each run of spaces made one space.
screen() { $TMUX2 capture-pane -p | sed 's/  */ /g; s/ *$//'; }

$TMUX new -d -x30 -y8 "seq 1 30; cat" || exit 1
$TMUX set -g status off || exit 1
$TMUX set -g mouse on || exit 1
$TMUX set -g copy-mode-position-format '#[align=right][#{copy_position}/#{copy_position_limit}]' || exit 1
$TMUX2 new -d -x30 -y8 "env TERM=xterm-256color $TMUX attach" || exit 1
sleep 1

[ "$($TMUX show -gwv copy-mode-line-numbers)" = off ] || fail "default is not off"
$TMUX set -w copy-mode-line-numbers bogus 2>/dev/null && fail "bogus accepted"
$TMUX show -gwv copy-mode-line-number-style >/dev/null || fail "no copy-mode-line-number-style"
$TMUX show -gwv copy-mode-current-line-number-style >/dev/null || fail "no copy-mode-current-line-number-style"

# check MODE EXPECTED-POSITION EXPECTED-SCREEN: enter copy mode, go up twice.
check() {
	$TMUX set -w copy-mode-line-numbers $1 || exit 1
	$TMUX copy-mode || exit 1
	$TMUX send -X cursor-up || exit 1
	$TMUX send -X cursor-up || exit 1
	sleep 0.5
	got=$($TMUX display -p '#{copy_position}/#{copy_position_limit}')
	[ "$got" = "$2" ] || fail "$1: position $got, want $2"
	got=$(screen)
	[ "$got" = "$3" ] || fail "$1: screen
$got
want
$3"
	$TMUX send -X cancel
}

check off 0/23 '24 [0/23]
25
26
27
28
29
30'
check default 0/23 ' 0 24 [0/23]
 1 25
 2 26
 3 27
 4 28
 5 29
 6 30
 7'
check absolute 24/31 ' 24 24 [24/31]
 25 25
 26 26
 27 27
 28 28
 29 29
 30 30
 31'
check relative 24/31 ' 5 24 [24/31]
 4 25
 3 26
 2 27
 1 28
 0 29
 1 30
 2'
check hybrid 24/31 ' 5 24 [24/31]
 4 25
 3 26
 2 27
 1 28
 29 29
 1 30
 2'

# goto-line counts from the first line of history in the absolute modes.
$TMUX set -w copy-mode-line-numbers absolute || exit 1
$TMUX copy-mode || exit 1
$TMUX send -X goto-line 12 || exit 1
sleep 0.5
[ "$($TMUX display -p '#{copy_position}')" = 12 ] || fail "goto-line 12: $($TMUX display -p '#{copy_position}')"
$TMUX send -X goto-line 999 || exit 1
[ "$($TMUX display -p '#{copy_position}')" = 24 ] || fail "goto-line 999: $($TMUX display -p '#{copy_position}')"
$TMUX send -X cancel

# The cursor does not go into the numbers: the first column of the text is
# column 5 of the screen.
$TMUX set -w copy-mode-line-numbers absolute || exit 1
$TMUX copy-mode || exit 1
$TMUX send -X start-of-line || exit 1
sleep 0.5
[ "$($TMUX2 display -p '#{cursor_x}')" = 4 ] || fail "cursor_x: $($TMUX2 display -p '#{cursor_x}')"
$TMUX send -X cancel

# A click that enters copy mode leaves the line numbers off.
$TMUX bind -n MouseDown1Pane copy-mode || exit 1
$TMUX2 send-keys -l "$(printf '\033[<0;5;3M\033[<0;5;3m')"
sleep 1
[ "$($TMUX display -p '#{pane_in_mode}')" = 1 ] || fail "click did not enter copy mode"
got=$(screen | head -1)
case "$got" in
' '*[0-9]' '[0-9]*) fail "line numbers after a click: $got" ;;
esac
$TMUX send -X cancel

$TMUX kill-server 2>/dev/null
$TMUX2 kill-server 2>/dev/null
exit 0
