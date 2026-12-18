#!/bin/sh

# The path of a pane in the info view of choose-tree is drawn with its bytes: a
# byte that is not valid UTF-8 is dropped by the screen, as in tmux 3.8, and it
# does not become the replacement character U+FFFD. Read the screen of the
# outer server that runs the client.

PATH=/bin:/usr/bin
TERM=screen
LC_ALL=C.UTF-8
export PATH TERM LC_ALL

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
. ./regress-common.inc
INNER="$TEST_TMUX -Ltest -f/dev/null"
OUTER="$TEST_TMUX -Ltest2 -f/dev/null"
DIR=$(mktemp -d) || exit 1

cleanup()
{
	stop_server $OUTER
	stop_server $INNER
	rm -rf "$DIR"
}
trap cleanup 0 1 15

status=0

# run NAME BYTES WANT: start the servers, with a pane that runs in a directory
# with the name p BYTES, and compare what is drawn for the path of the pane.
run()
{
	name=$1
	bytes=$2
	want=$3
	stop_server $OUTER
	stop_server $INNER
	mkdir "$DIR/p$bytes" || exit 1
	$INNER new-session -d -x 100 -y 40 -s t -c "$DIR/p$bytes" cat || exit 1
	$INNER set-option -g status off || exit 1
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

	# The info view of the last item (the pane).
	$INNER choose-tree -t t:0 || exit 1
	sleep 0.3
	for k in M-+ G i; do
		$INNER send-keys -t t:0 "$k"
		sleep 0.3
	done
	sleep 0.3
	got=$($OUTER capture-pane -p -t a | grep -a 'Path' | head -1 | cat -v |
	    sed -n 's/.*Path.*\/\(px[^ \/]*y\) .*/\1/p')
	[ "$got" = "p$want" ] || { echo "$name: info path '$got', want 'p$want'" >&2; status=1; }
	$INNER send-keys -t t:0 q
}

b1=$(printf 'x\200y')
b2=$(printf 'x\351y')
run ascii xay xay
run 200 "$b1" xy
run 351 "$b2" xy
exit $status
