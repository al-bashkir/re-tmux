#!/bin/sh

# recentre-top-bottom (C-l in emacs copy mode) puts the cursor line in the
# middle of the pane, then at the top, then at the bottom, and again. Moving
# the cursor to another line starts the cycle again at the middle.

PATH=/bin:/usr/bin
TERM=screen

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
TMUX="$TEST_TMUX -f/dev/null -Ltest"
$TMUX kill-server 2>/dev/null

fail() { echo "$1"; $TMUX kill-server 2>/dev/null; exit 1; }
pos() { $TMUX display -p '#{copy_cursor_y} #{scroll_position}'; }

$TMUX new -d -x30 -y11 "seq 1 100; cat" || exit 1
$TMUX set -g status off || exit 1
sleep 1

$TMUX list-keys -T copy-mode | grep -q 'C-l .*send-keys -X recentre-top-bottom' ||
	fail "C-l is not bound to recentre-top-bottom"

$TMUX copy-mode || exit 1
$TMUX send -X goto-line 40 || exit 1
$TMUX send -X top-line || exit 1
$TMUX send -X cursor-down || exit 1
$TMUX send -X cursor-down || exit 1
[ "$(pos)" = "2 40" ] || fail "start: $(pos)"

# check NAME EXPECTED: one more recentre-top-bottom.
check() {
	$TMUX send -X recentre-top-bottom || fail "$1: command failed"
	[ "$(pos)" = "$2" ] || fail "$1: $(pos), want $2"
}
check "1 (middle)" "5 43"
check "2 (top)" "0 38"
check "3 (bottom)" "10 48"
check "4 (middle)" "5 43"
check "5 (top)" "0 38"
check "6 (bottom)" "10 48"

# Another line starts again at the middle.
$TMUX send -X cursor-down || exit 1
[ "$(pos)" = "10 47" ] || fail "moved: $(pos)"
check "after a move (middle)" "5 42"
check "after a move (top)" "0 37"

# At the first line of history nothing can scroll.
$TMUX send -X history-top || exit 1
check "history-top 1" "0 90"
check "history-top 2" "0 90"
check "history-top 3" "0 90"

$TMUX kill-server 2>/dev/null
exit 0
