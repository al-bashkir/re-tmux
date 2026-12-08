#!/bin/sh

# Fails on tmux 3.8 on purpose: retmux feature, tmux 3.8 has no toggle-agents command.
#
# With the agents sidebar shown, a click on an entry (on either of its two lines) switches the
# client to that agent and the sidebar loses the focus; a click on the title or below the last
# entry does nothing; the wheel moves the selection. The window area starts after the sidebar, so
# a click in a pane makes that pane the active one, and the border of two panes can be dragged
# to resize them, as when the sidebar is hidden.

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
# where: session:window.pane of the client.
where() { $TMUX display -p -c "$client" '#{session_name}:#{window_index}.#{pane_index}'; }
width() { $TMUX display -p -c "$client" '#{window_width}'; }
active() { $TMUX display -p -t main:0 '#{pane_index}'; }
# selected: session:window of the entry that shows in reverse video in the sidebar (empty when no
# entry does). The windows of the agents are named like their place (1.0 for the window 1, pane
# 0): the first line of an entry has the session, the second one the window, and a reverse line
# is a sidebar line, as the panes here print no reverse video.
selected() {
	rows=$($TMUX2 capture-pane -e -p -t0 | grep "$(printf '\033\[7m')" | sed 's/\x1b\[[0-9;]*m//g')
	s=$(echo "$rows" | sed -n 's/^[^ ]* \([a-z]*\) · .*│.*$/\1/p')
	w=$(echo "$rows" | sed -n 's/^  \([0-9]*\.[0-9]*\)\( · .*\)\{0,1\} *│.*$/\1/p')
	[ -n "$s" ] && [ -n "$w" ] && echo "$s:$w"
}
fail() {
	echo "$1: selected '$(selected)', at '$(where)', width '$(width)', active '$(active)'"
	echo "$($TMUX2 capture-pane -p -t0 2>&1)"
	cleanup
	exit 1
}

# wait_until MESSAGE COMMAND: wait (at most about 15 s) until the command succeeds.
wait_until() {
	n=0
	while ! eval "$2"; do
		n=$((n + 1))
		[ $n -le 300 ] || fail "$1"
		sleep 0.05
	done
}
key() { $TMUX2 send-keys "$@"; }
# wait_selected LABEL, wait_where LABEL, wait_active PANE_INDEX: wait for the state.
wait_selected() {
	want=$1
	wait_until "the selected entry is not $1" '[ "$(selected)" = "$want" ]'
}
wait_where() {
	want=$1
	wait_until "the client is not at $1" '[ "$(where)" = "$want" ]'
}
wait_active() {
	want=$1
	wait_until "the active pane is not $1" '[ "$(active)" = "$want" ]'
}
# Mouse events, as SGR sequences sent to the client that runs in the outer server. The columns and
# the rows are counted from 1. A click is a press and a release.
click() { $TMUX2 send-keys -l "$(printf '\033[<0;%s;%sM\033[<0;%s;%sm' $1 $2 $1 $2)"; }
wheel_up() { $TMUX2 send-keys -l "$(printf '\033[<64;%s;%sM' $1 $2)"; }
wheel_down() { $TMUX2 send-keys -l "$(printf '\033[<65;%s;%sM' $1 $2)"; }
# drag FROM_COLUMN TO_COLUMN ROW: press, move in two steps, release.
drag() {
	$TMUX2 send-keys -l "$(printf '\033[<0;%s;%sM' $1 $3)"
	$TMUX2 send-keys -l "$(printf '\033[<32;%s;%sM' $(($1 + 1)) $3)"
	$TMUX2 send-keys -l "$(printf '\033[<32;%s;%sM' $2 $3)"
	$TMUX2 send-keys -l "$(printf '\033[<0;%s;%sm' $2 $3)"
}
# nothing_changes COMMAND...: run the mouse command and check that the client stays where it is
# and that no pane changes; a key after it shows the client handled the events.
nothing_changes() {
	was="$(where) $(active) $(width)"
	"$@"
	sleep 0.5
	[ "$(where) $(active) $(width)" = "$was" ] || fail "the state changed: $was"
}

stop_server $TMUX2
stop_server $TMUX

# Window 0 of main has two panes side by side; agents are in main:1, main:2 and other:0.
$TMUX new -d -x80 -y24 -s main cat || fail "new failed"
$TMUX set -g mouse on || fail "set failed"
$TMUX splitw -h -t main:0 cat || fail "splitw failed"
$TMUX selectp -t main:0.0 || fail "selectp failed"
$TMUX neww -d -n 1.0 "$D/claude" || fail "neww failed"
$TMUX neww -d -n 2.0 "$D/claude" || fail "neww failed"
$TMUX new -d -x80 -y24 -s other -n 0.0 "$D/claude" || fail "new failed"
for p in %2 %3 %4; do
	$TMUX send-keys -t$p hello Enter
	wait_until "pane $p is not an agent" '[ -n "$($TMUX display -p -t$p "#{pane_agent_state}")" ]'
