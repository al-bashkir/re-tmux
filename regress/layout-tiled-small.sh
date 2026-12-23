#!/bin/sh
# Fails on tmux 3.8 on purpose: the tiled layout of a window with too few lines for its rows runs out of memory.

# The tiled layout of more rows than the window has lines: the window grows
# until each pane has a line. The same for more columns than the window has
# cells.

PATH=/bin:/usr/bin
TERM=screen

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
TMUX="$TEST_TMUX -f/dev/null -Ltest"
$TMUX kill-server 2>/dev/null

# A server which asks for millions of lines stops here, not the machine.
ulimit -v 2000000 2>/dev/null

SERVER=
# A server which hangs does not answer kill-server.
cleanup()
{
	timeout 5 $TMUX kill-server 2>/dev/null
	[ -n "$SERVER" ] && kill -9 "$SERVER" 2>/dev/null
}
trap cleanup 0
trap 'exit 1' 1 2 3 15

fail() { echo "$1"; exit 1; }

# check WIDTH HEIGHT PANES OPTION VALUE WANT: the size of the window after the
# tiled layout.
check()
{
	$TMUX new-window -d -n w 'sleep 100' || fail "new-window"
	i=1
	while [ $i -lt $3 ]; do
		$TMUX split-window -d -t w 'sleep 100' \; select-layout -t w tiled ||
			fail "split-window"
		i=$((i+1))
	done
	$TMUX resize-window -t w -x$1 -y$2 || fail "resize-window"
	$TMUX set -w -t w $4 $5 || fail "set $4"
	timeout 5 $TMUX select-layout -t w tiled || fail "$4 $5: no answer"
	got=$(timeout 5 $TMUX display -p -t w '#{window_width}x#{window_height}')
	[ "$got" = "$6" ] || fail "$4 $5: got '$got', want '$6'"
	$TMUX kill-window -t w || fail "kill-window"
}

$TMUX new -d -x200 -y200 'sleep 100' || exit 1
SERVER=$($TMUX display -p '#{pid}')
# 14 rows of one line need 27 lines.
check 40 12 14 tiled-layout-max-columns 1 40x27
# 5 columns of one cell need 9 cells.
check 3 200 5 tiled-layout-min-columns 5 9x200

exit 0
