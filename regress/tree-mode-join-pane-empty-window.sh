#!/bin/sh

# join-pane takes the last pane out of a window before that window is
# destroyed. The window has no active pane for a moment, and a tree mode that
# is open in the destination pane rebuilds the tree in that moment. The server
# must not crash.

PATH=/bin:/usr/bin
TERM=screen

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
TMUX="$TEST_TMUX -Ltest -f/dev/null"
$TMUX kill-server 2>/dev/null

$TMUX new -d -s s1 -x80 -y24 cat || exit 1
side=$($TMUX split-window -d -P -F '#{pane_id}' -t s1:0 cat) || exit 1
$TMUX break-pane -d -s "$side" || exit 1
(printf 'choose-tree -w\n'
 sleep 1
 $TMUX join-pane -d -s "$side" -t s1:0.0
 sleep 1) | $TMUX -C attach -t s1 >/dev/null
out=$($TMUX display-message -p alive 2>&1)
$TMUX kill-server 2>/dev/null
[ "$out" = "alive" ] || { echo "got: $out"; exit 1; }
exit 0
