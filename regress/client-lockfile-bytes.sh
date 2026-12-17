#!/bin/sh

# A client that starts a server takes the lock of the file "SOCKET.lock" first, also when the
# path of the socket has bytes that are not valid UTF-8 (here 0x80 and 0xe9), as in tmux 3.8: it
# waits while another process holds the lock, and it does not lock a file with another name
# (%s-invalid-utf8.lock).

PATH=/bin:/usr/bin
TERM=screen
LC_ALL=C.UTF-8
export PATH TERM LC_ALL

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
DIR=$(cd "$(mktemp -d)" && pwd -P) || exit 1
mkdir "$DIR/cwd" || exit 1
cd "$DIR/cwd" || exit 1
TMUX=

cleanup()
{
	touch "$DIR/release"
	[ -n "$TMUX" ] && $TMUX kill-server 2>/dev/null
	rm -rf "$DIR"
}
trap cleanup 0 1 15

fail()
{
	echo "$*" >&2
	exit 1
}

# check NAME BYTE: hold the lock file of the socket, start a server, and see that the client
# waits until the lock is free.
check()
{
	sock="$DIR/s$2y"
	TMUX="$TEST_TMUX -S $sock -f/dev/null"
	rm -f "$DIR/release"

	flock "$sock.lock" sh -c "while [ ! -e '$DIR/release' ]; do sleep 0.1; done" &
	n=0
	while [ ! -e "$sock.lock" ]; do
		n=$((n + 1))
		[ $n -le 100 ] || fail "$1: no lock file"
		sleep 0.1
	done
	# The lock is taken when the file is there: flock opens the file, then locks it.
	sleep 0.3

	$TMUX new-session -d 'sleep 100' &
	client=$!
	n=0
	while [ $n -lt 15 ]; do
		[ ! -S "$sock" ] || fail "$1: the server started while the lock was held"
		n=$((n + 1))
		sleep 0.1
	done

	touch "$DIR/release"
	wait "$client" || fail "$1: new-session failed"
	$TMUX has-session || fail "$1: no server after the lock was free"
	$TMUX kill-server
	[ -z "$(ls "$DIR/cwd")" ] || fail "$1: files in the directory of the client: $(ls "$DIR/cwd")"
	TMUX=
}

check ascii a
check 200 "$(printf '\200')"
check 351 "$(printf '\351')"
exit 0
