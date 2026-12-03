#!/bin/sh

# A monitor whose target is not empty, "%*", "%N", "@*" or "@N" is an error and
# not a monitor of the session (tmux 557967c36c "Do not silently make a session
# monitor if the target is unknown").

PATH=/bin:/usr/bin
TERM=screen

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
TMUX="$TEST_TMUX -f/dev/null -Ltest"
$TMUX kill-server 2>/dev/null

fail() { echo "$1"; $TMUX kill-server 2>/dev/null; exit 1; }

$TMUX new -d -s s 'sleep 100' || exit 1

for what in bogus %-1 @x %x @; do
	err=$($TMUX set-hook -g -B "@h:$what:#{session_name}" 'display ok' 2>&1)
	[ "$err" = "invalid subscription: @h:$what:#{session_name}" ] ||
		fail "target '$what': got '$err'"
done
[ -z "$($TMUX show-hooks -g -B)" ] || fail "an invalid subscription was added"

for what in "" %0 %\* @0 @\*; do
	$TMUX set-hook -g -B "@h:$what:#{session_name}" 'display ok' ||
		fail "target '$what' was refused"
	[ "$($TMUX show-hooks -g -B)" = "@h:$what:#{session_name}" ] ||
		fail "target '$what': got '$($TMUX show-hooks -g -B)'"
done

$TMUX kill-server 2>/dev/null
exit 0
