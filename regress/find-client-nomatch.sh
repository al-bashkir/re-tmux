#!/bin/sh

# A -t target that matches no client is an error, also when other clients
# are attached.

PATH=/bin:/usr/bin
TERM=screen

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
TMUX="$TEST_TMUX -Ltest"
$TMUX kill-server 2>/dev/null

$TMUX -f/dev/null new -d || exit 1
(sleep 3) | $TMUX -C attach >/dev/null 2>&1 &
sleep 1
[ "$($TMUX lsc | wc -l)" -ge 1 ] || exit 1
# refresh-client needs its client (show-messages may run without one since 3.6).
$TMUX refresh-client -t nosuchclient >/dev/null 2>&1 && exit 1

$TMUX kill-server 2>/dev/null
exit 0
