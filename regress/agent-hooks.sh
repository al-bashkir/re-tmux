#!/bin/sh

# Fails on tmux 3.8 on purpose: retmux feature, tmux 3.8 has no agents and never fires the events
# @agent-done and @agent-blocked.
#
# The user hooks @agent-done and @agent-blocked run when an agent that nobody sees is done or
# needs input. The hook has the name and the state of the agent, and the pane, window and session,
# as the formats hook_agent_name, hook_agent_state, hook_pane, hook_window_index and
# hook_session_name; the target of the hook is the pane of the agent.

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

# wait_option NAME VALUE: wait (at most about 15 s) until the global option has the value.
wait_option() {
	n=0
	while [ "$($TMUX show -gv "$1" 2>/dev/null)" != "$2" ]; do
		n=$((n + 1))
		[ $n -le 300 ] || fail "$1 is '$($TMUX show -gv "$1" 2>&1)', not '$2'"
		sleep 0.05
	done
}

stop_server $TMUX

# No client is attached, so no pane is seen: the agent gives a notice.
$TMUX new -d -x80 -y24 -s main cat || { cleanup; exit 1; }
$TMUX set-hook -g @agent-done 'set -gF @done "#{hook_agent_name} #{hook_agent_state} #{hook_pane} #{hook_session_name}:#{hook_window_index}"' ||
	fail "set-hook failed"
$TMUX set-hook -g @agent-blocked 'set -gF @blocked "#{hook_agent_state} #{pane_id}"' ||
	fail "set-hook failed"
$TMUX neww -d "$D/claude" || fail "neww failed"

# The agent shows a sign of work and then none: it is done.
$TMUX send-keys -t%1 'esc to interrupt' Enter
n=0
while [ "$($TMUX display -p -t%1 '#{pane_agent_state}')" != working ]; do
	n=$((n + 1))
	[ $n -le 300 ] || fail "the agent does not work"
	sleep 0.05
done
$TMUX send-keys -R -t%1
wait_option @done 'claude done %1 main:1'

$TMUX set-agent-state -t%1 blocked || fail "set-agent-state failed"
wait_option @blocked 'blocked %1'

cleanup
exit 0
