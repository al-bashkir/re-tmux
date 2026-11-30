#!/bin/sh

# A window-style that uses a user option (#{@bg}) is evaluated again when the
# user option changes, so the colour of the pane changes.

PATH=/bin:/usr/bin
TERM=screen

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
TMUX="$TEST_TMUX -f/dev/null -Ltest"
TMUX2="${OUTER_TMUX:-$TEST_TMUX} -f/dev/null -Ltest2"
$TMUX kill-server 2>/dev/null
$TMUX2 kill-server 2>/dev/null

fail() { echo "$1"; $TMUX kill-server 2>/dev/null; $TMUX2 kill-server 2>/dev/null; exit 1; }
line() { $TMUX2 capture-pane -pe | sed -n 1p; }

$TMUX new -d -x40 -y10 'echo hello; sleep 100' || exit 1
$TMUX set -g status off
$TMUX set -g @bg red
$TMUX set -g window-style 'bg=#{@bg}'
$TMUX2 new -d -x40 -y10 "env TERM=xterm-256color $TMUX attach" || exit 1
sleep 1
line | grep -q '41mhello' || fail "red at the start: $(line | od -c | head -3)"

$TMUX set -g @bg blue
sleep 1
line | grep -q '44mhello' || fail "blue after the change: $(line | od -c | head -3)"

$TMUX kill-server 2>/dev/null
$TMUX2 kill-server 2>/dev/null
exit 0
