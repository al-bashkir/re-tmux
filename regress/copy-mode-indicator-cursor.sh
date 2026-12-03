#!/bin/sh

# The copy mode indicator (copy-mode-position-format) is drawn again when the
# cursor moves, so it can show the position of the cursor.

PATH=/bin:/usr/bin
TERM=screen

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
TMUX="$TEST_TMUX -f/dev/null -Ltest"
TMUX2="${OUTER_TMUX:-$TEST_TMUX} -f/dev/null -Ltest2"
$TMUX kill-server 2>/dev/null
$TMUX2 kill-server 2>/dev/null

fail() { echo "$1"; $TMUX kill-server 2>/dev/null; $TMUX2 kill-server 2>/dev/null; exit 1; }

$TMUX new -d -x40 -y10 cat || exit 1
$TMUX set -g status off
$TMUX set -g copy-mode-position-format '#[align=right]Y=#{copy_cursor_y}'
$TMUX2 new -d -x40 -y10 "env TERM=xterm-256color $TMUX attach" || exit 1
sleep 1

$TMUX copy-mode || exit 1
$TMUX send-keys -X cursor-down
sleep 0.5
out=$($TMUX2 capture-pane -p | sed -n 1p)
case "$out" in
*Y=1) ;;
*) fail "indicator after cursor-down: '$out'" ;;
esac

$TMUX kill-server 2>/dev/null
$TMUX2 kill-server 2>/dev/null
exit 0
