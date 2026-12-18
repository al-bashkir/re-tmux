#!/bin/sh

# The prompt of a pane (command-prompt -P) puts the real terminal cursor at
# the end of the text, on the last row of the pane, and the cursor follows the
# text that is typed. A pane that is not at the left of the window has the
# column of the prompt added to the column of the pane.

PATH=/bin:/usr/bin
TERM=screen

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
TMUX="$TEST_TMUX -f/dev/null -Ltest"
TMUX2="${OUTER_TMUX:-$TEST_TMUX} -f/dev/null -Ltest2"
$TMUX kill-server 2>/dev/null
$TMUX2 kill-server 2>/dev/null

fail() { echo "$1"; $TMUX2 kill-server 2>/dev/null; $TMUX kill-server 2>/dev/null; exit 1; }

# Wait (at most 5 s) until the cursor of the outer terminal is where $1 says.
wait_cursor() {
	n=0
	while [ $n -lt 50 ]; do
		[ "$($TMUX2 display -p '#{cursor_flag} #{cursor_x} #{cursor_y}')" = "$1" ] && return 0
		sleep 0.1
		n=$((n+1))
	done
	return 1
}

$TMUX new -d -x60 -y12 cat || exit 1
$TMUX set -g status off
$TMUX set -s escape-time 0
$TMUX2 new -d -x60 -y12 "env TERM=xterm-256color $TMUX attach" || exit 1
sleep 1

# One pane: the prompt is "> abc" on the last row (row 11).
$TMUX command-prompt -P -b -p '>' -I abc 'set -g @r %%' || fail "command-prompt"
wait_cursor '1 5 11' || fail "one pane: $($TMUX2 display -p '#{cursor_flag} #{cursor_x} #{cursor_y}')"
$TMUX2 send-keys -l de
wait_cursor '1 7 11' || fail "typed text: $($TMUX2 display -p '#{cursor_flag} #{cursor_x} #{cursor_y}')"
$TMUX2 send-keys Escape
sleep 0.5

# A pane at the right: the column of the pane (30) is added.
$TMUX split-window -h -l 30 cat || fail "split-window"
sleep 0.5
$TMUX command-prompt -P -b -p '>' -I abc 'set -g @r %%' || fail "command-prompt, right pane"
wait_cursor '1 35 11' || fail "right pane: $($TMUX2 display -p '#{cursor_flag} #{cursor_x} #{cursor_y}')"

$TMUX2 kill-server 2>/dev/null
$TMUX kill-server 2>/dev/null
exit 0
