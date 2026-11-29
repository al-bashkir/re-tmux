#!/bin/sh

# customize-mode opens with user (@) options set, without crashing.

PATH=/bin:/usr/bin
TERM=screen

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
TMUX="$TEST_TMUX -Ltest"
$TMUX kill-server 2>/dev/null

$TMUX -f/dev/null new -d -x200 -y50 || exit 1
$TMUX set -g @useropt1 one || exit 1
$TMUX set -g @useropt2 two || exit 1
$TMUX customize-mode || exit 1
sleep 1
[ "$($TMUX display -p '#{pane_mode}')" = "options-mode" ] || exit 1
$TMUX has || exit 1

$TMUX kill-server 2>/dev/null
exit 0
