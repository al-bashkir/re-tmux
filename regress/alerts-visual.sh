#!/bin/sh

# The visual-bell, visual-activity and visual-silence options: a client that is
# attached to the session gets the bell of the terminal (off and both), and a
# message in the status line (on and both): "Bell in window 1" for a window that
# is not the current one, "Bell in current window" for the current one. The
# client runs in a pane of an outer server, so the outer window shows the
# status line in its pane, and the outer window has a bell flag when the bell
# byte arrives.

PATH=/bin:/usr/bin
TERM=screen
LC_ALL=C.UTF-8
export LC_ALL

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
. ./regress-common.inc

fail()
{
	echo "$*" >&2
	stop_server $TMUX2
	stop_server $TMUX
	exit 1
}

# wait_until COMMAND...: run COMMAND until it succeeds (at most 10 s).
wait_until()
{
	i=0
	while [ $i -lt 100 ]; do
		"$@" && return 0
		i=$((i + 1))
		sleep 0.1
	done
	return 1
}

screen_has()
{
	$TMUX2 capture-pane -p -t 0 | grep -q "$1"
}

outer_bell()
{
	[ "$($TMUX2 display -p '#{window_bell_flag}')" = 1 ]
}

attached()
{
	[ -n "$($TMUX list-clients -F x)" ]
}

# scenario N TYPE VISUAL WINDOW MESSAGE BELL
#   N: number of the scenario (the sockets of the servers)
#   TYPE: bell, activity or silence
#   VISUAL: value of the option visual-TYPE
#   WINDOW: window that has the alert (the current window is 0)
#   MESSAGE: the text of the status message, or "none"
#   BELL: 1 if the outer window gets the bell byte, else 0
scenario()
{
	TMUX="$TEST_TMUX -f/dev/null -Ltest$1"
	TMUX2="${OUTER_TMUX:-$TEST_TMUX} -f/dev/null -Ltest2$1"
	$TMUX new -d -s abc -x80 -y8 sh || exit 1
	$TMUX new-window -d -t abc: sh || exit 1
	$TMUX set -g display-time 20000 || exit 1
	$TMUX set -g "visual-$2" "$3" || exit 1
	$TMUX2 new -d -x80 -y8 \
		"env TERM=xterm-256color LC_ALL=C.UTF-8 $TMUX -u attach -t abc" ||
		exit 1
	wait_until attached || fail "$1: the client did not attach"
	# Wait until the shells have drawn their first line, so that this
	# output is not the alert.
	sleep 1
	$TMUX2 set -g monitor-bell on || exit 1

	case $2 in
	bell) $TMUX send-keys -t abc:$4 "printf '\\007'" Enter || exit 1 ;;
	activity)
		$TMUX setw -g monitor-activity on || exit 1
		$TMUX send-keys -t abc:$4 x Enter || exit 1
		;;
	silence) $TMUX setw -t abc:$4 monitor-silence 1 || exit 1 ;;
	esac

	if [ "$5" != none ]; then
		wait_until screen_has "$5" ||
			fail "$1: no message '$5': $($TMUX2 capture-pane -p -t 0 | tail -2)"
	fi
	if [ "$6" = 1 ]; then
		wait_until outer_bell || fail "$1: the outer window has no bell"
	else
		sleep 1
		outer_bell && fail "$1: the outer window has a bell"
	fi
	if [ "$5" = none ]; then
		screen_has "[A-Za-z]* in \(current \)\?window" &&
			fail "$1: a message in the status line"
	fi

	stop_server $TMUX2
	stop_server $TMUX
}

scenario 1 bell on 1 "Bell in window 1" 0
scenario 2 bell both 0 "Bell in current window" 1
scenario 3 bell off 1 none 1
scenario 4 activity on 1 "Activity in window 1" 0
scenario 5 activity both 1 "Activity in window 1" 1
scenario 6 silence on 1 "Silence in window 1" 0

exit 0
