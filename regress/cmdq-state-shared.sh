#!/bin/sh

# The commands of one command list share one state. A command that sets the
# current target (select-pane in another window) changes it for the commands
# after it in the list: with no target they use the window of that pane, not
# the current window of the session.

PATH=/bin:/usr/bin
TERM=screen

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
TMUX="$TEST_TMUX -f/dev/null -Ltest"
$TMUX kill-server 2>/dev/null

fail() { echo "$1"; $TMUX kill-server 2>/dev/null; exit 1; }

$TMUX new -d -x40 -y10 -n one cat || exit 1
$TMUX new-window -d -n two cat || exit 1
$TMUX split-window -d -t two cat || exit 1

# In one list: the window of the current state, not the window of the session.
out=$($TMUX select-pane -t two.1 \; display -p '#{window_name}') || fail "list failed"
[ "$out" = "two" ] || fail "same list: '$out'"

# In separate commands each one has its own state: the window of the session.
$TMUX select-pane -t two.0 || fail "select-pane failed"
$TMUX select-pane -t two.1 || fail "select-pane failed"
out=$($TMUX display -p '#{window_name}') || fail "display failed"
[ "$out" = "one" ] || fail "separate: '$out'"

$TMUX kill-server 2>/dev/null
exit 0
