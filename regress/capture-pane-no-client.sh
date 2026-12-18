#!/bin/sh

# Fails on tmux 3.8 on purpose: tmux 3.8 dereferences a null client in capture-pane -p with no client and the server crashes.
# A command of a config file has no client. capture-pane -p there gives an
# error and the server stays alive. Without -p the buffer is set as always.

PATH=/bin:/usr/bin
TERM=screen
export TERM

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
OUT=$(mktemp -d) || exit 1
TMUX_TMPDIR="$OUT"
export TMUX_TMPDIR
TMUX="$TEST_TMUX -Ltest"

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

cat >"$OUT/conf" <<'EOF'
new-session -d -x 20 -y 3 -s s sleep 100
capture-pane -p -t s:0
capture-pane -b kept -t s:0
EOF

$TMUX -f"$OUT/conf" start-server || fail "start-server failed"

# The server must be alive and have the session.
n=0
until $TMUX has-session -t s 2>/dev/null; do
	n=$((n + 1))
	[ $n -le 50 ] || fail "the server stopped on capture-pane -p with no client"
	sleep 0.1
done

# The command after the error in the file ran: the file goes on after an error.
$TMUX show-buffer -b kept >/dev/null 2>&1 || fail "the buffer of the next command is not there"

exit 0
