#!/bin/sh

# CSI C when the cursor waits after the last column of a full line (cx is the
# width) must not underflow the room to the right of the cursor: the cursor
# stays in the last column and the next character replaces the last one.

PATH=/bin:/usr/bin
TERM=screen

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
TMUX="$TEST_TMUX -Ltest"
$TMUX kill-server 2>/dev/null

$TMUX -f/dev/null new -d -x10 -y3 "printf 'xxxxxxxxxx\033[Cy'; sleep 5" || exit 1
sleep 1
$TMUX has || exit 1

exit_status=0

line=$($TMUX capture-pane -p | head -1)
if [ "$line" != xxxxxxxxxy ]; then
	echo "line: [$line]"
	exit_status=1
fi
cursor=$($TMUX display -p '#{cursor_x},#{cursor_y}')
if [ "$cursor" != 10,0 ]; then
	echo "cursor: [$cursor]"
	exit_status=1
fi

$TMUX kill-server 2>/dev/null
exit $exit_status
