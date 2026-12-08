#!/bin/sh

# Fails on tmux 3.8 on purpose: retmux feature, tmux 3.8 has no agents and no window_agent_state
# format.
#
# The format window_agent_state is the most urgent state of the agents in a window (blocked, done,
# working, idle), empty if the window has no agent. A change of an agent redraws the status line
# of every client, so a status line with the format follows at once.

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

# wait_screen TEXT: wait (at most about 15 s) until the screen of the client has the text.
wait_screen() {
	n=0
	while ! $TMUX2 capture-pane -p -t0 | grep -q "$1"; do
		n=$((n + 1))
		[ $n -le 300 ] || fail "the client does not show '$1': $($TMUX2 capture-pane -p -t0)"
		sleep 0.05
	done
}

# wait_window_state WINDOW STATE: wait (at most about 15 s) until the window has the state.
wait_window_state() {
	n=0
	while [ "$($TMUX display -p -t"$1" '#{window_agent_state}')" != "$2" ]; do
		n=$((n + 1))
		[ $n -le 300 ] || fail "window $1 has state '$($TMUX display -p -t"$1" '#{window_agent_state}')', not '$2'"
		sleep 0.05
	done
}

$TMUX new -d -x80 -y24 -s main cat || { cleanup; exit 1; }
$TMUX set -g status-interval 0 || fail "set failed"
$TMUX set -g window-status-format '#I:#{window_agent_state}' || fail "set failed"
$TMUX neww -d "$D/claude" || fail "neww failed"
$TMUX splitw -d -t:1 "$D/claude" || fail "splitw failed"

# The most urgent state of the panes of the window.
$TMUX set-agent-state -t%1 working || fail "set-agent-state failed"
$TMUX set-agent-state -t%2 blocked || fail "set-agent-state failed"
wait_window_state :1 blocked
[ -z "$($TMUX display -p -t:0 '#{window_agent_state}')" ] || fail "window 0 has a state"
$TMUX set-agent-state -t%2 idle || fail "set-agent-state failed"
wait_window_state :1 working

# A change redraws the status line of the client: no output and no timer does it.
$TMUX2 new -d -x80 -y24 "env TERM=xterm-256color LC_ALL=C.UTF-8 $TMUX -u attach" || fail "new failed"
wait_screen "1:working"
$TMUX set-agent-state -t%2 blocked || fail "set-agent-state failed"
wait_screen "1:blocked"

cleanup
exit 0
