#!/bin/sh

# previous-prompt walks up line by line; with no prompt it must reach the
# top line without an integer overflow.

PATH=/bin:/usr/bin
TERM=screen

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
TMUX="$TEST_TMUX -Ltest"
$TMUX kill-server 2>/dev/null

$TMUX -f/dev/null new -d -x80 -y24 || exit 1
$TMUX copy-mode -t0 || exit 1
$TMUX send -t0 -X cursor-down || exit 1
$TMUX send -t0 -X previous-prompt
$TMUX has || exit 1

$TMUX kill-server 2>/dev/null
exit 0
