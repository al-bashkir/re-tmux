#!/bin/sh

# tmux 2b091d91d3: split-window inside a floating pane makes a new floating
# pane next to it (below, or to the right with -h, before with -b, as wide or
# tall as the window with -f) with the same size, instead of a new pane over
# it. A pane that does not fit in the window is moved, and the space is shared
# by both panes.

PATH=/bin:/usr/bin
TERM=screen

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
TMUX="$TEST_TMUX -f/dev/null -Ltest"
$TMUX kill-server 2>/dev/null

fail() { echo "$1"; $TMUX kill-server 2>/dev/null; exit 1; }

$TMUX new-session -d -x100 -y30 || exit 1

# chk label "new-pane arguments" "split-window flags" "expected panes"
# A window of 100 by 30 with a floating pane (the last one before the split),
# then the pane is split: size, position and floating flag of every pane.
chk() {
	$TMUX new-window -d -t :1 || fail "$1: new-window"
	$TMUX new-pane -t :1 $2 || fail "$1: new-pane"
	$TMUX split-window -t :1.1 $3 || fail "$1: split-window"
	got=$($TMUX list-panes -t :1 -F '#{pane_width}x#{pane_height}+#{pane_left}+#{pane_top}/#{pane_floating_flag}' |
	    tr '\n' ' ')
	$TMUX kill-window -t :1
	[ "$got" = "$4 " ] || fail "$1: expected '$4' got '$got'"
}

N='-x 20 -y 8 -X 10 -Y 5'
chk below "$N" "" '100x30+0+0/0 18x6+11+6/1 18x6+11+14/1'
chk right "$N" -h '100x30+0+0/0 18x6+11+6/1 18x6+31+6/1'
chk before "$N" -b '100x30+0+0/0 18x4+11+2/1 18x4+11+8/1'
chk before-right "$N" -hb '100x30+0+0/0 12x6+4+6/1 11x6+18+6/1'
chk full-width "$N" -f '100x30+0+0/0 18x6+11+6/1 92x14+4+14/1'
chk full-height "$N" -hf '100x30+0+0/0 18x6+11+6/1 65x26+31+2/1'
chk full-width-before "$N" -bf '92x4+4+2/1 100x30+0+0/0 18x4+11+8/1'
chk full-height-before "$N" -hbf '12x26+4+2/1 100x30+0+0/0 11x6+18+6/1'

E='-x 30 -y 10 -X 68 -Y 18'
chk edge-below "$E" "" '100x30+0+0/0 28x4+68+19/1 28x3+68+25/1'
chk edge-right "$E" -h '100x30+0+0/0 13x8+68+19/1 13x8+83+19/1'
chk edge-before "$E" -b '100x30+0+0/0 28x8+68+9/1 28x8+68+19/1'
chk edge-before-right "$E" -hb '100x30+0+0/0 28x8+38+19/1 28x8+68+19/1'
chk edge-full-width "$E" -f '100x30+0+0/0 28x4+68+19/1 92x3+4+25/1'
chk edge-full-height "$E" -hf '100x30+0+0/0 13x8+68+19/1 13x26+83+2/1'

C='-x 20 -y 8 -X 0 -Y 0'
chk corner-below "$C" "" '100x30+0+0/0 18x6+4+2/1 18x6+4+10/1'
chk corner-right "$C" -h '100x30+0+0/0 18x6+4+2/1 18x6+24+2/1'
chk corner-before "$C" -b '100x30+0+0/0 18x2+4+2/1 18x2+4+6/1'
chk corner-before-right "$C" -hb '100x30+0+0/0 8x6+4+2/1 8x6+14+2/1'

# A pane of the smallest size, and a pane with no border (the border of the
# window is used for the position of the new pane).
chk small "-x 4 -y 3 -X 10 -Y 5" "" '100x30+0+0/0 2x1+11+6/1 2x1+11+9/1'
chk no-border "-B none -x 20 -y 8 -X 10 -Y 5" "" '100x30+0+0/0 20x8+10+5/1 20x8+10+15/1'

# A tiled pane is split as before.
$TMUX new-window -d -t :1 || fail "new-window"
$TMUX new-pane -t :1 $N || fail "new-pane"
$TMUX split-window -t :1.0 || fail "split-window tiled"
got=$($TMUX list-panes -t :1 -F '#{pane_width}x#{pane_height}+#{pane_left}+#{pane_top}/#{pane_floating_flag}' |
    tr '\n' ' ')
[ "$got" = '100x15+0+0/0 100x14+0+16/0 18x6+11+6/1 ' ] || fail "tiled: got '$got'"

$TMUX kill-server 2>/dev/null
exit 0
