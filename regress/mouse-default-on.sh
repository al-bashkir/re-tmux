#!/bin/sh

# The mouse option is on by default, as in a tmux 3.8 build.

PATH=/bin:/usr/bin
TERM=screen

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
TMUX="$TEST_TMUX -f/dev/null -Ltest"
$TMUX kill-server 2>/dev/null

fail() { echo "$1"; $TMUX kill-server 2>/dev/null; exit 1; }

$TMUX new -d -x80 -y24 || exit 1
m=$($TMUX show -gv mouse)
[ "$m" = on ] || fail "mouse is '$m' by default, expected 'on'"

$TMUX kill-server 2>/dev/null
exit 0
