#!/bin/sh
# Fails on tmux 3.8 on purpose: tmux 3.8 closes descriptor 0 and replaces the socket on SIGUSR1.
# Socket activation by systemd. A server that starts with LISTEN_PID and LISTEN_FDS=1 uses the
# socket that it is given (descriptor 3): it does not make a socket of its own (the file of the
# socket stays the same), the path of the socket is the path of the server, and a client that
# connects is served. tmux 3.8 does this when it is built with libsystemd. The server is started
# as `tmux -D`, as in a systemd unit: LISTEN_PID is the pid of that process, so a server that forks
# does not see the socket. The first connection only wakes systemd-socket-activate and the server
# never serves it, so the first client is only a trigger, and its descriptors are files: a pipe
# would stay open for ever. Skipped when systemd-socket-activate is missing.
. ./regress-common.inc
PATH=/bin:/usr/bin
TERM=screen
[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
command -v systemd-socket-activate >/dev/null 2>&1 || {
	echo "systemd-socket-activate is not installed: skipped"
	exit 0
}
DIR=$(cd "$(mktemp -d)" && pwd -P) || exit 1
TMUX_TMPDIR="$DIR"
export TMUX_TMPDIR
TMUX="$TEST_TMUX -f/dev/null -S $DIR/sock"
ACT=
cleanup()
{
	[ -z "$ACT" ] || kill "$ACT" 2>/dev/null
	stop_server $TMUX
	rm -rf "$DIR"
}
trap cleanup 0 1 15
fail()
{
	echo "$*" >&2
	exit 1
}
# names: the names of the sessions, on one line (empty if the server does not answer in time).
names()
{
	timeout 5 $TMUX list-sessions -F '#{session_name}' >"$DIR/names" 2>/dev/null </dev/null
	tr '\n' ' ' <"$DIR/names"
}

echo "new-session -d -s a" >"$DIR/conf"
# systemd-socket-activate runs the command, with the socket on descriptor 3, at the first
# connection.
systemd-socket-activate -l "$DIR/sock" -- $TEST_TMUX -f"$DIR/conf" -S "$DIR/sock" -D \
	>"$DIR/activate.log" 2>&1 </dev/null &
ACT=$!
n=0
while [ ! -S "$DIR/sock" ]; do
	n=$((n + 1))
	[ $n -le 100 ] || fail "systemd-socket-activate made no socket"
	sleep 0.1
done
INODE=$(stat -c %i "$DIR/sock")

# The trigger. It ends by itself, or at the time limit.
timeout 2 $TMUX list-sessions >/dev/null 2>&1 </dev/null
n=0
while [ "$(names)" != "a " ]; do
	n=$((n + 1))
	[ $n -le 10 ] || fail "the activated server does not answer: $(cat "$DIR/activate.log")"
done
[ "$(stat -c %i "$DIR/sock")" = "$INODE" ] || fail "the server made a new socket"
timeout 10 $TMUX new-session -d -s b || fail "a client cannot use the activated socket"
[ "$(names)" = "a b " ] || fail "the sessions are not a and b: $(names)"
[ "$($TMUX display-message -p '#{socket_path}')" = "$DIR/sock" ] || fail "the socket path is wrong"

# The standard input of the server stays open.
SERVER=$($TMUX display-message -p '#{pid}')
[ "$(readlink "/proc/$SERVER/fd/0")" = /dev/null ] ||
	fail "the server closed its standard input: $(readlink "/proc/$SERVER/fd/0")"
# SIGUSR1 makes no new socket in place of the one of systemd.
kill -USR1 "$SERVER" || fail "no server"
sleep 1
[ "$(stat -c %i "$DIR/sock")" = "$INODE" ] || fail "SIGUSR1 made a new socket"
[ "$(names)" = "a b " ] || fail "the server does not answer after SIGUSR1: $(names)"
exit 0
