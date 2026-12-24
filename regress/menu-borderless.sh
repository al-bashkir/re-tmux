#!/bin/sh
# Fails on tmux 3.8 on purpose: tmux 3.8 keeps the size of a menu with borders for "-b none".
#
# A menu with no border lines is only as large as its items: no box, no empty row or column, and
# the mouse chooses the item of the row that it is on.

PATH=/bin:/usr/bin
TERM=screen

. ./regress-common.inc
[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
TMUX="$TEST_TMUX -Ltest"
TMUX2="${OUTER_TMUX:-$TEST_TMUX} -Ltest2"
stop_servers

fail() { echo "$1"; $TMUX kill-server 2>/dev/null; $TMUX2 kill-server 2>/dev/null; exit 1; }

# row N: the text of row N of the outer screen.
row() { $TMUX2 capture-pane -p | sed -n "$1p"; }
row_is() { [ "$(row "$1")" = "$2" ]; }
chosen_is() { [ "$($TMUX show-options -gqv @chosen)" = "$1" ]; }

$TMUX -f/dev/null new -d -x40 -y10 'sleep 100' || exit 1
$TMUX set -g status off
$TMUX set -g mouse on
$TMUX2 -f/dev/null new -d -x40 -y10 "env TERM=xterm-256color $TMUX -u attach" || exit 1
wait_for_clients 1 $TMUX || fail "no client"

menu()
{
	$TMUX display-menu -M -b none -x5 -y3 -T title \
		one a 'set -g @chosen one' '' two-longer b 'set -g @chosen two' &
}

menu
wait_until row_is 1 '      one        (a)' || fail "row 1: '$(row 1)'"
# The line of a menu with no border lines is blank.
row_is 2 '' || fail "row 2: '$(row 2)'"
row_is 3 '      two-longer (b)' || fail "row 3: '$(row 3)'"
row_is 4 '' || fail "row 4: '$(row 4)'"

# A click on the first row chooses the first item.
$TMUX2 send-keys -l "$(printf '\033[<0;7;1M\033[<0;7;1m')"
wait_until chosen_is one || fail "no item from the first row"

menu
wait_until row_is 3 '      two-longer (b)' || fail "second menu"
# The first column of the menu is part of it.
$TMUX2 send-keys -l "$(printf '\033[<0;6;3M\033[<0;6;3m')"
wait_until chosen_is two || fail "no item from the third row"

stop_servers
exit 0
