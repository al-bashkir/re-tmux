#!/bin/sh

# A client with the no-detach-on-destroy flag moves to another session when its
# session is destroyed, even if detach-on-destroy is on.

PATH=/bin:/usr/bin
TERM=screen

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
TMUX="$TEST_TMUX -f/dev/null -Ltest"
$TMUX kill-server 2>/dev/null

$TMUX new -d -s keep cat || exit 1
$TMUX new -d -s gone cat || exit 1

# Attach a control client to "gone"; it stays attached while sleep runs.
(echo "refresh-client -f no-detach-on-destroy"; sleep 4) |
	$TMUX -C attach -t gone >/dev/null 2>&1 &
sleep 1
$TMUX list-clients -F '#{client_flags}' | grep -q no-detach-on-destroy || exit 1

$TMUX kill-session -t gone || exit 1
sleep 1
[ "$($TMUX list-clients -F '#{client_session}')" = "keep" ] || exit 1

$TMUX kill-server 2>/dev/null
exit 0
