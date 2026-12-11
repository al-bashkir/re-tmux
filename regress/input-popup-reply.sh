#!/bin/sh

# The parser of a popup answers a terminal query of its program: the reply
# (here the primary device attributes, CSI c) goes to the job of the popup, and
# the program reads it from its input. Read the screen of the outer server that
# runs the client.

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

stop_server $OUTER
stop_server $INNER
$INNER new-session -d -x 80 -y 24 -s t cat || fail "new-session failed"
$INNER set-option -g status off || fail "set-option failed"
$OUTER new-session -d -x 80 -y 24 -s a \
	"exec env TERM=xterm-256color $INNER -u attach-session -t t" ||
	fail "outer new-session failed"
$OUTER set-option -g status off || fail "outer set-option failed"
i=0
while [ -z "$($INNER list-clients -F '#{client_name}' 2>/dev/null)" ]; do
	i=$((i + 1))
	[ $i -lt 200 ] || fail "the client did not attach"
	sleep 0.05
done
sleep 0.3

# The program asks (CSI c) and writes the first 4 bytes that it reads to a file (the rest of the
# reply depends on the build: it lists the sixel graphics if they are built in).
$INNER display-popup -w 40 -h 8 \
	"stty raw -echo; printf '\\033[c'; dd bs=1 count=4 of=$DIR/out 2>/dev/null; sleep 60" &

want=$(printf '\033[?1')
i=0
while [ "$(cat "$DIR/out" 2>/dev/null)" != "$want" ]; do
	i=$((i + 1))
	[ $i -lt 100 ] || fail "the reply is '$(od -An -c "$DIR/out" 2>&1)'"
	sleep 0.2
done

$INNER display-popup -C
wait
exit 0
