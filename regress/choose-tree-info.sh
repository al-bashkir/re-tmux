#!/bin/sh
# Fails on tmux 3.8 on purpose: choose-tree has no -i there.

# choose-tree -i opens with the information view in place of the preview.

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

wait_outer()
{
	i=0
	while [ "$i" -lt 50 ]; do
		$OUTER capture-pane -p | grep -q "$1" && return 0
		sleep 0.2
		i=$((i + 1))
	done
	return 1
}

$TMUX new-session -d -x100 -y30 'echo ready; exec cat' || exit 1
$OUTER new-session -d -x100 -y30 "$TMUX attach" || exit 1
wait_outer ready || fail "the client did not attach"

$TMUX choose-tree -i -w || fail "choose-tree -i failed"
wait_outer 'view: info' || fail "not the info view"

exit 0
