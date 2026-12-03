#!/bin/sh

# A tree mode in a pane with no room for its list draws nothing (tmux
# 85e3ca5ae2 "Check for width/height 0"): customize mode needs a pane of 13
# lines; in a smaller pane it has a height of 0 and the pane stays blank.

PATH=/bin:/usr/bin
TERM=screen

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
TMUX="$TEST_TMUX -f/dev/null -Ltest"
TMUX2="${OUTER_TMUX:-$TEST_TMUX} -f/dev/null -Ltest2"
$TMUX kill-server 2>/dev/null
$TMUX2 kill-server 2>/dev/null

fail() { echo "$1"; $TMUX kill-server 2>/dev/null; $TMUX2 kill-server 2>/dev/null; exit 1; }
count() { $TMUX2 capture-pane -p -t a | grep -c "$1"; }

$TMUX new -d -x80 -y40 'sleep 100' || exit 1
$TMUX set -g status off || exit 1
$TMUX2 new -d -x80 -y40 -s a "env TERM=xterm-256color LC_ALL=C.UTF-8 $TMUX -u attach" || exit 1
sleep 1

# A pane of 8 lines: no list.
$TMUX split-window -d -v -l 8 'sleep 100' || fail "split-window 8"
$TMUX customize-mode -t :.1 || fail "customize-mode 8"
sleep 1
[ "$(count 'Server Options')" = 0 ] || fail "the list is drawn in a pane of 8 lines"
$TMUX kill-pane -t :.1 || fail "kill-pane"
sleep 1

# A pane of 18 lines: the list.
$TMUX split-window -d -v -l 18 'sleep 100' || fail "split-window 18"
$TMUX customize-mode -t :.1 || fail "customize-mode 18"
sleep 1
[ "$(count 'Server Options')" -ge 1 ] || fail "no list in a pane of 18 lines"

# The server is still there and the pane can leave the mode.
$TMUX send-keys -t :.1 q
sleep 1
[ "$($TMUX display -p -t :.1 '#{pane_in_mode}')" = 0 ] || fail "the mode did not end"

$TMUX kill-server 2>/dev/null
$TMUX2 kill-server 2>/dev/null
exit 0
