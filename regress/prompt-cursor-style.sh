#!/bin/sh

# prompt-cursor-colour and prompt-cursor-style set the cursor in the command
# prompt. The outer server must read the cursor_colour and cursor_shape formats.

PATH=/bin:/usr/bin
TERM=screen

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
TMUX="$TEST_TMUX -Ltest"
TMUX2="${OUTER_TMUX:-$TEST_TMUX} -Ltest2"
$TMUX kill-server 2>/dev/null
$TMUX2 kill-server 2>/dev/null

$TMUX -f/dev/null new -d -x80 -y24 cat || exit 1
$TMUX set -g prompt-cursor-colour red || exit 1
$TMUX set -g prompt-cursor-style bar || exit 1
$TMUX2 -f/dev/null new -d -x80 -y24 "env TERM=xterm-256color $TMUX attach" || exit 1
sleep 1
$TMUX2 send-keys C-b :
sleep 1
out=$($TMUX2 display -p '#{cursor_shape} #{cursor_colour}')

$TMUX kill-server 2>/dev/null
$TMUX2 kill-server 2>/dev/null
[ "$out" = "bar #800000" ] || { echo "got: $out"; exit 1; }
exit 0
