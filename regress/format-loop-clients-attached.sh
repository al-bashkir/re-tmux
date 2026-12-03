#!/bin/sh

# The L: loop lists the attached clients only: the client of a command that
# runs from outside, which is not attached, is not in it.

PATH=/bin:/usr/bin
TERM=screen

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
TMUX="$TEST_TMUX -f/dev/null -Ltest"
TMUX2="${OUTER_TMUX:-$TEST_TMUX} -f/dev/null -Ltest2"
$TMUX kill-server 2>/dev/null
$TMUX2 kill-server 2>/dev/null

fail() { echo "$1"; $TMUX kill-server 2>/dev/null; $TMUX2 kill-server 2>/dev/null; exit 1; }

$TMUX new -d -x40 -y10 || exit 1
[ -z "$($TMUX display-message -p '#{L:x}')" ] || fail "no client is attached: $($TMUX display-message -p '#{L:x}')"

$TMUX2 new -d -x40 -y10 "env TERM=xterm-256color $TMUX attach" || exit 1
sleep 1
out=$($TMUX display-message -p '#{L:x}')
[ "$out" = x ] || fail "one client is attached: '$out'"

$TMUX kill-server 2>/dev/null
$TMUX2 kill-server 2>/dev/null
exit 0
