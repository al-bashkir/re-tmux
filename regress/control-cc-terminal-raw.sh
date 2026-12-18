#!/bin/sh

# A client that attaches with -CC sets its terminal to a raw mode that keeps the line speed: no
# line editing, no echo, no signal characters, 8 bits and no parity, the output with the NL to CR NL
# change, the input with the CR to NL change and any character to restart the output, and a read
# that waits for 1 character with no time limit. The terminal is a pane of a second server, and the
# mode is read with "stty -a" while the client runs.

. ./regress-common.inc

PATH=/bin:/usr/bin
TERM=screen

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
TMUX="$TEST_TMUX -f/dev/null -Ltest"
TMUX2="$TEST_TMUX -f/dev/null -Ltest2"
DIR=$(mktemp -d) || exit 1
mkfifo "$DIR/go" || exit 1

cleanup()
{
	exec 4>&-
	stop_server $TMUX2
	stop_server $TMUX
	rm -rf "$DIR"
}
trap cleanup 0 1 15

fail()
{
	echo "$*" >&2
	exit 1
}

# wait_for COMMAND...: wait (at most 10 s) until the command succeeds.
wait_for()
{
	n=0
	until "$@"; do
		n=$((n + 1))
		[ $n -gt 100 ] && fail "timeout: $*"
		sleep 0.1
	done
}

has_client() { [ -n "$($TMUX list-clients -F x)" ]; }

stop_server $TMUX2
stop_server $TMUX
$TMUX new-session -d -x80 -y24 -s main 'sleep 100' || fail "new-session failed"

# The terminal waits for the fifo, so that the mode before the client is read first.
$TMUX2 new-session -d -x80 -y24 "read x <$DIR/go; stty -a >$DIR/before; $TMUX -CC attach; sleep 100" || fail "outer new-session failed"
exec 4<>"$DIR/go"
echo go >&4

wait_for has_client
tty=$($TMUX list-clients -F '#{client_tty}')
# The mode is set before the client sends its first message: wait for the change.
n=0
while :; do
	stty -a -F "$tty" >"$DIR/during" || fail "stty failed on $tty"
	cmp -s "$DIR/before" "$DIR/during" || break
	n=$((n + 1))
	[ $n -gt 100 ] && fail "the terminal mode did not change"
	sleep 0.1
done

# words FILE: the words of the lines of stty -a, one in a line, without the speed and the size.
words() { tr ';\n' '  ' <"$1" | tr -s ' ' '\n' | grep -v -e '^$'; }
words "$DIR/during" >"$DIR/words"

for w in -icanon -echo -isig -iexten -ixon -ixoff -inlcr -igncr -parenb -istrip -ignbrk -brkint \
	-ignpar -parmrk -inpck icrnl ixany opost onlcr cs8 cread hupcl; do
	grep -qx -e "$w" "$DIR/words" || fail "no '$w' in: $(tr '\n' ' ' <"$DIR/words")"
done
grep -qx -e 'min' "$DIR/words" && [ "$(sed -n 's/.*min = \([0-9]*\).*/\1/p' "$DIR/during")" = 1 ] ||
	fail "min is not 1: $(cat "$DIR/during")"
[ "$(sed -n 's/.*time = \([0-9]*\).*/\1/p' "$DIR/during")" = 0 ] ||
	fail "time is not 0: $(cat "$DIR/during")"

# The line speed is the one that the terminal had.
want=$(sed -n 's/^speed \([0-9]*\) baud.*/\1/p' "$DIR/before")
[ -n "$want" ] || fail "no speed before: $(cat "$DIR/before")"
[ "$(sed -n 's/^speed \([0-9]*\) baud.*/\1/p' "$DIR/during")" = "$want" ] ||
	fail "the speed is not $want: $(cat "$DIR/during")"
exit 0
