#!/bin/sh

# The key code is built from type, modifiers and flags in separate bits (tmux
# 2ff0dd3fef). The order of list-keys follows from it: function keys sort before
# mouse keys, and the wheel down keys before the wheel up keys. User1000 is a
# valid user key (the last one), User1001 is not.

PATH=/bin:/usr/bin
TERM=screen

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
TMUX="$TEST_TMUX -f/dev/null -Ltest"
$TMUX kill-server 2>/dev/null
trap "$TMUX kill-server 2>/dev/null" 0 1 15

$TMUX new -d || exit 1

# Line number of a key in the copy-mode table.
pos() {
	$TMUX list-keys -T copy-mode | awk -v k="$1" '$4 == k { print NR }'
}

right=$(pos Right)
down=$(pos WheelDownPane)
up=$(pos WheelUpPane)
click=$(pos MouseDown1Pane)
[ -n "$right" ] && [ -n "$down" ] && [ -n "$up" ] && [ -n "$click" ] || exit 1

if [ "$right" -ge "$click" ]; then
	echo "function key Right ($right) is after MouseDown1Pane ($click)"
	exit 1
fi
if [ "$down" -ge "$up" ]; then
	echo "WheelDownPane ($down) is not before WheelUpPane ($up)"
	exit 1
fi

$TMUX bind -n User1000 display-message x || exit 1
# (C tmux 3.8 prints the name cut to User100; tmux-rs prints User1000.)
$TMUX list-keys -T root | grep -q 'root *User100.* display-message x' || exit 1
$TMUX bind -n User1001 display-message x 2>/dev/null && exit 1

exit 0
