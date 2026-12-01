#!/bin/sh

# resize-pane -x and -y for a floating pane count the border: a size of 3 or
# more gives a pane two cells smaller, a size of 1 or 2 is used as it is (tmux
# 778a15b64a "Take account of borders when resizing floating panes").

PATH=/bin:/usr/bin
TERM=screen

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
TMUX="$TEST_TMUX -f/dev/null -Ltest"
$TMUX kill-server 2>/dev/null

fail() { echo "$1"; $TMUX kill-server 2>/dev/null; exit 1; }

$TMUX new -d -x80 -y24 'sleep 100' || exit 1
$TMUX set -g status off || exit 1
$TMUX new-pane -d -x 30 -y 10 -X 20 -Y 6 'sleep 100' || fail "new-pane"

# chk ARGS WIDTH HEIGHT
chk() {
	$TMUX resize-pane -t %1 $1 || fail "resize-pane $1 failed"
	got=$($TMUX list-panes -F '#{pane_id} #{pane_width}x#{pane_height}' | grep '^%1 ' | cut -d' ' -f2)
	[ "$got" = "$2x$3" ] || fail "resize-pane $1: '$got', want '$2x$3'"
}

chk '-x 20 -y 8' 18 6
chk '-x 3 -y 3' 1 1
chk '-x 2 -y 2' 2 2
chk '-x 1 -y 1' 1 1
chk '-x 50% -y 50%' 38 10
chk '-x 79 -y 23' 77 21
chk '-x 100%' 78 21

# A tiled pane is not changed by this.
$TMUX split-window -d -h -t %0 'sleep 100' || fail "split-window"
$TMUX resize-pane -t %0 -x 30 || fail "resize-pane tiled"
[ "$($TMUX list-panes -F '#{pane_id} #{pane_width}' | grep '^%0 ')" = "%0 30" ] || fail "tiled pane width"

$TMUX kill-server 2>/dev/null
exit 0
