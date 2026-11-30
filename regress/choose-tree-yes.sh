#!/bin/sh

# choose-tree -y accepts the confirmation prompts of the mode itself, so the
# x key kills the window without asking.

PATH=/bin:/usr/bin
TERM=screen

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
TMUX="$TEST_TMUX -f/dev/null -Ltest"
TMUX2="${OUTER_TMUX:-$TEST_TMUX} -f/dev/null -Ltest2"
$TMUX kill-server 2>/dev/null
$TMUX2 kill-server 2>/dev/null

fail() { echo "$1"; $TMUX kill-server 2>/dev/null; $TMUX2 kill-server 2>/dev/null; exit 1; }

$TMUX new -d -x80 -y24 cat || exit 1
$TMUX neww -d cat || exit 1
$TMUX neww -d cat || exit 1
$TMUX2 new -d -x80 -y24 "env TERM=xterm-256color $TMUX attach" || exit 1
sleep 1

# Without -y the prompt is shown and the window stays.
$TMUX choose-tree -w || exit 1
$TMUX send-keys Down Down x
sleep 1
[ "$($TMUX list-windows | wc -l)" = 3 ] || fail "killed without -y"
$TMUX send-keys Escape q

$TMUX choose-tree -wy || exit 1
$TMUX send-keys Down Down x
sleep 1
[ "$($TMUX list-windows | wc -l)" = 2 ] || fail "not killed with -y"

$TMUX kill-server 2>/dev/null
$TMUX2 kill-server 2>/dev/null
exit 0
