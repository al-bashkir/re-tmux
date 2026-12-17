#!/bin/sh

# The title of a popup is drawn with its bytes: a byte that is not valid UTF-8
# is dropped by the screen, as in tmux 3.8, and it does not become the
# replacement character U+FFFD. Read the screen of the outer server that runs
# the client.

PATH=/bin:/usr/bin
TERM=screen
LC_ALL=C.UTF-8
export PATH TERM LC_ALL

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
. ./regress-common.inc
INNER="$TEST_TMUX -Ltest -f/dev/null"
OUTER="$TEST_TMUX -Ltest2 -f/dev/null"

cleanup()
{
	stop_server $OUTER
	stop_server $INNER
}
trap cleanup 0 1 15

status=0

# run NAME BYTES WANT: open a popup whose title is tx, BYTES and y, and compare
# the title on the screen with WANT.
run()
{
	name=$1
	bytes=$2
	want=$3
	stop_server $OUTER
	stop_server $INNER
	$INNER new-session -d -x 80 -y 24 -s t cat || exit 1
	$INNER set-option -g status off || exit 1
	$OUTER new-session -d -x 80 -y 24 -s a \
	    "exec env TERM=xterm-256color $INNER -u attach-session -t t" || exit 1
	$OUTER set-option -g status off || exit 1
	i=0
	while [ -z "$($INNER list-clients -F '#{client_name}' 2>/dev/null)" ]; do
		i=$((i + 1))
		[ $i -lt 200 ] || { echo "$name: the client did not attach" >&2; exit 1; }
		sleep 0.05
	done
	sleep 0.3

	$INNER display-popup -T "tx${bytes}y" -w 30 -h 6 cat &
	title=
	i=0
	while [ -z "$title" ] && [ $i -lt 50 ]; do
		i=$((i + 1))
		sleep 0.2
		title=$($OUTER capture-pane -p -t a | grep -a '┌' | head -1 |
		    sed -n 's/.*─\(tx[^─]*\)─.*/\1/p')
	done
	[ "$title" = "$want" ] ||
		{ echo "$name: title '$title', want '$want'" >&2; status=1; }
	$INNER display-popup -C
	wait
}

b1=$(printf '\200')
b2=$(printf '\351')
run ascii a txay
run 200 "$b1" txy
run 351 "$b2" txy
exit $status
