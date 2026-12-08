#!/bin/sh

# Fails on tmux 3.8 on purpose: retmux feature, tmux 3.8 has no set-agent-state command.
#
# set-agent-state gives a pane the state of an agent, for a program that tells
# it. The pane does not need the name of an agent. The output, the silence and
# the bells of the pane do not change a state that was reported, and "none"
# takes the state away.

PATH=/bin:/usr/bin
TERM=screen

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
TMUX="$TEST_TMUX -f/dev/null -Ltest"
. ./regress-common.inc

fail() { echo "$1"; stop_server $TMUX; exit 1; }

stop_server $TMUX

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

$TMUX new -d -x80 -y24 -s main cat || exit 1
$TMUX set -g status off || fail "set failed"
$TMUX neww sh || fail "neww failed"
[ "$(state %0)" = "" ] || fail "a new pane has a state"

# Each state can be set, also for a pane that is not an agent.
$TMUX set-agent-state -t%0 working || fail "set-agent-state working failed"
[ "$(state %0)" = "working" ] || fail "working: got '$(state %0)'"

# Output does not change a reported state, and neither does silence. Silence
# makes a guessed agent done after 3 s: this is the one place where the test
# waits for a time and not for a state, because it checks that nothing happens.
$TMUX send-keys -t%0 hello Enter
n=0
while [ "$($TMUX capture-pane -p -t%0 | grep -c hello)" -lt 2 ]; do
	n=$((n + 1))
	[ $n -le 300 ] || fail "cat wrote nothing"
	sleep 0.05
done
n=0
while [ $n -lt 40 ]; do
	[ "$(state %0)" = "working" ] || fail "the state changed to '$(state %0)'"
	n=$((n + 1))
	sleep 0.1
done

$TMUX set-agent-state -t%0 blocked || fail "set-agent-state blocked failed"
[ "$(state %0)" = "blocked" ] || fail "blocked: got '$(state %0)'"

# Nobody sees the window (no client), so done stays done.
$TMUX set-agent-state -t%0 done || fail "set-agent-state done failed"
[ "$(state %0)" = "done" ] || fail "done: got '$(state %0)'"

$TMUX set-agent-state -t%0 idle || fail "set-agent-state idle failed"
[ "$(state %0)" = "idle" ] || fail "idle: got '$(state %0)'"

$TMUX set-agent-state -t%0 none || fail "set-agent-state none failed"
[ "$(state %0)" = "" ] || fail "none: got '$(state %0)'"

# A word that is not a state is an error and changes nothing.
got=$($TMUX set-agent-state -t%0 bogus 2>&1)
[ $? -ne 0 ] || fail "bogus did not fail"
[ "$got" = "invalid agent state: bogus" ] || fail "bogus: got '$got'"
[ "$(state %0)" = "" ] || fail "bogus: got a state '$(state %0)'"

# Without -t the pane that runs the command is the target (as for any command
# of a client outside a session: the active pane of the window of $TMUX_PANE
# that is current in its session, so the window of %1 is current).
$TMUX send-keys -t%1 "$TEST_TMUX set-agent-state idle" Enter
wait_state %1 idle
[ "$(state %0)" = "" ] || fail "the other pane got the state '$(state %0)'"

stop_server $TMUX
exit 0
