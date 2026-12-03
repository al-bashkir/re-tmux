#!/bin/sh

# A popup has no pane: the sequences that read the cursor-style window option
# (default cursor style, DECRQSS) and DCS strings must not crash the server.

PATH=/bin:/usr/bin
TERM=screen

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
TMUX="$TEST_TMUX -Ltest"
TMUX2="${OUTER_TMUX:-$TEST_TMUX} -Ltest2"
$TMUX kill-server 2>/dev/null
$TMUX2 kill-server 2>/dev/null

$TMUX -f/dev/null new -d -x40 -y10 || exit 1
$TMUX2 -f/dev/null new -d -x40 -y10 "env TERM=xterm-256color $TMUX -u attach" || exit 1
sleep 1

# The command waits for the popup to close.
$TMUX display-popup -E -w30 -h5 "printf '\033[0 q\033P\$q q\033\\\\\033Pqx\033\\\\\033Ptmux;x\033\\\\'; sleep 100" &
sleep 2
[ "$($TMUX display -p alive)" = alive ] || { echo "server died"; exit 1; }

$TMUX kill-server 2>/dev/null
$TMUX2 kill-server 2>/dev/null
exit 0
