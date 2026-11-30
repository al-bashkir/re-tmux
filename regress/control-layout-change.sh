#!/bin/sh

# A control client gets one %layout-change line for a window when its layout
# changes, and none for a window of the session which is not its own.

PATH=/bin:/usr/bin
TERM=screen

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
TMUX="$TEST_TMUX -Ltest"
$TMUX kill-server 2>/dev/null

D=$(mktemp -d)
trap "rm -rf $D; $TMUX kill-server 2>/dev/null" 0 1 15

fail() { echo "$1"; cat -v "$D/out"; exit 1; }

$TMUX -f/dev/null new -d -s a -x40 -y10 cat || exit 1
$TMUX new -d -s b -x40 -y10 cat || exit 1
(
	sleep 1
	$TMUX split-window -d -t a:0
	$TMUX split-window -d -t b:0
	sleep 1
) | $TMUX -C attach -t a >"$D/out"

grep -a -q '^%layout-change @0 [0-9a-f]*,40x10,0,0\[40x5,0,0,0,40x4,0,6,2\] [0-9a-f]*,40x10,0,0\[40x5,0,0,0,40x4,0,6,2\] \*$' "$D/out" ||
	fail "no %layout-change of @0"
[ "$(grep -a -c '^%layout-change' "$D/out")" = 1 ] || fail "not one %layout-change line"
exit 0
