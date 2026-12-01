#!/bin/sh

# With two panes one above the other and pane scrollbars on, the border
# between them has the active colour on half of it (the half next to the
# active pane), as it has without scrollbars.

PATH=/bin:/usr/bin
TERM=screen

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
TMUX="$TEST_TMUX -f/dev/null -Ltest"
TMUX2="${OUTER_TMUX:-$TEST_TMUX} -f/dev/null -Ltest2"
$TMUX kill-server 2>/dev/null
$TMUX2 kill-server 2>/dev/null

fail() { echo "$1"; $TMUX kill-server 2>/dev/null; $TMUX2 kill-server 2>/dev/null; exit 1; }

# colours: the number of distinct colour changes on the border row of the
# client, which is the row after the first pane (row 11, 0-based 10).
colours() {
	$TMUX2 capture-pane -p -e | sed -n 11p | grep -o '\[3[0-9]m' | tr '\n' ' '
}

$TMUX new -d -x40 -y21 'sleep 100' || exit 1
$TMUX set -g status off || exit 1
$TMUX set -g pane-border-indicators colour || exit 1
$TMUX set -g pane-active-border-style fg=red || exit 1
$TMUX set -g pane-border-style fg=blue || exit 1
$TMUX split-window -d -v 'sleep 100' || exit 1
$TMUX select-pane -t 0 || exit 1
$TMUX2 new -d -x40 -y21 "env TERM=xterm-256color $TMUX attach" || exit 1
sleep 1
plain=$(colours)

$TMUX set -g pane-scrollbars on || exit 1
sleep 1
with=$($TMUX2 capture-pane -p -e | sed -n 11p | grep -o '\[3[0-9]m' | tr '\n' ' ')
[ -n "$plain" ] || fail "no colours on the border without scrollbars"
[ "$plain" = "$with" ] || fail "the colours of the border are '$plain' without and '$with' with scrollbars"

$TMUX kill-server 2>/dev/null
$TMUX2 kill-server 2>/dev/null
exit 0
