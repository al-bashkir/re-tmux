#!/bin/sh

# A separator line of a menu is added only after an item: a separator at the
# start of a menu and a separator that follows another separator are dropped.

PATH=/bin:/usr/bin
TERM=screen

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
TMUX="$TEST_TMUX -f/dev/null -Ltest"
TMUX2="${OUTER_TMUX:-$TEST_TMUX} -f/dev/null -Ltest2"
$TMUX kill-server 2>/dev/null
$TMUX2 kill-server 2>/dev/null

fail() { echo "$1"; $TMUX kill-server 2>/dev/null; $TMUX2 kill-server 2>/dev/null; exit 1; }

$TMUX new -d -x40 -y10 cat || exit 1
$TMUX set -g status off || exit 1
$TMUX2 new -d -x40 -y10 "env TERM=xterm-256color LC_ALL=C.UTF-8 $TMUX -u attach" || exit 1
sleep 1

# The menu is at the top: border, First, one separator, Second, border.
$TMUX display-menu -x0 -y5 "" "" First a '' "" "" "" Second b '' &
sleep 1
screen=$($TMUX2 capture-pane -p | head -5)
echo "$screen" | sed -n 2p | grep -q First || fail "First is not on the line after the border: $screen"
echo "$screen" | sed -n 3p | grep -q '├' || fail "no separator after First: $screen"
echo "$screen" | sed -n 4p | grep -q Second || fail "Second is not after one separator: $screen"

$TMUX kill-server 2>/dev/null
$TMUX2 kill-server 2>/dev/null
exit 0
