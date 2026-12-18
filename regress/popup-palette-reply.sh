#!/bin/sh

# The parser of a popup keeps the palette of the popup: the program of the popup
# sets the entry 200 of the palette with OSC 4, and a query (OSC 4 with ?) for
# the entry 200 is answered from the palette, before OSC 104 resets the entry.
# The program reads the first reply from its input.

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

# The program sets the entry, queries it (28 bytes), resets it and queries it
# again, and writes the first 28 bytes that it reads to a file.
$INNER display-popup -w 40 -h 8 \
	"stty raw -echo; printf '\\033]4;200;rgb:10/20/30\\033\\\\\\033]4;200;?\\033\\\\\\033]104;200\\033\\\\\\033]4;200;?\\033\\\\'; dd bs=1 count=28 of=$DIR/out 2>/dev/null; sleep 60" &

want=$(printf '\033]4;200;rgb:1010/2020/3030\033\\')
i=0
while [ "$(cat "$DIR/out" 2>/dev/null)" != "$want" ]; do
	i=$((i + 1))
	[ $i -lt 100 ] || fail "the reply is '$(od -An -c "$DIR/out" 2>&1)'"
	sleep 0.2
done

$INNER display-popup -C
wait
exit 0
