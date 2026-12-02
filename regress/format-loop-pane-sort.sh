#!/bin/sh

# The P: loop sorts panes by ID (the default), by index (i) or by Z order (z),
# with r to reverse the order. Any other letter is the ID order.

PATH=/bin:/usr/bin
TERM=screen

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
TMUX="$TEST_TMUX -f/dev/null -Ltest"
$TMUX kill-server 2>/dev/null
sleep 0.3

fail() { echo "$1"; $TMUX kill-server 2>/dev/null; exit 1; }
# test_format format expected
test_format() {
	out=$($TMUX display-message -p -t s "$1")
	[ "$out" = "$2" ] || fail "'$1': expected '$2', got '$out'"
}

# %0 %1 %2 are tiled and %3 %4 are floating. After the swap the index order
# is %2 %0 %1 %3 %4, and the floating panes are above the tiled ones: %4 is
# the topmost.
$TMUX new -d -s s -x80 -y24 'sleep 100' || exit 1
$TMUX set -g status off || exit 1
$TMUX split-window -d -t s 'sleep 100' || exit 1
$TMUX split-window -d -t s 'sleep 100' || exit 1
$TMUX new-pane -d -x 10 -y 5 -X 3 -Y 1 'sleep 100' || exit 1
$TMUX new-pane -d -x 10 -y 5 -X 20 -Y 1 'sleep 100' || exit 1
$TMUX swap-pane -d -s %0 -t %2 || exit 1
[ "$($TMUX list-panes -F '#{pane_id}' | tr '\n' ' ')" = '%2 %0 %1 %3 %4 ' ] || fail "start"

test_format '#{P:#{pane_id} }' '%0 %1 %2 %3 %4 '
test_format '#{P/r:#{pane_id} }' '%4 %3 %2 %1 %0 '
test_format '#{P/i:#{pane_id} }' '%2 %0 %1 %3 %4 '
test_format '#{P/ir:#{pane_id} }' '%4 %3 %1 %0 %2 '
test_format '#{P/z:#{?pane_floating_flag,#{pane_id} ,}}' '%4 %3 '
test_format '#{P/zr:#{?pane_floating_flag,#{pane_id} ,}}' '%3 %4 '
test_format '#{P/z:#{?pane_floating_flag,,#{pane_id} }}' '%2 %0 %1 '
test_format '#{P/x:#{pane_id} }' '%0 %1 %2 %3 %4 '
test_format '#{P/n:#{pane_id} }' '%0 %1 %2 %3 %4 '
test_format '#{P/i:#{pane_id}#{?loop_last_flag,,-}}' '%2-%0-%1-%3-%4'

$TMUX kill-server 2>/dev/null
exit 0
