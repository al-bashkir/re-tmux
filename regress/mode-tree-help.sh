#!/bin/sh

# F1 (or C-h, which a terminal sends as Backspace) in a mode with a tree shows
# a help popup with the keys of the mode; any key closes it.

PATH=/bin:/usr/bin
TERM=screen

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
TMUX="$TEST_TMUX -Ltest"
TMUX2="${OUTER_TMUX:-$TEST_TMUX} -Ltest2"
$TMUX kill-server 2>/dev/null
$TMUX2 kill-server 2>/dev/null

$TMUX -f/dev/null new -d -x80 -y40 || exit 1
$TMUX set-buffer text || exit 1
$TMUX2 -f/dev/null new -d -x80 -y40 "env TERM=xterm-256color $TMUX -u attach" || exit 1
sleep 1

fail() {
	echo "$1"
	$TMUX2 capture-pane -p
	$TMUX kill-server 2>/dev/null
	$TMUX2 kill-server 2>/dev/null
	exit 1
}

screen() {
	$TMUX2 capture-pane -p -t 0
}

# mode key help-key text-of-the-mode
check() {
	$TMUX "$1" || exit 1
	sleep 1
	$TMUX2 send-keys "$2" || exit 1
	sleep 1
	screen | grep -q 'Move cursor up' || fail "$1 $2: no help"
	screen | grep -q "$3" || fail "$1 $2: no mode text $3"
	$TMUX2 send-keys x || exit 1
	sleep 1
	screen | grep -q 'Move cursor up' && fail "$1 $2: help not closed"
	$TMUX2 send-keys q || exit 1
	sleep 1
}

check choose-tree F1 'Choose selected item'
check choose-tree F1 'Swap current and next window'
check choose-buffer F1 'Paste selected buffer'
check choose-client F1 'Detach tagged clients'
check customize-mode F1 'Set tagged options to default value'

$TMUX kill-server 2>/dev/null
$TMUX2 kill-server 2>/dev/null
exit 0
