#!/bin/sh

# The command prompt uses the real terminal cursor (visible, at the end of the
# text typed) instead of an emulated one drawn with reverse video.

PATH=/bin:/usr/bin
TERM=screen

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
TMUX="$TEST_TMUX -Ltest"
TMUX2="${OUTER_TMUX:-$TEST_TMUX} -Ltest2"
$TMUX kill-server 2>/dev/null
$TMUX2 kill-server 2>/dev/null

$TMUX -f/dev/null new -d -x80 -y24 cat || exit 1
$TMUX2 -f/dev/null new -d -x80 -y24 "env TERM=xterm-256color $TMUX attach" || exit 1
sleep 1
$TMUX2 send-keys C-b :
sleep 1
$TMUX2 send-keys abc
sleep 1
out=$($TMUX2 display -p '#{cursor_flag} #{cursor_x} #{cursor_y}')

$TMUX kill-server 2>/dev/null
$TMUX2 kill-server 2>/dev/null
[ "$out" = "1 4 23" ] || { echo "got: $out"; exit 1; }
exit 0
