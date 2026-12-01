#!/bin/sh

# The default pane menu hides Swap Marked for a floating pane (tmux
# de60750506, because floating panes cannot be swapped yet). The oracle
# /usr/bin/tmux 3.8 fails this on purpose: a later commit lets floating panes
# be swapped and shows the item again.

PATH=/bin:/usr/bin
TERM=screen

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
TMUX="$TEST_TMUX -f/dev/null -Ltest"
$TMUX kill-server 2>/dev/null

OUT=$($TMUX start-server \; list-keys -T root MouseDown3Pane) || exit 1
$TMUX kill-server 2>/dev/null

want='#{?#{!:#{pane_floating_flag}},#{?pane_marked_set,,-}Swap Marked,}'
echo "$OUT" | grep -qF "$want" || { echo "missing: $want"; exit 1; }
exit 0
