#!/bin/sh

# The formats pane_flags (* active, - last, Z zoomed, F floating),
# pane_zoomed_flag and pane_floating_flag.

PATH=/bin:/usr/bin
TERM=screen

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
TMUX="$TEST_TMUX -f/dev/null -Ltest"

# test_format $target $format $expected_result
test_format()
{
	out=$($TMUX display-message -p -t "$1" "$2")
	if [ "$out" != "$3" ]; then
		echo "Format test failed for '$2' in $1."
		echo "Expected: '$3'"
		echo "But got   '$out'"
		$TMUX kill-server 2>/dev/null
		exit 1
	fi
}

$TMUX kill-server 2>/dev/null
$TMUX new-session -d -x40 -y10 || exit 1
F='#{pane_flags}|#{pane_zoomed_flag}|#{pane_floating_flag}'

# One pane: active, not last.
test_format :.0 "$F" '*|0|0'

# Two panes: the new one is active and the old one is the last.
$TMUX split-window -d || exit 1
test_format :.0 "$F" '*|0|0'
test_format :.1 "$F" '|0|0'
$TMUX select-pane -t :.1 || exit 1
test_format :.0 "$F" '-|0|0'
test_format :.1 "$F" '*|0|0'

# A zoomed pane has Z, the other panes do not.
$TMUX resize-pane -Z -t :.1 || exit 1
test_format :.1 "$F" '*Z|1|0'
test_format :.0 "$F" '-|0|0'
$TMUX resize-pane -Z -t :.1 || exit 1
test_format :.1 "$F" '*|0|0'
test_format :.0 "$F" '-|0|0'

$TMUX kill-server 2>/dev/null
exit 0
