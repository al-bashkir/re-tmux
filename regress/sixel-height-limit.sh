#!/bin/sh

# Fails on tmux 3.8 on purpose: it forwards the image in the old encoded form.
# A sixel image is only as high as the last pixel that is set: a pixel in the
# last rows below the height limit is kept. The parser used to make the image
# 6 rows higher than the pixels and refused the image.

PATH=/bin:/usr/bin
TERM=screen

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
TMUX="$TEST_TMUX -Ltest"
TMUX2="${OUTER_TMUX:-$TEST_TMUX} -Ltest2"
$TMUX kill-server 2>/dev/null
$TMUX2 kill-server 2>/dev/null

OUT=$(mktemp)
trap "rm -f $OUT" 0 1 15

# 1666 new lines of 6 rows put the last pixel on row 9996 of 10000.
NL=$(printf '%1666s' '' | tr ' ' -)
$TMUX -f/dev/null new -d -x40 -y10 "sleep 3; printf '\033P0;1q#0;2;100;0;0#0@$NL@\033\\\\'; sleep 3" || exit 1
$TMUX set -g status off || exit 1
$TMUX set -as terminal-features ',*:kittygraphics@' || exit 1
$TMUX2 -f/dev/null new -d -x80 -y24 "env TERM=xterm-256color $TMUX -T sixel attach" || exit 1
sleep 1
# What the client writes to its terminal is the output of the outer pane.
$TMUX2 pipe-pane -O "cat >$OUT" || exit 1
sleep 5

$TMUX kill-server 2>/dev/null
$TMUX2 kill-server 2>/dev/null
# The last rows of the image are in the pane.
grep -aq 'q"1;1;1;13#0;2;100;0;0' "$OUT" || { echo "image not forwarded"; exit 1; }
exit 0
