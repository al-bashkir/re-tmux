#!/bin/sh

# swap-pane between two windows moves the panes in the Z index lists as well.
# The redraw code walks the Z index list of the window until it is back at the
# active pane, so a pane in the list of the other window stopped the server.

PATH=/bin:/usr/bin
TERM=screen

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
TMUX="$TEST_TMUX -f/dev/null -Ltest"
TMUX2="${OUTER_TMUX:-$TEST_TMUX} -f/dev/null -Ltest2"
$TMUX kill-server 2>/dev/null
$TMUX2 kill-server 2>/dev/null

fail() { echo "$1"; $TMUX kill-server 2>/dev/null; $TMUX2 kill-server 2>/dev/null; exit 1; }

$TMUX new -d -x40 -y10 'sleep 100' || exit 1
$TMUX set -g status off || exit 1
$TMUX split-window -h 'sleep 100' || exit 1
$TMUX new-window 'sleep 100' || exit 1
$TMUX split-window -v 'sleep 100' || exit 1
$TMUX2 new -d -x40 -y10 "env TERM=xterm-256color $TMUX attach" || exit 1
sleep 1

# Swap a pane of each window, and swap them back.
$TMUX swap-pane -s:0.0 -t:1.1 || fail "swap-pane"
sleep 1
$TMUX select-window -t:0 || fail "select-window"
sleep 1
$TMUX swap-pane -s:0.1 -t:1.0 || fail "swap-pane again"
sleep 1
$TMUX select-window -t:1 || fail "select-window 1"
sleep 1

# The pane that is at a position is the one found there.
[ "$($TMUX display -p -t:0 '#{window_panes}')" = 2 ] || fail "panes of window 0"
[ "$($TMUX display -p -t:1 '#{window_panes}')" = 2 ] || fail "panes of window 1"
$TMUX select-pane -t'{bottom-right}' || fail "select-pane by position"
$TMUX has-session 2>/dev/null || fail "the server stopped"

$TMUX kill-server 2>/dev/null
$TMUX2 kill-server 2>/dev/null
exit 0
