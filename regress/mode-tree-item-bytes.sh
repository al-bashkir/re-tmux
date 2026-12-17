#!/bin/sh

# The text of an item of a tree mode (choose-tree -F, choose-client -F) is drawn
# with its bytes: a byte that is not valid UTF-8 is dropped by the screen, as in
# tmux 3.8, and it does not become the replacement character U+FFFD. Capture the
# bytes that a real attached client gets (an outer server copies the pane output
# to a file).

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

# t NAME LETTER COMMAND...: run the command (it opens a tree mode whose items
# have the text LETTER, then x, then the bytes of @bad, then y) and compare the
# text that is drawn with LETTER, x, the bytes that 3.8 draws, y. Escape closes
# the mode.
t()
{
	name=$1
	letter=$2
	want=$3
	shift 3
	settle
	: >"$DIR/log"
	"$@" || fail "$name: the command failed"
	settle
	got=$(cat -v "$DIR/log" | tr '\n' '|' | grep -a -o "${letter}x[^xy|]\{0,9\}y" | head -1)
	$INNER send-keys -t t:0 q
	[ "$got" = "${letter}x${want}y" ] || fail "$name: drew '$got', want '${letter}x${want}y'"
}

b1=$(printf 'x\200y')
b2=$(printf 'x\351y')
$INNER set-option -g @bad xay || exit 1
t tree-ascii n a $INNER choose-tree -t t:0 -N -F 'n#{@bad}'
t client-ascii c a $INNER choose-client -t t:0 -N -F 'c#{@bad}'
$INNER set-option -g @bad "$b1" || exit 1
t tree-200 n '' $INNER choose-tree -t t:0 -N -F 'n#{@bad}'
t client-200 c '' $INNER choose-client -t t:0 -N -F 'c#{@bad}'
$INNER set-option -g @bad "$b2" || exit 1
t tree-351 n '' $INNER choose-tree -t t:0 -N -F 'n#{@bad}'
t client-351 c '' $INNER choose-client -t t:0 -N -F 'c#{@bad}'
exit 0
