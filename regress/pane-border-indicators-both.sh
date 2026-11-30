#!/bin/sh

# The arrow of pane-border-indicators is drawn also when the option is "both"
# and there are two panes.

PATH=/bin:/usr/bin
TERM=screen

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
TMUX="$TEST_TMUX -f/dev/null -Ltest"
TMUX2="${OUTER_TMUX:-$TEST_TMUX} -f/dev/null -Ltest2"

# draw MODE SETUP: the screen of the client, in the outer server, after SETUP.
draw() {
	$TMUX kill-server 2>/dev/null
	$TMUX2 kill-server 2>/dev/null
	$TMUX new -d -x40 -y12 cat || exit 1
	$TMUX set -g status off
	$TMUX set -g pane-border-indicators "$1"
	eval "$2"
	$TMUX2 new -d -x40 -y12 "env TERM=xterm-256color LC_ALL=C.UTF-8 $TMUX attach" || exit 1
	sleep 1.5
	$TMUX2 capture-pane -p
	$TMUX kill-server 2>/dev/null
	$TMUX2 kill-server 2>/dev/null
}

fail() { echo "$1"; exit 1; }

# Two panes side by side: the arrow is on the second line of the border.
out=$(draw both "$TMUX split-window -h cat" | sed -n 2p)
[ "$out" = "                    →" ] || fail "both, two panes side by side: '$out'"

# Two panes one above the other: the arrow is in the second column.
out=$(draw both "$TMUX split-window -v cat" | sed -n 7p)
[ "$out" = "─↓──────────────────────────────────────" ] ||
	fail "both, two panes one above the other: '$out'"
exit 0
