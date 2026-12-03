#!/bin/sh

# Dragging the scrollbar slider in a window taller than the client uses the
# window row of the mouse, not the row on the client.

PATH=/bin:/usr/bin
TERM=screen

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
TMUX="$TEST_TMUX -f/dev/null -Ltest"
TMUX2="${OUTER_TMUX:-$TEST_TMUX} -f/dev/null -Ltest2"
$TMUX kill-server 2>/dev/null
$TMUX2 kill-server 2>/dev/null

fail() { echo "$1"; $TMUX kill-server 2>/dev/null; $TMUX2 kill-server 2>/dev/null; exit 1; }
mouse() { $TMUX2 send-keys -l "$(printf "$1")"; sleep 1; }

$TMUX new -d -x40 -y30 "seq 1 200; cat" || exit 1
$TMUX set -g status off || exit 1
$TMUX set -g mouse on || exit 1
$TMUX set -g window-size manual || exit 1
$TMUX set -wg pane-scrollbars on || exit 1
$TMUX2 new -d -x40 -y10 "env TERM=xterm-256color $TMUX attach" || exit 1
sleep 1

# The client shows rows 20 to 29 of the window. The slider is at the bottom of
# the scrollbar: grab it on the last row and drag it up by 3 rows.
mouse '\033[<0;40;10M\033[<32;40;9M\033[<32;40;8M\033[<32;40;7M\033[<0;40;7m'
pos=$($TMUX display -p '#{scroll_position}')
echo "scroll_position $pos"
[ -n "$pos" ] && [ "$pos" -gt 0 ] || fail "no scroll: '$pos'"
[ "$pos" -lt 100 ] || fail "dragging 3 rows scrolled to $pos"

$TMUX kill-server 2>/dev/null
$TMUX2 kill-server 2>/dev/null
exit 0
