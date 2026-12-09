#!/bin/sh

# The keys x and X of choose-tree that open no prompt (X with no tagged item,
# and x when the item has no target) still draw the tree and redraw the pane, as
# in tmux 3.8. Capture the bytes that a real attached client gets (an outer
# server copies the pane output to a file): after X, the client must get a
# redraw.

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

fail()
{
	echo "$*" >&2
	exit 1
}

# settle: wait until the size of the capture has not changed for 0.4 s (at
# most 10 s).
settle()
{
	last=-1
	same=0
	i=0
	while [ $same -lt 4 ] && [ $i -lt 100 ]; do
		size=$(wc -c <"$DIR/log")
		if [ "$size" = "$last" ]; then same=$((same + 1)); else same=0; fi
		last=$size
		i=$((i + 1))
		sleep 0.1
	done
}

stop_server $OUTER
stop_server $INNER
$INNER new-session -d -x 80 -y 24 -s t cat || exit 1
$INNER set-option -g status off || exit 1
: >"$DIR/log"
$OUTER new-session -d -x 80 -y 24 -s a \
    "while [ ! -e '$DIR/go' ]; do sleep 0.01; done; exec env TERM=xterm-256color $INNER -u attach-session -t t" || exit 1
$OUTER set-option -g status off || exit 1
$OUTER pipe-pane -o -t a "cat >>'$DIR/log'" || exit 1
touch "$DIR/go"
i=0
while [ -z "$($INNER list-clients -F '#{client_name}' 2>/dev/null)" ]; do
	i=$((i + 1))
	[ $i -lt 200 ] || fail "the client did not attach"
	sleep 0.05
done

# The tree is open and drawn.
settle
$INNER choose-tree -t t:0 -N || fail "choose-tree failed"
settle
[ "$($INNER display-message -p -t t:0 '#{pane_in_mode}')" = 1 ] ||
	fail "the tree is not open"

# X with no tagged item opens no prompt: the pane is redrawn.
: >"$DIR/log"
$OUTER send-keys -t a X
settle
[ -s "$DIR/log" ] || fail "X with no tagged item: no redraw"
[ "$($INNER display-message -p -t t:0 '#{pane_in_mode}')" = 1 ] ||
	fail "X closed the tree"

$INNER send-keys -t t:0 q
exit 0
