#!/bin/sh

# display-panes -k kills its pane when the mode ends. Another mode that
# replaces panes mode is not the end of it: the pane stays, in the new mode,
# and the commands that go on with the pane (copy-mode, the output of
# run-shell) work on a pane that is there. The server runs with freed memory
# filled, so a use of a killed pane shows. Fails on tmux 3.8 on purpose: C kills
# the pane when the new mode replaces panes mode, then uses the freed pane, and
# the server stops.

PATH=/bin:/usr/bin
TERM=screen

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
TMP=$(mktemp -d) || exit 1
TMUX_TMPDIR="$TMP"
export TMUX_TMPDIR
TMUX="$TEST_TMUX -LtestA$$ -f/dev/null"

cleanup()
{
	$TMUX kill-server 2>/dev/null
	rm -rf "$TMP"
}
trap cleanup EXIT

fail()
{
	echo "$1" >&2
	exit 1
}

wait_format()
{
	i=0
	while [ "$i" -lt 50 ]; do
		got=$($TMUX display-message -p -t "$1" "$2" 2>/dev/null)
		[ "$got" = "$3" ] && return 0
		sleep 0.2
		i=$((i + 1))
	done
	fail "$1: expected '$3' for $2, got '$got'"
}

MALLOC_PERTURB_=85 $TMUX new-session -d -s m -x 80 -y 24 'cat' || exit 1
$TMUX split-window -t m:0 'cat' || exit 1
p0=$($TMUX display-message -p -t m:0.0 '#{pane_id}')
p1=$($TMUX display-message -p -t m:0.1 '#{pane_id}')

# copy-mode after display-panes -k in one command line.
$TMUX display-panes -k -d 0 -t "$p1" \; copy-mode -t "$p1" ||
	fail "display-panes -k then copy-mode failed"
wait_format "$p1" '#{pane_mode}' 'copy-mode'
$TMUX list-panes -t m:0 -F '#{pane_id}' | grep -q -x "$p1" ||
	fail "the pane was killed when copy-mode replaced panes mode"
$TMUX send-keys -t "$p1" -X cancel || fail "cancel failed"
wait_format "$p1" '#{pane_in_mode}' 0
$TMUX list-panes -t m:0 -F '#{pane_id}' | grep -q -x "$p1" ||
	fail "the pane was killed when copy-mode ended"

# The output of run-shell goes to the pane in view mode.
$TMUX display-panes -k -d 0 -t "$p0" \; run-shell -t "$p0" 'echo hi' ||
	fail "display-panes -k then run-shell failed"
wait_format "$p0" '#{pane_mode}' 'view-mode'
$TMUX list-panes -t m:0 -F '#{pane_id}' | grep -q -x "$p0" ||
	fail "the pane was killed when view mode replaced panes mode"
$TMUX send-keys -t "$p0" -X cancel || fail "cancel view mode failed"
wait_format "$p0" '#{pane_in_mode}' 0
$TMUX list-panes -t m:0 -F '#{pane_id}' | grep -q -x "$p0" ||
	fail "the pane was killed when view mode ended"

# The pane is killed when the mode itself ends.
$TMUX display-panes -k -d 0 -t "$p1" || fail "display-panes -k failed"
wait_format "$p1" '#{pane_mode}' 'panes-mode'
$TMUX send-keys -t "$p1" -X cancel 2>/dev/null
$TMUX list-sessions >/dev/null || fail "the server is gone"

exit 0
