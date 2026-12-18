#!/bin/sh

# A pane that is paused for a control client (refresh-client -A %N:pause) while
# output is queued for it that the client has not read: the pane goes on making
# output, and the client ignores it. The offsets of the client in the buffer of
# the pane are then behind the start of the buffer, which the server cut after
# the other users of the buffer. The server must go on, and after continue the
# client gets only the new output.
#
# The terminal that does not read is a pipe that nothing reads until a file
# exists.

PATH=/bin:/usr/bin
TERM=screen
LC_ALL=C.UTF-8
export LC_ALL

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
DIR=$(mktemp -d) || exit 1
TMUX_TMPDIR="$DIR"
export TMUX_TMPDIR
TMUX="$TEST_TMUX -Ltest -f/dev/null"
OUT=$DIR/out
GO=$DIR/go
IN=$DIR/in

cleanup()
{
	exec 3>&- 2>/dev/null
	: >"$GO"
	$TMUX kill-server 2>/dev/null
	rm -rf "$DIR"
}
trap cleanup EXIT

fail()
{
	echo "$*" >&2
	exit 1
}

# wait_for TEXT: wait (at most 20 s) until a line of the output has TEXT.
wait_for()
{
	n=0
	until grep -q -- "$1" "$OUT" 2>/dev/null; do
		n=$((n + 1))
		[ $n -le 200 ] || fail "missing '$1': $(tail -c 300 "$OUT" | cut -c1-200 | cat -v)"
		sleep 0.1
	done
}

$TMUX new-session -d -s t -x 80 -y 24 \
	'yes xxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxx | head -c 1500000; exec cat' ||
	fail "new-session failed"
pane=$($TMUX display-message -p -t t '#{pane_id}')
mkfifo "$IN"
exec 3<>"$IN"
: >"$OUT"
$TMUX -C attach-session -t t <"$IN" 2>&1 |
	(
		n=0
		while [ ! -f "$GO" ] && [ $n -lt 600 ]; do
			sleep 0.1
			n=$((n + 1))
		done
		cat >"$OUT"
	) &
n=0
until $TMUX list-clients -F x 2>/dev/null | grep -q x; do
	n=$((n + 1))
	[ $n -le 100 ] || fail "no control client"
	sleep 0.1
done
client=$($TMUX list-clients -F '#{client_name}' | head -1)

# The flood fills the pipe, and what is left is queued for the client.
sleep 1
$TMUX refresh-client -t "$client" -A "$pane:pause" || fail "pause"
sleep 0.5
for text in one two three; do
	$TMUX send-keys -t "$pane" "$text" Enter
	sleep 0.5
	$TMUX has-session -t t || fail "the server has gone after $text"
done

# The client reads now.
: >"$GO"
wait_for "^%pause $pane\$"
$TMUX refresh-client -t "$client" -A "$pane:continue" || fail "continue"
wait_for "^%continue $pane\$"
$TMUX send-keys -t "$pane" later Enter
wait_for "^%output $pane later"
if grep -q '^%output [^ ]* \(one\|two\|three\)' "$OUT"; then
	fail "output of the paused pane: $(grep -m2 '^%output [^ ]* \(one\|two\|three\)' "$OUT" | cut -c1-100)"
fi

$TMUX has-session -t t || fail "the server has gone"
exit 0
