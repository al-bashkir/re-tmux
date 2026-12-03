#!/bin/sh

# With pane-border-status bottom and a scrollbar, the line under the upper
# (inactive) pane is its status line and has the inactive border colour (blue),
# not the active one (red) at the start.

PATH=/bin:/usr/bin
TERM=screen

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
TMUX="$TEST_TMUX -f/dev/null -Ltest"
TMUX2="${OUTER_TMUX:-$TEST_TMUX} -f/dev/null -Ltest2"
$TMUX kill-server 2>/dev/null
$TMUX2 kill-server 2>/dev/null

fail() { echo "$1"; $TMUX kill-server 2>/dev/null; $TMUX2 kill-server 2>/dev/null; exit 1; }

$TMUX new -d -x40 -y11 cat || exit 1
$TMUX set -g status off || exit 1
$TMUX set -wg pane-scrollbars on || exit 1
$TMUX set -wg pane-border-status bottom || exit 1
$TMUX set -wg pane-border-style fg=blue || exit 1
$TMUX set -wg pane-active-border-style fg=red || exit 1
$TMUX split-window -v cat || exit 1
$TMUX2 new -d -x40 -y11 "env TERM=xterm-256color $TMUX attach" || exit 1
sleep 1
# The upper pane is rows 1 to 5, its status line is row 6.
line=$($TMUX2 capturep -pe | sed -n 6p | cat -v)
case "$line" in
*'[31m'*) fail "active colour on the status line of the inactive pane: $line" ;;
esac
case "$line" in
*'[34m'*) ;;
*) fail "no inactive colour on the status line: $line" ;;
esac

$TMUX kill-server 2>/dev/null
$TMUX2 kill-server 2>/dev/null
exit 0
