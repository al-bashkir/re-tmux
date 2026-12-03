#!/bin/sh

# The prompt mark of a line (OSC 133;A) stays on the line when the line is
# cleared (tmux 7383c04205): previous-prompt in copy mode finds a prompt whose
# line was cleared with ESC [ 2 K after the mark.

PATH=/bin:/usr/bin
TERM=screen

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
TMUX="$TEST_TMUX -f/dev/null -Ltest"
$TMUX kill-server 2>/dev/null

fail() { echo "$1"; $TMUX kill-server 2>/dev/null; exit 1; }

# Line 2 (row 2) is marked as a prompt, written and cleared. Rows 3 to 5 hold text.
$TMUX new -d -x40 -y12 "printf 'r0\r\nr1\r\n\033]133;A\007prompt\033[2K\r\nr3\r\nr4\r\nr5'; cat" || exit 1
sleep 1
$TMUX copy-mode -t0 || fail "copy-mode failed"
[ "$($TMUX display-message -p -t0 '#{copy_cursor_y}')" = 5 ] || fail "cursor not on row 5"
$TMUX send -t0 -X previous-prompt || fail "previous-prompt failed"
[ "$($TMUX display-message -p -t0 '#{copy_cursor_y}')" = 2 ] || fail "previous-prompt did not find the cleared prompt line"

$TMUX kill-server 2>/dev/null
exit 0
