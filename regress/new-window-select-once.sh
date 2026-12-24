#!/bin/sh
# Fails on tmux 3.8 on purpose: new-window -S expands the name twice

# new-window -S looks for a window with the name that it would give a new
# window: the name is expanded once.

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

$TMUX new-session -d -s s -n one 'exec cat' || exit 1
# The name is "#{session_name}" as text.
$TMUX new-window -d -t s: -n '##{session_name}' 'exec cat' || exit 1
$TMUX new-window -S -t s: -n '##{session_name}' 'exec cat' || exit 1
out=$($TMUX list-windows -t s -F '#{window_index}#{?window_active,*,}:#{window_name}' |
    tr '\n' ' ')
[ "$out" = '0:one 1*:#{session_name} ' ] || fail "new-window -S: $out"

exit 0
