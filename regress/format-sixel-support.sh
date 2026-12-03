#!/bin/sh

# The sixel_support format is 1 when sixel images are supported (the default
# build).

PATH=/bin:/usr/bin
TERM=screen

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
TMUX="$TEST_TMUX -Ltest"
$TMUX kill-server 2>/dev/null

$TMUX -f/dev/null new -d || exit 1
out=$($TMUX display -p '#{sixel_support}')
$TMUX kill-server 2>/dev/null
[ "$out" = "1" ] || { echo "got: $out"; exit 1; }
exit 0
