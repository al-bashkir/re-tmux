#!/bin/sh

# Fails on tmux 3.8 on purpose: retmux feature, tmux 3.8 has no toggle-agents command.
#
# The user option @agents-sidebar lets the agents sidebar open by itself. A sidebar that opens by
# itself never has the focus (the keys stay with the pane). With the option unset (or "manual")
# nothing opens. "start" opens the sidebar when a client attaches, and the user can close it.
# "always" keeps it open: toggle-agents and q only move the focus. "agents" keeps it open while at
# least one agent exists, then closes it, unless the user opened it by hand. A change of the option
# on a server that runs agents takes effect within a second.

PATH=/bin:/usr/bin
TERM=screen

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
D=$(mktemp -d) || exit 1
TMUX="$TEST_TMUX -f$D/conf -Ltest"
TMUX2="${OUTER_TMUX:-$TEST_TMUX} -f/dev/null -Ltest2"
. ./regress-common.inc

ln -s /bin/cat "$D/claude" || exit 1

cleanup() {
	stop_server $TMUX2
	stop_server $TMUX
	rm -f "$D/claude" "$D/conf"
	rmdir "$D"
}
fail() { echo "$1"; echo "$($TMUX2 capture-pane -ep -t0 2>&1)"; cleanup; exit 1; }

# wait_until MESSAGE COMMAND: wait (at most about 15 s) until the command succeeds.
wait_until() {
	n=0
	while ! eval "$2"; do
		n=$((n + 1))
		[ $n -le 300 ] || fail "$1"
		sleep 0.05
	done
}

cap() { $TMUX2 capture-pane -p -t0; }
width() { $TMUX display -p -t:0 '#{window_width}'; }
# wait_shown, wait_hidden: the sidebar (26 columns of the 80) is there, or the window has all 80.
wait_shown() {
	wait_until "$1: the window is not 54 wide: $(width)" '[ "$(width)" = 54 ]'
	wait_until "$1: no sidebar title" 'cap | head -n 1 | grep -q "^ Agents"'
}
wait_hidden() {
	wait_until "$1: the window is not 80 wide: $(width)" '[ "$(width)" = 80 ]'
	wait_until "$1: the sidebar stays" '! cap | head -n 1 | grep -q Agents'
}
# focused: an entry shows in reverse video in the sidebar. Only a sidebar with the focus has a
# selection.
focused() {
	$TMUX2 capture-pane -e -p -t0 | grep "$(printf '\033\[7m')" |
		sed 's/\x1b\[[0-9;]*m//g' | grep -q '^[^ ]* [a-z]* · '
}
wait_focused() { wait_until "$1: the sidebar has no focus" 'focused'; }
wait_blurred() { wait_until "$1: the sidebar has the focus" '! focused'; }
# settle: time for a sidebar that must not open to open, if it would.
settle() { sleep 0.6; }
# is_agent PANE: the pane is an agent.
is_agent() { [ -n "$($TMUX display -p -t"$1" '#{pane_agent_state}')" ]; }

# start MODE: a server of one window (a plain pane) and, with a second argument, an agent window,
# and a client that attaches. MODE (it can be empty) is set in the config file of the server.
start() {
	stop_server $TMUX2
	stop_server $TMUX
	: >"$D/conf"
	[ -z "$1" ] || echo "set -g @agents-sidebar $1" >"$D/conf"
	$TMUX new -d -x80 -y24 -s main cat || fail "$1: new failed"
	if [ -n "$2" ]; then
		$TMUX neww -d "$D/claude" || fail "$1: neww failed"
		$TMUX send-keys -t%1 hello Enter
		wait_until "$1: the pane is not an agent" 'is_agent %1'
	fi
	$TMUX2 new -d -x80 -y24 "env TERM=screen LC_ALL=C.UTF-8 $TMUX -u attach -t main" ||
		fail "$1: new failed"
	wait_until "$1: the client did not attach" '[ -n "$($TMUX list-clients 2>/dev/null)" ]'
	client=$($TMUX list-clients -F '#{client_name}' | head -n 1)
}

# By default nothing opens by itself, and it is the same for "manual" and a value that is not one.
for mode in "" manual bogus; do
	start "$mode" agent
	settle
	wait_hidden "default '$mode'"
done

# start: the sidebar opens when the client attaches, without the focus.
start start agent
wait_shown start
settle
! focused || fail "start: the sidebar has the focus"
$TMUX2 send-keys zzz
wait_until "start: the pane did not get the keys" '$TMUX capture-pane -p -t%0 | grep -q "^zzz"'
! focused || fail "start: a key moved the focus"
# The user can close it: toggle-agents gives the focus, the next one hides it. It stays hidden.
$TMUX toggle-agents -c "$client" || fail "start: toggle-agents failed"
wait_focused start
$TMUX toggle-agents -c "$client" || fail "start: toggle-agents failed"
wait_hidden start
sleep 1.5
[ "$(width)" = 80 ] || fail "start: the sidebar opened again"

# always: toggle-agents and q only move the focus.
start always agent
wait_shown always
settle
! focused || fail "always: the sidebar has the focus"
$TMUX toggle-agents -c "$client" || fail "always: toggle-agents failed"
wait_focused always
$TMUX toggle-agents -c "$client" || fail "always: toggle-agents failed"
wait_blurred always
$TMUX toggle-agents -c "$client" || fail "always: toggle-agents failed"
wait_focused always
$TMUX2 send-keys q
wait_blurred always
sleep 0.6
wait_shown always
# A change of the option on a server with an agent takes effect without a new client.
start "" agent
settle
wait_hidden runtime
$TMUX set -g @agents-sidebar always || fail "set failed"
wait_shown runtime
! focused || fail "runtime: the sidebar has the focus"
$TMUX set -g @agents-sidebar manual || fail "set failed"
wait_hidden runtime

# agents: the sidebar is open while an agent exists.
start agents
settle
wait_hidden agents
$TMUX set-agent-state -t%0 working || fail "agents: set-agent-state failed"
wait_shown agents
settle
! focused || fail "agents: the sidebar has the focus"
# It cannot be closed: toggle-agents only moves the focus.
$TMUX toggle-agents -c "$client" || fail "agents: toggle-agents failed"
wait_focused agents
$TMUX toggle-agents -c "$client" || fail "agents: toggle-agents failed"
wait_blurred agents
sleep 0.6
wait_shown agents
# The last agent goes: it closes.
$TMUX set-agent-state -t%0 none || fail "agents: set-agent-state failed"
wait_hidden agents
# A sidebar that the user opened stays when the agents come and go.
$TMUX toggle-agents -c "$client" || fail "agents: toggle-agents failed"
wait_shown agents
$TMUX set-agent-state -t%0 working || fail "agents: set-agent-state failed"
sleep 0.6
$TMUX set-agent-state -t%0 none || fail "agents: set-agent-state failed"
sleep 1.5
wait_shown agents

cleanup
exit 0
