#!/bin/sh

# Respawning a pane of a zoomed window keeps the layout cell that the window
# restores when it is unzoomed: the panes are the same size after the unzoom.

PATH=/bin:/usr/bin
TERM=screen

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
TMUX="$TEST_TMUX -f/dev/null -Ltest"
$TMUX kill-server 2>/dev/null

fail() { echo "$1"; $TMUX kill-server 2>/dev/null; exit 1; }

$TMUX new -d -x80 -y24 'sleep 100' || exit 1
$TMUX set -g status off || exit 1
$TMUX split-window -d -h 'sleep 100' || exit 1
before=$($TMUX list-panes -F '#{pane_id} #{pane_width}x#{pane_height}' | tr '\n' ' ')

$TMUX resize-pane -Z -t %0 || fail "zoom"
$TMUX respawn-pane -k -t %0 'sleep 100' || fail "respawn-pane"
$TMUX resize-pane -Z -t %0 || fail "unzoom"
$TMUX has-session 2>/dev/null || fail "the server stopped"

after=$($TMUX list-panes -F '#{pane_id} #{pane_width}x#{pane_height}' | tr '\n' ' ')
[ "$before" = "$after" ] || fail "sizes '$after' differ from '$before'"

# The window can still be changed.
$TMUX split-window -d -t %1 'sleep 100' || fail "split-window"
$TMUX kill-server 2>/dev/null
exit 0
