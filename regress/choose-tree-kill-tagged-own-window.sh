#!/bin/sh

# choose-tree with its own pane tagged before another pane: X y. Killing the
# own pane frees the mode while mode_tree_each_tagged walks the lines of the
# tree. The server must stay alive. Fails on tmux 3.8 on purpose: C goes on
# with the freed lines and the server stops.

PATH=/bin:/usr/bin
TERM=screen
# Fill freed memory, so that a read after free is not silent.
MALLOC_PERTURB_=165
export MALLOC_PERTURB_

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
TMUX="$TEST_TMUX -f/dev/null -Ltest"
TMUX2="${OUTER_TMUX:-$TEST_TMUX} -f/dev/null -Ltest2"
$TMUX kill-server 2>/dev/null
$TMUX2 kill-server 2>/dev/null

fail() { echo "$1"; $TMUX kill-server 2>/dev/null; $TMUX2 kill-server 2>/dev/null; exit 1; }

$TMUX new -d -x80 -y24 -s s cat || exit 1
$TMUX splitw -d -t s:0 cat || exit 1
$TMUX neww -d cat || exit 1
$TMUX set -s escape-time 0 || exit 1
$TMUX2 new -d -x80 -y25 "env TERM=xterm-256color $TMUX attach -t s:0" || exit 1
sleep 1

# The cursor starts on pane 0 (this tree); t tags it and moves down to pane 1;
# the second t tags that one.
$TMUX choose-tree -t s:0.0 || exit 1
sleep 0.5
$TMUX2 send-keys t
$TMUX2 send-keys t
sleep 0.5
$TMUX2 send-keys X
sleep 0.5
$TMUX2 send-keys y
sleep 1

$TMUX display -p alive >/dev/null 2>&1 || fail "server stopped"
# The own pane is killed. The mode is gone with it, so the walk over the tagged
# lines ends there and the other pane stays.
got=$($TMUX list-panes -t s:0 -F '#{pane_id}' 2>&1)
[ "$got" = "%1" ] || fail "panes of window 0: '$got', want '%1'"

$TMUX kill-server 2>/dev/null
$TMUX2 kill-server 2>/dev/null
exit 0
