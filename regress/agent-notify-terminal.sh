#!/bin/sh

# Fails on tmux 3.8 on purpose: retmux feature, tmux 3.8 has no agent notifications.
#
# When an agent that nobody sees is done or needs input, the client gets a desktop notification
# on its terminal (here OSC 9, as TERM_PROGRAM=ghostty says). The option @agents-notify chooses
# the channels: "terminal" (the default) and "message" (a message in the status line).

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
	rm -f "$D/claude" "$D/out"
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

# wait_out TEXT: wait (at most about 15 s) until the raw output of the client has the text.
wait_out() {
	n=0
	while ! grep -a -q "$1" "$D/out"; do
		n=$((n + 1))
		[ $n -le 300 ] || fail "$2"
		sleep 0.05
	done
}

$TMUX new -d -x80 -y24 -s main cat || { cleanup; exit 1; }
$TMUX set -g display-time 60000 || fail "set failed"
# The agent of window 1 is not seen: the client shows window 0.
$TMUX neww -d "$D/claude" || fail "neww failed"
$TMUX2 new -d -x80 -y24 "env TERM=xterm-256color TERM_PROGRAM=ghostty LC_ALL=C.UTF-8 $TMUX -u attach" ||
	fail "new failed"
n=0
while [ -z "$($TMUX list-clients 2>/dev/null)" ]; do
	n=$((n + 1))
	[ $n -le 300 ] || fail "the client did not attach"
	sleep 0.05
done

# The raw output of the outer pane is what the inner server writes to its client.
$TMUX2 pipe-pane -t0 "cat >>'$D/out'" || fail "pipe-pane failed"

E=$(printf '\033')
# The agent shows a sign of work, and then the sign goes away: it is done.
$TMUX send-keys -t%1 'esc to interrupt' Enter
n=0
while [ "$($TMUX display -p -t%1 '#{pane_agent_state}')" != working ]; do
	n=$((n + 1))
	[ $n -le 300 ] || fail "the agent does not work"
	sleep 0.05
done
$TMUX send-keys -R -t%1
wait_out "${E}]9;agent claude in main:1.0 is done${E}" "the terminal got no OSC 9 for the done agent"

# Weak check (it can only miss, not fail wrongly): the default has no message.
$TMUX2 capture-pane -p -t0 | grep -q "is done" && fail "the default gave a message"

# Both channels: a blocked agent gives the OSC 9 and the message.
$TMUX set -g @agents-notify 'terminal,message' || fail "set failed"
$TMUX set-agent-state -t%1 blocked || fail "set-agent-state failed"
wait_out "${E}]9;agent claude in main:1.0 needs input${E}" \
	"the terminal got no OSC 9 for the blocked agent"
wait_screen "agent claude in main:1.0 needs input"

cleanup
exit 0
