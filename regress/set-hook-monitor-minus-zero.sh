#!/bin/sh

# The number of a monitor target is read like scanf "%d": "%-0" is the pane
# with the number 0, while "%-1" is not a number that can be used.

PATH=/bin:/usr/bin
TERM=screen

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
TMUX="$TEST_TMUX -f/dev/null -Ltest"
$TMUX kill-server 2>/dev/null

fail() { echo "$1"; $TMUX kill-server 2>/dev/null; exit 1; }

$TMUX new -d -s s 'sleep 100' || exit 1

$TMUX set-hook -g -B '@h:%-0:#{session_name}' 'display ok' ||
	fail "target %-0 was refused"
[ "$($TMUX show-hooks -g -B)" = '@h:%0:#{session_name}' ] ||
	fail "target %-0: got '$($TMUX show-hooks -g -B)'"

$TMUX set-hook -g -B '@h:@-0:#{session_name}' 'display ok' ||
	fail "target @-0 was refused"
[ "$($TMUX show-hooks -g -B)" = '@h:@0:#{session_name}' ] ||
	fail "target @-0: got '$($TMUX show-hooks -g -B)'"

err=$($TMUX set-hook -g -B '@g:%-1:#{session_name}' 'display ok' 2>&1)
[ "$err" = 'invalid subscription: @g:%-1:#{session_name}' ] ||
	fail "target %-1: got '$err'"

$TMUX kill-server 2>/dev/null
exit 0
