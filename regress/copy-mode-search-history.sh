#!/bin/sh

# A search match in the history is above the visible screen; placing the
# cursor on it must not underflow.

PATH=/bin:/usr/bin
TERM=screen

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
TMUX="$TEST_TMUX -Ltest"
$TMUX kill-server 2>/dev/null

$TMUX -f/dev/null new -d -x80 -y10 'echo needle; seq 1 30; cat' || exit 1
$TMUX set -gw mode-keys emacs || exit 1
sleep 1
$TMUX copy-mode -t0 || exit 1
$TMUX send -t0 -X search-backward needle
$TMUX send -t0 -X history-top
$TMUX send -t0 -X search-forward needle
$TMUX has || exit 1

$TMUX kill-server 2>/dev/null
exit 0
