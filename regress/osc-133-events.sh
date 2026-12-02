#!/bin/sh

# The OSC 133 sequences of a shell fire events (tmux 512255b9a7 "Add formats
# and events for OSC 133 commands"): pane-shell-prompt for A,
# pane-command-started for C and pane-command-finished for D, the last two
# with the status, the times and the duration of the command.

PATH=/bin:/usr/bin
TERM=screen

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
TMUX="$TEST_TMUX -f/dev/null -Ltest"
$TMUX kill-server 2>/dev/null

fail() { echo "$1"; $TMUX kill-server 2>/dev/null; exit 1; }
# wait_for OPTION REGEX: wait until the value of the user option matches the
# extended regular expression.
wait_for() {
	i=0
	while [ $i -lt 50 ]; do
		got=$($TMUX show -gv "$1" 2>/dev/null)
		printf '%s\n' "$got" | grep -Eq "$2" && return 0
		sleep 0.1
		i=$((i + 1))
	done
	fail "$1: expected '$2' but got '$got'"
}

$TMUX new -d -x40 -y10 'cat' || exit 1
tty=$($TMUX display-message -p '#{pane_tty}')
pane=$($TMUX display-message -p '#{pane_id}')
$TMUX set -g @prompt none || exit 1
$TMUX set -g @started none || exit 1
$TMUX set -g @finished none || exit 1
$TMUX set-hook -g pane-shell-prompt 'set -gF @prompt "#{hook_pane}/#{hook_window}"' || exit 1
$TMUX set-hook -g pane-command-started 'set -gF @started "#{hook_command_status}|#{hook_command_start_time}|#{hook_command_end_time}|#{hook_command_duration}"' || exit 1
$TMUX set-hook -g pane-command-finished 'set -gF @finished "#{hook_command_status}|#{hook_command_end_time}|#{hook_command_duration}"' || exit 1

printf '\033]133;A\007' >"$tty"
wait_for @prompt "^$pane/@0\$"

# A started command has a start time and no status or end time yet.
printf '\033]133;C\007' >"$tty"
wait_for @started '^\|[0-9]+\|\|[0-9]+$'

# A finished command has its status, end time and duration.
printf '\033]133;D;7\007' >"$tty"
wait_for @finished '^7\|[0-9]+\|[0-9]+$'

$TMUX kill-server 2>/dev/null
exit 0
