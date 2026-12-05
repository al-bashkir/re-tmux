#!/bin/sh

# Fails on tmux 3.8 on purpose: retmux feature, tmux 3.8 has no toggle-agents command.
#
# The agents sidebar marks the agent of the current pane with a background colour, also when the
# sidebar has no focus: the two rows of the entry whose pane is the active pane of the current
# window of the client get the colours of message-style (or of @agents-current-style, when it is
# set), and no entry is marked while the client is in a pane that is not an agent. The mark follows
# select-window, select-pane, switch-client and next-agent at once. The border column has the
# colours of pane-border-style. A sidebar with the focus shows its cursor in reverse video on the
# row, and the mark stays under it.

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

E=$(printf '\033')
# line N: the line N (from 0) of the screen of the client, with its escape sequences.
line() { $TMUX2 capture-pane -ep -t0 | sed -n "$(($1 + 1))p"; }
# marked N: the line N has the background colour 60 (the mark).
marked() { line "$1" | grep -q "48;5;60"; }
# marks: the lines of the sidebar that have the mark (a list of numbers, or "none"). The entries
# are at the rows 1 and 2 (main:1.0), 3 and 4 (main:2.0), 5 and 6 (main:3.0) and 7 and 8
# (other:0.0).
marks() {
	r=
	for y in 0 1 2 3 4 5 6 7 8 9 10; do
		marked $y && r="$r $y"
	done
	echo "${r:-none}" | sed 's/^ //'
}
wait_marks() {
	want=$1
	wait_until "the marked rows are '$(marks)', not '$want'" '[ "$(marks)" = "$want" ]'
}
state() { $TMUX display -p -t"$1" '#{pane_agent_state}'; }
key() { $TMUX2 send-keys "$@"; }

stop_server $TMUX2
stop_server $TMUX

# Window 0 is a plain pane; the agents are in windows 1, 2 and 3 (window 3 has a plain pane too)
# and in the session other.
$TMUX new -d -x120 -y24 -s main cat || fail "new failed"
$TMUX neww -d "$D/claude" || fail "neww failed"
$TMUX neww -d "$D/claude" || fail "neww failed"
$TMUX neww -d "$D/claude" || fail "neww failed"
$TMUX splitw -d -t:3 cat || fail "splitw failed"
$TMUX new -d -x120 -y24 -s other "$D/claude" || fail "new failed"
# The first output shows that a pane is an agent.
for p in %1 %2 %3 %5; do
	$TMUX send-keys -t$p hello Enter
	wait_until "the pane $p did not become an agent" '[ -n "$(state '$p')" ]'
done
# Values of a dark theme: message-style is the surface of the theme, pane-border-style its border.
$TMUX set -g message-style bg=colour60,fg=colour253 || fail "set failed"
$TMUX set -g pane-border-style fg=colour61 || fail "set failed"
$TMUX set -s escape-time 0 || fail "set failed"
# No timer redraws the status line: only the change itself can move the mark.
$TMUX set -g status-interval 0 || fail "set failed"
$TMUX2 new -d -x120 -y24 "env TERM=xterm-256color LC_ALL=C.UTF-8 $TMUX -u attach -t main" ||
	fail "new failed"
wait_until "the client did not attach" '[ -n "$($TMUX list-clients 2>/dev/null)" ]'
client=$($TMUX list-clients -F '#{client_name}' | head -n 1)

# Window 0 is not an agent: the sidebar shows with the focus, and then without it. Nothing is marked.
$TMUX toggle-agents -c "$client" || fail "toggle-agents failed"
wait_until "no sidebar" '$TMUX2 capture-pane -p -t0 | head -n 1 | grep -q "^ Agents"'
key Escape
wait_until "the cursor stays" '! line 1 | grep -q "${E}\[7m"'
wait_marks none

# select-window to an agent: its two rows have the mark, no other row, and the dot of the state.
$TMUX select-window -t main:1 || fail "select-window failed"
wait_marks "1 2"
$TMUX select-window -t main:2 || fail "select-window failed"
wait_marks "3 4"
# A window that is not an agent: no mark.
$TMUX select-window -t main:0 || fail "select-window failed"
wait_marks none

# select-pane: the agent pane of window 3, then its plain pane.
$TMUX select-window -t main:3 || fail "select-window failed"
wait_marks "5 6"
$TMUX select-pane -t main:3.1 || fail "select-pane failed"
wait_marks none
$TMUX select-pane -t main:3.0 || fail "select-pane failed"
wait_marks "5 6"

# switch-client to another session, and back.
$TMUX switch-client -c "$client" -t other || fail "switch-client failed"
wait_marks "7 8"
$TMUX switch-client -c "$client" -t main || fail "switch-client failed"
wait_marks "5 6"

# next-agent and previous-agent.
$TMUX next-agent -c "$client" || fail "next-agent failed"
wait_marks "7 8"
$TMUX previous-agent -c "$client" || fail "previous-agent failed"
wait_marks "5 6"

# The mark has the colours of message-style: the foreground too.
line 5 | grep -q "38;5;253" || fail "the mark has no foreground colour 253"
# The border column has the colours of pane-border-style: not the default cell.
line 12 | grep -q "${E}\[38;5;61m│" || fail "the border does not have the colour 61"

# @agents-current-style replaces message-style for the mark.
$TMUX set -g @agents-current-style bg=red || fail "set failed"
wait_until "the mark is not red" 'line 5 | grep -q "${E}\[41m" && ! marked 5'
wait_until "the other rows have the red" '! line 3 | grep -q "41m"'
$TMUX set -gu @agents-current-style || fail "set failed"
wait_marks "5 6"

# A sidebar with the focus: the cursor is in reverse video on its row, and the mark stays under
# it. The cursor starts on the current entry (the last next-agent put it there), the third.
key C-b a
wait_until "the cursor is not on the third entry" 'line 5 | grep -q "[;[]7[;m]"'
marked 5 || fail "the cursor row has no mark"
key Up
wait_until "the cursor is not on the second entry" 'line 3 | grep -q "[;[]7[;m]"'
! line 5 | grep -q "[;[]7[;m]" || fail "the cursor stays on the current row"
marked 5 || fail "the current row lost the mark"
! marked 3 || fail "the cursor row has the mark"

cleanup
exit 0
