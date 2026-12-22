#!/bin/sh

# Fails on tmux 3.8 on purpose: retmux feature, the agents sidebar, and tmux 3.8 has no side status.
#
# The side status line and the agents sidebar, both shown: the side status line is at the edge of
# the terminal (left or right), the sidebar is between it and the window area. Checks the window
# size, the columns that each part is drawn in, a click on an agent, a click on a window in the
# side status line, a drag of the side status border and terminals too narrow for both.

PATH=/bin:/usr/bin
TERM=screen
LC_ALL=C.UTF-8
export PATH TERM LC_ALL

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
TMUX="$TEST_TMUX -f/dev/null -LtestA$$"
TMUX2="$TEST_TMUX -f/dev/null -LtestB$$"
. ./regress-common.inc

D=$(mktemp -d) || exit 1
ln -s /bin/cat "$D/claude" || exit 1

cleanup() {
	stop_server $TMUX2
	stop_server $TMUX
	rm -f "$D/claude"
	rmdir "$D"
}
trap cleanup 0
trap 'exit 1' 1 2 15
fail() {
	echo "$side: $*" >&2
	$TMUX2 capture-pane -p -t outer:0.0 >&2
	exit 1
}

cap() { $TMUX2 capture-pane -p -t outer:0.0; }
# part FROM N: the N columns from the column FROM (counted from 0) of each line but the last.
part() { cap | head -n 23 | sed "s/^.\{$1\}\(.\{0,$2\}\).*/\1/"; }
# line_at N: true if the column N is a border on every line of the window area.
line_at() { [ "$(part "$1" 1 | grep -c '^│$')" = 23 ]; }
is() { [ "$($TMUX display -p -t main: "#{$1}")" = "$2" ]; }
# mouse BUTTON COLUMN ROW M|m: one SGR mouse report, with columns and rows from 1.
mouse() {
	seq=$(printf '\033[<%s;%s;%s%s' "$1" "$2" "$3" "$4")
	$TMUX2 send-keys -t outer:0.0 -l "$seq" || fail "send mouse failed"
}
click() { mouse 0 "$1" "$2" M; mouse 0 "$1" "$2" m; }
drawn() {
	part "$side_column" 14 | grep -q '^w0' &&
	    part "$agents_column" 22 | grep -q '^ Agents' &&
	    part "$window_column" 5 | grep -q '^PANE0'
}

side=start
$TMUX new -d -x80 -y24 -s main "sh -c 'printf PANE0; exec sleep 100'" || exit 1
$TMUX neww -d -t main:1 "$D/claude" || exit 1
$TMUX set -g mouse on || exit 1
$TMUX set -g side-status-format \
    '#{W:#[range=window|#{window_index}]w#{window_index}#[norange]#[nl]}' || exit 1
$TMUX2 new -d -x80 -y24 'sleep 100' \; rename-session outer || exit 1
$TMUX2 set -g status off || exit 1
$TMUX2 set -g window-size manual || exit 1
$TMUX2 respawn-pane -k -t outer:0.0 "$TMUX -u attach" || exit 1
wait_for_clients 1 $TMUX || fail "the client did not attach"
client=$($TMUX list-clients -F '#{client_name}' | head -n 1)

# The agent shows a sign of work and then none, so the list has it.
$TMUX send-keys -t main:1 'esc to interrupt' Enter
wait_until output_is working $TMUX display -p -t main:1 '#{pane_agent_state}' ||
    fail "the agent does not work"
$TMUX send-keys -R -t main:1
wait_until output_is done $TMUX display -p -t main:1 '#{pane_agent_state}' ||
    fail "the agent is not done"
$TMUX toggle-agents -c "$client" || fail "toggle-agents failed"

for side in left right; do
	$TMUX set -g side-status "$side" || exit 1
	# A drag sets the width of the session: take the global one again.
	$TMUX set -u -t main side-status-width || exit 1
	# The sidebar has a third of the 66 columns that are left.
	if [ "$side" = left ]; then
		side_column=0 line=13 agents_column=14 border=35 window_column=36
	else
		side_column=67 line=66 agents_column=0 border=21 window_column=22
	fi
	$TMUX select-window -t main:0 || exit 1
	wait_until is window_width 44 || fail "the window is not 44 wide"
	wait_until drawn || fail "not all parts are drawn in their columns"
	wait_until line_at "$line" || fail "no side status line in column $line"
	wait_until line_at "$border" || fail "no sidebar border in column $border"

	# A click on the agent of the sidebar (the row after its title) selects its window.
	click $((agents_column + 3)) 2
	wait_until is window_index 1 || fail "a click on the agent selects no window"

	# A click on the first window of the side status line selects it.
	click $((side_column + 1)) 1
	wait_until is window_index 0 || fail "a click in the side status line selects no window"

	# A drag of the side status border sets the width. The sidebar is then a third of 60.
	if [ "$side" = left ]; then
		from=14 to=20
	else
		from=67 to=61
	fi
	mouse 0 "$from" 5 M
	mouse 32 "$to" 5 M
	mouse 0 "$to" 5 m
	wait_until is side-status-width 20 || fail "the drag does not set the width"
	wait_until is window_width 40 || fail "the window is not 40 wide after the drag"
done

# A terminal too narrow for both: the sidebar gives way, and no size goes below zero.
$TMUX set -u -t main side-status-width || exit 1
for side in left right; do
	$TMUX set -g side-status "$side" || exit 1
	# 2 columns are left: none for the sidebar.
	$TMUX2 resize-window -t outer:0 -x 16 || exit 1
	wait_until is window_width 2 || fail "16 columns: the window is not 2 wide"
	# No room for the side status line: it is off, and the sidebar has a third.
	$TMUX2 resize-window -t outer:0 -x 14 || exit 1
	wait_until is window_width 10 || fail "14 columns: the window is not 10 wide"
	$TMUX2 resize-window -t outer:0 -x 1 || exit 1
	wait_until is window_width 1 || fail "1 column: the window is not 1 wide"
	$TMUX2 resize-window -t outer:0 -x 80 || exit 1
	wait_until is window_width 44 || fail "the window is not 44 wide again"
done

exit 0
