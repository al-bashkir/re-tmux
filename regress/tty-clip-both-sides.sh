#!/bin/sh
# Fails on tmux 3.8 on purpose: a pane that is cut on both sides of the client shows the right columns.

# The window is wider than the client and the view is in the middle of the
# right pane, so both sides of that pane are outside the client. The pane does
# not start at column 0 of the window, so the columns drawn must count from the
# left side of the pane.

PATH=/bin:/usr/bin
TERM=screen

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
TMUX="$TEST_TMUX -f/dev/null -Ltest"
TMUX2="$TEST_TMUX -f/dev/null -Ltest2"
$TMUX kill-server 2>/dev/null
$TMUX2 kill-server 2>/dev/null

. ./regress-common.inc

GO=$(mktemp -u)
trap 'rm -f "$GO"; $TMUX kill-server 2>/dev/null; $TMUX2 kill-server 2>/dev/null' 0 1 15

fail() { echo "$1"; exit 1; }

# A row of 0123456789 repeated, so a character gives its column in the pane.
ROW=0123456789012345678901234567890123456789012345678901234567890123456789

$TMUX2 new -d -x100 -y5 'sleep 100' || exit 1
$TMUX2 set -g status off || exit 1
$TMUX2 splitw -h -l89 \
	"while [ ! -f $GO ]; do sleep 0.05; done; printf $ROW; sleep 100" || exit 1
$TMUX2 set -g window-size manual || exit 1
$TMUX new -d -x20 -y5 "env TERM=screen $TEST_TMUX -f/dev/null -Ltest2 attach" || exit 1
wait_for_clients 1 $TMUX2 || fail "no client"

# Move the view so that its left side is column 26 of the window: column 15 of
# the pane, which starts at column 11.
client=$($TMUX2 list-clients -F '#{client_name}')
$TMUX2 refresh-client -t "$client" -L 100 || exit 1
$TMUX2 refresh-client -t "$client" -R 26 || exit 1
: >"$GO"
want=56789012345678901234
wait_for_output "$want" sh -c "$TMUX capturep -p | head -1" ||
	fail "got '$($TMUX capturep -p | head -1)', want '$want'"

$TMUX kill-server 2>/dev/null
$TMUX2 kill-server 2>/dev/null
exit 0
