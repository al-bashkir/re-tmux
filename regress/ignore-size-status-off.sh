#!/bin/sh

# Fails on tmux 3.8 on purpose: an ignore-size client kept a status line that does not fit.

# A client of one line shows the pane, not the status line, also when its size
# is ignored.

PATH=/bin:/usr/bin
TERM=screen

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
TMUX="$TEST_TMUX -f/dev/null -Ltest"
. ./regress-common.inc
$TMUX kill-server 2>/dev/null
# The outer server shows what the clients of the inner one draw.
OUTER="$TEST_TMUX -f/dev/null -Ltest2"
$OUTER kill-server 2>/dev/null

cleanup() { $OUTER kill-server 2>/dev/null; $TMUX kill-server 2>/dev/null; }
fail() { echo "$1"; cleanup; exit 1; }

line() { $OUTER capture-pane -p -t small:; }
line_is() { [ "$(line)" = "$1" ]; }

$TMUX new-session -d -s s -x40 -y10 'printf pane; exec sleep 100' || exit 1
$TMUX set -g status-left 'STATUS' || exit 1
$TMUX set -g status-right '' || exit 1
$OUTER new -d -s big -x40 -y10 "$TMUX attach" || exit 1
wait_for_clients 1 $TMUX || fail "no client"
$OUTER new -d -s small -x40 -y1 "$TMUX attach -f ignore-size" || exit 1
wait_for_clients 2 $TMUX || fail "no second client"

wait_until line_is pane || fail "one line: '$(line)'"

cleanup
exit 0
