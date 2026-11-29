#!/bin/sh

# The first line in customize-mode has no item data. Moving off it must
# not crash the server.

PATH=/bin:/usr/bin
TERM=screen

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
TMUX="$TEST_TMUX -Ltest"
$TMUX kill-server 2>/dev/null

$TMUX -f/dev/null new -d || exit 1
printf 'customize-mode\nsend-keys j\n' | $TMUX -C attach >/dev/null
$TMUX has || exit 1

$TMUX kill-server 2>/dev/null
exit 0
