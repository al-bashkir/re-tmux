#!/bin/sh

# Fails on tmux 3.8 on purpose: an integer expression out of range gave a number.

# An integer expression with a side or a result that is NaN or does not fit in
# 64 bits gives nothing.

PATH=/bin:/usr/bin
TERM=screen

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
TMUX="$TEST_TMUX -Ltest -f/dev/null"
$TMUX kill-server 2>/dev/null

fail() { echo "$1"; $TMUX kill-server 2>/dev/null; exit 1; }

check()
{
	v=$($TMUX display-message -p "$1")
	[ "$v" = "$2" ] || fail "$1: '$v', expected '$2'"
}

$TMUX new-session -d 'exec sleep 100' || exit 1

check '<#{e|/:1,0}>' '<>'
check '<#{e|%:1,0}>' '<>'
check '<#{e|*:9999999999,9999999999}>' '<>'
check '<#{e|+:1e30,1}>' '<>'
check '<#{e|-:7,9}>' '<-2>'
check '<#{e|/:-1,2}>' '<0>'
check '<#{e|/|f:1,0}>' '<inf>'

$TMUX kill-server 2>/dev/null
exit 0
