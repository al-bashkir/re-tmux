#!/bin/sh

# The input-buffer-size server option sets how many bytes of one control
# string a pane accepts before it drops the string.

PATH=/bin:/usr/bin
TERM=screen

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
TMUX="$TEST_TMUX -f/dev/null -Ltest"
$TMUX kill-server 2>/dev/null

$TMUX new -d -x40 -y10 -n first cat || exit 1
[ "$($TMUX show -sv input-buffer-size)" = "1048576" ] || exit 1
# The minimum is the default.
$TMUX set -s input-buffer-size 1048575 2>/dev/null && exit 1

# An OSC title string of 1200000 bytes is over the default limit and is dropped.
cmd="printf '\\033]2;'; head -c 1200000 /dev/zero | tr '\\000' x; printf '\\007'; cat"
$TMUX new-window -d -n small "$cmd" || exit 1
sleep 3
[ "$($TMUX display -p -t small '#{pane_title}' | wc -c)" -lt 100 ] || exit 1

$TMUX set -s input-buffer-size 4194304 || exit 1
$TMUX new-window -d -n big "$cmd" || exit 1
sleep 3
[ "$($TMUX display -p -t big '#{pane_title}' | wc -c)" -gt 1200000 ] || exit 1

$TMUX kill-server 2>/dev/null
exit 0
