#!/bin/sh

# split-window -I reads the standard input of the client. When the pane goes
# away while the input still comes, the server cancels the read: the client
# ends with status 1 and the server stays. When the client goes away while it
# reads, the server stays and the pane stays.

PATH=/bin:/usr/bin
TERM=screen
LC_ALL=C.UTF-8
export LC_ALL

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
OUT=$(mktemp -d) || exit 1
TMUX_TMPDIR="$OUT"
export TMUX_TMPDIR
TMUX="$TEST_TMUX -Ltest -f/dev/null"

fail()
{
	echo "$*" >&2
	$TMUX kill-server 2>/dev/null || true
	rm -rf "$OUT"
	exit 1
}

cleanup()
{
	$TMUX kill-server 2>/dev/null || true
	rm -rf "$OUT"
}
trap cleanup EXIT

# panes N: wait until the session has N panes.
panes()
{
	i=0
	while [ $i -lt 100 ]; do
		[ "$($TMUX list-panes -F x | wc -l | tr -d ' ')" = "$1" ] && return 0
		i=$((i + 1))
		sleep 0.1
	done
	fail "the session does not get $1 panes: $($TMUX list-panes -F x | wc -l)"
}

# slow: print a line every 0.1 s, up to 10 s.
slow()
{
	i=0
	while [ $i -lt 100 ]; do
		echo line
		sleep 0.1
		i=$((i + 1))
	done
}

$TMUX new-session -d -s s -x 80 -y 24 sleep 100 || fail "new-session failed"

# The pane goes away while the input comes.
slow 2>/dev/null | $TMUX split-window -I -d >"$OUT/out" 2>&1 &
pid=$!
panes 2
$TMUX kill-pane -t s:.1 || fail "kill-pane failed"
wait "$pid"
status=$?
[ "$status" = 1 ] || fail "the client of the killed pane ends with status $status, want 1"
$TMUX has-session -t s || fail "the server does not work after the cancel of a read"
panes 1

# The client goes away while it reads.
slow 2>/dev/null | $TMUX split-window -I -d >"$OUT/out" 2>&1 &
pid=$!
panes 2
kill "$pid" 2>/dev/null
wait "$pid" 2>/dev/null
$TMUX has-session -t s || fail "the server does not work after a client was killed in a read"
panes 2

exit 0
