#!/bin/sh

# A new session with window-size manual has no window yet; sizing it must
# not crash (upstream fixed this after 3.5a).

PATH=/bin:/usr/bin
TERM=screen

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
TMUX="$TEST_TMUX -Ltest"
$TMUX kill-server 2>/dev/null

$TMUX -f/dev/null new -d \; set -g window-size manual || exit 1
$TMUX new -d -s second || exit 1
$TMUX has -t second || exit 1

$TMUX kill-server 2>/dev/null
exit 0
