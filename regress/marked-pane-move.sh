#!/bin/sh

# The marked pane stays marked when its window is moved with move-window or
# swap-window.

PATH=/bin:/usr/bin
TERM=screen

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
TMUX="$TEST_TMUX -f/dev/null -Ltest"
$TMUX kill-server 2>/dev/null

fail() { echo "$1"; $TMUX kill-server 2>/dev/null; exit 1; }
marked() { $TMUX display-message -p -t "$1" '#{pane_marked}'; }

$TMUX new -d -x40 -y10 || exit 1
$TMUX neww -d || exit 1
$TMUX select-pane -m -t:0 || exit 1
[ "$(marked :0)" = 1 ] || fail "not marked"

$TMUX move-window -s:0 -t:5 || exit 1
[ "$(marked :5)" = 1 ] || fail "move-window: '$(marked :5)'"

$TMUX swap-window -s:5 -t:1 || exit 1
[ "$(marked :1)" = 1 ] || fail "swap-window: '$(marked :1)'"

$TMUX kill-server 2>/dev/null
exit 0
