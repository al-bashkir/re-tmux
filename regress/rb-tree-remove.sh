#!/bin/sh

# Removing entries from the server's red-black trees (paste buffers, key
# tables, options, windows) must keep the trees valid.

PATH=/bin:/usr/bin
TERM=screen

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
TMUX="$TEST_TMUX -Ltest"
$TMUX kill-server 2>/dev/null

$TMUX -f/dev/null new -d -s a || exit 1

# Past buffer-limit (50) the oldest buffers are removed.
i=0
while [ $i -lt 60 ]; do $TMUX set-buffer x$i || exit 1; i=$((i + 1)); done
[ "$($TMUX lsb | wc -l)" -eq 50 ] || exit 1

$TMUX unbind-key -a -T root || exit 1
$TMUX set-hook -gu window-linked || exit 1
$TMUX set-hook -gu window-unlinked || exit 1

i=0
while [ $i -lt 120 ]; do $TMUX neww -d -t a: || exit 1; i=$((i + 1)); done
$TMUX kill-server || exit 1

exit 0
