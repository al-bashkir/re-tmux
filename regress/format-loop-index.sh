#!/bin/sh

# The S:, W:, P: and L: loops set loop_index (0 for the first item) and
# loop_last_flag (tmux 624db256c6). The session menu of the status line uses
# them to list the 5 sessions used last instead of Next and Previous.

PATH=/bin:/usr/bin
TERM=screen

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
TMUX="$TEST_TMUX -f/dev/null -Ltest"
TMUX2="${OUTER_TMUX:-$TEST_TMUX} -f/dev/null -Ltest2"
$TMUX kill-server 2>/dev/null
$TMUX2 kill-server 2>/dev/null

fail() { echo "$1"; $TMUX kill-server 2>/dev/null; $TMUX2 kill-server 2>/dev/null; exit 1; }
# test_format target format expected
test_format() {
	out=$($TMUX display-message -p -t "$1" "$2")
	[ "$out" = "$3" ] || fail "'$2': expected '$3', got '$out'"
}

$TMUX new -d -s s0 -x60 -y20 'sleep 100' || exit 1
for n in 1 2 3 4 5 6 7; do
	$TMUX new -d -s s$n 'sleep 100' || fail "new-session s$n"
	sleep 1.1
done
$TMUX new-window -d -t s1: 'sleep 100' || fail "new-window"
$TMUX split-window -d -t s1:0 'sleep 100' || fail "split-window"

test_format s1: '[#{S:#{loop_index}:#{loop_last_flag} }]' '[0:0 1:0 2:0 3:0 4:0 5:0 6:0 7:1 ]'
test_format s1: '[#{W:#{loop_index}:#{loop_last_flag} }]' '[0:0 1:1 ]'
test_format s1:0 '[#{P:#{loop_index}:#{loop_last_flag} }]' '[0:0 1:1 ]'
# The index follows the sort order, not the number of the object.
test_format s1: '[#{S/t:#{loop_index}#{session_name} }]' '[0s7 1s6 2s5 3s4 4s3 5s2 6s1 7s0 ]'
test_format s1: '[#{S/nr:#{loop_index}#{session_name} }]' '[0s7 1s6 2s5 3s4 4s3 5s2 6s1 7s0 ]'
test_format s1: '[#{W/ir:#{loop_index}#{window_index} }]' '[01 10 ]'
# The alternative for the active item has the index too.
test_format s1: '[#{S:#{loop_index}a,#{loop_index}b}]' '[0a1a2a3a4a5a6a7a]'
# Not set outside a loop.
test_format s1: '[#{loop_index}#{loop_last_flag}]' '[]'

# Clients: the nested client is the only attached client.
$TMUX2 new -d -s o -x60 -y20 "env TERM=xterm-256color $TMUX attach -t s3" || fail "new outer"
sleep 1
test_format s3 '[#{L:#{loop_index}#{loop_last_flag} }]' '[01 ]'

# The menu of the status line has the sessions used last, not Next/Previous.
$TMUX list-keys -T root MouseDown3StatusLeft | grep -q 'S/t:#{?#{&&:#{<:#{loop_index},6},#{!:#{session_active}}}' ||
	fail "no loop_index in MouseDown3StatusLeft"
$TMUX list-keys -T root MouseDown3StatusLeft | grep -q "'Next'" && fail "Next in the menu"
client=$($TMUX list-clients -F '#{client_name}' | head -n 1)
$TMUX run-shell -C -c "$client" "display-menu -c $client -xM -yW -T 's3' #{S/t:#{?#{&&:#{<:#{loop_index},6},#{!:#{session_active}}},'Switch To #[underscore]#{session_name}' '' {switch-client -t=#{session_id}#} ,}} '' 'Renumber' 'N' {move-window -r}" &
# The command can wait until the menu is closed.
sleep 1
out=$($TMUX2 capture-pane -p) || fail "capture"
n=$(echo "$out" | grep -c 'Switch To')
echo "$out" | grep 'Switch To' | grep -q 'Switch To s3' && fail "the current session is in the menu"
[ "$n" = 5 ] || fail "menu items: $n"

$TMUX kill-server 2>/dev/null
$TMUX2 kill-server 2>/dev/null
exit 0
