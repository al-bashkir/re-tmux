#!/bin/sh

# Fails on tmux 3.8 on purpose: pane formats count a zoom and a scrollbar

PATH=/bin:/usr/bin
TERM=screen
LC_ALL=C.UTF-8
export PATH TERM LC_ALL

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
. ./regress-common.inc
TMUX="$TEST_TMUX -Ltest -f/dev/null"

trap 'stop_server $TMUX' 0 1 15
stop_server $TMUX

status=0
check()
{
	got=$($TMUX display -p -t "$2" "$3")
	[ "$got" = "$4" ] || { echo "$1: got '$got', want '$4'" >&2; status=1; }
}

$TMUX new -d -s a -x 80 -y 24 'sleep 100' || exit 1
$TMUX split-window -h -d -t a: 'sleep 100' || exit 1

# A scrollbar that takes space is part of its pane.
$TMUX set -g pane-scrollbars on || exit 1
$TMUX set -g pane-scrollbars-position left || exit 1
check 'left bar, first' a:0.0 '#{pane_at_left} #{pane_at_right}' '1 0'
$TMUX set -g pane-scrollbars-position right || exit 1
check 'right bar, second' a:0.1 '#{pane_at_left} #{pane_at_right}' '0 1'
$TMUX set -g pane-scrollbars off || exit 1

# A floating pane stays floating while another pane is zoomed.
f=$($TMUX new-pane -d -P -F '#{pane_id}' -t a:0.0 'sleep 100') || exit 1
$TMUX resize-pane -Z -t a:0.0 || exit 1
check zoomed "$f" '#{pane_floating_flag}' 1
check 'zoomed, tiled' a:0.1 '#{pane_floating_flag}' 0

exit $status
