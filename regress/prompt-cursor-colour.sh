#!/bin/sh
# Fails on tmux 3.8 on purpose: the cursor of a pane prompt keeps the colour of the pane there.

# prompt-cursor-colour is the colour of the cursor of a status prompt and of a
# pane prompt.

PATH=/bin:/usr/bin
TERM=screen

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
TMUX="$TEST_TMUX -LtestA$$ -f/dev/null"
OUTER="$TEST_TMUX -LtestB$$ -f/dev/null"
trap '$TMUX kill-server 2>/dev/null; $OUTER kill-server 2>/dev/null' EXIT

fail()
{
	echo "$1" >&2
	exit 1
}

wait_colour()
{
	i=0
	while [ "$i" -lt 50 ]; do
		got=$($OUTER display -p '#{cursor_colour}')
		[ "$got" = "$1" ] && return 0
		sleep 0.2
		i=$((i + 1))
	done
	return 1
}

$TMUX new-session -d -x80 -y24 cat || exit 1
$TMUX set -g prompt-cursor-colour red || exit 1
$OUTER new-session -d -x80 -y24 "env TERM=xterm-256color $TMUX attach" || exit 1
i=0
while [ -z "$($TMUX list-clients 2>/dev/null)" ]; do
	[ "$i" -lt 50 ] || fail "the client did not attach"
	sleep 0.2
	i=$((i + 1))
done

$OUTER send-keys C-b : || exit 1
wait_colour '#800000' || fail "status prompt: cursor colour '$got'"
$OUTER send-keys C-c || exit 1
wait_colour none || fail "after the status prompt: cursor colour '$got'"

$TMUX command-prompt -b -P || exit 1
wait_colour '#800000' || fail "pane prompt: cursor colour '$got'"
$OUTER send-keys C-c || exit 1
wait_colour none || fail "after the pane prompt: cursor colour '$got'"

exit 0
