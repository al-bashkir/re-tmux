#!/bin/sh

# Entering a second mode must create it and make it the active mode.

PATH=/bin:/usr/bin
TERM=screen

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
TMUX="$TEST_TMUX -Ltest"
$TMUX kill-server 2>/dev/null

$TMUX -f/dev/null new -d || exit 1
$TMUX copy-mode || exit 1
[ "$($TMUX display -p '#{pane_mode}')" = "copy-mode" ] || exit 1
$TMUX choose-tree || exit 1
[ "$($TMUX display -p '#{pane_mode}')" = "tree-mode" ] || exit 1

$TMUX kill-server 2>/dev/null
exit 0
