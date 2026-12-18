#!/bin/sh

# The target of the hook that a command fires (after-COMMAND, and
# command-error when it fails): the target of the command (for a command with
# no target flag, the session of the client: the newest session for a command
# client with no session), else the current target that a command before it in
# the same list set, else the session of the client.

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

$TMUX new -d -x40 -y10 -s a -n wa 'sleep 100' || exit 1
$TMUX new-window -d -t a: -n wa2 'sleep 100' || exit 1
$TMUX new -d -x40 -y10 -s b -n wb 'sleep 100' || exit 1
$TMUX set -g @after none || exit 1
$TMUX set -g @error none || exit 1
$TMUX set-hook -g after-list-sessions 'set -gF @after "#{hook_event}/#{session_name}"' || exit 1
$TMUX set-hook -g after-rename-window 'set -gF @after "#{hook_event}/#{session_name}/#{window_name}"' || exit 1
$TMUX set-hook -g command-error 'set -gF @error "#{hook_event}/#{session_name}"' || exit 1

# The target of the command.
$TMUX rename-window -t a:wa renamed || exit 1
wait_for @after after-rename-window/a/renamed

# No target flag: the best session (the newest one).
$TMUX set -g @after none || exit 1
$TMUX list-sessions -F x >/dev/null || exit 1
wait_for @after after-list-sessions/b

# An error: the target of the failed command is not found, so the hook takes
# the current target that a command before it in the same list set (the
# session a), else the best session.
$TMUX select-window -t a:nosuch 2>/dev/null && fail "select-window did not fail"
wait_for @error command-error/b
$TMUX set -g @error none || exit 1
$TMUX select-window -t a:1 \; select-window -t b:nosuch 2>/dev/null &&
	fail "select-window did not fail"
wait_for @error command-error/a

# A command that works does not fire command-error.
$TMUX set -g @error none || exit 1
$TMUX list-sessions -F x >/dev/null || exit 1
sleep 0.5
[ "$($TMUX show -gv @error)" = none ] || fail "command-error fired for a good command"

$TMUX kill-server 2>/dev/null
exit 0
