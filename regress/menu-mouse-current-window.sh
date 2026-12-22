#!/bin/sh

# Fails on tmux 3.8 on purpose: a menu for another window was not visible.

# A menu that the mouse opens for another window shows on the current window.

PATH=/bin:/usr/bin
TERM=screen

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
TMUX="$TEST_TMUX -f/dev/null -Ltest"
. ./regress-common.inc
$TMUX kill-server 2>/dev/null
# The outer server shows what the client of the inner one draws.
OUTER="$TEST_TMUX -f/dev/null -Ltest2"
$OUTER kill-server 2>/dev/null

cleanup() { $OUTER kill-server 2>/dev/null; $TMUX kill-server 2>/dev/null; }
fail() { echo "$1"; $OUTER capture-pane -p -t0; cleanup; exit 1; }
shown() { $OUTER capture-pane -p -t0 | grep -q "$1"; }

$TMUX new-session -d -s s -n one -x80 -y20 'exec sleep 100' || exit 1
$TMUX new-window -d -t s: -n two 'exec sleep 100' || exit 1
$TMUX set -g mouse on || exit 1
$TMUX set -g status-left '' || exit 1
$TMUX set -g window-status-format '#W' || exit 1
$TMUX set -g window-status-current-format '#W' || exit 1
$TMUX bind -n MouseDown1Status display-menu -t= -xM -yS \
    'menu of #{window_name}' a '' || exit 1
$OUTER new -d -x80 -y20 "$TMUX attach" || exit 1
wait_for_clients 1 $TMUX || fail "no client"
wait_until shown 'one two' || fail "no status line"

# A press on the name of the window "two" (column 6 of the last line). The
# release would close the menu.
$OUTER send-keys -t0 -l "$(printf '\033[<0;6;20M')" || exit 1
wait_until shown 'menu of two' || fail "menu not shown"
v=$($TMUX display-message -p -t s: '#{window_name}')
[ "$v" = one ] || fail "current window: $v"

cleanup
exit 0
