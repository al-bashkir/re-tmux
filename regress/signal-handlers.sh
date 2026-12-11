#!/bin/sh

# The signals that the server and a client process catch (a handler is set) and ignore. Both
# catch INT, HUP, CHLD, CONT, TERM, USR1, USR2 and WINCH, and ignore QUIT, PIPE, TSTP, TTIN and
# TTOU. Only the bits of these 13 signals are compared: the shell that starts the test can ignore
# others, and a runtime can catch others.

. ./regress-common.inc

PATH=/bin:/usr/bin
TERM=screen

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
TMUX="$TEST_TMUX -f/dev/null -Ltest"
DIR=$(mktemp -d) || exit 1
WAITER=

cleanup()
{
	[ -z "$WAITER" ] || kill $WAITER 2>/dev/null
	stop_server $TMUX
	rm -rf "$DIR"
}
trap cleanup 0 1 15

fail()
{
	echo "$*" >&2
	exit 1
}

# The bits of INT HUP CHLD CONT TERM USR1 USR2 WINCH (caught) and of PIPE TSTP TTIN TTOU QUIT
# (ignored).
CAUGHT=$((0x8034A03))
IGNORED=$((0x381004))

# check NAME PID: wait (at most 10 s) until the process has caught the 8 signals, then compare
# the caught and the ignored signals.
check()
{
	n=0
	while :; do
		cgt=$(sed -n 's/^SigCgt:[[:space:]]*//p' "/proc/$2/status")
		[ -n "$cgt" ] && [ $((0x$cgt & CAUGHT)) -eq $CAUGHT ] && break
		n=$((n + 1))
		[ $n -gt 100 ] && fail "$1: the signals are not caught (SigCgt $cgt)"
		sleep 0.1
	done
	ign=$(sed -n 's/^SigIgn:[[:space:]]*//p' "/proc/$2/status")
	cgt=$((0x$cgt & (CAUGHT | IGNORED)))
	ign=$((0x$ign & (CAUGHT | IGNORED)))
	[ $cgt -eq $CAUGHT ] || fail "$1: caught $(printf '%x' $cgt), want $(printf '%x' $CAUGHT)"
	[ $ign -eq $IGNORED ] || fail "$1: ignored $(printf '%x' $ign), want $(printf '%x' $IGNORED)"
}

[ -r /proc/self/status ] || { echo "no /proc, skipped"; exit 0; }

stop_server $TMUX
$TMUX new-session -d -x80 -y24 'sleep 100' || fail "new-session failed"
check server "$($TMUX display-message -p '#{pid}')"

# A client process that waits for the server.
$TMUX wait-for never &
WAITER=$!
check client $WAITER
exit 0
