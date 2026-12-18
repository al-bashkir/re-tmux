#!/bin/sh

# select-layout -E spreads panes side by side with the whole width of the
# window, also when the panes have scrollbars.

PATH=/bin:/usr/bin
TERM=screen

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
. ./regress-common.inc
TMUX="$TEST_TMUX -f/dev/null -Ltest"
$TMUX kill-server 2>/dev/null

# Widths of three panes in a window that is $1 columns wide, after a spread.
widths() {
	stop_server $TMUX
	$TMUX new -d -x$1 -y24 cat || exit 1
	$TMUX set -g pane-scrollbars on || exit 1
	$TMUX split-window -h -l 10 cat || exit 1
	$TMUX split-window -h -l 5 cat || exit 1
	$TMUX select-layout -E || exit 1
	$TMUX list-panes -F '#{pane_width}' | tr '\n' ' '
}

w=$(widths 80)
[ "$w" = "25 25 25 " ] || { echo "80: $w"; exit 1; }

$TMUX kill-server 2>/dev/null
exit 0
