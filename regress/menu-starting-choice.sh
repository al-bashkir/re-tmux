#!/bin/sh

# The starting choice of a menu (display-menu -C): a number chooses that item,
# or the next item that can be chosen after it if it is a dim item or a line;
# a number past the last item chooses the last item that can be chosen; - gives
# no choice, so Enter closes the menu. Each run opens the menu, presses Enter,
# and the item that ran sets @sel.

PATH=/bin:/usr/bin
TERM=screen

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
. ./regress-common.inc
TMUX="$TEST_TMUX -f/dev/null -Ltest"
TMUX2="${OUTER_TMUX:-$TEST_TMUX} -f/dev/null -Ltest2"

cleanup()
{
	stop_server "$TMUX2"
	stop_server "$TMUX"
}
trap cleanup 0 1 15
stop_server "$TMUX2"
stop_server "$TMUX"

status=0

$TMUX new -d -x60 -y30 cat || exit 1
$TMUX set -g status off || exit 1
$TMUX2 new -d -x60 -y30 "env TERM=xterm-256color LC_ALL=C.UTF-8 $TMUX -u attach" || exit 1
i=0
while [ -z "$($TMUX list-clients -F x 2>/dev/null)" ]; do
	i=$((i + 1))
	[ $i -lt 100 ] || { echo "the client did not attach"; exit 1; }
	sleep 0.05
done

# run NAME WANT CHOICE: open the menu with the starting choice CHOICE.
run()
{
	name=$1
	want=$2
	choice=$3
	$TMUX set -g @sel none
	$TMUX display-menu -x0 -y0 -C "$choice" \
	    One "" "set -g @sel 1" \
	    Two "" "set -g @sel 2" \
	    -Dim3 "" "set -g @sel 3" \
	    "" \
	    Five "" "set -g @sel 5" \
	    Six "" "set -g @sel 6" \
	    -Dim7 "" "set -g @sel 7" &
	sleep 0.3
	$TMUX2 send-keys Enter
	i=0
	got=none
	while [ $i -lt 20 ]; do
		i=$((i + 1))
		got=$($TMUX show -gqv @sel)
		[ "$got" != none ] && break
		sleep 0.1
	done
	wait
	[ "$got" = "$want" ] || { echo "$name: chose $got, want $want"; status=1; }
}

run zero 1 0
run second 2 1
run dim 5 2
run line 5 3
run fifth 5 4
run sixth 6 5
run last-is-dim 1 6
run past-the-end 6 7
run far-past-the-end 6 100
run none none -
exit $status
