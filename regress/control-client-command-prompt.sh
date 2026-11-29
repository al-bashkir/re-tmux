#!/bin/sh

# A control client has a prompt screen with no rows; reinitialising it
# must not underflow the scroll region.

PATH=/bin:/usr/bin
TERM=screen

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
TMUX="$TEST_TMUX -Ltest"
$TMUX kill-server 2>/dev/null

$TMUX -f/dev/null new -d || exit 1
(echo command-prompt; sleep 0.5) | $TMUX -C attach >/dev/null
$TMUX has || exit 1

$TMUX kill-server 2>/dev/null
exit 0
