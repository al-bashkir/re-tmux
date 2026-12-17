#!/bin/sh

# list-keys shows the note and the table of a key byte for byte, also when they
# have bytes that are not valid UTF-8 (here 0x80): the formats key_note and
# key_table, the notes of -N, the errors for a table and for a key, and the line
# that -1 puts in the status line of the client (it is in the log of the server).
# This is as in tmux 3.8.

PATH=/bin:/usr/bin
TERM=screen
LC_ALL=C.UTF-8
export LC_ALL

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
TMUX="$TEST_TMUX -f/dev/null -Ltest"
TMUX2="$TEST_TMUX -f/dev/null -Ltest2"
$TMUX kill-server 2>/dev/null
$TMUX2 kill-server 2>/dev/null

fail()
{
	echo "$1"
	$TMUX kill-server 2>/dev/null
	$TMUX2 kill-server 2>/dev/null
	exit 1
}

$TMUX new -d -x80 -y24 -s a 'sleep 100' || exit 1

bad=$(printf 'x\200y')

$TMUX bind -T "t$bad" -N "n$bad" a display-message "c$bad" || fail "bind"

out=$($TMUX list-keys -T "t$bad" -F '#{key_note}|#{key_table}|#{key_command}' 2>&1)
[ "$out" = "n$bad|t$bad|display-message c"'x\200y' ] ||
	fail "-F: '$(printf %s "$out" | od -c | head -3)'"

out=$($TMUX list-keys -N -T "t$bad" 2>&1)
[ "$out" = "C-b a n$bad" ] ||
	fail "-N: '$(printf %s "$out" | od -c | head -3)'"

# The errors for a table and for a key show their bytes.
out=$($TMUX list-keys -T "n$bad" 2>&1)
[ "$out" = "table n$bad doesn't exist" ] ||
	fail "table: '$(printf %s "$out" | od -c | head -3)'"
out=$($TMUX list-keys "C-$bad" 2>&1)
[ "$out" = "invalid key: C-$bad" ] ||
	fail "key: '$(printf %s "$out" | od -c | head -3)'"

# -1 puts the key in the status line of the client.
$TMUX2 new-session -d -x 80 -y 24 -s o "env TERM=screen LC_ALL=C.UTF-8 $TEST_TMUX -f/dev/null -Ltest attach-session -t a" ||
	fail "outer"
n=0
while [ "$($TMUX list-clients 2>/dev/null | wc -l)" -ne 1 ]; do
	n=$((n + 1))
	[ $n -lt 100 ] || fail "no client"
	sleep 0.1
done
$TMUX list-keys -1 -T "t$bad" a >/dev/null 2>&1 || fail "list-keys -1"
# The message is in the log of the server with its bytes. (The status line of the
# client draws the byte in another way on retmux: not pinned here.)
want="message: bind-key  -T t$bad a display-message c"'x\200y'
n=0
while ! $TMUX show-messages 2>&1 | LC_ALL=C grep -a -F -q -- "$want"; do
	n=$((n + 1))
	[ $n -lt 50 ] || fail "log: '$($TMUX show-messages 2>&1 | LC_ALL=C grep -a 'message: bind' | od -c | head -4)'"
	sleep 0.1
done

$TMUX display -p ok >/dev/null 2>&1 || fail "the server exited"
$TMUX2 kill-server 2>/dev/null
$TMUX kill-server 2>/dev/null
exit 0
