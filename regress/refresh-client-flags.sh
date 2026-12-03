#!/bin/sh

# refresh-client -f sets and clears client flags.

PATH=/bin:/usr/bin
TERM=screen

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
TMUX="$TEST_TMUX -f/dev/null -Ltest"
$TMUX kill-server 2>/dev/null

$TMUX new -d -s one cat || exit 1

(echo "refresh-client -f ignore-size"; sleep 2; echo "refresh-client -f '!ignore-size'"; sleep 2) |
	$TMUX -C attach -t one >/dev/null 2>&1 &
sleep 1
$TMUX list-clients -F '#{client_flags}' | grep -q ignore-size || exit 1
sleep 2
$TMUX list-clients -F '#{client_flags}' | grep -q ignore-size && exit 1

$TMUX kill-server 2>/dev/null
exit 0
