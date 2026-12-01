#!/bin/sh

# A rectangle selection can extend past the end of the line the cursor is on,
# as in vi with virtualedit=block; without a rectangle the cursor stays on the
# line.

PATH=/bin:/usr/bin
TERM=screen

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
TMUX="$TEST_TMUX -f/dev/null -Ltest"
$TMUX kill-server 2>/dev/null

fail() { echo "$1"; $TMUX kill-server 2>/dev/null; exit 1; }

$TMUX new -d -x30 -y6 "printf 'abc\nlonger line of text\nxy\n'; sleep 100" || exit 1
sleep 1
cx() { $TMUX display -p '#{copy_cursor_x}'; }
cy() { $TMUX display -p '#{copy_cursor_y}'; }
right() { for i in 1 2 3 4 5 6 7 8; do $TMUX send-keys -X cursor-right; done; }
start() {
	$TMUX send-keys -X top-line || fail "top-line"
	$TMUX send-keys -X start-of-line || fail "start-of-line"
}

$TMUX copy-mode || exit 1

# Without a selection the cursor stops at the end of "abc".
start
[ "$(cy)" = 0 ] || fail "the cursor is on line $(cy)"
right
end=$(cx)
[ "$end" -le 4 ] || fail "no selection: the cursor is at $end"

# With a selection that is not a rectangle it stops there too.
start
$TMUX send-keys -X begin-selection
right
[ "$(cx)" = "$end" ] || fail "selection: the cursor is at $(cx), not $end"
$TMUX send-keys -X clear-selection

# A rectangle selection goes on to the 8 columns that were asked for.
start
$TMUX send-keys -X rectangle-on
$TMUX send-keys -X begin-selection
right
[ "$(cx)" -ge 8 ] || fail "rectangle: the cursor is at $(cx), not 8"
[ "$(cx)" -gt "$end" ] || fail "rectangle: the cursor is at $(cx), not past $end"

$TMUX kill-server 2>/dev/null
exit 0
