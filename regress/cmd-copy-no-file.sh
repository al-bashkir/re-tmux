#!/bin/sh

# The commands of a key binding that is made from a command string, and not
# read from a file, have no file name. A prompt that has the answer put in
# copies them, and they run as they did before.

PATH=/bin:/usr/bin
TERM=screen

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
TMUX="$TEST_TMUX -f/dev/null -Ltest"
TMUX2="${OUTER_TMUX:-$TEST_TMUX} -f/dev/null -Ltest2"
$TMUX kill-server 2>/dev/null
$TMUX2 kill-server 2>/dev/null

fail()
{
	echo "$1"
	$TMUX kill-server 2>/dev/null
	$TMUX2 kill-server 2>/dev/null
	exit 1
}

$TMUX new -d -x80 -y24 cat || exit 1
# The keys of the test reach the client of the inner server through this one.
$TMUX2 new -d -x80 -y24 "env TERM=xterm-256color $TMUX attach" || exit 1
sleep 1

# wait_for OPTION WANT: wait until the option has the value.
wait_for()
{
	i=0
	while [ $i -lt 50 ]; do
		[ "$($TMUX show -gqv "$1")" = "$2" ] && return 0
		sleep 0.1
		i=$((i + 1))
	done
	fail "$1: '$($TMUX show -gqv "$1")', expected '$2'"
}

$TMUX bind-key -n F9 'command-prompt -b -I x { set -g @a "[%1]" ; set -g @b "(%1)" }' ||
	fail "bind-key failed"
$TMUX2 send-keys F9
sleep 0.5
$TMUX2 send-keys Enter
wait_for @a '[x]'
wait_for @b '(x)'

$TMUX kill-server 2>/dev/null
$TMUX2 kill-server 2>/dev/null
exit 0
