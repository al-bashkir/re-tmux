#!/bin/sh

# swap-pane refuses to swap a floating pane (made with new-pane), with a tiled
# pane or with another floating pane, and the panes stay where they are.
# (tmux 3.8 swaps floating panes, from a later commit: the script is for this
# build only.)

PATH=/bin:/usr/bin
TERM=screen

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
TMUX="$TEST_TMUX -f/dev/null -Ltest"
$TMUX kill-server 2>/dev/null

fail() { echo "$1"; $TMUX kill-server 2>/dev/null; exit 1; }

$TMUX new -d -x80 -y24 'sleep 100' || exit 1
$TMUX set -g status off || exit 1
$TMUX split-window -d 'sleep 100' || exit 1
$TMUX new-pane -d -x 20 -y 10 -X 5 -Y 3 'sleep 100' || exit 1
$TMUX new-pane -d -x 20 -y 10 -X 30 -Y 3 'sleep 100' || exit 1

state() { $TMUX list-panes -F '#{pane_id}:#{pane_floating_flag}:#{pane_left},#{pane_top}' | tr '\n' ' '; }
before=$(state)
[ "$($TMUX list-panes | wc -l)" -eq 4 ] || fail "start: $before"

# Two floating panes.
out=$($TMUX swap-pane -s %2 -t %3 2>&1) && fail "swapped two floating panes"
[ "$out" = "cannot swap floating panes" ] || fail "two floating panes: '$out'"

# A tiled and a floating pane.
out=$($TMUX swap-pane -s %0 -t %2 2>&1) && fail "swapped a tiled and a floating pane"
[ "$out" = "cannot swap floating panes" ] || fail "tiled and floating: '$out'"
out=$($TMUX swap-pane -s %2 -t %0 2>&1) && fail "swapped a floating and a tiled pane"
[ "$out" = "cannot swap floating panes" ] || fail "floating and tiled: '$out'"

[ "$(state)" = "$before" ] || fail "panes changed: $before, now $(state)"

# Two tiled panes can be swapped.
$TMUX swap-pane -d -s %0 -t %1 || fail "swap of two tiled panes"

$TMUX kill-server 2>/dev/null
exit 0
