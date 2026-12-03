#!/bin/sh

# A floating pane does not take space from the tiled layout: resizing a tiled
# pane or the window moves space between the tiled panes only and leaves the
# floating pane alone (tmux b26b240613 "Fix tiled pane resizing with floating
# layout cells").

PATH=/bin:/usr/bin
TERM=screen

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
TMUX="$TEST_TMUX -f/dev/null -Ltest"
$TMUX kill-server 2>/dev/null

fail() { echo "$1"; $TMUX kill-server 2>/dev/null; exit 1; }

# chk PANE EXPECTED: the size of the pane is WxH.
chk() {
	got=$($TMUX display-message -p -t "$1" '#{pane_width}x#{pane_height}')
	[ "$got" = "$2" ] || fail "$3: pane $1 is $got, expected $2"
}

$TMUX new -d -x80 -y24 'sleep 100' || exit 1
$TMUX split-window -d -v 'sleep 100' || exit 1
$TMUX split-window -d -h -t :0.0 'sleep 100' || exit 1
$TMUX new-pane -d -x 20 -y 8 -X 30 -Y 5 'sleep 100' || exit 1
chk %0 40x12 start
chk %2 39x12 start
chk %1 80x11 start
chk %3 18x6 start

$TMUX resize-pane -t %2 -x 50 || exit 1
chk %0 29x12 "resize -x"
chk %2 50x12 "resize -x"
chk %3 18x6 "resize -x"

$TMUX resize-pane -t %0 -y 4 || exit 1
chk %0 29x4 "resize -y"
chk %2 50x4 "resize -y"
chk %1 80x19 "resize -y"
chk %3 18x6 "resize -y"

$TMUX resize-window -x 30 -y 12 || exit 1
chk %0 4x1 "resize-window"
chk %2 25x1 "resize-window"
chk %1 30x10 "resize-window"

$TMUX kill-server 2>/dev/null
exit 0
