#!/bin/sh

# The error texts of a client that cannot connect ("no server running on" and "error connecting
# to") show the path of the socket with its bytes, also when they are not valid UTF-8 (here 0x80
# and 0xe9), as in tmux 3.8: the text does not have %s-invalid-utf8 in place of the path.

PATH=/bin:/usr/bin
TERM=screen
LC_ALL=C.UTF-8
export PATH TERM LC_ALL

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
DIR=$(cd "$(mktemp -d)" && pwd -P) || exit 1
PID=

cleanup()
{
	[ -n "$PID" ] && kill -9 "$PID" 2>/dev/null
	rm -rf "$DIR"
}
trap cleanup 0 1 15

fail()
{
	echo "$*" >&2
	exit 1
}

# check NAME BYTE: a socket that is not there, and a socket that no server listens on.
check()
{
	sock="$DIR/s$2y"
	TMUX="$TEST_TMUX -S $sock -f/dev/null"

	$TMUX list-sessions 2>"$DIR/err" && fail "$1: list-sessions worked"
	printf 'error connecting to %s (No such file or directory)\n' "$sock" >"$DIR/want"
	cmp -s "$DIR/want" "$DIR/err" || fail "$1: got '$(cat -v "$DIR/err")'"

	# A server that is killed leaves its socket.
	$TMUX new-session -d 'sleep 100' || fail "$1: new-session failed"
	PID=$($TMUX display-message -p '#{pid}')
	kill -9 "$PID" || fail "$1: no kill"
	n=0
	while kill -0 "$PID" 2>/dev/null; do
		n=$((n + 1))
		[ $n -le 100 ] || fail "$1: the server did not exit"
		sleep 0.1
	done
	PID=
	$TMUX list-sessions 2>"$DIR/err" && fail "$1: list-sessions worked, with no server"
	printf 'no server running on %s\n' "$sock" >"$DIR/want"
	cmp -s "$DIR/want" "$DIR/err" || fail "$1: got '$(cat -v "$DIR/err")'"
	rm -f "$sock"
}

check ascii a
check 200 "$(printf '\200')"
check 351 "$(printf '\351')"
exit 0
