#!/bin/sh

# A popup that cuts a wide character in two: the half of the character that
# stays visible is drawn as a space and the text after the popup keeps its
# place.

PATH=/bin:/usr/bin
TERM=screen

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
TMUX="$TEST_TMUX -f/dev/null -Ltest"
TMUX2="${OUTER_TMUX:-$TEST_TMUX} -f/dev/null -Ltest2"
$TMUX kill-server 2>/dev/null
$TMUX2 kill-server 2>/dev/null

fail() { echo "$1"; $TMUX2 kill-server 2>/dev/null; $TMUX kill-server 2>/dev/null; exit 1; }

$TMUX new -d -x80 -y24 "sh -c 'i=0; while [ \$i -lt 22 ]; do
	echo 全全全全全全全全全全全全全全全全全全全 0123456789; i=\$((i+1)); done; sleep 100'" || exit 1
$TMUX set -g status off
$TMUX2 new -d -x80 -y25 "env TERM=xterm-256color $TMUX -u attach" || exit 1
sleep 1

# The popup covers columns 11 to 28. The wide characters are in the columns 10
# and 11 (cut at the left) and 28 and 29 (cut at the right).
$TMUX display-popup -B -x11 -y2 -w18 -h2 -E 'echo POPUP; sleep 100' >/dev/null 2>&1 &
sleep 1
want='全全全全全 POPUP              全全全全 0123456789'
got=$($TMUX2 capture-pane -p | sed -n 1p)
[ "$got" = "$want" ] || fail "got [$got] want [$want]"

$TMUX2 kill-server 2>/dev/null
$TMUX kill-server 2>/dev/null
exit 0
