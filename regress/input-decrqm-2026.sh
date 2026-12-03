#!/bin/sh

# A pane can ask for the synchronized output mode (DECRQM ?2026): 2 when it is
# off, 1 when it is on.

PATH=/bin:/usr/bin
TERM=screen

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
TMUX="$TEST_TMUX -f/dev/null -Ltest"
$TMUX kill-server 2>/dev/null

OUT=$(mktemp)
trap "rm -f $OUT $OUT.want" 0 1 15

Q='\033[?2026$p\033[?2026h\033[?2026$p\033[?2026l\033[?2026$p'
$TMUX new -d -x80 -y24 "stty raw -echo; printf '$Q'; timeout --foreground 3 dd bs=1 count=1000 of=$OUT 2>/dev/null" || exit 1
sleep 4
$TMUX kill-server 2>/dev/null

printf '\033[?2026;2$y\033[?2026;1$y\033[?2026;2$y' >$OUT.want
cmp -s $OUT $OUT.want || { echo "got:"; od -c $OUT; echo "want:"; od -c $OUT.want; exit 1; }
exit 0
