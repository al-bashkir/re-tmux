#!/bin/sh
# Fails on tmux 3.8 on purpose: 3.8 takes the floating pane for a neighbour of the border.

# A drag of the border between two tiled panes resizes them when a floating pane
# is also in the layout, outside the place of the drag.

. ./regress-common.inc

PATH=/bin:/usr/bin
TERM=screen

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
TMUX="$TEST_TMUX -f/dev/null -Ltest"
TMUX2="${OUTER_TMUX:-$TEST_TMUX} -f/dev/null -Ltest2"
$TMUX kill-server 2>/dev/null
$TMUX2 kill-server 2>/dev/null
trap '$TMUX2 kill-server 2>/dev/null; $TMUX kill-server 2>/dev/null' EXIT

fail() { echo "$1" >&2; exit 1; }

$TMUX new-session -d -x 60 -y 20 'sleep 100' || exit 1
$TMUX set -g status off \; set -g mouse on \; set -g window-size manual || exit 1
$TMUX split-window -h 'sleep 100' || exit 1
$TMUX select-pane -t 0 || exit 1
# The floating pane is at the top left, after the first pane in the layout.
$TMUX new-pane -d -x 10 -y 4 -X 3 -Y 2 'sleep 100' || exit 1
$TMUX2 new-session -d -x 60 -y 20 "env TERM=xterm-256color $TMUX attach" ||
    exit 1
$TMUX2 set -g status off || exit 1
wait_for_clients 1 $TMUX || fail "no client"

width() { $TMUX display-message -p -t 0 '#{pane_width}'; }
before=$(width)
border=$((before + 1))
mouse() { $TMUX2 send-keys -l "$(printf '\033[<%s;%s;15%s' "$1" "$2" "$3")"; }
mouse 0 $border M
mouse 32 $((border + 5)) M
mouse 0 $((border + 5)) m
wait_for_output $((before + 5)) width || fail "width $(width), not $((before + 5))"
exit 0
