#!/bin/sh

# #{C:...} gives 0 when the text is not on the screen, and the line number
# when it is.

PATH=/bin:/usr/bin
TERM=screen

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
TMUX="$TEST_TMUX -Ltest"
$TMUX kill-server 2>/dev/null

$TMUX -f/dev/null new -d -x40 -y10 "printf 'one\nneedle\n'; cat" || exit 1
sleep 1
[ "$($TMUX display -p '#{C:zzznomatch}')" = "0" ] || exit 1
[ "$($TMUX display -p '#{C:needle}')" = "2" ] || exit 1

$TMUX kill-server 2>/dev/null
exit 0
