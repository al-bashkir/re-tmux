#!/bin/sh

# A job that stops itself (SIGSTOP) gets a SIGCONT from the server, and goes on:
# the job of a popup has a pty, so it is a process group leader and the signal
# reaches it. The popup is found by the text that the job writes on the screen
# of the outer server after it has been stopped.

PATH=/bin:/usr/bin
TERM=screen
LC_ALL=C.UTF-8
export LC_ALL

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
OUT=$(mktemp -d) || exit 1
TMUX_TMPDIR="$OUT"
export TMUX_TMPDIR
TMUX="$TEST_TMUX -Ltest -f/dev/null"
TMUX2="${OUTER_TMUX:-$TEST_TMUX} -Ltest2 -f/dev/null"

cleanup()
{
	$TMUX2 kill-server 2>/dev/null || true
	$TMUX kill-server 2>/dev/null || true
	rm -rf "$OUT"
}
trap cleanup EXIT

fail()
{
	echo "$*" >&2
	exit 1
}

$TMUX new-session -d -s s -x 40 -y 10 sleep 100 || fail "new-session failed"
$TMUX set -g status off || fail "set failed"
$TMUX2 new-session -d -x 40 -y 10 "env TERM=xterm-256color $TMUX attach; sleep 100" ||
	fail "outer new-session failed"
n=0
until [ "$($TMUX list-clients 2>/dev/null | wc -l)" -eq 1 ]; do
	n=$((n + 1))
	[ $n -le 50 ] || fail "the client did not attach"
	sleep 0.1
done
C=$($TMUX list-clients -F '#{client_name}')

# wait_screen TEXT: wait until TEXT is on the screen of the outer server.
wait_screen()
{
	n=0
	until $TMUX2 capture-pane -p | grep -q "$1"; do
		n=$((n + 1))
		[ $n -le 50 ] || fail "'$1' is not on the screen"
		sleep 0.1
	done
}

$TMUX display-popup -c "$C" -E 'kill -STOP $$; echo resumed; sleep 100' >/dev/null 2>&1 &
wait_screen resumed
$TMUX display-popup -c "$C" -C >/dev/null 2>&1
wait

exit 0
