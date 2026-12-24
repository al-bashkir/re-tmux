#!/bin/sh
# Fails on tmux 3.8 on purpose: 3.8 sends no space for the cell at the cursor.

# The format #{prompt_input} gives the bytes of the input of the prompt: a byte
# that is not valid UTF-8 is not changed to the replacement character. Capture
# the bytes that a real attached client gets (an outer server copies the pane
# output to a file) with a message-format that shows the input first.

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
client=$($INNER list-clients -F '#{client_name}')

# t NAME WANT COMMAND...: run the command (it opens a prompt on the client)
# and compare the text that is drawn on the last line (the cursor goes to the
# line 24, then the text comes) with WANT. C-c closes the prompt.
t()
{
	name=$1
	want=$2
	shift 2
	settle
	: >"$DIR/log"
	"$@" || fail "$name: the command failed"
	settle
	got=$(cat -v "$DIR/log" | tr '\n' '|' | grep -a -o '\[24d[^|]*' | head -1 | sed 's/\^\[.*//')
	$INNER send-keys -K -c "$client" C-c || fail "$name: no C-c"
	# Then comes the space at the cursor.
	want="$want "
	[ "$got" = "[24d$want" ] || fail "$name: drew '$got', want '[24d$want'"
}

$INNER set-option -g message-format '[#{prompt_input}]#{message}' || exit 1
b1=$(printf '\200')
b2=$(printf '\351')
t pi-ascii '[ixay]q: ixay' $INNER command-prompt -b -t "$client" -I "ixay" -p "q:" "display-message x"
t pi-200 '[ixy]q: ixM-^@y' $INNER command-prompt -b -t "$client" -I "ix${b1}y" -p "q:" "display-message x"
t pi-351 '[ixy]qixM-iy' $INNER command-prompt -b -t "$client" -I "ix${b2}y" -p "q:" "display-message x"
exit 0
