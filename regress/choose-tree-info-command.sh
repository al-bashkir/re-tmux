#!/bin/sh
# Fails on tmux 3.8 on purpose: the information view has no command rows there.

# The information view of a pane in choose-tree shows the command line that the
# shell of the pane reported, its times and its status.

PATH=/bin:/usr/bin
TERM=screen
LC_ALL=C.UTF-8
export LC_ALL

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
	$OUTER capture-pane -p >&2
	return 1
}

$TMUX new-session -d -x100 -y40 cat || exit 1
$TMUX split-window -h 'printf "\033]133;C;cmdline_url=ls%%20-l\007\033]133;D;3\007ready\n"; exec cat' ||
	exit 1
$OUTER new-session -d -x100 -y40 "$TMUX attach" || exit 1
wait_outer ready || fail "the client did not attach"

$TMUX choose-tree -i -Z || fail "choose-tree -i failed"
wait_outer 'view: info' || fail "not the info view"
wait_outer 'Command Line .*ls -l' || fail "no command line"
wait_outer 'Command Start .*[0-9][0-9]:[0-9][0-9]' || fail "no start time"
wait_outer 'Command End .*(status 3)' || fail "no status"

exit 0
