#!/bin/sh

# Attributes in menu-style (for example bold) are applied to menu items.

PATH=/bin:/usr/bin
TERM=screen

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
TMUX="$TEST_TMUX -Ltest"
TMUX2="${OUTER_TMUX:-$TEST_TMUX} -Ltest2"
$TMUX kill-server 2>/dev/null
$TMUX2 kill-server 2>/dev/null

$TMUX -f/dev/null new -d -x80 -y24 cat || exit 1
$TMUX set -wg menu-style 'bg=red,bold' || exit 1
$TMUX2 -f/dev/null new -d -x80 -y24 "env TERM=xterm-256color $TMUX attach" || exit 1
sleep 1
$TMUX display-menu -x0 -y0 'item one' a true 'item two' b true >/dev/null 2>&1 &
sleep 1
# The second item is not selected so it uses menu-style.
out=$($TMUX2 capture-pane -pe|sed -n 3p)
$TMUX kill-server 2>/dev/null
$TMUX2 kill-server 2>/dev/null
case "$out" in *"$(printf '\033[1m')"*) exit 0 ;; esac
echo "got: $out"
exit 1
