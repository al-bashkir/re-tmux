#!/bin/sh

# ED 1 (clear to start of screen) on the top row must not underflow the
# row count.

PATH=/bin:/usr/bin
TERM=screen

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
TMUX="$TEST_TMUX -Ltest"
$TMUX kill-server 2>/dev/null

$TMUX -f/dev/null new -d -x10 -y3 "printf 'AB\r\033[1J'; sleep 5" || exit 1
sleep 1
$TMUX has || exit 1

$TMUX kill-server 2>/dev/null
exit 0
