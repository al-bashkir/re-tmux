#!/bin/sh

# The usage of kill-pane names its -t target as a pane, as in C.

PATH=/bin:/usr/bin
TERM=screen

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
TMUX="$TEST_TMUX -Ltest"
$TMUX kill-server 2>/dev/null

u=$($TMUX -f/dev/null list-commands kill-pane) || exit 1
case "$u" in
'kill-pane (killp) [-a] '*'[-t target-pane]') exit 0 ;;
esac
echo "usage: [$u]"
exit 1
