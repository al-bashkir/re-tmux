#!/bin/sh

# split-window and new-pane can block until the command of the new pane exits:
# the client waits, and its exit status is the one of the command (128 plus the
# signal if it was killed). 3.8 names the flag -W (-B was the name in
# d5c9196348); the script uses the one that the tmux accepts.

PATH=/bin:/usr/bin
TERM=screen

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
TMUX="$TEST_TMUX -f/dev/null -Ltest"
$TMUX kill-server 2>/dev/null

fail() { echo "$1"; $TMUX kill-server 2>/dev/null; exit 1; }

$TMUX new -d -x80 -y24 cat || exit 1
if $TMUX splitw -dW true 2>/dev/null; then B=-W; else B=-B; fi

for c in split-window new-pane; do
	# The client waits and gets the status of the command.
	start=$(date +%s)
	$TMUX $c $B 'sleep 1; exit 3'
	rc=$?
	end=$(date +%s)
	[ $rc = 3 ] || fail "$c: status $rc, want 3"
	[ $((end - start)) -ge 1 ] || fail "$c: did not wait"

	$TMUX $c $B 'exit 0'
	[ $? = 0 ] || fail "$c: status of exit 0"

	# A command killed by a signal gives 128 plus the signal.
	$TMUX $c $B 'kill -9 $$'
	rc=$?
	[ $rc = 137 ] || fail "$c: killed status $rc, want 137"

	# The pane is gone after the wait.
	[ "$($TMUX list-panes | wc -l)" = 1 ] || fail "$c: pane left"

	# A dead pane that is kept (remain-on-exit) still ends the wait.
	$TMUX set -g remain-on-exit on || exit 1
	$TMUX $c $B 'exit 4'
	[ $? = 4 ] || fail "$c: status with remain-on-exit"
	[ "$($TMUX list-panes | wc -l)" = 2 ] || fail "$c: dead pane not kept"
	$TMUX kill-pane -a -t %0 || exit 1
	$TMUX set -g remain-on-exit off || exit 1
done

# Without the flag the command returns at once.
start=$(date +%s)
$TMUX splitw -d 'sleep 2' || exit 1
end=$(date +%s)
[ $((end - start)) -le 1 ] || fail "waited without the flag"

# Killing the pane ends the wait too.
$TMUX splitw $B 'sleep 100' &
sleep 1
id=$($TMUX list-panes -F '#{pane_id} #{pane_start_command}' | grep 'sleep 100' | cut -d' ' -f1)
[ -n "$id" ] || fail "no pane that waits"
$TMUX kill-pane -t "$id" || fail "kill-pane"
wait

$TMUX kill-server 2>/dev/null
exit 0
