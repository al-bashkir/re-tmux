#!/bin/sh

# Fails on tmux 3.8 on purpose: retmux feature, tmux 3.8 has no pane_agent_state format.
#
# A pane whose foreground process has the name of an agent gets a state in
# pane_agent_state: working while it shows a sign of work (text such as "esc
# to interrupt" at the bottom of the screen), done when the sign goes away and
# nobody saw the pane, blocked after a bell, idle when it does nothing, or
# when the sign goes away and the pane is seen. Output alone changes no state.
# Other panes keep an empty value.

PATH=/bin:/usr/bin
TERM=screen

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
TMUX="$TEST_TMUX -f/dev/null -Ltest"
TMUX2="${OUTER_TMUX:-$TEST_TMUX} -f/dev/null -Ltest2"
. ./regress-common.inc

D=$(mktemp -d) || exit 1
ln -s /bin/cat "$D/claude" || exit 1

cleanup() {
	stop_server $TMUX2
	stop_server $TMUX
	rm -f "$D/claude"
	rmdir "$D"
}
fail() { echo "$1"; cleanup; exit 1; }

stop_server $TMUX2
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

$TMUX new -d -x80 -y24 -s main "$D/claude" || { cleanup; exit 1; }
$TMUX set -g status off || fail "set failed"
$TMUX neww -d cat || fail "neww failed"
[ "$(state %0)" = "" ] || fail "an agent pane that wrote nothing has a state"

# Output alone does not change the state: the first output shows the agent, and it is idle.
$TMUX send-keys -t%0 hello Enter
wait_state %0 idle

# A sign of work makes the agent work. Nobody sees the window, so it is done when the sign
# goes away.
$TMUX send-keys -t%0 'esc to interrupt' Enter
wait_state %0 working
$TMUX send-keys -R -t%0
wait_state %0 done

# A bell blocks it.
$TMUX send-keys -t%0 C-g Enter
wait_state %0 blocked

# A pane that is not an agent has no state.
$TMUX send-keys -t%1 hello Enter
n=0
while [ "$($TMUX capture-pane -p -t%1 | grep -c hello)" -lt 2 ]; do
	n=$((n + 1))
	[ $n -le 300 ] || fail "cat in %1 wrote nothing"
	sleep 0.05
done
[ "$(state %1)" = "" ] || fail "cat has the state '$(state %1)'"

# A client that shows the window sees the agent, so it is idle when quiet.
$TMUX2 new -d -x80 -y24 "env TERM=xterm-256color LC_ALL=C.UTF-8 $TMUX -u attach" || fail "new failed"
n=0
while [ -z "$($TMUX list-clients 2>/dev/null)" ]; do
	n=$((n + 1))
	[ $n -le 300 ] || fail "the client did not attach"
	sleep 0.05
done
# The bell is old and nobody needs to be told about it any more: the agent is idle.
wait_state %0 idle
$TMUX send-keys -t%0 'esc to interrupt' Enter
wait_state %0 working
$TMUX send-keys -R -t%0
wait_state %0 idle

cleanup
exit 0
