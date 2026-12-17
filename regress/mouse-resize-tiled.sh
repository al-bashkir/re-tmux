#!/bin/sh

# Dragging the border between two tiled panes (MouseDrag1Border, resize-pane
# -M) moves the border with the mouse. The drag ends when the button is
# released: a move after that does not resize.

PATH=/bin:/usr/bin
TERM=screen

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
TMUX="$TEST_TMUX -f/dev/null -Ltest"
TMUX2="${OUTER_TMUX:-$TEST_TMUX} -f/dev/null -Ltest2"
$TMUX kill-server 2>/dev/null
$TMUX2 kill-server 2>/dev/null

fail() { echo "$1"; $TMUX kill-server 2>/dev/null; $TMUX2 kill-server 2>/dev/null; exit 1; }

# Send events (SGR sequences) to the client that runs in the outer server.
send() { $TMUX2 send-keys -l "$(printf "$1")"; sleep 0.3; }
widths() { $TMUX list-panes -F '#{pane_width}' | tr '\n' ' '; }

$TMUX new -d -x81 -y21 'sleep 100' || exit 1
$TMUX set -g status off || exit 1
$TMUX set -g mouse on || exit 1
$TMUX split-window -h 'sleep 100' || exit 1
[ "$(widths)" = "40 40 " ] || fail "start: $(widths)"
$TMUX2 new -d -x81 -y21 "env TERM=xterm-256color $TMUX attach" || exit 1
sleep 1

# The border is at column 41 (1-based). Press on it and drag 6 columns right.
send '\033[<0;41;5M\033[<32;44;5M\033[<32;47;5M'
[ "$(widths)" = "46 34 " ] || fail "during the drag: $(widths)"

# Release: the drag ends. A move of the mouse with no button down does not
# resize.
send '\033[<0;47;5m'
[ "$(widths)" = "46 34 " ] || fail "after release: $(widths)"
send '\033[<35;60;5M'
[ "$(widths)" = "46 34 " ] || fail "after a move with no button: $(widths)"

$TMUX kill-server 2>/dev/null
$TMUX2 kill-server 2>/dev/null
exit 0
