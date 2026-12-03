#!/bin/sh

# A pane status line that starts to the right of the visible part of a window
# that is bigger than the client must not stop the server (the draw code
# subtracted the sizes in the wrong order).

PATH=/bin:/usr/bin
TERM=screen

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
TMUX="$TEST_TMUX -f/dev/null -Ltest"
TMUX2="${OUTER_TMUX:-$TEST_TMUX} -f/dev/null -Ltest2"
$TMUX kill-server 2>/dev/null
$TMUX2 kill-server 2>/dev/null

fail() { echo "$1"; $TMUX kill-server 2>/dev/null; $TMUX2 kill-server 2>/dev/null; exit 1; }

$TMUX new -d -x120 -y40 cat || exit 1
$TMUX set -g status off || exit 1
$TMUX set -g window-size manual || exit 1
$TMUX set -g pane-border-status top || exit 1
$TMUX set -g pane-border-format ' #{pane_index}:#{pane_width}x#{pane_height} ' || exit 1
$TMUX split-window -h cat || exit 1
$TMUX split-window -v cat || exit 1
$TMUX2 new -d -x80 -y24 "env TERM=xterm-256color $TMUX attach" || exit 1
sleep 1
$TMUX select-pane -t:.0 || exit 1
sleep 1
$TMUX select-pane -t:.2 || exit 1
sleep 1

$TMUX has-session 2>/dev/null || fail "the server stopped"
$TMUX2 capture-pane -p | head -1 | grep -q ' 0:' || fail "no status line of pane 0: $($TMUX2 capture-pane -p | head -1)"

$TMUX kill-server 2>/dev/null
$TMUX2 kill-server 2>/dev/null
exit 0
