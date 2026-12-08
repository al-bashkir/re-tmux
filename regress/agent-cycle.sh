#!/bin/sh

# Fails on tmux 3.8 on purpose: tmux 3.8 has no next-agent or previous-agent.
#
# next-agent and previous-agent switch the client to the next or previous agent in the order of
# the agents sidebar, and wrap around at both ends. A client that is not on an agent starts at the
# first (next) or the last (previous) one. With -a only the blocked and done agents count. The
# sidebar keeps its focus state, and its selection follows. With no agent they fail.

PATH=/bin:/usr/bin
TERM=screen

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
TMUX="$TEST_TMUX -f/dev/null -Ltest"
TMUX2="${OUTER_TMUX:-$TEST_TMUX} -f/dev/null -Ltest2"
. ./regress-common.inc

cleanup() {
	stop_server $TMUX2
	stop_server $TMUX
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
	echo "$1: at '$(where)', selected '$(selected)', width '$(width)'"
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
# wait_where LABEL: wait until the client is at session:window.pane.
wait_where() {
	want=$1
	wait_until "the client is not at $1" '[ "$(where)" = "$want" ]'
}
# go COMMAND LABEL: run next-agent or previous-agent (with its flags), and wait for the place.
go() {
	$TMUX "$1" -c "$client" $2 || fail "$1 $2 failed"
	wait_where "$3"
}
# goto LABEL: switch the client to a place that is not an agent, or that is an agent.
goto() {
	$TMUX switch-client -c "$client" -t "$1" || fail "switch-client $1 failed"
	wait_where "$1"
}

stop_server $TMUX2
stop_server $TMUX

# The agents, in the order of the sidebar: main:1.0 (%1, done), main:2.0 (%2, working), other:0.0
# (%3, blocked) and other:1.0 (%4, idle). main:0.0 is not an agent.
$TMUX new -d -x80 -y24 -s main cat || fail "new failed"
$TMUX neww -d -n 1.0 cat || fail "neww failed"
$TMUX neww -d -n 2.0 cat || fail "neww failed"
$TMUX new -d -x80 -y24 -s other -n 0.0 cat || fail "new failed"
$TMUX neww -d -n 1.0 cat || fail "neww failed"
$TMUX set-agent-state -t%1 done || fail "set-agent-state failed"
$TMUX set-agent-state -t%2 working || fail "set-agent-state failed"
$TMUX set-agent-state -t%3 blocked || fail "set-agent-state failed"
$TMUX set-agent-state -t%4 idle || fail "set-agent-state failed"
$TMUX2 new -d -x80 -y24 "env TERM=screen LC_ALL=C.UTF-8 $TMUX -u attach -t main" || fail "new failed"
wait_until "the client did not attach" '[ -n "$($TMUX list-clients 2>/dev/null)" ]'
client=$($TMUX list-clients -F '#{client_name}' | head -n 1)
wait_where main:0.0

# From a pane that is not an agent, next goes to the first agent and previous to the last.
go next-agent "" main:1.0
goto main:0.0
go previous-agent "" other:1.0

# Next, in the order of the sidebar, and around the end.
goto main:1.0
go next-agent "" main:2.0
go next-agent "" other:0.0
go next-agent "" other:1.0
go next-agent "" main:1.0

# Previous, around the start, and back.
go previous-agent "" other:1.0
go previous-agent "" other:0.0
go previous-agent "" main:2.0
go previous-agent "" main:1.0

# With -a only blocked and done agents count: main:1.0 and other:0.0.
go next-agent -a other:0.0
go next-agent -a main:1.0
go previous-agent -a other:0.0
go previous-agent -a main:1.0
# A working or idle agent is not in the list: the first (next) or the last (previous) one.
goto main:2.0
go next-agent -a main:1.0
goto main:2.0
go previous-agent -a other:0.0
goto other:1.0
go next-agent -a main:1.0

# A shown sidebar keeps its focus, and the selection follows.
$TMUX toggle-agents -c "$client" || fail "toggle-agents failed"
wait_until "the window is not 54 wide" '[ "$(width)" = 54 ]'
wait_until "the sidebar has no focus" '[ -n "$(selected)" ]'
go next-agent "" main:2.0
wait_until "the selection did not follow to main:2.0" '[ "$(selected)" = main:2.0 ]'
go previous-agent "" main:1.0
wait_until "the selection did not follow to main:1.0" '[ "$(selected)" = main:1.0 ]'
go previous-agent "" other:1.0
wait_until "the selection did not follow to other:1.0" '[ "$(selected)" = other:1.0 ]'
# -a: the selection is the index in the whole list.
go next-agent -a main:1.0
wait_until "the selection did not follow to main:1.0" '[ "$(selected)" = main:1.0 ]'
go next-agent -a other:0.0
wait_until "the selection did not follow to other:0.0" '[ "$(selected)" = other:0.0 ]'
# Without the focus the sidebar stays shown and does not get it.
$TMUX2 send-keys Escape
wait_until "Escape did not end the focus" '[ -z "$(selected)" ]'
go next-agent "" other:1.0
sleep 0.3
[ -z "$(selected)" ] || fail "the sidebar got the focus"
[ "$(width)" = 54 ] || fail "the sidebar is not shown"
# A hidden sidebar stays hidden.
$TMUX toggle-agents -c "$client" || fail "toggle-agents failed"
$TMUX toggle-agents -c "$client" || fail "toggle-agents failed"
wait_until "the sidebar is not hidden" '[ "$(width)" = 80 ]'
go next-agent "" main:1.0
[ "$(width)" = 80 ] || fail "the sidebar is shown"

# With no blocked or done agent, -a fails; without -a the agents are there.
$TMUX set-agent-state -t%1 idle || fail "set-agent-state failed"
$TMUX set-agent-state -t%3 idle || fail "set-agent-state failed"
for cmd in next-agent previous-agent; do
	got=$($TMUX $cmd -a -c "$client" 2>&1)
	[ "$got" = "no agents are blocked or done" ] || fail "$cmd -a said '$got'"
done
go next-agent "" main:2.0

# With no agent both fail.
for p in %1 %2 %3 %4; do
	$TMUX set-agent-state -t$p none || fail "set-agent-state failed"
done
for cmd in next-agent previous-agent; do
	got=$($TMUX $cmd -c "$client" 2>&1)
	[ "$got" = "no agents" ] || fail "$cmd said '$got'"
	got=$($TMUX $cmd -a -c "$client" 2>&1)
	[ "$got" = "no agents are blocked or done" ] || fail "$cmd -a said '$got'"
done
[ "$(where)" = main:2.0 ] || fail "the client moved"

cleanup
exit 0
