#!/bin/sh

# The title of the menu of a line in a tree mode (the name of the line, here a
# user option in customize-mode) is drawn with its bytes: a byte that is not
# valid UTF-8 is dropped by the screen, as in tmux 3.8, and it does not become
# the replacement character U+FFFD. The menu opens with the right button of the
# mouse. Read the screen of the outer server that runs the client.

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

# run NAME BYTES WANT: start the servers, with a user option whose name is @nx,
# BYTES and y, open the menu of its line and compare the title with WANT.
run()
{
	name=$1
	bytes=$2
	want=$3
	stop_server $OUTER
	stop_server $INNER
	$INNER new-session -d -x 100 -y 30 -s t cat || exit 1
	$INNER set-option -g status off || exit 1
	$INNER set-option -g mouse on || exit 1
	$INNER set-option -g "@nx${bytes}y" v || exit 1
	$OUTER new-session -d -x 100 -y 30 -s a \
	    "exec env TERM=xterm-256color $INNER -u attach-session -t t" || exit 1
	$OUTER set-option -g status off || exit 1
	i=0
	while [ -z "$($INNER list-clients -F '#{client_name}' 2>/dev/null)" ]; do
		i=$((i + 1))
		[ $i -lt 200 ] || { echo "$name: the client did not attach" >&2; exit 1; }
		sleep 0.05
	done
	sleep 0.5

	# Show only that option and expand the tree: its line is the third row.
	$INNER customize-mode -t t:0 -f '#{m:@nx*,#{option_name}}' || exit 1
	sleep 0.3
	$INNER send-keys -t t:0 M-+
	sleep 0.3
	# No button release: one in the same input closes the menu.
	$OUTER send-keys -t a -l "$(printf '\033[<2;12;3M')"
	got=
	i=0
	while [ -z "$got" ] && [ $i -lt 50 ]; do
		i=$((i + 1))
		sleep 0.2
		got=$($OUTER capture-pane -p -t a | grep -a '@nx' | grep -a '┌' |
		    head -1 | sed -n 's/.*\(@nx[^─]*\)─.*/\1/p')
	done
	[ "$got" = "$want" ] ||
		{ echo "$name: title '$got', want '$want'" >&2; status=1; }
	$INNER send-keys -t t:0 Escape q
}

b1=$(printf '\200')
b2=$(printf '\351')
run ascii a @nxay
run 200 "$b1" @nxy
run 351 "$b2" @nxy
exit $status
