#!/bin/sh

# Tab completion of a command in a prompt where the names that match have a
# common start that ends inside a UTF-8 character (the command aliases xa-é
# and xa-è both start with the bytes xa- and 0xc3) does not stop the server.

PATH=/bin:/usr/bin
TERM=screen

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
TMUX="$TEST_TMUX -f/dev/null -Ltest"
TMUX2="${OUTER_TMUX:-$TEST_TMUX} -f/dev/null -Ltest2"
$TMUX kill-server 2>/dev/null
$TMUX2 kill-server 2>/dev/null

fail() { echo "$1"; $TMUX kill-server 2>/dev/null; $TMUX2 kill-server 2>/dev/null; exit 1; }

$TMUX new -d -x60 -y10 cat || exit 1
$TMUX set -s 'command-alias[100]' 'xa-é=list-keys' || exit 1
$TMUX set -s 'command-alias[101]' 'xa-è=list-keys' || exit 1
$TMUX2 new -d -x60 -y10 "env TERM=xterm-256color $TMUX attach" || exit 1
sleep 1

$TMUX command-prompt -b || exit 1
sleep 0.3
$TMUX2 send-keys -l xa
$TMUX2 send-keys Tab
sleep 0.5
$TMUX display -p alive >/dev/null 2>&1 || fail "server stopped by Tab"
$TMUX2 send-keys Escape
sleep 0.3

$TMUX kill-server 2>/dev/null
$TMUX2 kill-server 2>/dev/null
exit 0
