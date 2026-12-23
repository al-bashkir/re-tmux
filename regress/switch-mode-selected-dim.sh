#!/bin/sh
# Fails on tmux 3.8 on purpose: the selected row of switch-mode is dimmed there.

# The selected row of switch-mode has no dim text, the other rows have it. A
# format sees is_selected.

PATH=/bin:/usr/bin
TERM=screen

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
TMUX="$TEST_TMUX -LtestA$$ -f/dev/null"
OUTER="$TEST_TMUX -LtestB$$ -f/dev/null"
trap '$TMUX kill-server 2>/dev/null; $OUTER kill-server 2>/dev/null' EXIT

fail()
{
	echo "$1" >&2
	$OUTER capture-pane -pe >&2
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

# The escapes of the row that has $1.
row()
{
	$OUTER capture-pane -pe | grep "$1"
}

$TMUX new-session -d -s one -x80 -y20 'echo ready; exec cat' || exit 1
$TMUX new-session -d -s two cat || exit 1
$OUTER new-session -d -x80 -y20 "$TMUX attach -t one" || exit 1
wait_outer ready || fail "the client did not attach"

$TMUX switch-mode -t one: || fail "switch-mode failed"
wait_outer '^two ' || fail "no list"
dim=$(printf '\033\[2m')
row '^.*one.*windows' | grep -q "$dim" && fail "the selected row is dimmed"
row 'two.*windows' | grep -q "$dim" || fail "the other row is not dimmed"

$TMUX send-keys -t one: C-c || exit 1
$TMUX switch-mode -t one: -F '#{session_name}=#{is_selected}' || exit 1
wait_outer 'one=1' || fail "no is_selected for the selected row"
wait_outer 'two=0' || fail "no is_selected for the other row"

exit 0
