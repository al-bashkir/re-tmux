#!/bin/sh

# repeat-time and initial-repeat-time accept values up to 2000000.

PATH=/bin:/usr/bin
TERM=screen

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
TMUX="$TEST_TMUX -Ltest"
$TMUX kill-server 2>/dev/null

$TMUX -f/dev/null new -d || exit 1
for o in repeat-time initial-repeat-time; do
	$TMUX set -g $o 2000000 || exit 1
	[ "$($TMUX show -gv $o)" = 2000000 ] || exit 1
	$TMUX set -g $o 2000001 2>/dev/null && exit 1
done
$TMUX kill-server 2>/dev/null
exit 0
