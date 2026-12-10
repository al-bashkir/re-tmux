#!/bin/sh

# A child process that tmux starts (pane, run-shell, if-shell, pipe-pane, popup, and the command of
# detach-client -E in the client) has only the file descriptors 0, 1 and 2 when its program runs.
# The child runs ls, which has the directory of its own descriptors open as number 3, so a list of
# "0 1 2 3" is the clean one. Any other number is a descriptor that leaked from the server or the
# client.

. ./regress-common.inc

PATH=/bin:/usr/bin
TERM=screen

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
TMUX="$TEST_TMUX -f/dev/null -Ltest"
TMUX2="$TEST_TMUX -f/dev/null -Ltest2"
DIR=$(mktemp -d) || exit 1

cleanup()
{
	stop_server $TMUX2
	stop_server $TMUX
	rm -rf "$DIR"
}
trap cleanup 0 1 15

fail()
{
	echo "$*" >&2
	exit 1
}

# wait_file FILE: wait (at most 10 s) until ls has written FILE.
wait_file()
{
	n=0
	while [ ! -s "$1" ]; do
		n=$((n + 1))
		[ $n -gt 100 ] && fail "no output in $1"
		sleep 0.1
	done
}

# check NAME: the descriptors that the child NAME listed.
check()
{
	wait_file "$DIR/$1"
	got=$(tr '\n' ' ' <"$DIR/$1")
	[ "$got" = "0 1 2 3 " ] || fail "$1: descriptors '$got', want '0 1 2 3 '"
}

LS="exec ls /proc/self/fd"

stop_server $TMUX2
stop_server $TMUX
$TMUX new-session -d -x80 -y24 'sleep 100' || fail "new-session failed"

$TMUX new-window -d "$LS >$DIR/pane" || fail "new-window failed"
check pane

$TMUX run-shell "$LS >$DIR/run" || fail "run-shell failed"
check run

$TMUX if-shell "$LS >$DIR/if" 'display-message ok' || fail "if-shell failed"
check if

$TMUX pipe-pane -t 0 "$LS >$DIR/pipe" || fail "pipe-pane failed"
check pipe

# The popup and detach-client -E need a client: it runs in a pane of another server.
$TMUX2 new-session -d -x80 -y24 "env TERM=xterm-256color $TMUX attach" || fail "outer new-session failed"
n=0
while [ -z "$($TMUX list-clients -F '#{client_name}')" ]; do
	n=$((n + 1))
	[ $n -gt 100 ] && fail "no client"
	sleep 0.1
done
C=$($TMUX list-clients -F '#{client_name}')

# display-popup waits for the popup to close, so run it in the background.
$TMUX display-popup -c "$C" -E "$LS >$DIR/popup" &
check popup

$TMUX detach-client -t "$C" -E "$LS >$DIR/detach" || fail "detach-client failed"
check detach

exit 0
