#!/bin/sh

# confirm-before -y runs the command when Enter is pressed; without -y Enter
# does not run it.

PATH=/bin:/usr/bin
TERM=screen

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
TMUX="$TEST_TMUX -f/dev/null -Ltest"
TMUX2="${OUTER_TMUX:-$TEST_TMUX} -f/dev/null -Ltest2"
$TMUX kill-server 2>/dev/null
$TMUX2 kill-server 2>/dev/null

$TMUX new -d -x40 -y10 cat || exit 1
$TMUX2 new -d -x40 -y10 "env TERM=xterm-256color $TMUX attach" || exit 1
sleep 1

$TMUX confirm-before -b -y 'set -g @ran yes'
sleep 1
$TMUX2 send-keys Enter
sleep 1
[ "$($TMUX show -gqv @ran)" = "yes" ] || { echo "-y: not run"; exit 1; }

$TMUX confirm-before -b 'set -g @ran2 yes'
sleep 1
$TMUX2 send-keys Enter
sleep 1
[ -z "$($TMUX show -gqv @ran2)" ] || { echo "no -y: run"; exit 1; }

$TMUX kill-server 2>/dev/null
$TMUX2 kill-server 2>/dev/null
exit 0
