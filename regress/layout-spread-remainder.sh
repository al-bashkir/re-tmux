#!/bin/sh

# select-layout -E spreads the panes out evenly: the cells that are left over
# go one each to the first panes, not all to the last pane.

PATH=/bin:/usr/bin
TERM=screen

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
. ./regress-common.inc
TMUX="$TEST_TMUX -f/dev/null -Ltest"
$TMUX kill-server 2>/dev/null

# Widths of four panes in a window that is $1 columns wide, after a spread.
widths() {
	stop_server $TMUX
	$TMUX new -d -x$1 -y24 cat || exit 1
	$TMUX split-window -h -l 10 cat || exit 1
	$TMUX split-window -h -l 5 cat || exit 1
	$TMUX split-window -h -l 7 cat || exit 1
	$TMUX select-layout -E || exit 1
	$TMUX list-panes -F '#{pane_width}' | tr '\n' ' '
}

# No cells are left over.
[ "$(widths 79)" = "19 19 19 19 " ] || { echo "79: $(widths 79)"; exit 1; }
[ "$(widths 80)" = "20 19 19 19 " ] || { echo "80: $(widths 80)"; exit 1; }
[ "$(widths 85)" = "21 21 20 20 " ] || { echo "85: $(widths 85)"; exit 1; }

$TMUX kill-server 2>/dev/null
exit 0
