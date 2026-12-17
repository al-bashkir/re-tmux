#!/bin/sh

# A line of the help of a tree mode has the value of the option
# tree-mode-border-style expanded in it. The text is drawn with its bytes: a
# byte that is not valid UTF-8 is dropped by the screen, as in tmux 3.8, and it
# does not become the replacement character U+FFFD. Here the value of the option
# is `fg=#{@c}` (a style with a format is not checked when it is set), and the
# user option @c ends the style early, so that its bytes are drawn as text.
# Read the screen of the outer server that runs the client.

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

# run NAME BYTES WANT: start the servers, with @c set to red], BYTES and [, open
# the help of choose-tree and compare the text between the key and the words of
# the first line of the help with WANT.
run()
{
	name=$1
	bytes=$2
	want=$3
	stop_server $OUTER
	stop_server $INNER
	$INNER new-session -d -x 100 -y 40 -s t cat || exit 1
	$INNER set-option -g status off || exit 1
	$INNER set-option -gw @c "red]x${bytes}y[" || exit 1
	$INNER set-option -gw tree-mode-border-style 'fg=#{@c}' || exit 1
	$OUTER new-session -d -x 100 -y 40 -s a \
	    "exec env TERM=xterm-256color $INNER -u attach-session -t t" || exit 1
	$OUTER set-option -g status off || exit 1
	i=0
	while [ -z "$($INNER list-clients -F '#{client_name}' 2>/dev/null)" ]; do
		i=$((i + 1))
		[ $i -lt 200 ] || { echo "$name: the client did not attach" >&2; exit 1; }
		sleep 0.05
	done
	sleep 0.5

	$INNER choose-tree -t t:0 || exit 1
	sleep 0.3
	$OUTER send-keys -t a F1
	got=
	i=0
	while [ -z "$got" ] && [ $i -lt 50 ]; do
		i=$((i + 1))
		sleep 0.2
		got=$($OUTER capture-pane -p -t a | grep -a 'Move cursor up' |
		    head -1 | sed -n 's/.*Up, k \(.*\) Move cursor up.*/\1/p')
	done
	[ "$got" = "$want" ] ||
		{ echo "$name: help '$got', want '$want'" >&2; status=1; }
	$INNER send-keys -t t:0 q
}

b1=$(printf '\200')
b2=$(printf '\351')
run ascii a 'xay[,acs]x'
run 200 "$b1" 'xy[,acs]x'
run 351 "$b2" 'xy[,acs]x'
exit $status
