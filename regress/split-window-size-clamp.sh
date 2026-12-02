#!/bin/sh

# A size larger than the pane (split-window -l 100 -b in a pane of 24 rows) is
# cut to the room that is left: the new pane gets all but one row and one row
# for the border, and the server keeps running (the sum wraps in C and is cut).

PATH=/bin:/usr/bin
TERM=screen

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
TMUX="$TEST_TMUX -f/dev/null -Ltest"
$TMUX kill-server 2>/dev/null

fail() { echo "$1"; $TMUX kill-server 2>/dev/null; exit 1; }

$TMUX new -d -x80 -y24 -s main cat || exit 1
$TMUX set -g status off || fail "set failed"

$TMUX split-window -d -b -l 100 cat || fail "split-window -b -l 100 failed"
[ "$($TMUX list-panes -F '#{pane_height}' | tr '\n' ' ')" = "1 22 " ] || fail "-b -l 100: wrong heights"

$TMUX split-window -d -b -h -l 100 cat || fail "split-window -b -h -l 100 failed"
$TMUX has-session -t main || fail "server is gone"
# The pane 1 row high is split side by side: 1 + border + 78 columns.
$TMUX list-panes -F '#{pane_width}' | grep -q '^1$' || fail "-b -h -l 100: no pane 1 column wide"

$TMUX kill-server 2>/dev/null
exit 0
