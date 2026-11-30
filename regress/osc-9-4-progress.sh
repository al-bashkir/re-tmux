#!/bin/sh

# OSC 9;4 sets the progress bar of a pane: pane_pb_state is hidden, normal,
# error, indeterminate or paused and pane_pb_progress is 0 to 100. A bad
# sequence is ignored, the progress is kept if none is given or if the state
# is indeterminate, and a reset clears both.

PATH=/bin:/usr/bin
TERM=screen

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
TMUX="$TEST_TMUX -f/dev/null -Ltest"
$TMUX kill-server 2>/dev/null

fail() { echo "$1"; $TMUX kill-server 2>/dev/null; exit 1; }

$TMUX new -d -x40 -y10 'sleep 100' || exit 1
tty=$($TMUX display-message -p '#{pane_tty}')

# send $sequence $state $progress: write the sequence to the pane, then wait
# for the formats to show the state and progress that are expected.
send()
{
	printf "$1" >"$tty"
	i=0
	while [ $i -lt 50 ]; do
		got=$($TMUX display-message -p '#{pane_pb_state} #{pane_pb_progress}')
		[ "$got" = "$2 $3" ] && return
		sleep 0.1
		i=$((i + 1))
	done
	fail "after '$1': expected '$2 $3' but got '$got'"
}

# A sequence that is ignored: send a good one after it, so that we know the
# bad one was handled.
ignored()
{
	printf "$1" >"$tty"
	send '\033]9;4;1;11\007' normal 11
	send '\033]9;4;1;12\007' normal 12
}

[ "$($TMUX display-message -p '#{pane_pb_state} #{pane_pb_progress}')" = "hidden 0" ] ||
	fail "start: '$($TMUX display-message -p '#{pane_pb_state} #{pane_pb_progress}')'"

send '\033]9;4;1;50\007' normal 50
send '\033]9;4;2\007' error 50
send '\033]9;4;3;70\007' indeterminate 50
send '\033]9;4;4;75\007' paused 75
send '\033]9;4;1;\007' normal 75
send '\033]9;4;1;100\033\\' normal 100
send '\033]9;4;0\007' hidden 100
send '\033]9;4;1;0\007' normal 0

# Bad sequences do not change anything.
ignored '\033]9;4;5;10\007'
ignored '\033]9;4;1;101\007'
ignored '\033]9;4;1;5x\007'
ignored '\033]9;4;1;99999999999999\007'
ignored '\033]9;4;x\007'
ignored '\033]9;4\007'
ignored '\033]9;4;\007'
ignored '\033]9;3;1;10\007'
ignored '\033]9;\007'

# A new program in the pane (the screen is reinitialised) clears the state and
# the progress.
$TMUX respawn-pane -k 'sleep 100' || fail "respawn-pane"
sleep 0.5
got=$($TMUX display-message -p '#{pane_pb_state} #{pane_pb_progress}')
[ "$got" = "hidden 0" ] || fail "after respawn-pane: '$got'"

$TMUX kill-server 2>/dev/null
exit 0
