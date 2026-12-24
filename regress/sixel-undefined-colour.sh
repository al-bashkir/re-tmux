#!/bin/sh

# Fails on tmux 3.8 on purpose: it forwards the register without a colour.
# A sixel image may draw with a colour register that it does not define (or
# define after the data). The outer terminal gets the pixels in black.

PATH=/bin:/usr/bin
TERM=screen

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
TMUX="$TEST_TMUX -Ltest"
TMUX2="${OUTER_TMUX:-$TEST_TMUX} -Ltest2"
$TMUX kill-server 2>/dev/null
$TMUX2 kill-server 2>/dev/null

OUT=$(mktemp)
trap "rm -f $OUT" 0 1 15

$TMUX -f/dev/null new -d -x40 -y10 "sleep 3; printf '\033P0;1q#0;2;100;0;0#3~~~\033\\\\'; sleep 3" || exit 1
$TMUX set -g status off || exit 1
$TMUX set -as terminal-features ',*:kittygraphics@' || exit 1
$TMUX2 -f/dev/null new -d -x80 -y24 "env TERM=xterm-256color $TMUX -T sixel attach" || exit 1
sleep 1
# What the client writes to its terminal is the output of the outer pane.
$TMUX2 pipe-pane -O "cat >$OUT" || exit 1
sleep 5

$TMUX kill-server 2>/dev/null
$TMUX2 kill-server 2>/dev/null
grep -aq '#0;2;0;0;0#0~~~' "$OUT" || { echo "image with an undefined colour register lost"; exit 1; }
exit 0
