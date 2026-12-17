#!/bin/sh

# split-window inside a floating pane that is at an edge of the window: the pane
# is moved inside the window, and the space is shared by both panes, with one
# line less for the pane that is last when the space is even. A pane that has
# no room for a new pane gives the error "no space for a new pane" and the
# window keeps its panes.

PATH=/bin:/usr/bin
TERM=screen

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
TMUX="$TEST_TMUX -f/dev/null -Ltest"
$TMUX kill-server 2>/dev/null

fail() { echo "$1"; $TMUX kill-server 2>/dev/null; exit 1; }

$TMUX new-session -d -x100 -y30 || exit 1

panes() {
	$TMUX list-panes -t :1 -F '#{pane_width}x#{pane_height}+#{pane_left}+#{pane_top}/#{pane_floating_flag}' |
	    tr '\n' ' '
}

# chk label "new-pane arguments" "split-window flags" "expected panes"
chk() {
	$TMUX new-window -d -t :1 || fail "$1: new-window"
	$TMUX new-pane -t :1 $2 || fail "$1: new-pane"
	$TMUX split-window -t :1.1 $3 || fail "$1: split-window"
	got=$(panes)
	$TMUX kill-window -t :1
	[ "$got" = "$4 " ] || fail "$1: expected '$4' got '$got'"
}

# A pane that ends below the bottom of the window is moved up.
chk bottom "-x 20 -y 10 -X 40 -Y 25" "" '100x30+0+0/0 18x3+41+20/1 18x3+41+25/1'
# The new pane is above, at the top of the window, and the space is even.
chk top-before "-x 20 -y 9 -X 10 -Y 0" -b '100x30+0+0/0 18x3+11+2/1 18x2+11+7/1'
# The new pane is to the right, at the edge of the window, and the space is even.
chk right-edge "-x 31 -y 10 -X 68 -Y 18" -h '100x30+0+0/0 14x8+67+19/1 13x8+83+19/1'

# A pane of 4 by 3 in the corner has no room for a new pane before it.
$TMUX new-window -d -t :1 || fail "new-window"
$TMUX new-pane -t :1 -x 4 -y 3 -X 0 -Y 0 || fail "new-pane"
for flags in -b -hb; do
	err=$($TMUX split-window -t :1.1 $flags 2>&1) && fail "no space ($flags): split-window worked"
	[ "$err" = "no space for a new pane" ] || fail "no space ($flags): got '$err'"
	got=$(panes)
	[ "$got" = '100x30+0+0/0 2x1+1+1/1 ' ] || fail "no space ($flags): panes changed: '$got'"
done

$TMUX kill-server 2>/dev/null
exit 0
