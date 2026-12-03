#!/bin/sh

# The format pane_output_generation counts how often the output of a pane was
# parsed: it is 0 for a pane with no output and grows by one for each new block
# of output (tmux b402687fcd "Add a generation counter to pane output").

PATH=/bin:/usr/bin
TERM=screen

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
TMUX="$TEST_TMUX -f/dev/null -Ltest"
$TMUX kill-server 2>/dev/null

fail() { echo "$1"; $TMUX kill-server 2>/dev/null; exit 1; }

gen() { $TMUX display-message -p -t s '#{pane_output_generation}'; }

# wait_gen N: wait until the counter is N.
wait_gen() {
	i=0
	while [ $i -lt 50 ]; do
		[ "$(gen)" = "$1" ] && return 0
		sleep 0.1
		i=$((i + 1))
	done
	fail "counter is '$(gen)', expected '$1'"
}

$TMUX new -d -s s -x20 -y5 'cat' || exit 1
sleep 0.5
[ "$(gen)" = 0 ] || fail "pane with no output: got '$(gen)', expected 0"

$TMUX send-keys -t s a || exit 1
wait_gen 1
sleep 0.5
[ "$(gen)" = 1 ] || fail "idle pane: got '$(gen)', expected 1"

$TMUX send-keys -t s b || exit 1
wait_gen 2

$TMUX kill-server 2>/dev/null
exit 0
