#!/bin/sh

# With remain-on-exit failed-key, a pane that exits with status 0 closes at
# once and a pane that fails stays until a key is typed by a normal client.

PATH=/bin:/usr/bin
TERM=screen

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
TMUX="$TEST_TMUX -f/dev/null -Ltest"
TMUX2="${OUTER_TMUX:-$TEST_TMUX} -f/dev/null -Ltest2"
$TMUX kill-server 2>/dev/null
$TMUX2 kill-server 2>/dev/null

fail() { echo "$1"; $TMUX kill-server 2>/dev/null; $TMUX2 kill-server 2>/dev/null; exit 1; }
panes() { $TMUX list-panes | wc -l; }

$TMUX new -d -x40 -y10 'sleep 100' || exit 1
$TMUX set -g remain-on-exit failed-key || exit 1
[ "$($TMUX show -gv remain-on-exit)" = failed-key ] || fail "option not set"

# A successful exit closes the pane.
$TMUX split-window -d 'true' || exit 1
sleep 1
[ "$(panes)" -eq 1 ] || fail "a pane that succeeded stayed"

# A failed exit keeps the pane.
$TMUX split-window -d 'false' || exit 1
sleep 1
[ "$(panes)" -eq 2 ] || fail "a pane that failed was closed"
[ "$($TMUX list-panes -F '#{pane_dead}' | paste -sd,)" = "0,1" ] || fail "no dead pane"
$TMUX select-pane -t :.1 || exit 1

# A normal client closes it with a key.
$TMUX2 new -d -x40 -y10 "env -u TMUX TERM=xterm-256color $TMUX attach" || exit 1
sleep 1
$TMUX2 send-keys x
sleep 1
[ "$(panes)" -eq 1 ] || fail "a key did not close the pane that failed"

$TMUX kill-server 2>/dev/null
$TMUX2 kill-server 2>/dev/null
exit 0
