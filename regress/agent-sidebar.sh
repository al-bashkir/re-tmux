#!/bin/sh

# Fails on tmux 3.8 on purpose: retmux feature, tmux 3.8 has no toggle-agents command.
#
# toggle-agents (prefix a) shows a column on the left of the window area that lists the agents:
# a title, then two lines for each agent (its session, name and state, then its window and place),
# and a border on the right. The window gets the columns that are left (26 less than the terminal
# at 80 columns), and its panes are drawn after the sidebar, also when they scroll. A second
# toggle-agents hides the sidebar and gives the window its width back. Run for the terminals
# xterm-256color and screen.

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
fail() { echo "$1"; echo "$($TMUX2 capture-pane -p -t0 2>&1)"; cleanup; exit 1; }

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
# window_rows: the lines of the window area of the screen (24 lines, the last one is the status).
window_rows() { cap | head -n 23; }
# column N: the character in the column N (counted from 0) of each line.
column() { LC_ALL=C.UTF-8 sed -n "s/^.\{$1\}\(.\).*/\1/p"; }
# from_column N: the lines from the column N on.
from_column() { LC_ALL=C.UTF-8 sed "s/^.\{$1\}//"; }
# upto_column N: the columns before N.
upto_column() { LC_ALL=C.UTF-8 sed "s/^\(.\{$1\}\).*/\1/"; }
# border N: true if the column N is a border on every line of the window area.
border() { [ "$(window_rows | column "$1" | grep -c '^│$')" = 23 ]; }
width() { $TMUX display -p -t:0 '#{window_width}'; }

# check TERM: the whole test for the terminal TERM of the client.
check() {
	stop_server $TMUX2
	stop_server $TMUX

	# Window 0 prints numbers after a line of input; window 1 is an agent.
	script='sh -c "read x; seq 1 200; exec cat"'
	$TMUX new -d -x80 -y24 -s main "$script" || fail "new failed"
	$TMUX neww -d "$D/claude" || fail "neww failed"
	$TMUX2 new -d -x80 -y24 "env TERM=$1 LC_ALL=C.UTF-8 $TMUX -u attach" || fail "new failed"
	wait_until "the client did not attach" '[ -n "$($TMUX list-clients 2>/dev/null)" ]'
	client=$($TMUX list-clients -F '#{client_name}' | head -n 1)

	[ "$(width)" = 80 ] || fail "$1: the window is not 80 wide: $(width)"
	cap | head -n 1 | grep -q '^ Agents' && fail "$1: the sidebar is shown at the start"

	# The agent shows a sign of work and then none, and nobody sees window 1: it is done.
	$TMUX send-keys -t%1 'esc to interrupt' Enter
	wait_until "$1: the agent does not work" '[ "$($TMUX display -p -t%1 "#{pane_agent_state}")" = working ]'
	$TMUX send-keys -R -t%1
	wait_until "$1: the agent is not done" '[ "$($TMUX display -p -t%1 "#{pane_agent_state}")" = done ]'

	# The key shows the sidebar, 26 columns of the 80.
	$TMUX2 send-keys C-b a
	wait_until "$1: the window is not 54 wide: $(width)" '[ "$(width)" = 54 ]'
	wait_until "$1: no sidebar title" 'cap | head -n 1 | grep -q "^ Agents"'
	wait_until "$1: the sidebar border is not in column 25" 'border 25'
	rows=$(window_rows | upto_column 25)
	echo "$rows" | LC_ALL=C.UTF-8 grep -q '^● main · claude  *done$' || fail "$1: no entry: $rows"
	echo "$rows" | grep -q '^  claude\( · .*\)\{0,1\} *$' || fail "$1: no window: $rows"

	# Output of the panes does not touch the sidebar, and they draw after it.
	$TMUX splitw -h -t:0 "$script" || fail "splitw failed"
	wait_until "$1: the window is not split" 'border 53'
	before=$(window_rows | upto_column 26)
	$TMUX send-keys -t%2 Enter
	wait_until "$1: the right pane has no numbers" '$TMUX capture-pane -p -t%2 | grep -q "^200$"'
	$TMUX send-keys -t%0 Enter
	wait_until "$1: the left pane has no numbers" '$TMUX capture-pane -p -t%0 | grep -q "^200$"'
	wait_until "$1: the left pane is not drawn after the sidebar" \
		'window_rows | from_column 26 | upto_column 27 | grep -q "^200 *$"'
	wait_until "$1: the right pane is not drawn" \
		'window_rows | from_column 54 | grep -q "^200$"'
	after=$(window_rows | upto_column 26)
	[ "$before" = "$after" ] || fail "$1: the sidebar changed: $before -- $after"
	border 25 || fail "$1: the sidebar border is broken"
	border 53 || fail "$1: the pane border is broken"
	[ "$(window_rows | from_column 54 | grep -c '^[0-9]\{1,3\}$')" = 22 ] ||
		fail "$1: the right pane has bad lines"
	[ "$(window_rows | from_column 26 | upto_column 27 | grep -c '^[0-9]\{1,3\} *$')" = 22 ] ||
		fail "$1: the left pane has bad lines"

	# The command hides it: the window gets its width back.
	$TMUX toggle-agents -c "$client" || fail "toggle-agents failed"
	wait_until "$1: the window is not 80 wide: $(width)" '[ "$(width)" = 80 ]'
	wait_until "$1: the sidebar stays" '! cap | head -n 1 | grep -q Agents'
	! border 25 || fail "$1: the border stays"
}

check xterm-256color
check screen

cleanup
exit 0
