#!/bin/sh

# The default pane menu (right click on a pane) has a Paste item, shown when
# there is a buffer and the pane is not in a mode.

PATH=/bin:/usr/bin
TERM=screen

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
TMUX="$TEST_TMUX -f/dev/null -Ltest"
$TMUX kill-server 2>/dev/null
trap "$TMUX kill-server 2>/dev/null" 0 1 15

$TMUX new -d || exit 1
out=$($TMUX list-keys -T root MouseDown3Pane)
case "$out" in
*'Paste #[underscore]#{=/9/...:buffer_sample}'*' p { paste-buffer }'*) ;;
*) echo "no paste item: $out"; exit 1 ;;
esac
exit 0
