#!/bin/sh

# A drag that starts on the second click of a double click must not stop when
# the double click timer fires (while the button is still down).

PATH=/bin:/usr/bin
TERM=screen

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
TMUX="$TEST_TMUX -f/dev/null -Ltest"
TMUX2="${OUTER_TMUX:-$TEST_TMUX} -f/dev/null -Ltest2"
$TMUX kill-server 2>/dev/null
$TMUX2 kill-server 2>/dev/null

fail() { echo "$1"; $TMUX kill-server 2>/dev/null; $TMUX2 kill-server 2>/dev/null; exit 1; }
# Send mouse events, as SGR sequences, to the client that runs in the outer server.
mouse() { $TMUX2 send-keys -l "$(printf "$1")"; }

$TMUX new -d -x81 -y21 cat || exit 1
$TMUX set -g status off || exit 1
$TMUX set -g mouse on || exit 1
$TMUX bind -n MouseDragEnd1Pane set -g @end pane || exit 1
$TMUX bind -n MouseDragEnd1Border set -g @end border || exit 1
$TMUX split-window -h cat || exit 1
$TMUX2 new -d -x81 -y21 "env TERM=xterm-256color $TMUX attach" || exit 1
sleep 1

# Press, release, press again on the border (column 41), then start dragging.
mouse '\033[<0;41;5M\033[<0;41;5m\033[<0;41;5M\033[<32;43;5M'
# The double click timer (300 ms) fires while the button is down.
sleep 1
[ -z "$($TMUX show -gqv @end)" ] || fail "drag stopped: $($TMUX show -gqv @end)"

# Releasing the button ends the drag.
mouse '\033[<0;43;5m'
sleep 1
[ -n "$($TMUX show -gqv @end)" ] || fail "drag not ended"

$TMUX kill-server 2>/dev/null
$TMUX2 kill-server 2>/dev/null
exit 0
