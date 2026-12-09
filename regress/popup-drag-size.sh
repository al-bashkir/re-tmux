#!/bin/sh

# A drag with the right button that starts on the border of a popup (not on
# its top or left side) changes the size of the popup, and a drag that starts
# with the meta key and the left button moves it. A size that leaves no room for
# the border is not taken. The sizes and places are read from the corners of
# the box on the outer screen.

PATH=/bin:/usr/bin
TERM=screen

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
TMUX="$TEST_TMUX -f/dev/null -Ltest"
TMUX2="${OUTER_TMUX:-$TEST_TMUX} -f/dev/null -Ltest2"
$TMUX kill-server 2>/dev/null
$TMUX2 kill-server 2>/dev/null

fail() { echo "$1"; $TMUX kill-server 2>/dev/null; $TMUX2 kill-server 2>/dev/null; exit 1; }
# Send a mouse event ($1 is the button code, $2 M or m, then column and row) as
# SGR sequence to the client that runs in the outer server.
mouse() { $TMUX2 send-keys -l "$(printf '\033[<%s;%s;%s%s' $1 $3 $4 $2)"; sleep 0.3; }
# The corners of the box on the outer screen: the row and the column of the
# top left corner and of the bottom right corner (1-based).
box() {
	$TMUX2 capture-pane -p | LC_ALL=C.UTF-8 awk '
		{ i = index($0, "┌"); if (i) { tl = NR ":" length(substr($0, 1, i - 1)) + 1 } }
		{ i = index($0, "┘"); if (i) { br = NR ":" length(substr($0, 1, i - 1)) + 1 } }
		END { print tl " " br }'
}

$TMUX new -d -x80 -y24 cat || exit 1
$TMUX set -g status off || exit 1
$TMUX set -g mouse on || exit 1
$TMUX2 new -d -x80 -y24 "env TERM=xterm-256color LC_ALL=C.UTF-8 $TMUX -u attach" || exit 1
sleep 1
# The command waits for the popup to close.
$TMUX display-popup -x 10 -y 12 -w 20 -h 8 -E cat &
sleep 1
# The popup is in the columns 11 to 30 and the rows 5 to 12 (1-based).
[ "$(box)" = "5:11 12:30" ] || fail "start: $(box)"

# The right button on the right border, and a drag: the bottom right corner
# follows the mouse.
mouse 2 M 30 8
mouse 34 M 30 9
mouse 34 M 36 10
mouse 2 m 36 10
[ "$(box)" = "5:11 9:35" ] || fail "right border drag: $(box)"

# The same on the bottom border.
mouse 2 M 20 9
mouse 34 M 21 9
mouse 34 M 35 14
mouse 2 m 35 14
[ "$(box)" = "5:11 13:34" ] || fail "bottom border drag: $(box)"

# A size that leaves no room for the border is not taken.
mouse 2 M 34 8
mouse 34 M 34 9
mouse 34 M 12 12
mouse 34 M 12 5
mouse 2 m 12 5
[ "$(box)" = "5:11 13:34" ] || fail "too small: $(box)"

# The left button with the meta key (the code 8 is the meta bit) inside the
# popup, and a drag: the popup moves.
mouse 8 M 20 8
mouse 40 M 22 9
mouse 40 M 24 10
mouse 8 m 24 10
[ "$(box)" = "7:15 15:38" ] || fail "meta drag: $(box)"

$TMUX kill-server 2>/dev/null
$TMUX2 kill-server 2>/dev/null
exit 0
