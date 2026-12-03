#!/bin/sh

# A prompt in a pane (command-prompt -P) is drawn for a client that views only
# the right part of a bigger window: the first cells of the prompt are cut off
# and the rest is drawn on the line of the pane. The prompt must not stop the
# server.
#
# The client is an inner tmux attached inside a pane of an outer tmux; the
# outer pane is captured.

PATH=/bin:/usr/bin
TERM=screen
LC_ALL=C.UTF-8
export TERM LC_ALL

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
TMUX="$TEST_TMUX -LtestA$$ -f/dev/null"
TMUX2="$TEST_TMUX -LtestB$$ -f/dev/null"

TMP=$(mktemp)
trap "rm -f $TMP; $TMUX kill-server 2>/dev/null; $TMUX2 kill-server 2>/dev/null" \
	0 1 15

fail() {
	echo "$*" >&2
	exit 1
}

$TMUX kill-server 2>/dev/null
$TMUX2 kill-server 2>/dev/null

$TMUX2 new -d -x40 -y14 'sleep 100' || exit 1
$TMUX2 set -g status off || exit 1
$TMUX2 set -g window-size manual || exit 1
$TMUX2 resizew -x60 -y20 || exit 1

$TMUX new -d -x40 -y14 || exit 1
$TMUX set -g status off || exit 1
$TMUX send -l "$TMUX2 attach" || exit 1
$TMUX send Enter || exit 1
sleep 1

# View the bottom right part of the window: the prompt is on its last line.
$TMUX2 refresh-client -R 100 || exit 1
$TMUX2 refresh-client -D 100 || exit 1
sleep 1

client=$($TMUX2 list-clients -F '#{client_name}') || exit 1
$TMUX2 command-prompt -b -P -t "$client" -p 'name:' \
	-I 'abcdefghijklmnopqrstuvwxyz0123456789ABCDEFGHIJKLMNOPQRSTUVWXYZ' \
	'display-message x' || fail "command-prompt -P failed"
sleep 1

$TMUX2 display-message -p alive >/dev/null || fail "inner server stopped"
$TMUX display-message -p alive >/dev/null || fail "outer server stopped"

# The window is 60 wide and the client 40: the first 20 cells are not shown, so
# the line of the prompt is the end of the text.
$TMUX capturep -p >$TMP || exit 1
grep -q '^xyz0123456789ABCDEFGHIJKLMNOPQRSTUVWXYZ' $TMP ||
	fail "end of the prompt not drawn on the client"
grep -q 'name:' $TMP && fail "cut off start of the prompt drawn"

# Typing still works.
$TMUX2 send-keys -t "$client" a || exit 1
sleep 1
$TMUX2 display-message -p alive >/dev/null || fail "inner server stopped after a key"
exit 0
