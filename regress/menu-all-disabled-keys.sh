#!/bin/sh

# A menu in which every item is disabled must not run off the item list
# (index out of range, server stops) when Home, End, Page Up/Down or the
# arrow keys move the choice (upstream 347baa6f3e, GitHub issue 5255).

PATH=/bin:/usr/bin
TERM=screen

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
TMUX="$TEST_TMUX -f/dev/null -Ltest"
TMUX2="$TEST_TMUX -f/dev/null -Ltest2"
$TMUX kill-server 2>/dev/null
$TMUX2 kill-server 2>/dev/null

fail() { echo "$1"; $TMUX kill-server 2>/dev/null; $TMUX2 kill-server 2>/dev/null; exit 1; }

$TMUX2 new -d -x40 -y10 'sleep 100' || exit 1
$TMUX2 set -g status off || exit 1
$TMUX new -d -x40 -y10 "env TERM=xterm-256color $TEST_TMUX -f/dev/null -Ltest2 attach" || exit 1
sleep 1
c=$($TMUX2 list-clients -F '#{client_name}')
# Every item is disabled (a name that starts with -).
$TMUX2 display-menu -c "$c" -x 2 -y 2 -- '-one' a true '-two' b true '-three' c true >/dev/null 2>&1 &
sleep 1
$TMUX capturep -p | grep -q 'three' || fail "no menu"

for k in g G Home End Down Up j k NPage PPage G Up g Down; do
	$TMUX send-keys "$k"
	sleep 0.3
	$TMUX2 has-session 2>/dev/null || fail "server stopped after $k"
done
$TMUX capturep -p | grep -q 'three' || fail "menu gone"
$TMUX send-keys q
sleep 0.5
$TMUX capturep -p | grep -q 'three' && fail "menu still open after q"
$TMUX2 has-session 2>/dev/null || fail "server stopped"

$TMUX kill-server 2>/dev/null
$TMUX2 kill-server 2>/dev/null
exit 0
