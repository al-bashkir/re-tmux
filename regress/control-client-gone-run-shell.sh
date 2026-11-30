#!/bin/sh

# A control client can exit while a run-shell job still prints for it; the
# output must not be written to freed control state.

PATH=/bin:/usr/bin
TERM=screen

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
TMUX="$TEST_TMUX -Ltest"
$TMUX kill-server 2>/dev/null

$TMUX -f/dev/null new -d || exit 1
(echo "run-shell 'sleep 1; echo TEST'"; sleep 0.3) | $TMUX -C attach >/dev/null
sleep 2
$TMUX has || exit 1

$TMUX kill-server 2>/dev/null
exit 0
