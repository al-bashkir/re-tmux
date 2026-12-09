#!/bin/sh

# The command that a tree mode runs for an item can fail. The error message
# that the client gets keeps the bytes of the command: the command name has the
# byte \200, and the message in the log of the server names it as it is.

PATH=/bin:/usr/bin
TERM=screen
LC_ALL=C.UTF-8
export LC_ALL

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
OUT=$(mktemp -d) || exit 1
TMUX_TMPDIR="$OUT"
export TMUX_TMPDIR
TMUX="$TEST_TMUX -Ltest -f/dev/null"
TMUX2="${OUTER_TMUX:-$TEST_TMUX} -Ltest2 -f/dev/null"

fail()
{
	echo "$*" >&2
	$TMUX2 kill-server 2>/dev/null || true
	$TMUX kill-server 2>/dev/null || true
	rm -rf "$OUT"
	exit 1
}

cleanup()
{
	$TMUX2 kill-server 2>/dev/null || true
	$TMUX kill-server 2>/dev/null || true
	rm -rf "$OUT"
}
trap cleanup EXIT

$TMUX new-session -d -s a -x 80 -y 24 -n a1 cat || fail "new-session failed"
$TMUX set -g status off || fail "set status failed"
$TMUX2 new-session -d -x 80 -y 24 "env TERM=xterm-256color $TMUX attach -t a" ||
	fail "outer new-session failed"
n=0
until [ "$($TMUX list-clients 2>/dev/null | wc -l)" -eq 1 ]; do
	n=$((n + 1))
	[ $n -le 50 ] || fail "the client did not attach"
	sleep 0.1
done
OUTER=$($TMUX2 list-panes -F '#{pane_id}' | head -n 1)
[ -n "$OUTER" ] || fail "no outer pane"

# lastmessage: the last message of the status line in the message log (the log has
# the bytes of the message; the screen drops a byte that is not UTF-8), in hex.
lastmessage()
{
	$TMUX show-messages | grep -a 'message: ' | tail -n 1 | sed -e 's/^.*message: //' | od -An -v -tx1 | tr -d ' \n'
}

# message WANT: wait (at most 5 s) until the last message is WANT (in hex).
message()
{
	n=0
	while [ "$(lastmessage)" != "$1" ]; do
		n=$((n + 1))
		[ $n -le 50 ] || fail "the last message is '$(lastmessage)', want '$1'"
		sleep 0.1
	done
}

$TMUX choose-tree -N -t a:0 "$(printf 'nosuchx\200ycmd')" || fail "choose-tree failed"
sleep 0.3
$TMUX2 send-keys -t "$OUTER" Enter || fail "send-keys failed"
want=$(printf 'Unknown command: nosuchx\200ycmd\n' | od -An -v -tx1 | tr -d " \n")
message "$want"
