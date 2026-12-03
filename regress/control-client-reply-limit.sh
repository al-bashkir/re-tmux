#!/bin/sh

# The command replies buffered for a control client that does not read are
# bounded (64 MB). The client is told to exit with "too far behind" and drops
# when it is past the limit, instead of the server holding every reply.
#
# The terminal of the client is a fifo whose read end is held open but never
# read. About 100 MB of replies are asked for by show-buffer.

PATH=/bin:/usr/bin
TERM=screen

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
TMUX="$TEST_TMUX -Ltest$$"
$TMUX kill-server 2>/dev/null

DIR=$(mktemp -d)
FIFO=$DIR/fifo
mkfifo "$FIFO" || exit 1

cleanup() {
	$TMUX kill-server 2>/dev/null
	exec 8<&- 9>&- 2>/dev/null
	rm -rf "$DIR"
}
trap cleanup 0 1 15

$TMUX -f/dev/null new -d -x 80 -y 24 -s rt || exit 1

# A buffer of 1 MB in lines of 100 characters.
yes 0123456789012345678901234567890123456789012345678901234567890123456789012345678901234567890123456789 |
	head -c 1048576 >"$DIR/big" || exit 1
$TMUX load-buffer -b big "$DIR/big" || exit 1

# The control client reads commands from a fifo; its output goes down the fifo
# that is never read.
mkfifo "$DIR/in" || exit 1
$TMUX -f/dev/null -C attach -t rt <"$DIR/in" >"$FIFO" 2>&1 &
exec 9>"$DIR/in"
exec 8<"$FIFO"

n=0
while [ $n -lt 50 ]; do
	$TMUX lsc -F '#{client_name}' 2>/dev/null | grep -q . && break
	sleep 0.1
	n=$((n + 1))
done
$TMUX lsc -F '#{client_name}' 2>/dev/null | grep -q . ||
	{ echo "control client did not attach"; exit 1; }

# Ask for the buffer 100 times.
i=0
while [ $i -lt 100 ]; do
	echo "show-buffer -b big" >&9
	i=$((i + 1))
done

# The client has to be gone: it was told to exit when its replies passed the
# limit and it never read them, so it is dropped after the exit timeout (10
# seconds) at the latest.
n=0
while [ $n -lt 100 ]; do
	$TMUX lsc -F '#{client_name}' 2>/dev/null | grep -q . || exit 0
	sleep 0.2
	n=$((n + 1))
done

echo "control client with 100 MB of unread replies was not dropped"
exit 1
