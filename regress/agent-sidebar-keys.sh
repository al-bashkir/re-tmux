#!/bin/sh

# Fails on tmux 3.8 on purpose: retmux feature, tmux 3.8 has no toggle-agents command.
#
# While the agents sidebar has the focus, Up/k and Down/j move the selection (it stays inside the
# list), Enter switches the client to the selected agent and gives the focus back to the pane (the
# sidebar stays), Escape gives the focus back, and q hides the sidebar. The prefix key still
# works, and any other key goes to the pane and ends the focus.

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
	echo "$1: selected '$(selected)', at '$(where)', width '$(width)'"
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
# wait_selected LABEL: wait until the entry with the label is the selected one.
wait_selected() {
	want=$1
	wait_until "the selected entry is not $1" '[ "$(selected)" = "$want" ]'
}
# wait_where LABEL: wait until the client is at session:window.pane.
wait_where() {
	want=$1
	wait_until "the client is not at $1" '[ "$(where)" = "$want" ]'
}
# wait_blurred: wait until no entry is selected: the sidebar has no focus.
wait_blurred() {
	wait_until "$1" '[ -z "$(selected)" ]'
}

stop_server $TMUX2
stop_server $TMUX

# Window 0 of main is a plain pane; agents are in main:1, main:2 and other:0.
$TMUX new -d -x80 -y24 -s main cat || fail "new failed"
$TMUX neww -d -n 1.0 "$D/claude" || fail "neww failed"
$TMUX neww -d -n 2.0 "$D/claude" || fail "neww failed"
$TMUX new -d -x80 -y24 -s other -n 0.0 "$D/claude" || fail "new failed"
for p in %1 %2 %3; do
	$TMUX send-keys -t$p hello Enter
	wait_until "pane $p is not an agent" '[ -n "$($TMUX display -p -t$p "#{pane_agent_state}")" ]'
done
$TMUX2 new -d -x80 -y24 "env TERM=screen LC_ALL=C.UTF-8 $TMUX -u attach -t main" || fail "new failed"
wait_until "the client did not attach" '[ -n "$($TMUX list-clients 2>/dev/null)" ]'
client=$($TMUX list-clients -F '#{client_name}' | head -n 1)
wait_where main:0.0

# The prefix key and a show the sidebar with the focus, on the first entry.
key C-b a
wait_until "the window is not 54 wide" '[ "$(width)" = 54 ]'
wait_selected main:1.0

# Down and j move, Up and k move back; the selection stays in the list.
key j
wait_selected main:2.0
key Down
wait_selected other:0.0
key Down j
sleep 0.3
wait_selected other:0.0
key k
wait_selected main:2.0
key Up
wait_selected main:1.0
key Up k
sleep 0.3
wait_selected main:1.0

# Enter switches the client to the selected entry and ends the focus: the sidebar stays.
key Down Enter
wait_where main:2.0
wait_blurred "Enter did not end the focus"
[ "$(width)" = 54 ] || fail "the sidebar is not shown"
# A key goes to the pane now.
key j
wait_until "the pane did not get j" '$TMUX capture-pane -p -t%2 | grep -q "^j"'
[ "$(where)" = main:2.0 ] || fail "the client moved"

# The key gives the focus back; Enter in another session, then Escape.
key C-b a
wait_selected main:2.0
key Down Enter
wait_where other:0.0
wait_blurred "Enter did not end the focus"
key C-b a
wait_selected other:0.0
key Escape
wait_blurred "Escape did not end the focus"
[ "$(width)" = 54 ] || fail "Escape hid the sidebar"
[ "$(where)" = other:0.0 ] || fail "the client moved"
key x
wait_until "the pane did not get x" '$TMUX capture-pane -p -t%3 | grep -q "^x"'

# The prefix passes through while the sidebar has the focus: C-b c makes a window.
key C-b a
wait_selected other:0.0
[ "$($TMUX display -p -c "$client" '#{session_windows}')" = 1 ] || fail "bad window count"
key C-b c
wait_until "C-b c did not make a window" \
	'[ "$($TMUX display -p -c "$client" "#{session_windows}")" = 2 ]'
[ "$(width)" = 54 ] || fail "the sidebar is not shown"

# Any other key ends the focus and does its work: here the pane gets it.
key a
wait_blurred "a did not end the focus"
wait_until "the pane did not get a" \
	'$TMUX capture-pane -p -t"$($TMUX display -p -c "$client" "#{pane_id}")" | grep -q "a$"'

# A bracketed paste is text: its k does not move the selection, the pane gets it and the sidebar
# gives the focus back.
key C-b a
wait_until "the sidebar has no focus" '[ -n "$(selected)" ]'
key -H 1b 5b 32 30 30 7e 6b 6b 6b 1b 5b 32 30 31 7e
wait_blurred "a paste did not end the focus"
wait_until "the pane did not get the paste" \
	'$TMUX capture-pane -p -t"$($TMUX display -p -c "$client" "#{pane_id}")" | grep -q "kkk"'

# q hides the sidebar: the window gets its width back.
key C-b a
wait_until "the sidebar has no focus" '[ -n "$(selected)" ]'
key q
wait_until "q did not hide the sidebar" '[ "$(width)" = 80 ]'
wait_until "the sidebar stays" '! $TMUX2 capture-pane -p -t0 | head -n 1 | grep -q Agents'

cleanup
exit 0
