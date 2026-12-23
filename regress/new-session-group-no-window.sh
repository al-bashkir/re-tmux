#!/bin/sh
# Fails on tmux 3.8 on purpose: there new-session -t also starts a window that it destroys at once

# A session that joins a group takes the windows of the group and makes none of
# its own: no hook for a new window, no window ID used.

PATH=/bin:/usr/bin
TERM=screen
export PATH TERM

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
TMUX="$TEST_TMUX -LtestA$$ -f/dev/null"
. ./regress-common.inc
trap 'stop_server $TMUX' EXIT

fail()
{
	echo "$1" >&2
	exit 1
}

check()
{
	out=$($TMUX "$@" | tr '\n' ' ')
	[ "$out" = "$expected" ] || fail "$*: '$out' is not '$expected'"
}

$TMUX new-session -d -s first -n one 'sleep 60' || exit 1
$TMUX new-window -d -n two 'sleep 60' || exit 1
$TMUX select-window -t first:1 || exit 1
$TMUX set -g base-index 5 || exit 1
$TMUX set -g @new '' || exit 1
$TMUX set-hook -g window-created 'set -ag @new x' || exit 1

# A session with no group yet, then the group that this made.
$TMUX new-session -d -s second -t first || exit 1
$TMUX new-session -d -s third -t second || exit 1
expected='0:@0:one 1:@1:two '
check list-windows -t second -F '#{window_index}:#{window_id}:#{window_name}'
check list-windows -t third -F '#{window_index}:#{window_id}:#{window_name}'
expected='first:1 second:0 third:0 '
check list-sessions -F '#{session_name}:#{window_index}'
expected=' '
check show -gv @new

# The next window takes the next ID.
$TMUX new-window -d -t first: 'sleep 60' || exit 1
expected='@2 '
check display -p -t first:5 '#{window_id}'
expected='x '
check show -gv @new

# A group name that is new still makes a window.
$TMUX new-session -d -s fourth -t nogroup || exit 1
expected='5:@3 '
check list-windows -t fourth -F '#{window_index}:#{window_id}'

# A command or a window name cannot go with -t.
$TMUX new-session -d -s no -t first 'sleep 60' 2>/dev/null &&
    fail "a command with -t was taken"
$TMUX new-session -d -s no -t first -n x 2>/dev/null &&
    fail "-n with -t was taken"

exit 0
