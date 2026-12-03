#!/bin/sh

# customize-mode -y accepts the confirmation prompts of the mode itself, so the
# d key resets the option to its default without asking.

PATH=/bin:/usr/bin
TERM=screen

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
TMUX="$TEST_TMUX -f/dev/null -Ltest"
TMUX2="${OUTER_TMUX:-$TEST_TMUX} -f/dev/null -Ltest2"
$TMUX kill-server 2>/dev/null
$TMUX2 kill-server 2>/dev/null

fail() { echo "$1"; $TMUX kill-server 2>/dev/null; $TMUX2 kill-server 2>/dev/null; exit 1; }

# Open customize-mode with the options expanded and select escape-time.
select_escape_time() {
	$TMUX customize-mode "$@" || exit 1
	sleep 1
	$TMUX send-keys Right
	sleep 1
	row=$($TMUX2 capture-pane -p | grep -n 'escape-time' | cut -d: -f1 | head -1)
	[ -n "$row" ] || fail "escape-time not listed"
	# The first row of the list is item 0.
	n=$((row - 1))
	while [ "$n" -gt 0 ]; do
		$TMUX send-keys Down
		n=$((n - 1))
	done
	sleep 1
}

$TMUX new -d -x80 -y40 cat || exit 1
$TMUX set -g status off || exit 1
$TMUX set -g escape-time 123 || exit 1
$TMUX2 new -d -x80 -y40 "env TERM=xterm-256color $TMUX attach" || exit 1
sleep 1

# Without -y the prompt is shown and the option stays.
select_escape_time
$TMUX send-keys d
sleep 1
[ "$($TMUX show -gv escape-time)" = 123 ] || fail "reset without -y"
$TMUX send-keys Escape q

select_escape_time -y
$TMUX send-keys d
sleep 1
[ "$($TMUX show -gv escape-time)" != 123 ] || fail "not reset with -y"

$TMUX kill-server 2>/dev/null
$TMUX2 kill-server 2>/dev/null
exit 0
