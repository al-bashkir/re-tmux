#!/bin/sh

# A pane is destroyed only after the exit status of its process is known, also
# with remain-on-exit off, so the pane-exited event carries the status (tmux
# 7b666e62be "Wait for pane exit status in all cases not just remain-on-exit").

PATH=/bin:/usr/bin
TERM=screen

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
TMUX="$TEST_TMUX -f/dev/null -Ltest"
$TMUX kill-server 2>/dev/null

fail() { echo "$1"; $TMUX kill-server 2>/dev/null; exit 1; }

# wait_st WANT: wait until the option @st has the value WANT.
wait_st() {
	i=0
	while [ $i -lt 50 ]; do
		[ "$($TMUX show -gv @st 2>/dev/null)" = "$1" ] && return 0
		sleep 0.1
		i=$((i + 1))
	done
	fail "pane-exited: got '$($TMUX show -gv @st 2>&1)', expected '$1'"
}

$TMUX new -d -s keep 'sleep 100' || exit 1
$TMUX set-hook -g pane-exited \
	'set -gF @st "#{hook_exit_status} #{hook_exit_success}"' || exit 1

# The process closes its terminal first, so tmux sees the end of the output
# before the process exits. It ignores SIGHUP: the hangup of the terminal
# would stop it at once (zsh keeps a descriptor of the terminal, bash does not).
$TMUX new-window -d -t keep \
	"trap '' HUP; exec 0<&- 1>&- 2>&-; sleep 1; exit 3" || exit 1
sleep 0.5
[ "$($TMUX list-windows -t keep | wc -l)" -eq 2 ] ||
	fail "the pane was destroyed before its process exited"
wait_st "3 0"

$TMUX set -gu @st
$TMUX new-window -d -t keep 'exit 4' || exit 1
wait_st "4 0"

$TMUX kill-server 2>/dev/null
exit 0
