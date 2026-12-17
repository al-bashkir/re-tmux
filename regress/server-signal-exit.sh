#!/bin/sh
# SIGTERM and SIGINT make the server close its sessions and tell its clients to exit: a control
# client gets "%exit" and ends, and the server process ends.
. ./regress-common.inc
PATH=/bin:/usr/bin
TERM=screen
[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
DIR=$(cd "$(mktemp -d)" && pwd -P) || exit 1
TMUX_TMPDIR="$DIR"
export TMUX_TMPDIR
TMUX="$TEST_TMUX -f/dev/null -Ltest"
SP=
cleanup()
{
	exec 3>&-
	[ -z "$SP" ] || kill -9 "$SP" 2>/dev/null
	stop_server $TMUX
	rm -rf "$DIR"
}
trap cleanup 0 1 15
fail()
{
	echo "$*" >&2
	exit 1
}

# check SIGNAL: the server gets the signal while a control client is attached to a session.
check()
{
	rm -f "$DIR/out" "$DIR/in"
	stop_server $TMUX
	$TMUX new-session -d -s one 'sleep 100' || fail "$1: new-session failed"
	$TMUX new-session -d -s two 'sleep 100' || fail "$1: new-session two failed"
	SP=$($TMUX display-message -p '#{pid}')
	[ -n "$SP" ] || fail "$1: no pid"
	mkfifo "$DIR/in" || fail "mkfifo failed"
	$TMUX -C attach -t one <"$DIR/in" >"$DIR/out" 2>&1 &
	CLIENT=$!
	exec 3>"$DIR/in"
	n=0
	until [ "$($TMUX list-clients | wc -l)" -eq 1 ]; do
		n=$((n + 1))
		[ $n -le 100 ] || fail "$1: the client did not attach"
		sleep 0.1
	done
	kill -$1 "$SP" || fail "$1: kill failed"
	n=0
	while kill -0 "$SP" 2>/dev/null; do
		n=$((n + 1))
		[ $n -le 100 ] || fail "$1: the server did not exit"
		sleep 0.1
	done
	SP=
	exec 3>&-
	wait $CLIENT
	grep -q '^%exit' "$DIR/out" || fail "$1: no %exit in '$(cat "$DIR/out")'"
}
check TERM
check INT
exit 0
