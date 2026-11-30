#!/bin/sh

# Respawning a pane gives it an empty buffer. Offsets into the old buffer
# (the pane's and a control client's) must be reset or the server panics.

PATH=/bin:/usr/bin
TERM=screen

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
TMUX="$TEST_TMUX -Ltest"
$TMUX kill-server 2>/dev/null

$TMUX -f/dev/null new -d -s rt 'sleep 60' || exit 1
(sleep 8) | $TMUX -C attach -t rt >/dev/null 2>&1 &
sleep 0.5
$TMUX neww -d -t rt 'while :; do echo yyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyy; sleep 0.01; done' || exit 1
sleep 1
$TMUX new -d -s other || exit 1
$TMUX movew -d -s rt:1 -t other: || exit 1
sleep 2
$TMUX respawn-pane -k -t other:1 'echo respawned; sleep 60' || exit 1
sleep 1
$TMUX has || exit 1

$TMUX kill-server 2>/dev/null
exit 0
