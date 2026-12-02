#!/bin/sh

# tmux 76b693aa81: a mouse move with no button held (it reports as a button
# release with the drag bit) only highlights an item of a menu that a mouse
# click opened. It never chooses an item and never closes the menu.

PATH=/bin:/usr/bin
TERM=screen

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
TMUX="$TEST_TMUX -f/dev/null -Ltest"
TMUX2="${OUTER_TMUX:-$TEST_TMUX} -f/dev/null -Ltest2"
$TMUX kill-server 2>/dev/null
$TMUX2 kill-server 2>/dev/null

fail() { echo "$1"; $TMUX kill-server 2>/dev/null; $TMUX2 kill-server 2>/dev/null; exit 1; }

$TMUX new -d -x60 -y12 'sleep 100' || exit 1
$TMUX set -g status off || exit 1
$TMUX set -g mouse on || exit 1
$TMUX bind -n MouseDown1Pane display-menu -xM -yM One o 'set -g @chosen yes' Two t '' ||
	exit 1
$TMUX2 new -d -x60 -y12 "env TERM=xterm-256color $TMUX attach" || exit 1
sleep 1

# Press the button (no release): the menu opens at the mouse.
$TMUX2 send-keys -l "$(printf '\033[<0;20;5M')"
sleep 1
row=$($TMUX2 capture-pane -p | grep -n 'One' | head -1 | cut -d: -f1)
[ -n "$row" ] || fail "no menu"

# Move over the item with no button held.
$TMUX2 send-keys -l "$(printf '\033[<35;24;%sM' "$row")"
sleep 1
$TMUX2 capture-pane -p | grep -q 'One' || fail "the menu closed on a mouse move"
[ -z "$($TMUX show -gqv @chosen)" ] || fail "a mouse move chose an item"

$TMUX kill-server 2>/dev/null
$TMUX2 kill-server 2>/dev/null
exit 0
