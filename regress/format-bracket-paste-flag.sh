#!/bin/sh

# bracket_paste_flag is 1 while the application in the pane has bracketed
# paste on (CSI ? 2004 h) and 0 otherwise.

PATH=/bin:/usr/bin
TERM=screen

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
TMUX="$TEST_TMUX -Ltest"
$TMUX kill-server 2>/dev/null

$TMUX -f/dev/null new -d -x40 -y10 "sleep 1; printf '\033[?2004h'; sleep 2; printf '\033[?2004l'; sleep 100" || exit 1
[ "$($TMUX display -p '#{bracket_paste_flag}')" = 0 ] || exit 1
sleep 2
[ "$($TMUX display -p '#{bracket_paste_flag}')" = 1 ] || { echo "not on"; exit 1; }
sleep 2
[ "$($TMUX display -p '#{bracket_paste_flag}')" = 0 ] || { echo "not off"; exit 1; }

$TMUX kill-server 2>/dev/null
exit 0
