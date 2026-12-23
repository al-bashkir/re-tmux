#!/bin/sh
# Fails on tmux 3.8 on purpose: e and E stop at the end of a wrapped line

# With vi keys, e and E on the last column of a wrapped line go on to the next
# line, as w and W do.

PATH=/bin:/usr/bin
TERM=screen
export PATH TERM

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
TMUX="$TEST_TMUX -LtestA$$ -f/dev/null"
. ./regress-common.inc
trap 'stop_server $TMUX' EXIT

fail()
{
	echo "$1" >&2
	exit 1
}

$TMUX new-session -d -x 10 -y 5 "printf 'abcdefghij klm'; exec cat" || exit 1
$TMUX set -w mode-keys vi || exit 1
wait_for_output ' klm' $TMUX capture-pane -p -S 1 -E 1 || exit 1

for key in next-word-end next-space-end; do
	$TMUX copy-mode || exit 1
	$TMUX send-keys -X history-top || exit 1
	$TMUX send-keys -X end-of-line || exit 1
	$TMUX send-keys -X cursor-up || exit 1
	$TMUX send-keys -X history-top || exit 1
	$TMUX send-keys -X -N 9 cursor-right || exit 1
	at=$($TMUX display -p '#{copy_cursor_x},#{copy_cursor_y}')
	[ "$at" = 9,0 ] || fail "$key: the cursor starts at $at"
	$TMUX send-keys -X $key || exit 1
	at=$($TMUX display -p '#{copy_cursor_x},#{copy_cursor_y}')
	[ "$at" = 3,1 ] || fail "$key: the cursor is at $at, not 3,1"
	$TMUX send-keys -X cancel || exit 1
done

exit 0
