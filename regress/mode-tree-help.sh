#!/bin/sh

# F1 (or C-h, which a terminal sends as Backspace) in a mode with a tree draws
# a help box with the keys of the mode inside the screen of the mode (tmux
# 6c46358be8; before it was a popup, one box line narrower on each side); any
# key closes it and is not used for anything else.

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

# mode key text-of-the-mode inner-width-of-the-box
check() {
	$TMUX "$1" || exit 1
	sleep 1
	$TMUX2 send-keys "$2" || exit 1
	sleep 1
	screen | grep -q 'Move cursor up' || fail "$1 $2: no help"
	screen | grep -q "$3" || fail "$1 $2: no mode text $3"
	# C-r does not search backward (tmux a97f643bd3): it is not in the help.
	screen | grep -q 'Search forward' || fail "$1 $2: no Search forward"
	screen | grep -q 'Search backward' && fail "$1 $2: C-r in the help"
	# The box is two cells wider than the text.
	screen | LC_ALL=C.UTF-8 grep -Eq "┌(─){$4}┐" || fail "$1 $2: no box of width $4"
	$TMUX2 send-keys x || exit 1
	sleep 1
	screen | grep -q 'Move cursor up' && fail "$1 $2: help not closed"
	$TMUX2 send-keys q || exit 1
	sleep 1
}

check choose-tree F1 'Choose selected item' 51
check choose-tree F1 'Swap current and next window' 51
check choose-buffer F1 'Paste selected buffer' 39
check choose-client F1 'Detach tagged clients' 39
check customize-mode F1 'Set tagged [a-z]*s to default value' 52

# The key that closes the help is used up: d would delete the buffer.
$TMUX choose-buffer || exit 1
sleep 1
$TMUX2 send-keys F1 || exit 1
sleep 1
$TMUX2 send-keys d || exit 1
sleep 1
[ "$($TMUX list-buffers | wc -l | tr -d ' ')" = 1 ] || fail "the key that closed the help was used"
screen | grep -q 'Move cursor up' && fail "help not closed by d"
$TMUX2 send-keys d || exit 1
sleep 1
[ "$($TMUX list-buffers | wc -l | tr -d ' ')" = 0 ] || fail "d does not delete the buffer after the help"

$TMUX kill-server 2>/dev/null
$TMUX2 kill-server 2>/dev/null
exit 0
