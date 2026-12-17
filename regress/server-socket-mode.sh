#!/bin/sh
# The mode of the socket of the server. The server adds the x bit for each r bit while a session is
# attached (a control client attaches), and takes the x bits away when no session is attached any
# more. The server does not change the umask of its own process when it makes its socket (a command
# it runs sees the umask that it had at the start), also after SIGUSR1 made the socket again. The
# server checks the state of the sessions only when it changes: the new socket that SIGUSR1 makes
# while a client is attached keeps the mode that bind gave it, without the x bits.
. ./regress-common.inc
PATH=/bin:/usr/bin
TERM=screen
[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
DIR=$(cd "$(mktemp -d)" && pwd -P) || exit 1
TMUX_TMPDIR="$DIR"
export TMUX_TMPDIR
TMUX="$TEST_TMUX -f/dev/null -Ltest"
cleanup()
{
	exec 3>&-
	stop_server $TMUX
	rm -rf "$DIR"
}
trap cleanup 0 1 15
fail()
{
	echo "$*" >&2
	exit 1
}
# mode: the mode of the socket as an octal number.
mode()
{
	stat -c %a "$SOCK" 2>/dev/null
}
# wait_mode WANT: wait (at most 10 s) until the mode is WANT.
wait_mode()
{
	n=0
	while [ "$(mode)" != "$1" ]; do
		n=$((n + 1))
		[ $n -le 100 ] || fail "the mode is $(mode), want $1 ($2)"
		sleep 0.1
	done
}
# umask_of_server: the umask that a command of the server runs with.
umask_of_server()
{
	rm -f "$DIR/umask"
	$TMUX run-shell "umask >$DIR/umask" || fail "run-shell failed"
	cat "$DIR/umask"
}

stop_server $TMUX
(umask 022 && $TMUX new-session -d -s keep 'sleep 100') || fail "new-session failed"
SOCK=$($TMUX display-message -p '#{socket_path}')
[ -S "$SOCK" ] || fail "no socket"
BASE=$(mode)
# The x bit is not set for any user while no client is attached.
[ $((0$BASE & 0111)) -eq 0 ] || fail "the mode $BASE has an x bit before a client is attached"
[ $((0$BASE & 0400)) -ne 0 ] || fail "the owner cannot read the socket: $BASE"
ATTACHED=$(printf '%o' $((0$BASE | ((0$BASE & 0444) >> 2))))
[ "$(umask_of_server)" = "0022" ] || fail "the umask of the server is not the one at the start"

# A control client attaches: the x bits come.
mkfifo "$DIR/in" || fail "mkfifo failed"
$TMUX -C attach -t keep <"$DIR/in" >"$DIR/out" 2>&1 &
CLIENT=$!
exec 3>"$DIR/in"
wait_mode "$ATTACHED" "a client is attached"
# It detaches: the x bits go.
exec 3>&-
wait $CLIENT
wait_mode "$BASE" "no client is attached"

# SIGUSR1 makes the socket again: a new file, with the mode of a new socket, and the same umask.
PID=$($TMUX display-message -p '#{pid}')
INODE=$(stat -c %i "$SOCK")
kill -USR1 "$PID" || fail "kill failed"
n=0
while [ "$(stat -c %i "$SOCK" 2>/dev/null)" = "$INODE" ]; do
	n=$((n + 1))
	[ $n -le 100 ] || fail "SIGUSR1 did not make a new socket"
	sleep 0.1
done
wait_mode "$BASE" "a new socket"
[ "$($TMUX display-message -p '#{pid}')" = "$PID" ] || fail "the server changed"
[ "$(umask_of_server)" = "0022" ] || fail "the umask of the server changed after SIGUSR1"

# A client is attached when SIGUSR1 comes: the new socket has no x bits.
$TMUX -C attach -t keep <"$DIR/in" >"$DIR/out" 2>&1 &
CLIENT=$!
exec 3>"$DIR/in"
wait_mode "$ATTACHED" "a client is attached again"
INODE=$(stat -c %i "$SOCK")
kill -USR1 "$PID" || fail "kill failed"
n=0
while [ "$(stat -c %i "$SOCK" 2>/dev/null)" = "$INODE" ]; do
	n=$((n + 1))
	[ $n -le 100 ] || fail "SIGUSR1 did not make a new socket"
	sleep 0.1
done
wait_mode "$BASE" "a new socket while a client is attached"
$TMUX display-message -p ok >"$DIR/ok" 2>&1 || fail "no answer on the new socket"
exec 3>&-
wait $CLIENT
exit 0
