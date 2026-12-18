#!/bin/sh

# Fails on tmux 3.8 on purpose: retmux feature, tmux 3.8 has no toggle-agents command.
#
# A window that is linked into two sessions has one agent, and the agents sidebar lists it once:
# under the first session in the order of the names.

PATH=/bin:/usr/bin
TERM=screen

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
TMUX="$TEST_TMUX -f/dev/null -Ltest"
TMUX2="${OUTER_TMUX:-$TEST_TMUX} -f/dev/null -Ltest2"
. ./regress-common.inc

cleanup() {
	stop_server $TMUX2
	stop_server $TMUX
}
cap() { $TMUX2 capture-pane -p -t0; }
fail() { echo "$1"; echo "$(cap 2>&1)"; cleanup; exit 1; }

# wait_until MESSAGE COMMAND: wait (at most about 15 s) until the command succeeds.
wait_until() {
	n=0
	while ! eval "$2"; do
		n=$((n + 1))
		[ $n -le 300 ] || fail "$1"
		sleep 0.05
	done
}

stop_server $TMUX2
stop_server $TMUX

# The agent is in aaa:1, and the same window is linked as bbb:5.
$TMUX new -d -x80 -y24 -s aaa cat || fail "new failed"
$TMUX neww -d -n win cat || fail "neww failed"
$TMUX new -d -x80 -y24 -s bbb cat || fail "new failed"
$TMUX link-window -s aaa:1 -t bbb:5 || fail "link-window failed"
$TMUX set-agent-state -t%1 idle || fail "set-agent-state failed"
$TMUX2 new -d -x80 -y24 "env TERM=screen LC_ALL=C.UTF-8 $TMUX -u attach -t bbb" || fail "new failed"
wait_until "the client did not attach" '[ -n "$($TMUX list-clients 2>/dev/null)" ]'
client=$($TMUX list-clients -F '#{client_name}' | head -n 1)

$TMUX toggle-agents -c "$client" || fail "toggle-agents failed"
wait_until "the sidebar is not shown" 'cap | head -n 1 | grep -q "^ Agents"'
wait_until "the agent is not listed" 'cap | grep -q "^[^ ]* aaa · "'
[ "$(cap | head -n 23 | grep -c "^[^ ]* [a-z]* · ")" = 1 ] || fail "the agent is not listed once"
cap | grep -q "^[^ ]* bbb · " && fail "the agent is listed under bbb"

cleanup
exit 0
