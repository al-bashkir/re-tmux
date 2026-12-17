#!/bin/sh

# The message log keeps message-limit messages, not more: after many commands
# show-messages lists as many lines as the limit (the last one is the line of
# show-messages itself).

PATH=/bin:/usr/bin
TERM=screen

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
TMUX="$TEST_TMUX -f/dev/null -Ltest"
$TMUX kill-server 2>/dev/null

fail() { echo "$1"; $TMUX kill-server 2>/dev/null; exit 1; }

$TMUX new -d -x40 -y10 cat || exit 1

for limit in 1 3 5; do
	$TMUX set -g message-limit $limit || fail "set $limit"
	for i in 1 2 3 4 5 6 7 8; do
		$TMUX display-message -p x >/dev/null || fail "display-message"
	done
	n=$($TMUX show-messages | wc -l)
	[ "$n" -eq "$limit" ] || fail "limit $limit: $n lines"
done

$TMUX kill-server 2>/dev/null
exit 0
