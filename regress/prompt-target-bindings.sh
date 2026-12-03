#!/bin/sh

# The prompt types target and window-target are gone, so the default bindings
# of ' (select a window by index) and . (move the window) do not name them:
# they open a command prompt that works.

PATH=/bin:/usr/bin
TERM=screen

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
TMUX="$TEST_TMUX -f/dev/null -Ltest"
TMUX2="${OUTER_TMUX:-$TEST_TMUX} -f/dev/null -Ltest2"
$TMUX kill-server 2>/dev/null
$TMUX2 kill-server 2>/dev/null

fail() { echo "$1"; $TMUX kill-server 2>/dev/null; $TMUX2 kill-server 2>/dev/null; exit 1; }

$TMUX new -d -x60 -y10 cat || exit 1
$TMUX neww -d cat || exit 1
$TMUX neww -d cat || exit 1
$TMUX select-window -t :0
$TMUX2 new -d -x60 -y10 "env TERM=xterm-256color $TMUX attach" || exit 1
sleep 1

$TMUX list-keys | grep -E -- '-T (target|window-target)' && fail "a binding names a removed type"

# Prefix ' and an index select the window.
$TMUX2 send-keys C-b "'"
sleep 0.5
$TMUX2 send-keys -l 2
$TMUX2 send-keys Enter
sleep 0.5
[ "$($TMUX display -p '#{window_index}')" = 2 ] || fail "' did not select window 2"

# Prefix . and an index move the window.
$TMUX2 send-keys C-b .
sleep 0.5
$TMUX2 send-keys -l 7
$TMUX2 send-keys Enter
sleep 0.5
[ "$($TMUX list-windows -F '#{window_index}' | tr '\n' ' ')" = "0 1 7 " ] || fail ". did not move the window: $($TMUX list-windows -F '#{window_index}' | tr '\n' ' ')"

$TMUX kill-server 2>/dev/null
$TMUX2 kill-server 2>/dev/null
exit 0
