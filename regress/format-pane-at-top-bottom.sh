#!/bin/sh

# #{pane_at_top} and #{pane_at_bottom} are 1 or 0, so #{?...} can test them.

PATH=/bin:/usr/bin
TERM=screen

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
TMUX="$TEST_TMUX -Ltest"
$TMUX kill-server 2>/dev/null

$TMUX -f/dev/null new -d -x80 -y24 || exit 1
$TMUX splitw -v || exit 1
F='#{pane_at_top}#{pane_at_bottom} #{?pane_at_top,top,-} #{?pane_at_bottom,bottom,-}'
top=$($TMUX display -p -t:.0 "$F")
bottom=$($TMUX display -p -t:.1 "$F")
$TMUX kill-server 2>/dev/null

[ "$top" = "10 top -" ] || { echo "top pane: [$top]"; exit 1; }
[ "$bottom" = "01 - bottom" ] || { echo "bottom pane: [$bottom]"; exit 1; }
exit 0
