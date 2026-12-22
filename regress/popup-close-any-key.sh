#!/bin/sh

# Fails on tmux 3.8 on purpose: display-popup is a pane after tmux 3.8, and its command returns when the program ends.
#
# display-popup -k: the popup stays when the command has exited, and any key
# closes it.

PATH=/bin:/usr/bin
TERM=screen

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
TMUX="$TEST_TMUX -Ltest"
TMUX2="${OUTER_TMUX:-$TEST_TMUX} -Ltest2"
$TMUX kill-server 2>/dev/null
$TMUX2 kill-server 2>/dev/null

fail()
{
	echo "$1"
	$TMUX kill-server 2>/dev/null
	$TMUX2 kill-server 2>/dev/null
	exit 1
}

modal() { $TMUX display -p '#{window_modal_pane}'; }

$TMUX -f/dev/null new -d -x80 -y24 || exit 1
$TMUX2 -f/dev/null new -d -x80 -y24 "env TERM=xterm-256color $TMUX attach" || exit 1
sleep 1

# display-popup waits for the command to exit, so run it in the background.
$TMUX display-popup -k -c "$($TMUX list-clients -F '#{client_name}')" "true" &
pid=$!
n=0
while kill -0 $pid 2>/dev/null; do
	n=$((n + 1))
	[ $n -lt 50 ] || fail "display-popup did not return when the command ended"
	sleep 0.1
done
[ -n "$(modal)" ] || fail "popup closed before a key"
$TMUX2 send-keys x
n=0
while [ -n "$(modal)" ]; do
	n=$((n + 1))
	[ $n -lt 50 ] || fail "popup did not close on a key"
	sleep 0.1
done

$TMUX kill-server 2>/dev/null
$TMUX2 kill-server 2>/dev/null
exit 0
