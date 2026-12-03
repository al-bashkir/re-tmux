#!/bin/sh

# clear-history redraws the window (tmux 95afd7549c adds server_redraw_window
# to cmd_capture_pane_exec): with the history gone the slider of the scrollbar
# fills the whole bar, and the client must show that without another change of
# the pane.

PATH=/bin:/usr/bin
TERM=screen

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
TMUX="$TEST_TMUX -f/dev/null -Ltest"
TMUX2="${OUTER_TMUX:-$TEST_TMUX} -f/dev/null -Ltest2"
$TMUX kill-server 2>/dev/null
$TMUX2 kill-server 2>/dev/null

fail() { echo "$1"; $TMUX kill-server 2>/dev/null; $TMUX2 kill-server 2>/dev/null; exit 1; }

ESC=$(printf '\033')
# bar N: the colours of the scrollbar cell on row N of the outer screen. The
# cell is a space, so capture-pane leaves only the two colour sequences that
# set it at the end of the line.
bar() {
	$TMUX2 capture-pane -p -e -t a | sed -n "$1p" | grep -o -E "(${ESC}\[[0-9;]*m){2}\$"
}

$TMUX new -d -x40 -y10 -s main 'seq 1 200; sleep 100' || exit 1
$TMUX set -g status off || exit 1
$TMUX set -g pane-scrollbars on || exit 1
$TMUX2 new -d -x40 -y10 -s a "env TERM=xterm-256color $TMUX attach" || exit 1
sleep 1

# With history the slider is one row at the bottom, so the top and the bottom
# row of the bar differ.
[ -n "$(bar 1)" ] || fail "no scrollbar in row 1"
[ "$(bar 1)" != "$(bar 10)" ] || fail "the slider fills the bar with history"

$TMUX clear-history || fail "clear-history"
sleep 1
[ "$(bar 1)" = "$(bar 10)" ] || fail "the slider does not fill the bar after clear-history"

$TMUX kill-server 2>/dev/null
$TMUX2 kill-server 2>/dev/null
exit 0
