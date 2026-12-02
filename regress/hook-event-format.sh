#!/bin/sh

# A hook gets the name of the event as the format hook_event, and the hooks of
# a window in a session get the index of the window as hook_window_index
# (tmux d29aa12117 "Replace the notification system with events").

PATH=/bin:/usr/bin
TERM=screen

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
TMUX="$TEST_TMUX -f/dev/null -Ltest"
$TMUX kill-server 2>/dev/null

fail() { echo "$1"; $TMUX kill-server 2>/dev/null; exit 1; }
# wait_for OPTION WANT: wait until the user option has the value.
wait_for() {
	i=0
	while [ $i -lt 50 ]; do
		got=$($TMUX show -gv "$1" 2>/dev/null)
		[ "$got" = "$2" ] && return 0
		sleep 0.1
		i=$((i + 1))
	done
	fail "$1: expected '$2' but got '$got'"
}

$TMUX new -d -x40 -y10 'sleep 100' || exit 1
$TMUX set -g @linked none || exit 1
$TMUX set -g @after none || exit 1
$TMUX set-hook -g window-linked 'set -gF @linked "#{hook_event}/#{hook_window_index}"' || exit 1
$TMUX set-hook -g after-rename-window 'set -gF @after "#{hook_event}/#{hook_argument_0}"' || exit 1

$TMUX new-window -d -t :5 'sleep 100' || exit 1
wait_for @linked window-linked/5

$TMUX rename-window -t :5 newname || exit 1
wait_for @after after-rename-window/newname

$TMUX kill-server 2>/dev/null
exit 0
