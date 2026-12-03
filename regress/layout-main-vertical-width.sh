#!/bin/sh

# main-vertical and main-vertical-mirrored use the option main-pane-width (a
# number of columns or a percentage) and other-pane-width; a value that is not
# valid gives the default of 80 columns, which is cut to the window. (The
# widths of the main pane were not taken from the option in main-vertical.)

PATH=/bin:/usr/bin
TERM=screen

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
TMUX="$TEST_TMUX -f/dev/null -Ltest"
$TMUX kill-server 2>/dev/null

fail() { echo "$1"; $TMUX kill-server 2>/dev/null; exit 1; }
# widths $wanted $what: the widths of the three panes
widths() {
	got=$($TMUX list-panes -F '#{pane_width}' | paste -sd,)
	[ "$got" = "$1" ] || fail "$2: widths $got (wanted $1)"
}

$TMUX new -d -x80 -y24 'sleep 100' || exit 1
$TMUX split-window -d 'sleep 100' || exit 1
$TMUX split-window -d 'sleep 100' || exit 1

for l in main-vertical main-vertical-mirrored; do
	$TMUX set -w main-pane-width 20 || exit 1
	$TMUX select-layout $l || exit 1
	widths 20,59,59 "$l 20"
	$TMUX set -w main-pane-width 30% || exit 1
	$TMUX select-layout $l || exit 1
	widths 23,56,56 "$l 30%"
	$TMUX set -w main-pane-width 20 || exit 1
	$TMUX set -w other-pane-width 10 || exit 1
	$TMUX select-layout $l || exit 1
	widths 69,10,10 "$l other 10"
	$TMUX set -wu other-pane-width || exit 1
done

$TMUX kill-server 2>/dev/null
exit 0
