#!/bin/sh

# A pipe-pane command that prints after its pane has died must not crash
# the server; the pane pipe is closed when the pane is destroyed.

PATH=/bin:/usr/bin
TERM=screen

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
TMUX="$TEST_TMUX -Ltest"
$TMUX kill-server 2>/dev/null

$TMUX -f/dev/null new -d -s pipe 'sleep 1' || exit 1
$TMUX set -t pipe:0 remain-on-exit on || exit 1
$TMUX pipe-pane -t pipe:0.0 -I 'sleep 2; printf x' || exit 1
sleep 3
$TMUX has || exit 1
[ "$($TMUX display -p -t pipe:0.0 '#{pane_dead}')" = 1 ] || exit 1

$TMUX kill-server 2>/dev/null
exit 0
