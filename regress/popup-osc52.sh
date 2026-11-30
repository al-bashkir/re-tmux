#!/bin/sh

# OSC 52 written by a program in a popup (a job without a pane) sets a paste
# buffer, and is passed on to the outer terminal.

PATH=/bin:/usr/bin
TERM=screen

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
TMUX="$TEST_TMUX -f/dev/null -Ltest"
TMUX2="${OUTER_TMUX:-$TEST_TMUX} -f/dev/null -Ltest2"
$TMUX kill-server 2>/dev/null
$TMUX2 kill-server 2>/dev/null

fail() { echo "$1"; $TMUX kill-server 2>/dev/null; $TMUX2 kill-server 2>/dev/null; exit 1; }

$TMUX new -d -x40 -y10 || exit 1
$TMUX set -g set-clipboard on || exit 1
$TMUX2 new -d -x40 -y10 "env TERM=xterm-256color $TMUX attach" || exit 1
sleep 1
$TMUX display-popup -E "printf '\\033]52;c;aGVsbG8=\\007'; sleep 1" &
sleep 1
got=$($TMUX show-buffer 2>&1)
[ "$got" = "hello" ] || fail "buffer from the popup is wrong: $got"
wait

$TMUX kill-server 2>/dev/null
$TMUX2 kill-server 2>/dev/null
exit 0
