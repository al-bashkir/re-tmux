#!/bin/sh

# The server keeps the descriptors of a client from its identify messages until the client is lost,
# and it closes them where tmux does. The number of open descriptors of the server (the list in
# /proc) is the pin:
# - a client with no terminal: only its socket stays, the two descriptors of stdin and stdout are
#   closed at once;
# - a control client with pipes: the socket and both descriptors stay;
# - a client with -CC and a client with a terminal: the socket and one descriptor stay (the output
#   descriptor is closed at the start);
# - when the client ends, every one of them is closed, also after detach-client;
# - kill-server ends a client that is attached.
# The terminals are panes of a second server.

. ./regress-common.inc

PATH=/bin:/usr/bin
TERM=screen

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
TMUX="$TEST_TMUX -f/dev/null -Ltest"
TMUX2="$TEST_TMUX -f/dev/null -Ltest2"
DIR=$(mktemp -d) || exit 1
mkfifo "$DIR/in" || exit 1

cleanup()
{
	exec 7>&-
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

# wait_for COMMAND...: wait (at most 10 s) until the command succeeds.
wait_for()
{
	n=0
	until "$@"; do
		n=$((n + 1))
		[ $n -gt 100 ] && fail "timeout: $*"
		sleep 0.1
	done
}

# fds: the number of open descriptors of the server.
fds()
{
	n=$(ls /proc/$PID/fd 2>/dev/null | wc -l)
	echo $((n))
}

# wait_fds N WHAT: wait (at most 10 s) until the server has N descriptors.
wait_fds()
{
	n=0
	while [ "$(fds)" -ne "$1" ]; do
		n=$((n + 1))
		[ $n -gt 100 ] && fail "$2: the server has $(fds) descriptors, want $1"
		sleep 0.1
	done
}

has_client() { [ -n "$($TMUX list-clients -F x)" ]; }
server_gone() { ! kill -0 "$PID" 2>/dev/null; }

stop_server $TMUX2
stop_server $TMUX
$TMUX new-session -d -x80 -y24 -s main 'sleep 100' || fail "new-session failed"
PID=$($TMUX display-message -p '#{pid}')
BASE=$(fds)

# A client with no terminal waits for a signal.
$TMUX wait-for chan &
wait_fds $((BASE + 1)) "client with no terminal"
$TMUX wait-for -S chan || fail "wait-for -S failed"
wait
wait_fds $BASE "client with no terminal ended"

# A control client with a pipe in and a file out.
$TMUX -C attach <"$DIR/in" >"$DIR/out" 2>&1 &
exec 7>"$DIR/in"
wait_fds $((BASE + 3)) "control client"
exec 7>&-
wait
wait_fds $BASE "control client ended"

# A client with -CC: an empty line ends it.
$TMUX2 new-session -d -x80 -y24 "$TMUX -CC attach; sleep 100" || fail "outer new-session failed"
wait_fds $((BASE + 2)) "client with -CC"
$TMUX2 send-keys -t 0 Enter || fail "send-keys failed"
wait_fds $BASE "client with -CC ended"
stop_server $TMUX2

# A client with a terminal, detached.
$TMUX2 new-session -d -x80 -y24 "env TERM=xterm-256color $TMUX attach; : >$DIR/detached; sleep 100" || fail "outer new-session failed"
wait_for has_client
wait_fds $((BASE + 2)) "client with a terminal"
$TMUX detach-client -t "$($TMUX list-clients -F '#{client_name}')" || fail "detach-client failed"
wait_for test -e "$DIR/detached"
wait_fds $BASE "client with a terminal detached"
stop_server $TMUX2

# kill-server ends a client with a terminal, and the server exits.
$TMUX2 new-session -d -x80 -y24 "env TERM=xterm-256color $TMUX attach; : >$DIR/killed; sleep 100" || fail "outer new-session failed"
wait_for has_client
wait_fds $((BASE + 2)) "client with a terminal"
$TMUX kill-server || fail "kill-server failed"
wait_for test -e "$DIR/killed"
wait_for server_gone

exit 0
