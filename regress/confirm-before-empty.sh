#!/bin/sh

# Fails on tmux 3.8 on purpose: tmux 3.8 reads a null pointer for the first
# command of confirm-before '' and the server crashes. Later tmux (155d6b3e,
# "Fix default prompt if no command") shows the prompt "Confirm? (y/n) " with
# no command name. The answer y runs nothing and the server stays alive.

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

$TMUX confirm-before -b '' || { echo "confirm-before ''"; exit 1; }

n=0
until $TMUX2 capture-pane -p | grep -q 'Confirm? (y/n)'; do
	n=$((n + 1))
	[ $n -le 50 ] || { echo "no default prompt"; $TMUX2 capture-pane -p; exit 1; }
	sleep 0.1
done

$TMUX2 send-keys y
sleep 1
$TMUX has-session || { echo "the server stopped after the answer"; exit 1; }

$TMUX kill-server 2>/dev/null
$TMUX2 kill-server 2>/dev/null
exit 0
