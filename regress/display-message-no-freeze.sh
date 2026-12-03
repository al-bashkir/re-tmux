#!/bin/sh

# A status line message freezes the client until it goes away. With
# display-message -C the pane is still updated while the message is displayed.

PATH=/bin:/usr/bin
TERM=screen

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
TMUX="$TEST_TMUX -f/dev/null -Ltest"
$TMUX kill-server 2>/dev/null
TMUX2="$TEST_TMUX -f/dev/null -Ltest2"
$TMUX2 kill-server 2>/dev/null

$TMUX2 new -d -x40 -y5 "sleep 2; echo UPDATED; sleep 100" || exit 1
$TMUX new -d -x40 -y5 "$TMUX2 attach" || exit 1
sleep 1
client=$($TMUX2 list-clients -F '#{client_name}')

# Whether the pane change shows in the outer terminal after the message.
shows_update() {
	$TMUX2 respawn-pane -k "sleep 2; echo UPDATED; sleep 100" || exit 1
	$TMUX2 display-message -c "$client" $1 -d 4000 "A message" || exit 1
	sleep 3
	$TMUX capture-pane -p | grep -q UPDATED
}

shows_update -C || { echo "-C: pane not updated"; exit 1; }
shows_update '' && { echo "no -C: pane updated"; exit 1; }

$TMUX kill-server 2>/dev/null
$TMUX2 kill-server 2>/dev/null
exit 0
