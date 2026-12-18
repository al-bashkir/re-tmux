#!/bin/sh

# When the terminal of an attached client goes away (here: its pane is killed,
# so the pty closes), the server reads end of file or an error from the
# terminal and loses the client. The server stays up and keeps its session,
# and a new client can attach.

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

# clients WANT: wait (at most 5 s) until the inner server has WANT clients.
clients()
{
	n=0
	until [ "$($TMUX list-clients 2>/dev/null | wc -l | tr -d ' ')" = "$1" ]; do
		n=$((n + 1))
		[ $n -le 50 ] || fail "want $1 clients, have $($TMUX list-clients 2>&1)"
		sleep 0.1
	done
}

$TMUX new-session -d -s s1 -x 80 -y 24 "sleep 100" || fail "new-session failed"

for i in 1 2; do
	$TMUX2 new-session -d -s o$i -x 80 -y 24 \
		"env TERM=xterm-256color $TMUX attach -t s1; sleep 100" ||
		fail "outer new-session $i failed"
	clients $i
done

# Kill the terminal of the first client: one client is left, and the server
# still answers.
$TMUX2 kill-session -t o1 || fail "kill-session o1 failed"
clients 1
$TMUX has-session -t s1 || fail "session s1 is gone"

# The same for the last client: the session stays with no client.
$TMUX2 kill-session -t o2 || fail "kill-session o2 failed"
clients 0
$TMUX has-session -t s1 || fail "session s1 is gone"

# A new client can attach.
$TMUX2 new-session -d -s o3 -x 80 -y 24 \
	"env TERM=xterm-256color $TMUX attach -t s1; sleep 100" ||
	fail "outer new-session 3 failed"
clients 1

exit 0
