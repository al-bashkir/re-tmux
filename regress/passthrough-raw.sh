#!/bin/sh

# A pane can send a string to the outer terminal with DCS tmux; ... ST, where
# each ESC in the string is doubled. This works when allow-passthrough is on
# (for a pane that is visible) or all (also for a pane that is not visible),
# and not when it is off. The string here is OSC 2, which sets the title of
# the outer pane (the pane of the server that has the client).

PATH=/bin:/usr/bin
TERM=screen

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
TMUX="$TEST_TMUX -f/dev/null -Ltest"
TMUX2="${OUTER_TMUX:-$TEST_TMUX} -f/dev/null -Ltest2"
$TMUX kill-server 2>/dev/null
$TMUX2 kill-server 2>/dev/null
trap "$TMUX kill-server 2>/dev/null; $TMUX2 kill-server 2>/dev/null" 0 1 15

fail() { echo "$1"; exit 1; }

$TMUX new -d -x40 -y10 'sleep 100' || exit 1
$TMUX2 new -d -x40 -y11 "env TERM=xterm-256color $TMUX attach" || exit 1
n=0
while [ -z "$($TMUX list-clients -F '#{client_name}' 2>/dev/null)" ]; do
	n=$((n + 1))
	[ $n -lt 100 ] || fail "the client did not attach"
	sleep 0.1
done

c=0
# case NAME ALLOW-PASSTHROUGH VISIBLE WANT-TITLE: a new pane (in a window that
# the client shows when VISIBLE is 1) sends OSC 2 with the title NAME. WANT is
# the title of the outer pane afterwards.
case_() {
	c=$((c + 1))
	$TMUX set -wg allow-passthrough "$2" || fail "$1: set-option"
	$TMUX2 select-pane -T RESET || fail "$1: select-pane -T"
	flags=-d
	[ "$3" = 1 ] && flags=
	$TMUX new-window $flags -n "$1" "printf '\033Ptmux;\033\033]2;$1\007\033\\\\'; printf '\033]2;DONE\007'; sleep 100" || fail "$1: new-window"
	# The pane has parsed its output when its title is DONE.
	i=0
	while [ "$($TMUX display -p -t "$1" '#{pane_title}')" != DONE ]; do
		i=$((i + 1))
		[ $i -lt 300 ] || fail "$1: the pane did not finish"
		sleep 0.1
	done
	# The client writes to its terminal in order: when the status line has a
	# new text, the string of the pane has gone to the outer terminal, if it
	# goes at all.
	$TMUX set -g status-left "M$c " || fail "$1: set-option status-left"
	i=0
	until $TMUX2 capturep -p | grep -q "M$c "; do
		i=$((i + 1))
		[ $i -lt 300 ] || fail "$1: the status line did not change"
		sleep 0.1
	done
	got=$($TMUX2 display -p '#{pane_title}')
	[ "$got" = "$4" ] || fail "$1: the title of the outer pane is '$got', want '$4'"
	$TMUX kill-window -t "$1"
	$TMUX select-window -t :0
}

case_ off-visible off 1 RESET
case_ on-visible on 1 on-visible
case_ on-hidden on 0 RESET
case_ all-hidden all 0 all-hidden
case_ all-visible all 1 all-visible

exit 0
