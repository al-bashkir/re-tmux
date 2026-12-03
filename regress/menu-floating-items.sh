#!/bin/sh

# The default pane menu hides the split and swap items for a floating pane.

PATH=/bin:/usr/bin
TERM=screen

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
TMUX="$TEST_TMUX -f/dev/null -Ltest"
$TMUX kill-server 2>/dev/null

OUT=$($TMUX start-server \; list-keys -T root MouseDown3Pane) || exit 1
$TMUX kill-server 2>/dev/null

for want in \
	'#{?#{!:#{pane_floating_flag}},Horizontal Split,}' \
	'#{?#{!:#{pane_floating_flag}},Vertical Split,}' \
	'#{?#{&&:#{!:#{pane_floating_flag}},#{>:#{window_panes},1}},Swap Up,}' \
	'#{?#{&&:#{!:#{pane_floating_flag}},#{>:#{window_panes},1}},Swap Down,}'; do
	echo "$OUT" | grep -qF "$want" || { echo "missing: $want"; exit 1; }
done
exit 0
