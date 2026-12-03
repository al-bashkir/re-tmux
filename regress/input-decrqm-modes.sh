#!/bin/sh

# A pane can ask for the state of the ANSI mode IRM and of the private modes
# DECCKM, DECCOLM, DECOM, DECAWM, DECTCEM, the alternate screen, the mouse
# modes and the theme updates (DECRQM). The reply has 1 for set, 2 for reset,
# 4 for always reset and 0 for a mode that is not known.

PATH=/bin:/usr/bin
TERM=screen

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
TMUX="$TEST_TMUX -f/dev/null -Ltest"
$TMUX kill-server 2>/dev/null

OUT=$(mktemp)
trap "rm -f $OUT $OUT.want" 0 1 15

Q=
# ask PREFIX MODE BEFORE AFTER: ask for the mode, set it, ask again and reset
# it. BEFORE and AFTER are the states in the two replies.
ask() {
	Q="$Q"'\033['"$1$2"'$p\033['"$1$2"'h\033['"$1$2"'$p\033['"$1$2"'l'
	printf '\033[%s%s;%s$y\033[%s%s;%s$y' "$1" "$2" "$3" "$1" "$2" "$4" >>$OUT.want
}
: >$OUT.want
ask '' 4 2 1
ask '?' 1 2 1
ask '?' 6 2 1
ask '?' 7 1 1
ask '?' 25 1 1
ask '?' 1000 2 1
ask '?' 1002 2 1
ask '?' 1003 2 1
ask '?' 1005 2 1
ask '?' 1049 2 1
ask '?' 2031 2 1

# DECCOLM is always reset, a mode that is not known has 0, and 0 is no mode.
Q="$Q"'\033[?3$p\033[?9999$p\033[99$p\033[0$p'
printf '\033[?3;4$y\033[?9999;0$y\033[99;0$y' >>$OUT.want

$TMUX new -d -x80 -y24 "stty raw -echo; printf '$Q'; timeout --foreground 3 dd bs=1 count=1000 of=$OUT 2>/dev/null" || exit 1
sleep 4
$TMUX kill-server 2>/dev/null

cmp -s $OUT $OUT.want || { echo "got:"; od -c $OUT; echo "want:"; od -c $OUT.want; exit 1; }
exit 0
