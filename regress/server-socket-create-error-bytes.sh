#!/bin/sh

# The error text of a server that cannot make its socket ("error creating") shows the path with its
# bytes, also when they are not valid UTF-8 (here 0x80 and 0xe9), as in tmux 3.8: the text does not
# have %s-invalid-utf8 in place of the path. The server that a client starts gives the text to the
# client; the server of -D prints it.

PATH=/bin:/usr/bin
TERM=screen
LC_ALL=C.UTF-8
export PATH TERM LC_ALL

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
DIR=$(cd "$(mktemp -d)" && pwd -P) || exit 1
TMUX_TMPDIR="$DIR"
export TMUX_TMPDIR

cleanup()
{
	rm -rf "$DIR"
}
trap cleanup 0 1 15

fail()
{
	echo "$*" >&2
	exit 1
}

# check NAME BYTE: the directory of the socket is not there.
check()
{
	sock="$DIR/missing$2dir/sock"
	printf 'error creating %s (No such file or directory)\n' "$sock" >"$DIR/want"

	$TEST_TMUX -S "$sock" -f/dev/null new-session -d 'sleep 100' 2>"$DIR/err"
	[ $? -eq 1 ] || fail "$1: the client did not exit with 1"
	cmp -s "$DIR/want" "$DIR/err" || fail "$1: client: got '$(cat -v "$DIR/err")'"

	timeout 10 $TEST_TMUX -S "$sock" -f/dev/null -D 2>"$DIR/err"
	[ $? -eq 1 ] || fail "$1: the server did not exit with 1"
	cmp -s "$DIR/want" "$DIR/err" || fail "$1: server: got '$(cat -v "$DIR/err")'"
}

check ascii a
check 200 "$(printf '\200')"
check 351 "$(printf '\351')"
exit 0
