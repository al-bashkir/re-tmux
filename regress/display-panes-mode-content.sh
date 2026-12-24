#!/bin/sh
# Fails on tmux 3.8 on purpose: the preview of display-panes shows what a pane in a mode shows.

# A pane in copy mode is drawn in the preview of display-panes as it is on the
# screen: the scrolled text and the selection.

PATH=/bin:/usr/bin
TERM=screen

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
TMUX="$TEST_TMUX -LtestA$$ -f/dev/null"
OUTER="$TEST_TMUX -LtestB$$ -f/dev/null"

cleanup()
{
	$TMUX kill-server 2>/dev/null
	$OUTER kill-server 2>/dev/null
}
trap cleanup EXIT

fail()
{
	echo "$1" >&2
	exit 1
}

wait_outer()
{
	i=0
	while [ "$i" -lt 50 ]; do
		$OUTER capture-pane -pe | grep -q "$1" && return 0
		sleep 0.2
		i=$((i + 1))
	done
	return 1
}

$TMUX new-session -d -x40 -y12 cat || exit 1
$TMUX set -g status off || exit 1
$TMUX set -g mode-style bg=red || exit 1
$TMUX split-window -d -h 'seq -f line%g 100; exec cat' || exit 1
$OUTER new-session -d -x40 -y12 "$TMUX attach" || exit 1
$OUTER set -g status off || exit 1
wait_outer line100 || fail "no pane output"

$TMUX copy-mode -t :0.1 || exit 1
$TMUX send-keys -t :0.1 -X history-top || exit 1
$TMUX send-keys -t :0.1 -X select-line || exit 1
wait_outer 'line3' || fail "no copy mode"

$TMUX display-panes -d0 || exit 1
# The big number of the preview shows that display-panes drew.
i=0
while [ "$($TMUX display -p -t :0.0 '#{pane_mode}')" != panes-mode ]; do
	[ "$i" -lt 50 ] || fail "no panes mode"
	sleep 0.2
	i=$((i + 1))
done
wait_outer 'line3' || fail "preview does not show the copy mode text"
$OUTER capture-pane -p | grep -q 'line100' && fail "preview shows the live text"
$OUTER capture-pane -pe | grep 'line1' | grep -q '41m' ||
	fail "preview does not show the selection"

exit 0
