#!/bin/sh

# The client ignores the signal TSTP (the terminal stop). When the server suspends it
# (suspend-client), the client gives TSTP its default action and stops itself; when it gets the
# signal CONT, it ignores TSTP again and tells the server, which clears the flag "suspended". The
# state of the signal is read from /proc/PID/status.
#
# The client runs in a pane of another server, and its process group can be an orphan: then the
# kernel drops TSTP and the client does not stop. The test does not need it to stop.

. ./regress-common.inc

PATH=/bin:/usr/bin
TERM=screen

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
TMUX="$TEST_TMUX -f/dev/null -Ltest"
TMUX2="$TEST_TMUX -f/dev/null -Ltest2"

cleanup()
{
	[ -z "$CP" ] || kill -CONT "$CP" 2>/dev/null
	stop_server $TMUX2
	stop_server $TMUX
}
trap cleanup 0 1 15

fail()
{
	echo "$*" >&2
	exit 1
}

CP=
TSTP=$((0x80000))

# tstp_ignored: true if the client ignores TSTP.
tstp_ignored()
{
	ign=$(sed -n 's/^SigIgn:[[:space:]]*//p' "/proc/$CP/status")
	[ -n "$ign" ] && [ $((0x$ign & TSTP)) -ne 0 ]
}

# wait_for WHAT COMMAND...: wait (at most 10 s) until the command succeeds.
wait_for()
{
	what=$1
	shift
	n=0
	until "$@"; do
		n=$((n + 1))
		[ $n -gt 100 ] && fail "timeout: $what"
		sleep 0.1
	done
}

suspended() { [ "$($TMUX display-message -p -c "$C" '#{client_flags}' 2>/dev/null | grep -c suspended)" -eq 1 ]; }
not_suspended() { ! suspended; }
not_ignored() { ! tstp_ignored; }

[ -r /proc/self/status ] || { echo "no /proc, skipped"; exit 0; }

stop_server $TMUX2
stop_server $TMUX
$TMUX new-session -d -x80 -y24 'sleep 100' || fail "new-session failed"

# The client runs in a pane of another server.
$TMUX2 new-session -d -x80 -y24 "env TERM=xterm-256color $TMUX attach" || fail "outer new-session failed"
n=0
while [ -z "$($TMUX list-clients -F '#{client_name}')" ]; do
	n=$((n + 1))
	[ $n -gt 100 ] && fail "no client"
	sleep 0.1
done
C=$($TMUX list-clients -F '#{client_name}')
CP=$($TMUX list-clients -F '#{client_pid}')
[ -n "$CP" ] || fail "no client pid"

wait_for "the client ignores TSTP at the start" tstp_ignored

$TMUX suspend-client -t "$C" || fail "suspend-client failed"
wait_for "the server marks the client as suspended" suspended
wait_for "the client gives TSTP its default action" not_ignored

kill -CONT "$CP" || fail "kill -CONT failed"
wait_for "the client ignores TSTP again" tstp_ignored
wait_for "the server clears the flag suspended" not_suspended
exit 0
