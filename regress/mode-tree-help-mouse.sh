#!/bin/sh

# A mouse event is ignored while the help of a mode with a tree is open: the
# help stays; a key still closes it (tmux 6b1219b370).

PATH=/bin:/usr/bin
TERM=screen

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
TMUX="$TEST_TMUX -Ltest"
TMUX2="${OUTER_TMUX:-$TEST_TMUX} -Ltest2"
$TMUX kill-server 2>/dev/null
$TMUX2 kill-server 2>/dev/null

$TMUX -f/dev/null new -d -x80 -y40 || exit 1
$TMUX set -g mouse on || exit 1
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

$TMUX choose-buffer || exit 1
sleep 1
$TMUX2 send-keys F1 || exit 1
sleep 1
screen | grep -q 'Move cursor up' || fail "no help"

# Press, release, wheel up and wheel down (SGR mouse) in the help box.
$TMUX2 send-keys -l "$(printf '\033[<0;10;5M\033[<0;10;5m\033[<64;10;5M\033[<65;10;5M')" || exit 1
sleep 1
screen | grep -q 'Move cursor up' || fail "help closed by the mouse"

# A key closes it and is not used for anything else.
$TMUX2 send-keys d || exit 1
sleep 1
screen | grep -q 'Move cursor up' && fail "help not closed by a key"
[ "$($TMUX list-buffers | wc -l | tr -d ' ')" = 1 ] || fail "the key that closed the help was used"

$TMUX kill-server 2>/dev/null
$TMUX2 kill-server 2>/dev/null
exit 0
