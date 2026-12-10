#!/bin/sh

# The position line of copy mode (copy-mode-position-format) keeps the bytes of
# the text that its format gives: a byte that is not valid UTF-8 is not drawn
# (as it is in any text that is drawn), and the text around it is. Capture the
# bytes that a real attached client gets: the client runs in a pane of an
# outer server, which copies the pane output to a file.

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
$INNER new-session -d -x 80 -y 24 -s t 'printf "line1\nline2\n"; cat' || exit 1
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

# t NAME WANT TEXT: set the user option @bad to TEXT, enter copy mode with a
# position format that shows it, and compare the text between P and Q on the
# first line with WANT. The mode ends again after the check.
t()
{
	name=$1
	want=$2
	$INNER set-option -g @bad "$3" || fail "$name: set-option failed"
	$INNER set-option -w copy-mode-position-format 'P#{@bad}Q' || fail "$name: set-option failed"
	settle
	: >"$DIR/log"
	$INNER copy-mode -t t:0 || fail "$name: copy-mode failed"
	settle
	got=$(cat -v "$DIR/log" | tr '\n' '|' | grep -a -o 'P[^^|]*' | head -1)
	$INNER send-keys -t t:0 -X cancel || fail "$name: cancel failed"
	[ "$got" = "$want" ] || fail "$name: drew '$got', want '$want'"
}

# 0x80 is not a start of a character: it is not drawn. 0xe9 starts a character
# of three bytes: it is not drawn, and it takes the next byte with it if that
# byte is not a continuation.
t ascii 'PxayQ' xay
t 200 'PxyQ' "$(printf 'x\200y')"
t 351 'PxyQ' "$(printf 'x\351y')"
exit 0
