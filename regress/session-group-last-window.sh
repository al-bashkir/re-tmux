#!/bin/sh
# When the last window of a group of sessions goes, all the sessions of the group go: none stays
# with no window. This holds for kill-window, unlink-window -k and move-window.

PATH=/bin:/usr/bin
TERM=screen

. ./regress-common.inc
[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
TMUX="$TEST_TMUX -Ltest -f/dev/null"
stop_server $TMUX
trap '$TMUX kill-server 2>/dev/null' 0 1 15

fail() { echo "$1"; exit 1; }

# check WHAT: only the session "keep" and the sessions in $2 are there.
check()
{
	out=$($TMUX list-sessions -F '#{session_name}:#{session_windows}' | tr '\n' ' ')
	[ "$out" = "$2" ] || fail "$1: '$out', want '$2'"
}

$TMUX new-session -d -s keep 'sleep 100' || exit 1
for cmd in "kill-window -t a:" "unlink-window -k -t a:"; do
	$TMUX new-session -d -s a 'sleep 100' || exit 1
	$TMUX new-session -d -s b -t a || exit 1
	$TMUX $cmd || fail "$cmd"
	check "$cmd" "keep:1 "
done

$TMUX new-session -d -s a 'sleep 100' || exit 1
$TMUX new-session -d -s b -t a || exit 1
$TMUX move-window -s a: -t keep:5 || fail "move-window"
check move-window "keep:2 "
exit 0
