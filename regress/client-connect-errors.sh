#!/bin/sh

# The client connects to the socket of the server. A path that is too long, and a socket that the
# user may not write to, are errors that the client prints ("error connecting to PATH (REASON)")
# also when it was to start the server. A socket that a killed server left is replaced by the
# server that a new client starts.

PATH=/bin:/usr/bin
TERM=screen
LC_ALL=C.UTF-8
export PATH TERM LC_ALL

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
DIR=$(cd "$(mktemp -d)" && pwd -P) || exit 1
TMUX=

cleanup()
{
	[ -n "$TMUX" ] && $TMUX kill-server 2>/dev/null
	chmod 700 "$DIR/s" 2>/dev/null
	rm -rf "$DIR"
}
trap cleanup 0 1 15

fail()
{
	echo "$*" >&2
	exit 1
}

# fails WHAT SOCKET COMMAND...: the command ends with status 1 and prints the error of a connect.
fails()
{
	what=$1
	sock=$2
	shift 2
	TMUX="$TEST_TMUX -S $sock -f/dev/null"
	$TMUX "$@" 2>"$DIR/err"
	[ $? -eq 1 ] || fail "$what: the status is not 1"
	printf 'error connecting to %s (%s)\n' "$sock" "$want" >"$DIR/want"
	cmp -s "$DIR/want" "$DIR/err" || fail "$what: got '$(cat -v "$DIR/err")'"
	TMUX=
}

# A path that does not fit in the address of a socket (108 bytes in all).
long=$(printf '%0100d' 0)
want="File name too long"
fails "too long" "$DIR/l$long" list-sessions
fails "too long, new-session" "$DIR/l$long" new-session -d 'sleep 100'

# A socket that the user may not use.
TMUX="$TEST_TMUX -S $DIR/s -f/dev/null"
$TMUX new-session -d 'sleep 100' || fail "new-session failed"
PID=$($TMUX display-message -p '#{pid}')
kill -9 "$PID" || fail "no kill"
n=0
while kill -0 "$PID" 2>/dev/null; do
	n=$((n + 1))
	[ $n -le 100 ] || fail "the server did not exit"
	sleep 0.1
done
[ -S "$DIR/s" ] || fail "no socket left"
chmod 000 "$DIR/s" || fail "chmod failed"
want="Permission denied"
fails "no permission" "$DIR/s" list-sessions
fails "no permission, new-session" "$DIR/s" new-session -d 'sleep 100'

# A socket that no server listens on is replaced when a client starts a server.
chmod 700 "$DIR/s" || fail "chmod back failed"
TMUX="$TEST_TMUX -S $DIR/s -f/dev/null"
$TMUX new-session -d 'sleep 100' || fail "new-session over the old socket failed"
$TMUX has-session || fail "no server over the old socket"
$TMUX kill-server
TMUX=
exit 0
