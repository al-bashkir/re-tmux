#!/bin/sh

# Fails on tmux 3.8 on purpose: retmux feature, tmux 3.8 has no agent notifications.
#
# When an agent that nobody sees is done or needs input, the attached clients get
# a message in the status line (the channel "message" of @agents-notify, which the script sets:
# the default is "terminal"). An agent in the window that a client shows gives no message, unless
# the terminal of the client has lost the focus (the user is in another application).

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

# wait_state PANE STATE: wait (at most about 15 s) until the pane has the state.
wait_state() {
	n=0
	while [ "$($TMUX display -p -t"$1" '#{pane_agent_state}')" != "$2" ]; do
		n=$((n + 1))
		[ $n -le 300 ] || fail "pane $1 does not get the state '$2'"
		sleep 0.05
	done
}

$TMUX new -d -x80 -y24 -s main cat || { cleanup; exit 1; }
$TMUX set -g display-time 60000 || fail "set failed"
$TMUX set -g @agents-notify message || fail "set failed"
$TMUX set -g focus-events on || fail "set failed"
# The agent of window 1 is not seen: the client shows window 0.
$TMUX neww -d "$D/claude" || fail "neww failed"
$TMUX2 new -d -x80 -y24 "env TERM=xterm-256color LC_ALL=C.UTF-8 $TMUX -u attach" || fail "new failed"
n=0
while [ -z "$($TMUX list-clients 2>/dev/null)" ]; do
	n=$((n + 1))
	[ $n -le 300 ] || fail "the client did not attach"
	sleep 0.05
done

# An agent in the window that the client shows is seen: it goes working and idle,
# and no message is shown.
$TMUX splitw -d -t:0 "$D/claude" || fail "splitw failed"
# Output before the program runs would use up the check for an agent (at most one in a second).
n=0
while [ "$($TMUX display -p -t%2 '#{pane_current_command}')" != claude ]; do
	n=$((n + 1))
	[ $n -le 300 ] || fail "pane %2 does not run claude"
	sleep 0.05
done
$TMUX send-keys -t%2 'esc to interrupt' Enter
wait_state %2 working
$TMUX send-keys -R -t%2
wait_state %2 idle
$TMUX2 capture-pane -p -t0 | grep -q "agent claude" && fail "a seen agent gave a message"

# The terminal loses the focus: the same agent is not seen, so the client gets a message and the
# agent stays done until the focus is back.
$TMUX send-keys -t%2 'esc to interrupt' Enter
wait_state %2 working
$TMUX2 send-keys -t0 -l "$(printf '\033[O')"
$TMUX send-keys -R -t%2
wait_screen "agent claude in main:0.1 is done"
wait_state %2 done
$TMUX2 send-keys -t0 -l "$(printf '\033[I')"
wait_state %2 idle

# An agent in another window is done: the client gets a message.
$TMUX send-keys -t%1 'esc to interrupt' Enter
wait_state %1 working
$TMUX send-keys -R -t%1
wait_screen "agent claude in main:1.0 is done"

# A report of a blocked state gives a message too.
$TMUX set-agent-state -t%1 blocked || fail "set-agent-state failed"
wait_screen "agent claude in main:1.0 needs input"

cleanup
exit 0
