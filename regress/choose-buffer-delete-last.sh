#!/bin/sh

# Deleting the last buffer in choose-buffer leaves an empty item list; the
# server must not crash.

PATH=/bin:/usr/bin
TERM=screen

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
TMUX="$TEST_TMUX -Ltest"
$TMUX kill-server 2>/dev/null

$TMUX -f/dev/null new -d || exit 1
$TMUX set-buffer -b a hello || exit 1
printf 'choose-buffer\nsend-keys d\n' | $TMUX -C attach >/dev/null
$TMUX has || exit 1
[ -z "$($TMUX lsb)" ] || exit 1

$TMUX kill-server 2>/dev/null
exit 0
