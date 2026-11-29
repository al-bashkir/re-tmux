#!/bin/sh

# A status message wider than 255 cells must be measured with a full-size
# integer (the length was a u8).

PATH=/bin:/usr/bin
TERM=screen

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
TMUX="$TEST_TMUX -Ltest"
$TMUX kill-server 2>/dev/null
TMUX2="$TEST_TMUX -Ltest2"
$TMUX2 kill-server 2>/dev/null

$TMUX -f/dev/null new -d || exit 1
$TMUX2 -f/dev/null new -d -x300 -y10 "$TMUX attach" || exit 1
sleep 1
MSG=$(awk 'BEGIN { for (i = 0; i < 300; i++) printf "x" }')
$TMUX display-message "$MSG" || exit 1
sleep 1
$TMUX has || exit 1

$TMUX kill-server 2>/dev/null
$TMUX2 kill-server 2>/dev/null
exit 0
