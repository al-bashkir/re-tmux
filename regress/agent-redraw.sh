#!/bin/sh

# Fails on tmux 3.8 on purpose: retmux feature, tmux 3.8 has no agents. In retmux, output with no
# sign of work (a clock, a countdown, a redraw after focus-out) does not make an agent working.
#
# The state of an agent that retmux guesses comes from signs on the screen: text such as "esc to
# interrupt" at the bottom of the pane, and not from the output. An agent that writes output with
# no sign stays idle, and the hook @agent-done does not run. When a sign is shown the agent works,
# and when the sign goes away it is done, with one @agent-done.

PATH=/bin:/usr/bin
TERM=screen

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
TMUX="$TEST_TMUX -f/dev/null -Ltest"
. ./regress-common.inc

D=$(mktemp -d) || exit 1
ln -s /bin/cat "$D/claude" || exit 1

cleanup() {
	stop_server $TMUX
	rm -f "$D/claude"
	rmdir "$D"
}
fail() { echo "$1"; cleanup; exit 1; }

# state PANE: the value of pane_agent_state.
state() { $TMUX display -p -t"$1" '#{pane_agent_state}'; }

# wait_state PANE STATE: wait (at most about 15 s) until the pane has the state.
wait_state() {
	n=0
	while [ "$(state "$1")" != "$2" ]; do
		n=$((n + 1))
		[ $n -le 300 ] || fail "pane $1 has state '$(state "$1")', not '$2'"
		sleep 0.05
	done
}

# done_count: how many times the hook @agent-done ran (one x for each).
done_count() { $TMUX show -gv @done | tr -cd x | wc -c | tr -d " "; }

stop_server $TMUX

# No client is attached, so no pane is seen: a done agent gives a notice.
$TMUX new -d -x80 -y24 -s main cat || { cleanup; exit 1; }
$TMUX set -g status off || fail "set failed"
$TMUX set -g @done '' || fail "set failed"
$TMUX set-hook -g @agent-done 'set -gF @done "#{@done}x"' || fail "set-hook failed"
$TMUX neww -d "$D/claude" || fail "neww failed"

# The first output shows that the pane is an agent. It starts idle.
$TMUX send-keys -t%1 hello Enter
n=0
while [ -z "$(state %1)" ]; do
	n=$((n + 1))
	[ $n -le 300 ] || fail "the pane did not become an agent"
	sleep 0.05
done
[ "$(state %1)" = "idle" ] || fail "output made the state '$(state %1)', not 'idle'"

# More output with no sign: the state stays idle. This is the one place where the test waits for
# a time and not for a state, because it checks that nothing happens: the old guess made the agent
# working at once, and done after 3 s.
n=0
while [ $n -lt 40 ]; do
	$TMUX send-keys -t%1 hello Enter
	[ "$(state %1)" = "idle" ] || fail "output made the state '$(state %1)', not 'idle'"
	n=$((n + 1))
	sleep 0.1
done
[ "$(done_count)" = 0 ] || fail "the hook @agent-done ran for output with no sign"

# A sign of work makes the agent work.
$TMUX send-keys -t%1 'esc to interrupt' Enter
wait_state %1 working

# The sign goes away: the agent is done, and the hook runs once.
$TMUX send-keys -R -t%1
wait_state %1 done
n=0
while [ "$(done_count)" = 0 ]; do
	n=$((n + 1))
	[ $n -le 300 ] || fail "the hook @agent-done did not run"
	sleep 0.05
done
[ "$(done_count)" = 1 ] || fail "the hook @agent-done ran $(done_count) times"

# It does not run again (a wait of a few ticks, as this checks that nothing happens).
sleep 2.5
[ "$(done_count)" = 1 ] || fail "the hook @agent-done ran again"
[ "$(state %1)" = "done" ] || fail "the state changed to '$(state %1)'"

cleanup
exit 0
