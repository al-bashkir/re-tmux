#!/bin/sh

. ./regress-common.inc

# A new floating pane without -X and -Y is placed 4 columns and 2 rows right
# and below the last one. The start is back at +4+2 when the window has no
# floating pane, and it is back there when the step would put any part of the
# new pane (and its border) outside the window.

PATH=/bin:/usr/bin
TERM=screen

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
TMUX="$TEST_TMUX -f/dev/null -Ltest$$"
$TMUX kill-server 2>/dev/null

fail() { echo "$1"; $TMUX kill-server 2>/dev/null; exit 1; }

# newpane ARGS: make a floating pane, print its place.
newpane() {
	$TMUX new-pane -d -P -F '#{pane_left}+#{pane_top}' "$@" 'sleep 100' ||
	    fail "new-pane $* failed"
}

# places N ARGS: make N floating panes, give the places in one line.
places() {
	n=$1
	shift
	out=
	while [ "$n" -gt 0 ]; do
		out="$out $(newpane "$@")"
		n=$((n - 1))
	done
	echo $out
}

expect() {
	[ "$1" = "$2" ] || fail "$3: got '$1', expected '$2'"
}

$TMUX new -d -x80 -y24 'sleep 100' || exit 1

# The first pane after the last floating pane was killed starts at +4+2 again.
expect "$(newpane -x20 -y8)" '4+2' 'first pane'
$TMUX kill-pane -t %1 || fail 'kill-pane failed'
expect "$(newpane -x20 -y8)" '4+2' 'pane after the last floating pane was killed'
expect "$(newpane -x20 -y8)" '8+4' 'second pane'
$TMUX kill-pane -t %2 || fail 'kill-pane failed'
$TMUX kill-pane -t %3 || fail 'kill-pane failed'
expect "$(newpane -x20 -y8)" '4+2' 'pane after all floating panes were killed'
stop_server $TMUX
sleep 1

# Panes 28 wide with a border (30 columns): the step starts again when the
# pane and its border do not fit.
$TMUX new -d -x80 -y24 'sleep 100' || exit 1
expect "$(places 14 -x30 -y8)" \
    '4+2 8+4 12+6 16+8 20+10 24+12 28+14 32+16 36+2 40+4 44+6 48+8 4+10 8+12' \
    'panes with a border'
stop_server $TMUX
sleep 1

# The same without a border.
$TMUX new -d -x80 -y24 'sleep 100' || exit 1
expect "$(places 14 -B none -x30 -y8)" \
    '4+2 8+4 12+6 16+8 20+10 24+12 28+14 32+16 36+2 40+4 44+6 48+8 4+10 8+12' \
    'panes with no border'
stop_server $TMUX
sleep 1

# A small window.
$TMUX new -d -x30 -y12 'sleep 100' || exit 1
expect "$(places 4 -x20 -y6)" '4+2 8+4 4+6 8+2' 'panes in a small window'
$TMUX kill-server
exit 0
