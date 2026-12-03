#!/bin/sh

# More bits of the tree modes are drawn in themelightgrey (tmux f5e9bcc1fc):
# the flags after a window name, the "N windows" of a session and the labels
# of the client info view.

PATH=/bin:/usr/bin
TERM=screen

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
TMUX="$TEST_TMUX -f/dev/null -Ltest"
TMUX2="${OUTER_TMUX:-$TEST_TMUX} -f/dev/null -Ltest2"
$TMUX kill-server 2>/dev/null
$TMUX2 kill-server 2>/dev/null

fail() {
	echo "$1"
	$TMUX2 capture-pane -p -e -t0 | cat -v
	$TMUX kill-server 2>/dev/null
	$TMUX2 kill-server 2>/dev/null
	exit 1
}
screen() { $TMUX2 capture-pane -p -e -t0; }
# The light grey of the theme as the outer server draws it (RGB).
GREY='38;2;16;32;48m'

$TMUX new -d -x70 -y20 -s main -n first cat || exit 1
$TMUX set -g status off || exit 1
$TMUX neww -d -n second cat || exit 1
$TMUX set -s theme dark || exit 1
$TMUX set -s dark-theme-light-grey '#102030' || exit 1
$TMUX2 new -d -x70 -y20 "env TERM=xterm-256color LC_ALL=C.UTF-8 $TMUX -u attach" || exit 1
sleep 1

# The flags of window 0 (the last window, not selected) and the window count
# of the session.
$TMUX select-window -t main:1 || exit 1
$TMUX choose-tree -w -t main:1.0 || exit 1
sleep 1
screen | grep -q "first[^a-z]*${GREY}-" || fail "no light grey window flags"
screen | grep -q "${GREY}: 2 windows" || fail "no light grey window count"
$TMUX send-keys -t main:1.0 q
sleep 1

# The labels of the info view of a client.
$TMUX choose-client || exit 1
sleep 1
$TMUX send-keys -t main:1.0 i
sleep 1
screen | grep -q "${GREY}Client Name" || fail "no light grey Client Name"
screen | grep -q "${GREY}Session" || fail "no light grey Session"

$TMUX kill-server 2>/dev/null
$TMUX2 kill-server 2>/dev/null
exit 0
