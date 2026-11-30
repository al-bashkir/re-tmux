#!/bin/sh

# choose-client allocates its mode data zeroed; the item list must be a
# valid empty Vec or the first update crashes the server.

PATH=/bin:/usr/bin
TERM=screen

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
TMUX="$TEST_TMUX -Ltest"
$TMUX kill-server 2>/dev/null

$TMUX -f/dev/null new -d || exit 1
echo choose-client | $TMUX -C attach >/dev/null
$TMUX has || exit 1

$TMUX kill-server 2>/dev/null
exit 0
