#!/bin/sh

# The server sets its own umask when it makes its socket, so the mode does not depend on the umask
# of the client that starts it: a socket of a label (-L) has the mode 660 (the group can use it),
# and a socket of a path (-S) has the mode 600. The umask of the process is the one that it had at
# the start, after the socket is made. A socket that is there before is replaced.

PATH=/bin:/usr/bin
TERM=screen
export PATH TERM

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
. ./regress-common.inc
DIR=$(cd "$(mktemp -d)" && pwd -P) || exit 1
TMUX_TMPDIR="$DIR"
export TMUX_TMPDIR

cleanup()
{
	stop_server $TMUX
	rm -rf "$DIR"
}
trap cleanup 0 1 15

fail()
{
	echo "$*" >&2
	exit 1
}

# check NAME UMASK WANT SOCKET FLAG...: start a server with the umask and the flags of the socket,
# and compare the mode of the socket and the umask that a command of the server has.
check()
{
	name=$1 mask=$2 want=$3 sock=$4
	shift 4
	TMUX="$TEST_TMUX -f/dev/null $*"
	stop_server $TMUX
	rm -f "$DIR/umask"
	(umask "$mask" && $TMUX new-session -d -s t 'sleep 100') || fail "$name: new-session failed"
	[ -S "$sock" ] || fail "$name: no socket $sock"
	got=$(stat -c %a "$sock")
	[ "$got" = "$want" ] || fail "$name: umask $mask: mode $got, want $want"
	$TMUX run-shell "umask >$DIR/umask" || fail "$name: run-shell failed"
	got=$(cat "$DIR/umask")
	[ "$got" = "$mask" ] || fail "$name: the umask of the server is $got, want $mask"
}

for mask in 0022 0077 0000; do
	# The socket of a label is in the directory of TMUX_TMPDIR: its path comes from the server.
	TMUX="$TEST_TMUX -f/dev/null -Ltest"
	stop_server $TMUX
	(umask "$mask" && $TMUX new-session -d -s t 'sleep 100') || fail "label: new-session failed"
	sock=$($TMUX display-message -p '#{socket_path}')
	got=$(stat -c %a "$sock")
	[ "$got" = 660 ] || fail "label: umask $mask: mode $got, want 660"
	rm -f "$DIR/umask"
	$TMUX run-shell "umask >$DIR/umask" || fail "label: run-shell failed"
	[ "$(cat "$DIR/umask")" = "$mask" ] || fail "label: umask $mask: the umask of the server is $(cat "$DIR/umask")"
	stop_server $TMUX

	check path "$mask" 600 "$DIR/s" -S"$DIR/s"
done

# A socket file that is there before (the server before it has died) is replaced.
TMUX="$TEST_TMUX -f/dev/null -S$DIR/old"
: >"$DIR/old"
$TMUX new-session -d -s t 'sleep 100' || fail "old file: new-session failed"
[ -S "$DIR/old" ] || fail "old file: not a socket"
stop_server $TMUX
exit 0
