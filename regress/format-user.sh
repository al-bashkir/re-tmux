#!/bin/sh

# The formats user and client_user are the name of the user (the name is
# cached after the first time, so ask twice).

PATH=/bin:/usr/bin
TERM=screen

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
TMUX="$TEST_TMUX -f/dev/null -Ltest"
TMUX2="${OUTER_TMUX:-$TEST_TMUX} -f/dev/null -Ltest2"
$TMUX kill-server 2>/dev/null
$TMUX2 kill-server 2>/dev/null

fail() { echo "$1"; $TMUX kill-server 2>/dev/null; $TMUX2 kill-server 2>/dev/null; exit 1; }

me=$(id -un)
$TMUX new -d -x40 -y10 || exit 1
for i in 1 2; do
	[ "$($TMUX display -p '#{user}')" = "$me" ] || fail "user: '$($TMUX display -p '#{user}')'"
done

$TMUX2 new -d -x40 -y10 "env TERM=xterm-256color $TMUX attach" || exit 1
sleep 1
for i in 1 2; do
	[ "$($TMUX list-clients -F '#{client_user}')" = "$me" ] ||
		fail "client_user: '$($TMUX list-clients -F '#{client_user}')'"
done

$TMUX kill-server 2>/dev/null
$TMUX2 kill-server 2>/dev/null
exit 0
