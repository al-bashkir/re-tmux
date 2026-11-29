#!/bin/sh

# The hyperlinks terminal feature adds the Hls capability (tmux builds
# with a modern terminfo always have it).

PATH=/bin:/usr/bin
TERM=screen

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
TMUX="$TEST_TMUX -Ltest"
$TMUX kill-server 2>/dev/null
TMUX2="$TEST_TMUX -Ltest2"
$TMUX2 kill-server 2>/dev/null

$TMUX2 -f/dev/null new -d "$TMUX -f/dev/null -T hyperlinks new" || exit 1
sleep 2
$TMUX show-messages -T | grep -q 'Hls: (string)' || exit 1

$TMUX kill-server 2>/dev/null
$TMUX2 kill-server 2>/dev/null
exit 0
