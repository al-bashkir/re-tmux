#!/bin/sh

# Inside a bracketed paste, a partial paste end key (ESC [ 2 0) is held for
# 500 milliseconds, not escape-time: the end key that comes in two parts with a
# pause between them is still the end key and not pasted text.

PATH=/bin:/usr/bin
TERM=screen

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
TMUX="$TEST_TMUX -f/dev/null -Ltest"
TMUX2="${OUTER_TMUX:-$TEST_TMUX} -f/dev/null -Ltest2"
$TMUX kill-server 2>/dev/null
$TMUX2 kill-server 2>/dev/null

OUT=$(mktemp)
trap "rm -f $OUT" 0 1 15

$TMUX new -d -x40 -y10 "stty raw -echo; cat >$OUT" || exit 1
$TMUX set -g escape-time 10
$TMUX2 new -d -x80 -y24 "env TERM=xterm-256color $TMUX attach" || exit 1
# Wait until the client has all its answers of the terminal (the start timer),
# else it holds a partial key for 500 milliseconds anyway.
sleep 6

# Paste start, "abc", and the first part of the paste end.
$TMUX2 send-keys -H 1b 5b 32 30 30 7e 61 62 63 1b 5b 32 30 || exit 1
sleep 0.2
$TMUX2 send-keys -H 31 7e || exit 1
sleep 1
$TMUX kill-server 2>/dev/null
$TMUX2 kill-server 2>/dev/null

[ "$(cat "$OUT")" = abc ] || { od -c "$OUT"; exit 1; }
exit 0
