#!/bin/sh

# With the status line at the top, dragging the slider of a pane scrollbar
# scrolls to the place of the mouse: dragging it from the bottom row to the
# top row of the scrollbar shows the first line of the history.

PATH=/bin:/usr/bin
TERM=screen

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
TMUX="$TEST_TMUX -f/dev/null -Ltest"
TMUX2="${OUTER_TMUX:-$TEST_TMUX} -f/dev/null -Ltest2"
$TMUX kill-server 2>/dev/null
$TMUX2 kill-server 2>/dev/null

fail() { echo "$1"; $TMUX kill-server 2>/dev/null; $TMUX2 kill-server 2>/dev/null; exit 1; }
# Send mouse events, as SGR sequences (column 40 is the scrollbar), to the
# client that runs in the outer server.
mouse() { $TMUX2 send-keys -l "$(printf "$1")"; sleep 1; }

$TMUX new -d -x40 -y10 "seq 1 200; cat" || exit 1
$TMUX set -g status-position top || exit 1
$TMUX set -g mouse on || exit 1
$TMUX set -wg pane-scrollbars on || exit 1
$TMUX2 new -d -x40 -y10 "env TERM=xterm-256color $TMUX attach" || exit 1
sleep 1

# The pane is rows 2 to 10 (1-based). Drag from the slider, at the bottom, up
# to the top row of the pane.
mouse '\033[<0;40;10M\033[<32;40;5M\033[<32;40;2M\033[<0;40;2m'
pos=$($TMUX display -p '#{pane_in_mode} #{scroll_position} #{history_size}')
[ "$pos" = "1 192 192" ] || fail "drag to the top: $pos"

$TMUX kill-server 2>/dev/null
$TMUX2 kill-server 2>/dev/null
exit 0
