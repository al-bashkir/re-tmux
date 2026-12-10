#!/bin/sh

# Two parts of the input parser that need no client:
# 1. The reply of the pane to the XTSMGRAPHICS queries (CSI ? Pi ; Pa ; Pv S): item 1 (colour
#    registers) with action 1 gives 1024 registers, item 2 and item 3 (the sixel and the regis
#    geometry) give the status 3 (failure).
# 2. The ground timer: a string that has no end (OSC with no BEL or ST) holds the parser for 5
#    seconds. After that the parser is at the ground state again, the string is lost and the text
#    that follows shows on the screen.

. ./regress-common.inc

PATH=/bin:/usr/bin
TERM=screen

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
TMUX="$TEST_TMUX -f/dev/null -Ltest"
DIR=$(mktemp -d) || exit 1
mkfifo "$DIR/fifo" || exit 1

cleanup()
{
	exec 3>&-
	stop_server $TMUX
	rm -rf "$DIR"
}
trap cleanup 0 1 15

fail()
{
	echo "$*" >&2
	exit 1
}

stop_server $TMUX

# The pane makes the queries and writes what it reads to a file.
$TMUX new-session -d -x80 -y24 -s main \
	"stty raw -echo; printf '\\033[?1;1;0S\\033[?2;1;0S\\033[?3;1;0S'; exec cat >$DIR/out" ||
	fail "new-session failed"
want=$(printf '\033[?1;0;1024S\033[?2;3;0S\033[?3;3;0S')
n=0
while [ "$(cat "$DIR/out" 2>/dev/null)" != "$want" ]; do
	n=$((n + 1))
	[ $n -gt 100 ] && fail "the replies are '$(od -An -c "$DIR/out" 2>&1)'"
	sleep 0.1
done

# A pane that reads a fifo: the test controls its bytes.
$TMUX new-window -d -n timer "cat $DIR/fifo" || fail "new-window failed"
exec 3<>"$DIR/fifo"
t0=$(date +%s)
printf '\033]2;lost' >&3
n=0
until $TMUX capture-pane -p -t timer | grep -q C; do
	printf 'C' >&3
	n=$((n + 1))
	[ $n -gt 75 ] && fail "the text did not show after the timer"
	sleep 0.2
done
t1=$(date +%s)
[ $((t1 - t0)) -ge 4 ] || fail "the text showed after $((t1 - t0)) s, the timer is 5 s"
case $($TMUX display-message -p -t timer '#{pane_title}') in
lost*) fail "the title of the lost string was set" ;;
esac
exit 0
