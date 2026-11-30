#!/bin/sh

# The window option tiled-layout-max-columns limits the number of columns of
# the tiled layout (0, the default, means no limit).

PATH=/bin:/usr/bin
TERM=screen

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
TMUX="$TEST_TMUX -f/dev/null -Ltest"
$TMUX kill-server 2>/dev/null

$TMUX new -d -x200 -y100 || exit 1
for i in 1 2 3 4 5 6 7 8; do $TMUX splitw && $TMUX selectl tiled || exit 1; done

# Number of different left and top positions of the panes.
cols() { $TMUX list-panes -F '#{pane_left}' | sort -u | wc -l | tr -d ' '; }
rows() { $TMUX list-panes -F '#{pane_top}' | sort -u | wc -l | tr -d ' '; }

[ "$($TMUX show -Awv tiled-layout-max-columns)" = 0 ] || { echo "default"; exit 1; }
$TMUX selectl tiled || exit 1
[ "$(cols)x$(rows)" = 3x3 ] || { echo "no limit: $(cols)x$(rows)"; exit 1; }

$TMUX set -w tiled-layout-max-columns 2 || exit 1
$TMUX selectl tiled || exit 1
[ "$(cols)x$(rows)" = 2x5 ] || { echo "2 columns: $(cols)x$(rows)"; exit 1; }

$TMUX set -w tiled-layout-max-columns 1 || exit 1
$TMUX selectl tiled || exit 1
[ "$(cols)x$(rows)" = 1x9 ] || { echo "1 column: $(cols)x$(rows)"; exit 1; }

$TMUX kill-server 2>/dev/null
exit 0
