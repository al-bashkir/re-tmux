#!/bin/sh

# respawn-window without -k works on a window whose pane is dead, and
# fails on a window with a live pane.

PATH=/bin:/usr/bin
TERM=screen

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
TMUX="$TEST_TMUX -Ltest"
$TMUX kill-server 2>/dev/null

$TMUX -f/dev/null new -d || exit 1
$TMUX set -g remain-on-exit on || exit 1
$TMUX neww -d 'true' || exit 1
sleep 1
[ "$($TMUX display -p -t:1 '#{pane_dead}')" = "1" ] || exit 1
$TMUX respawn-window -t:1 || exit 1
$TMUX respawn-window -t:0 2>/dev/null && exit 1

$TMUX kill-server 2>/dev/null
exit 0
