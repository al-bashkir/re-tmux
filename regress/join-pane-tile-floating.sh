#!/bin/sh
# Fails on tmux 3.8 on purpose: the space of a tiled pane comes from the next pane there.

. ./regress-common.inc

# join-pane with the same source and target tiles a floating pane: the pane
# takes half the space of its neighbour, goes last in the Z order and becomes
# the active pane unless -d is given. A neighbour that is too small grows, and
# the window grows if it must.

PATH=/bin:/usr/bin
TERM=screen

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
TMUX="$TEST_TMUX -f/dev/null -Ltest"
$TMUX kill-server 2>/dev/null
sleep 0.3

fail() { echo "$1"; $TMUX kill-server 2>/dev/null; exit 1; }

state() {
	$TMUX list-panes -F '#{pane_id} fl=#{pane_floating_flag} #{pane_width}x#{pane_height} @#{pane_left},#{pane_top} act=#{pane_active}' |
	    tr '\n' '|'
}

# One tiled pane: the floating pane takes half of the window.
$TMUX new -d -x80 -y24 'sleep 100' || exit 1
$TMUX set -g status off || exit 1
$TMUX new-pane -d -x 20 -y 10 -X 5 -Y 3 'sleep 100' || exit 1
[ "$($TMUX list-panes -f '#{pane_floating_flag}' -F '#{pane_id}')" = %1 ] || fail "start: $(state)"
$TMUX join-pane -d -s %1 -t %1 || fail "tile with -d"
want='%0 fl=0 80x11 @0,0 act=1|%1 fl=0 80x12 @0,12 act=0|'
[ "$(state)" = "$want" ] || fail "tile with -d: $(state)"
[ "$($TMUX list-panes -F '#{pane_z}' | sort -u | wc -l)" -eq 1 ] || fail "z-index not one level"

# It is not floating now.
out=$($TMUX join-pane -s %1 -t %1 2>&1) && fail "tiled a tiled pane"
[ "$out" = "source and target panes must be different" ] || fail "tiled pane: $out"
stop_server $TMUX
sleep 0.3

# Without -d the pane is active; the new cell takes the place of the floating one.
$TMUX new -d -x80 -y24 'sleep 100' || exit 1
$TMUX set -g status off || exit 1
$TMUX split-window -d 'sleep 100' || exit 1
$TMUX new-pane -d -x 20 -y 10 -X 5 -Y 3 'sleep 100' || exit 1
$TMUX join-pane -s %2 -t %2 || fail "tile"
want='%0 fl=0 80x5 @0,0 act=0|%1 fl=0 80x11 @0,13 act=0|%2 fl=0 80x6 @0,6 act=1|'
[ "$(state)" = "$want" ] || fail "tile: $(state)"
stop_server $TMUX
sleep 0.3

# small HEIGHT [BORDERS]: a window with three tiled panes and a floating one,
# which is then tiled.
small()
{
	$TMUX new -d -x80 -y"$1" 'sleep 100' || exit 1
	$TMUX set -g status off || exit 1
	$TMUX split-window -d -t %0 'sleep 100' || exit 1
	$TMUX split-window -d -t %1 'sleep 100' || exit 1
	$TMUX set -w pane-border-type "${2:-joined}" || exit 1
	$TMUX new-pane -d -t %1 -x 20 -y 5 -X 5 -Y 1 'sleep 100' || exit 1
	$TMUX join-pane -d -s %3 -t %3 || fail "small $1 $2: not tiled"
}

# size: the size of the window.
size() { $TMUX display-message -p '#{window_width}x#{window_height}'; }

# A neighbour that is too small grows: it takes space from the other panes.
small 8
want='%0 fl=0 80x2 @0,0 act=1|%1 fl=0 80x1 @0,3 act=0|%2 fl=0 80x1 @0,7 act=0|%3 fl=0 80x1 @0,5 act=0|'
[ "$(state)" = "$want" ] || fail "no space: $(state)"
[ "$(size)" = 80x8 ] || fail "no space: window $(size)"
stop_server $TMUX

# With separate borders the window grows when the borders need room.
small 8 separate
want='%0 fl=0 78x1 @1,1 act=1|%1 fl=0 78x1 @1,4 act=0|%2 fl=0 78x1 @1,10 act=0|%3 fl=0 78x1 @1,7 act=0|'
[ "$(size)" = 80x12 ] || fail "separate: window $(size) $(state)"
[ "$(state)" = "$want" ] || fail "separate: $(state)"

$TMUX display-message -p ok >/dev/null || fail "server stopped"
$TMUX kill-server 2>/dev/null
exit 0
