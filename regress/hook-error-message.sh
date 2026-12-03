#!/bin/sh

# An error from a command that has no client (a hook run by the server) after
# the configuration has finished goes to the server messages, as
# "message: ...", not to the list of configuration errors (tmux dc78d8f9ea
# "Do not add messages to cfg_causes after config has finished").

PATH=/bin:/usr/bin
TERM=screen

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
TMUX="$TEST_TMUX -f/dev/null -Ltest"
$TMUX kill-server 2>/dev/null

fail() { echo "$1"; $TMUX kill-server 2>/dev/null; exit 1; }

$TMUX new -d -x40 -y10 'sleep 100' || exit 1
$TMUX set -g bell-action any || exit 1
$TMUX set-hook -g alert-bell 'select-window -t nosuchwin' || exit 1
$TMUX new-window -d 'sleep 1; printf "\007"; sleep 100' || exit 1

i=0
while [ $i -lt 40 ]; do
	$TMUX show-messages | grep -q 'message: can.t find window: nosuchwin' && break
	sleep 0.25
	i=$((i + 1))
done
$TMUX show-messages | grep -q 'message: can.t find window: nosuchwin' ||
	fail "the error of the hook is not in the server messages"

$TMUX kill-server 2>/dev/null
exit 0
