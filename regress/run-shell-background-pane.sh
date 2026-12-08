#!/bin/sh

# run-shell -b with no -t and no client that is attached: the output and the
# "'cmd' returned N" text go to the active pane of the best session (the one
# with the newest activity), in view mode. If the pane of -t is gone when the
# command ends (its session was killed while the command waited), the output
# goes to the same place, and the server goes on.

PATH=/bin:/usr/bin
TERM=screen
LC_ALL=C.UTF-8
export LC_ALL

. ./regress-common.inc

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

# mode PANE: whether the pane is in a mode.
mode() { $TMUX display-message -p -t "$1" '#{pane_in_mode}:#{pane_mode}'; }

# inview PANE LINES WANT: wait (at most 5 s) until the pane is in view mode and
# its first LINES lines are WANT (the lines joined with |).
inview()
{
	n=0
	while :; do
		got=$($TMUX capture-pane -p -M -t "$1" | head -n "$2" | paste -s -d '|' -)
		[ "$(mode "$1")" = "1:view-mode" ] && [ "$got" = "$3" ] && return 0
		n=$((n + 1))
		[ $n -le 50 ] || fail "pane $1: mode '$(mode "$1")', text '$got', want '$3'"
		sleep 0.1
	done
}

$TMUX new-session -d -s a -x 80 -y 24 cat || fail "new-session a failed"
$TMUX new-session -d -s b -x 80 -y 24 cat || fail "new-session b failed"
$TMUX split-window -d -t b: cat || fail "split-window failed"
$TMUX set -g status off || fail "set status failed"

# No -t: the active pane of the best session, which is b.
$TMUX run-shell -b 'echo hello; exit 2' || fail "run-shell -b failed"
inview b:0.0 2 "hello|'echo hello; exit 2' returned 2"
[ "$(mode b:0.1)" = "0:" ] || fail "the other pane of b is in a mode"
[ "$(mode a:0.0)" = "0:" ] || fail "the pane of a is in a mode"
$TMUX send-keys -t b:0.0 -X cancel || fail "cancel failed"

# The pane of -t is gone: the output goes to the same pane, and the server
# goes on.
$TMUX new-session -d -s c -x 80 -y 24 cat || fail "new-session c failed"
$TMUX run-shell -b -d 1 -t c: 'echo gone' || fail "run-shell -b -d -t failed"
$TMUX kill-session -t c || fail "kill-session failed"
inview b:0.0 1 gone
[ "$($TMUX display-message -p -t a '#{session_name}')" = a ] || fail "the server is not well"

exit 0
