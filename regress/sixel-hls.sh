#!/bin/sh

# Fails on tmux 3.8 on purpose: it forwards the HLS definition unchanged.
# A sixel colour in the HLS space has a hue up to 360 degrees. The outer
# terminal gets the same colour as RGB.

PATH=/bin:/usr/bin
TERM=screen

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
TMUX="$TEST_TMUX -Ltest"
TMUX2="${OUTER_TMUX:-$TEST_TMUX} -Ltest2"
$TMUX kill-server 2>/dev/null
$TMUX2 kill-server 2>/dev/null

OUT=$(mktemp)
trap "rm -f $OUT" 0 1 15

$TMUX -f/dev/null new -d -x40 -y10 "sleep 3; printf '\033P0;1q#0;1;360;50;50~~~~\033\\\\'; sleep 3" || exit 1
$TMUX set -g status off || exit 1
$TMUX set -as terminal-features ',*:kittygraphics@' || exit 1
$TMUX2 -f/dev/null new -d -x80 -y24 "env TERM=xterm-256color $TMUX -T sixel attach" || exit 1
sleep 1
# What the client writes to its terminal is the output of the outer pane.
$TMUX2 pipe-pane -O "cat >$OUT" || exit 1
sleep 5

$TMUX kill-server 2>/dev/null
$TMUX2 kill-server 2>/dev/null
grep -aq '#0;2;25;25;75#0!4~' "$OUT" || { echo "HLS colour changed"; exit 1; }
exit 0
