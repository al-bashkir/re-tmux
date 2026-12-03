#!/bin/sh

# The W:, P: and L: loops have sort modifiers like S: (W and L by index, name
# or time, P by pane ID, all with r to reverse), loop_last_flag is set in the
# last iteration, and there are session_active, session_alert and
# session_{activity,bell,silence}_flag.

PATH=/bin:/usr/bin
TERM=screen

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
TMUX="$TEST_TMUX -f/dev/null -Ltest"
TMUX2="${OUTER_TMUX:-$TEST_TMUX} -f/dev/null -Ltest2"
$TMUX kill-server 2>/dev/null
$TMUX2 kill-server 2>/dev/null

fail() { echo "$1"; $TMUX kill-server 2>/dev/null; $TMUX2 kill-server 2>/dev/null; exit 1; }
# test_format target format expected [client]
test_format() {
	if [ -n "$4" ]; then
		out=$($TMUX display-message -p -t "$1" -c "$4" "$2")
	else
		out=$($TMUX display-message -p -t "$1" "$2")
	fi
	[ "$out" = "$3" ] || fail "'$2': expected '$3', got '$out'"
}

# Windows b, a, c have the IDs @0, @1, @2. Swap the first and the last so the
# order by index (c a b) is not the order by ID.
$TMUX new -d -s s -n b -x40 -y24 cat || exit 1
$TMUX new-window -d -t s: -n a cat || exit 1
$TMUX new-window -d -t s: -n c cat || exit 1
$TMUX swap-window -d -s s:0 -t s:2 || exit 1

test_format s: '#{W:#{window_name} }' 'c a b '
test_format s: '#{W/i:#{window_name} }' 'c a b '
test_format s: '#{W/ir:#{window_name} }' 'b a c '
test_format s: '#{W/n:#{window_name} }' 'a b c '
test_format s: '#{W/nr:#{window_name} }' 'c b a '
# An unknown field is the index.
test_format s: '#{W/x:#{window_name} }' 'c a b '
test_format s: '#{W/xr:#{window_name} }' 'b a c '
# loop_last_flag is 1 in the last iteration only.
test_format s: '#{W:#{window_name}#{?loop_last_flag,,-}}' 'c-a-b'
test_format s: '#{W/nr:#{window_name}#{?loop_last_flag,,-}}' 'c-b-a'
# By activity, the most recent first: touch a, then b.
$TMUX send-keys -t s:a x
sleep 1.1
$TMUX send-keys -t s:b x
sleep 0.2
test_format s: '#{W/t:#{window_name} }' 'b a c '
test_format s: '#{W/tr:#{window_name} }' 'c a b '

# Panes are sorted by ID: swap so the layout order is not the ID order.
$TMUX split-window -d -t s:a cat || exit 1
$TMUX split-window -d -t s:a cat || exit 1
$TMUX swap-pane -d -s s:a.0 -t s:a.2 || exit 1
layout=$($TMUX list-panes -t s:a -F '#{pane_id}' | tr '\n' ' ')
sorted=$($TMUX list-panes -t s:a -F '#{pane_id}' | sort | tr '\n' ' ')
rsorted=$($TMUX list-panes -t s:a -F '#{pane_id}' | sort -r | tr '\n' ' ')
[ "$layout" != "$sorted" ] || fail "panes are in ID order: $layout"
test_format s:a '#{P:#{pane_id} }' "$sorted"
test_format s:a '#{P/r:#{pane_id} }' "$rsorted"
# The field is not used for panes.
test_format s:a '#{P/n:#{pane_id} }' "$sorted"
test_format s:a '#{P:#{pane_id}#{?loop_last_flag,,-}}' \
    "$(echo $sorted | tr ' ' '-')"

# Clients: by index is the order of the list, by name is sorted.
$TMUX2 new -d -s o1 -x40 -y5 "env TERM=xterm-256color $TMUX attach -t s:a" || exit 1
$TMUX2 new -d -s o2 -x40 -y5 "env TERM=xterm-256color $TMUX attach -t s:c" || exit 1
sleep 1
n=$($TMUX list-clients | wc -l)
[ "$n" -eq 2 ] || fail "expected 2 clients, got $n"
first=$($TMUX list-clients -F '#{client_name}' | head -1)
second=$($TMUX list-clients -F '#{client_name}' | tail -1)
sorted=$(printf '%s\n%s\n' "$first" "$second" | sort | tr '\n' ' ')
rsorted=$(printf '%s\n%s\n' "$first" "$second" | sort -r | tr '\n' ' ')
#
# The command client of display-message is in the loop too (or not, in later
# versions), so only list the clients which are attached to a session.
c='#{?client_session,#{client_name} ,}'
test_format s: "#{L:$c}" "$first $second "
test_format s: "#{L/i:$c}" "$first $second "
test_format s: "#{L/ir:$c}" "$second $first "
test_format s: "#{L/n:$c}" "$sorted"
test_format s: "#{L/nr:$c}" "$rsorted"
# The last flag is set once.
test_format s: '#{L:#{?loop_last_flag,x,}}' 'x'

# session_active is 1 for the session of the client.
$TMUX new -d -s t cat || exit 1
test_format s: '#{S/n:#{session_active}}' '10' "$first"
test_format s: '#{S/nr:#{session_active}}' '01' "$first"

# Alert flags: a bell in a window which is not the current one.
test_format t: '#{session_bell_flag}#{session_activity_flag}#{session_silence_flag}' '000'
test_format t: '[#{session_alert}]' '[]'
$TMUX new-window -d -t t: 'sleep 0.5; printf "\007"; sleep 100' || exit 1
sleep 2
test_format t: '#{session_bell_flag}#{session_activity_flag}#{session_silence_flag}' '100'
test_format t: '#{session_alert}' '!'
test_format s: '#{session_alert}' ''

$TMUX kill-server 2>/dev/null
$TMUX2 kill-server 2>/dev/null
exit 0
