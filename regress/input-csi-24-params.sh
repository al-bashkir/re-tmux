#!/bin/sh

# A CSI sequence with 24 parameters fills the parameter list. The split
# code must reject it without indexing past the end of the list.

PATH=/bin:/usr/bin
TERM=screen

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
TMUX="$TEST_TMUX -Ltest"
$TMUX kill-server 2>/dev/null

P=$(awk 'BEGIN { for (i = 0; i < 23; i++) printf "0;"; printf "31" }')
$TMUX -f/dev/null new -d -x8 -y3 "printf '\033[${P}mX'; sleep 5" || exit 1
sleep 1
$TMUX has || exit 1
[ "$($TMUX capturep -p | head -1)" = "X" ] || exit 1

$TMUX kill-server 2>/dev/null
exit 0
