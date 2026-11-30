#!/bin/sh

# A menu that does not fit in a smaller client after a resize is moved so that
# it is inside the client.

PATH=/bin:/usr/bin
TERM=screen

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
TMUX="$TEST_TMUX -f/dev/null -Ltest"
TMUX2="$TEST_TMUX -f/dev/null -Ltest2"
$TMUX kill-server 2>/dev/null
$TMUX2 kill-server 2>/dev/null

fail() { echo "$1"; $TMUX kill-server 2>/dev/null; $TMUX2 kill-server 2>/dev/null; exit 1; }
# Column of the first character of the text "item" in the outer pane, from 0.
col() {
	$TMUX capturep -p | grep -m1 'item' | awk '{ print index($0, "item") - 1 }'
}

$TMUX2 new -d -x40 -y10 'sleep 100' || exit 1
$TMUX2 set -g status off || exit 1
$TMUX new -d -x40 -y10 "env TERM=xterm-256color $TEST_TMUX -f/dev/null -Ltest2 attach" || exit 1
sleep 1
c=$($TMUX2 list-clients -F '#{client_name}')
$TMUX2 display-menu -c "$c" -x 30 -y 3 'item' a true >/dev/null 2>&1 &
sleep 1
before=$(col)
# The menu is 8 wide and fits at x 30 of 40 columns, with the text at 32.
[ "$before" = 32 ] || fail "no menu: '$before'"

# Make the client narrower than the old position of the menu.
$TMUX resize-window -x 24 || fail "resize"
sleep 1
after=$(col)
[ -n "$after" ] && [ "$after" -gt 0 ] && [ "$after" -lt 20 ] || fail "after resize: '$after' (before $before)"

$TMUX kill-server 2>/dev/null
$TMUX2 kill-server 2>/dev/null
exit 0
