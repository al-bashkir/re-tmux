#!/bin/sh

# A pane whose cell is one line high keeps one line when the pane border
# status is at the top (tmux d565fd3b54 "Do not create zero size panes"): the
# line for the status is not taken from it. Every pane has at least one line
# in the layouts of a window that is too short for the panes.

PATH=/bin:/usr/bin
TERM=screen

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
TMUX="$TEST_TMUX -f/dev/null -Ltest"
$TMUX kill-server 2>/dev/null

fail() { echo "$1"; $TMUX kill-server 2>/dev/null; exit 1; }
min_height() { $TMUX list-panes -F '#{pane_height}' | sort -n | head -1; }

$TMUX new -d -x80 -y5 'sleep 100' || exit 1
$TMUX set -g status off || exit 1
$TMUX set -g pane-border-status top || exit 1
$TMUX splitw -d -v 'sleep 100' || fail "splitw"

for layout in main-horizontal-mirrored main-horizontal even-vertical tiled; do
	$TMUX select-layout $layout || fail "select-layout $layout"
	[ "$(min_height)" -ge 1 ] || fail "$layout: a pane has no line: $($TMUX list-panes -F '#{pane_id} #{pane_height}' | tr '\n' ' ')"
done

# Every pane of a window with many panes too: the panes that do not fit are
# refused, not made empty.
for i in 1 2 3 4; do
	$TMUX splitw -d -v 'sleep 100' 2>/dev/null
done
for layout in main-horizontal-mirrored even-vertical; do
	$TMUX select-layout $layout || fail "select-layout $layout"
	[ "$(min_height)" -ge 1 ] || fail "$layout, many: a pane has no line: $($TMUX list-panes -F '#{pane_id} #{pane_height}' | tr '\n' ' ')"
done

$TMUX display -p ok >/dev/null || fail "server gone"
$TMUX kill-server 2>/dev/null
exit 0
