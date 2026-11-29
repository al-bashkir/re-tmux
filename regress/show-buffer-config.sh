#!/bin/sh

# show-buffer in a config file runs without a client; it must not crash
# the server.

PATH=/bin:/usr/bin
TERM=screen

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
TMUX="$TEST_TMUX -Ltest"
$TMUX kill-server 2>/dev/null

TMP=$(mktemp)
trap "rm -f $TMP" 0 1 15
cat <<EOC >$TMP
set-buffer -b x y
show-buffer -b x
EOC

$TMUX -f$TMP new -d || exit 1
$TMUX has || exit 1

$TMUX kill-server 2>/dev/null
exit 0
