#!/bin/sh

# The layout checksum is a u_short that wraps on purpose; a long invalid
# layout string must be rejected without an overflow panic.

PATH=/bin:/usr/bin
TERM=screen

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
TMUX="$TEST_TMUX -Ltest"
$TMUX kill-server 2>/dev/null

$TMUX -f/dev/null new -d || exit 1
$TMUX selectl 0000,xxxxxxxxxxxxxxxxx 2>/dev/null && exit 1
$TMUX has || exit 1

$TMUX kill-server 2>/dev/null
exit 0