done
$TMUX2 new -d -x80 -y24 "env TERM=xterm-256color LC_ALL=C.UTF-8 $TMUX -u attach -t main" ||
	fail "new failed"
wait_until "the client did not attach" '[ -n "$($TMUX list-clients 2>/dev/null)" ]'
client=$($TMUX list-clients -F '#{client_name}' | head -n 1)
wait_where main:0.0

# pane_left N: the column (counted from 0) where the pane N starts in the window.
pane_left() { $TMUX display -p -t main:0.$1 '#{pane_left}'; }
# A click in a pane (the column counted from 0 in the terminal, 3 cells in) selects it.
click_pane() { click $(($1 + 3 + 1)) 5; }

# The baseline, with the sidebar hidden: clicks select the pane under them.
$TMUX selectp -t main:0.0
wait_active 0
click_pane "$(pane_left 1)"
wait_active 1
click_pane "$(pane_left 0)"
wait_active 0

# With the sidebar shown (26 columns): the same, the window starts after the sidebar. The
# sidebar is 26 columns, the window 54: a click that is not moved by the width lands in the
# wrong pane or outside the window.
key C-b a
wait_until "the window is not 54 wide" '[ "$(width)" = 54 ]'
wait_selected main:1.0
left=$(pane_left 0)
right=$(pane_left 1)
[ "$left" = 0 ] && [ "$right" -gt 20 ] || fail "bad layout: $left $right"
click_pane $((26 + right))
wait_active 1
click_pane $((26 + left))
wait_active 0
click_pane $((26 + right))
wait_active 1

# Dragging the border (the column before the right pane, in the window) by 4 columns makes the
# left pane 4 columns wider.
size=$($TMUX display -p -t main:0.0 '#{pane_width}')
drag $((26 + right - 1 + 1)) $((26 + right - 1 + 1 + 4)) 5
wait_until "the border did not move by 4" \
	'[ "$($TMUX display -p -t main:0.0 "#{pane_width}")" = $((size + 4)) ]'
drag $((26 + right - 1 + 1 + 4)) $((26 + right - 1 + 1)) 5
wait_until "the border did not move back" \
	'[ "$($TMUX display -p -t main:0.0 "#{pane_width}")" = $size ]'

# A click on an entry switches the client: either line of the entry, then the sidebar has no
# focus and stays. Rows: 1 title, 2-3 the first entry, 4-5 the second, 6-7 the third.
selected_is_empty() { [ -z "$(selected)" ]; }
click 5 3
wait_where main:1.0
wait_until "the click left the focus" selected_is_empty
[ "$(width)" = 54 ] || fail "the sidebar is not shown"
click 5 4
wait_where main:2.0
click 5 7
wait_where other:0.0
click 5 2
wait_where main:1.0
# The title and the space below the last entry are not entries.
nothing_changes click 5 1
nothing_changes click 5 8
nothing_changes click 5 20

# The wheel moves the selection of the focused sidebar, and Enter takes it.
key C-b a
wait_selected main:1.0
wheel_down 5 10
wait_selected main:2.0
wheel_down 5 10
wait_selected other:0.0
wheel_down 5 10
sleep 0.3
wait_selected other:0.0
wheel_up 5 10
wait_selected main:2.0
key Enter
wait_where main:2.0

# A menu from a right click is centred on the pointer (11 columns wide, so it starts 5 columns
# before it), and a click on its second item chooses it.
$TMUX bind -n MouseDown3Pane display-menu -xM -yM One o 'set -g @hit one' Two t 'set -g @hit two'
$TMUX2 send-keys -l "$(printf '\033[<2;40;8M')"
wait_until "the menu is not shown" '$TMUX2 capture-pane -p -t0 | grep -q "Two"'
menu_line=$($TMUX2 capture-pane -p -t0 | grep '┌' | head -n 1)
[ "$(printf '%s' "${menu_line%%┌*}" | LC_ALL=C.UTF-8 wc -m)" = 34 ] || fail "the menu is not at column 34"
row=$($TMUX2 capture-pane -p -t0 | grep -n 'Two' | head -n 1 | cut -d: -f1)
click 40 "$row"
wait_until "the menu item was not chosen" '[ "$($TMUX show -gv @hit 2>/dev/null)" = two ]'

# A click at the same place with the sidebar hidden is a click in the window again.
key C-b a
key q
wait_until "the sidebar stays" '[ "$(width)" = 80 ]'
$TMUX switchc -t main:0
wait_where main:0.0
$TMUX selectp -t main:0.0
wait_active 0
click_pane "$(pane_left 1)"
wait_active 1

cleanup
exit 0
