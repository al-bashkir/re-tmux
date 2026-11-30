#!/bin/sh

# detach-on-destroy no-detached: a client of a destroyed session goes to a
# detached session, and is detached when there is none (the other sessions are
# all attached).

PATH=/bin:/usr/bin
TERM=screen

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
TMUX="$TEST_TMUX -f/dev/null -Ltest"
$TMUX kill-server 2>/dev/null

$TMUX new -d -s keep cat || exit 1
$TMUX new -d -s gone cat || exit 1
$TMUX new -d -s spare cat || exit 1
$TMUX set -g detach-on-destroy no-detached || exit 1

# Control clients stay attached while sleep runs.
(sleep 6) | $TMUX -C attach -t keep >/dev/null 2>&1 &
(sleep 6) | $TMUX -C attach -t gone >/dev/null 2>&1 &
sleep 1
[ "$($TMUX list-clients | wc -l | tr -d ' ')" = 2 ] || { echo "clients"; exit 1; }

# A detached session (spare) exists: the client moves there.
$TMUX kill-session -t gone || exit 1
sleep 1
[ "$($TMUX list-clients -F '#{client_session}' | sort | tr '\n' ' ')" = "keep spare " ] ||
	{ echo "to the detached session: $($TMUX list-clients -F '#{client_session}')"; exit 1; }

# No detached session: the client of spare is detached.
$TMUX kill-session -t spare || exit 1
sleep 1
[ "$($TMUX list-clients -F '#{client_session}' | tr '\n' ' ')" = "keep " ] ||
	{ echo "no detached session: $($TMUX list-clients -F '#{client_session}')"; exit 1; }

$TMUX kill-server 2>/dev/null
exit 0
