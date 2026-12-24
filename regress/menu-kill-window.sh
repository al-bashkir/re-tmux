#!/bin/sh

# A key of a menu runs a function that destroys the window of the menu (the
# Cancel item of the menu of choose-tree -k kills the window). The server does
# not stop. The server fills freed memory, so a use of the window shows.
# Fails on tmux 3.8 on purpose: C uses the freed window and the server stops
# (tmux fixed it after 3.8 in 4054188d).

PATH=/bin:/usr/bin
TERM=screen

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
TMUX="$TEST_TMUX -f/dev/null -Ltest"
TMUX2="${OUTER_TMUX:-$TEST_TMUX} -f/dev/null -Ltest2"
$TMUX kill-server 2>/dev/null
$TMUX2 kill-server 2>/dev/null

fail() { echo "$1"; $TMUX kill-server 2>/dev/null; $TMUX2 kill-server 2>/dev/null; exit 1; }

MALLOC_PERTURB_=85 $TMUX new -d -s s -x40 -y20 cat || exit 1
$TMUX new-window -d -t s:1 cat || exit 1
$TMUX set -g mouse on || exit 1
$TMUX set -g status off || exit 1
$TMUX2 new -d -x40 -y20 "env TERM=xterm-256color $TMUX attach -t s:0" || exit 1
sleep 1

$TMUX choose-tree -k -t s:0.0 -w || exit 1
sleep 1
# Right button on the second line of the tree opens the menu. No release: one
# that comes in the same input goes to the menu and closes it.
$TMUX2 send-keys -l "$(printf '\033[<2;5;2M')"
sleep 1
$TMUX2 capture-pane -p | grep -q 'Select' || fail "no menu"
$TMUX2 send-keys q
sleep 1
[ "$($TMUX display -p ok)" = ok ] || fail "server stopped after the key"
[ "$($TMUX list-windows -t s -F '#{window_index}')" = 1 ] || fail "windows: $($TMUX list-windows -t s -F '#{window_index}')"

$TMUX kill-server 2>/dev/null
$TMUX2 kill-server 2>/dev/null
exit 0
