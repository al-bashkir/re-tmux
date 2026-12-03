#!/bin/sh

# list-sessions, list-windows, list-panes, list-clients and list-buffers sort
# with -O order, and -r reverses; without -O the list is in its own order.
# switch-client -n and -p take -O to move through the sessions in that order.

PATH=/bin:/usr/bin
TERM=screen

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
TMUX="$TEST_TMUX -f/dev/null -Ltest"
TMUX2="${OUTER_TMUX:-$TEST_TMUX} -f/dev/null -Ltest2"
$TMUX kill-server 2>/dev/null
$TMUX2 kill-server 2>/dev/null

fail() { echo "$1"; $TMUX kill-server 2>/dev/null; $TMUX2 kill-server 2>/dev/null; exit 1; }
# check expected command...: the command prints one item per line.
check() {
	want=$1; shift
	got=$("$@" | tr '\n' ' ')
	[ "$got" = "$want " ] || fail "$*: got '$got', want '$want'"
}

# Sessions b, a, c are created in this order (IDs and creation time), c is the
# most recent.
$TMUX new -d -s b -x80 -y24 -n n4 cat || exit 1
sleep 0.1
$TMUX new -d -s a -n n3 cat || exit 1
sleep 0.1
$TMUX new -d -s c -n n5 cat || exit 1
$TMUX set -g status off || exit 1

check 'a b c' $TMUX ls -O name -F '#{session_name}'
check 'c b a' $TMUX ls -O name -r -F '#{session_name}'
check 'b a c' $TMUX ls -O index -F '#{session_name}'
check 'c a b' $TMUX ls -O index -r -F '#{session_name}'
check 'b a c' $TMUX ls -O creation -F '#{session_name}'
check 'c a b' $TMUX ls -O creation -r -F '#{session_name}'
# Activity: the most recent first.
check 'c a b' $TMUX ls -O activity -F '#{session_name}'
check 'b a c' $TMUX ls -O activity -r -F '#{session_name}'
# Without -O the list is in the order of the tree (by name) and -r does nothing.
check 'a b c' $TMUX ls -F '#{session_name}'
check 'a b c' $TMUX ls -r -F '#{session_name}'
# The line number follows the new order.
check '0:a 1:b 2:c' $TMUX ls -F '#{line}:#{session_name}'
check '0:c 1:b 2:a' $TMUX ls -O name -r -F '#{line}:#{session_name}'

# Windows of a: the index order is n3 n1 n2, the name order n1 n2 n3. n1 is the
# one with the latest activity.
$TMUX new-window -d -t a: -n n1 cat || exit 1
$TMUX new-window -d -t a: -n n2 cat || exit 1
$TMUX swap-window -d -s a:0 -t a:2 || exit 1
check 'n2 n1 n3' $TMUX lsw -t a -F '#{window_name}'
sleep 0.2
$TMUX send-keys -t a:n3 x
sleep 0.2
$TMUX send-keys -t a:n1 x
sleep 0.2
check 'n2 n1 n3' $TMUX lsw -t a -O index -F '#{window_name}'
check 'n3 n1 n2' $TMUX lsw -t a -O index -r -F '#{window_name}'
check 'n1 n2 n3' $TMUX lsw -t a -O name -F '#{window_name}'
check 'n3 n2 n1' $TMUX lsw -t a -O name -r -F '#{window_name}'
check 'n1 n3 n2' $TMUX lsw -t a -O activity -F '#{window_name}'
check 'n2 n3 n1' $TMUX lsw -t a -O activity -r -F '#{window_name}'
check 'n2 n1 n3' $TMUX lsw -t a -F '#{window_name}'
# All windows, sorted as one list.
check 'a:n1 a:n2 a:n3 b:n4 c:n5' $TMUX lsw -a -O name -F '#{session_name}:#{window_name}'
check 'c:n5 b:n4 a:n3 a:n2 a:n1' $TMUX lsw -a -O name -r -F '#{session_name}:#{window_name}'

# Panes of a:n1: the layout order is not the order of the IDs.
$TMUX split-window -d -t a:n1 cat || exit 1
$TMUX split-window -d -t a:n1 cat || exit 1
$TMUX swap-pane -d -s a:n1.0 -t a:n1.2 || exit 1
layout=$($TMUX lsp -t a:n1 -F '#{pane_id}' | tr '\n' ' ' | sed 's/ $//')
sorted=$($TMUX lsp -t a:n1 -F '#{pane_id}' | sort | tr '\n' ' ' | sed 's/ $//')
rsorted=$($TMUX lsp -t a:n1 -F '#{pane_id}' | sort -r | tr '\n' ' ' | sed 's/ $//')
[ "$layout" != "$sorted" ] || fail "panes are in ID order: $layout"
check "$layout" $TMUX lsp -t a:n1 -F '#{pane_id}'
check "$layout" $TMUX lsp -t a:n1 -O index -F '#{pane_id}'
check "$layout" $TMUX lsp -t a:n1 -O name -F '#{pane_id}'
check "$sorted" $TMUX lsp -t a:n1 -O creation -F '#{pane_id}'
check "$rsorted" $TMUX lsp -t a:n1 -O creation -r -F '#{pane_id}'

# Buffers: sizes 1, 5, 3 and names bb, aa, cc, created in that order.
$TMUX set-buffer -b bb x || exit 1
sleep 0.1
$TMUX set-buffer -b aa xxxxx || exit 1
sleep 0.1
$TMUX set-buffer -b cc xxx || exit 1
check 'aa bb cc' $TMUX lsb -O name -F '#{buffer_name}'
check 'cc bb aa' $TMUX lsb -O name -r -F '#{buffer_name}'
check 'bb cc aa' $TMUX lsb -O size -F '#{buffer_name}'
check 'aa cc bb' $TMUX lsb -O size -r -F '#{buffer_name}'
check 'cc aa bb' $TMUX lsb -O creation -F '#{buffer_name}'
check 'bb aa cc' $TMUX lsb -O creation -r -F '#{buffer_name}'
check 'cc aa bb' $TMUX lsb -F '#{buffer_name}'

# Clients: o1 is the first, with the smaller size.
$TMUX2 new -d -s o1 -x40 -y10 "env TERM=xterm-256color $TMUX attach -t a" || exit 1
sleep 0.5
$TMUX2 new -d -s o2 -x60 -y10 "env TERM=xterm-256color $TMUX attach -t b" || exit 1
sleep 0.5
first=$($TMUX lsc -F '#{client_name}' | head -1)
second=$($TMUX lsc -F '#{client_name}' | tail -1)
[ "$first" != "$second" ] || fail "one client: $first"
byname=$(printf '%s\n%s\n' "$first" "$second" | sort | tr '\n' ' ' | sed 's/ $//')
rbyname=$(printf '%s\n%s\n' "$first" "$second" | sort -r | tr '\n' ' ' | sed 's/ $//')
check "$byname" $TMUX lsc -O name -F '#{client_name}'
check "$rbyname" $TMUX lsc -O name -r -F '#{client_name}'
sizes=$($TMUX lsc -O size -F '#{client_width}' | tr '\n' ' ')
[ "$sizes" = "40 60 " ] || fail "lsc -O size: '$sizes'"
sizes=$($TMUX lsc -O size -r -F '#{client_width}' | tr '\n' ' ')
[ "$sizes" = "60 40 " ] || fail "lsc -O size -r: '$sizes'"
# By creation the older client is first; by activity the newer.
w=$($TMUX lsc -O creation -F '#{client_width}' | tr '\n' ' ')
[ "$w" = "40 60 " ] || fail "lsc -O creation: '$w'"
w=$($TMUX lsc -O creation -r -F '#{client_width}' | tr '\n' ' ')
[ "$w" = "60 40 " ] || fail "lsc -O creation -r: '$w'"
w=$($TMUX lsc -O activity -F '#{client_width}' | tr '\n' ' ')
[ "$w" = "60 40 " ] || fail "lsc -O activity: '$w'"
# The line number follows the order too.
w=$($TMUX lsc -O size -r -F '#{line}:#{client_width}' | tr '\n' ' ')
[ "$w" = "0:60 1:40 " ] || fail "lsc line: '$w'"

# switch-client: the client o1 is in a. By name the next is b, by index
# (b a c) c, by name reversed c.
sw() {
	$TMUX switch-client -c "$first" "$@" || fail "switch-client $*"
	got=$($TMUX lsc -F '#{client_name} #{client_session}' | grep "^$first " | cut -d' ' -f2)
	$TMUX switch-client -c "$first" -t a || fail "switch-client -t a"
	echo "$got"
}
[ "$(sw -n -O name)" = b ] || fail "-n -O name: $(sw -n -O name)"
[ "$(sw -p -O name)" = c ] || fail "-p -O name: $(sw -p -O name)"
[ "$(sw -n -O index)" = c ] || fail "-n -O index: $(sw -n -O index)"
[ "$(sw -p -O index)" = b ] || fail "-p -O index: $(sw -p -O index)"
# Without -O the next session is the next by name.
[ "$(sw -n)" = b ] || fail "-n: $(sw -n)"
[ "$(sw -p)" = c ] || fail "-p: $(sw -p)"

$TMUX kill-server 2>/dev/null
$TMUX2 kill-server 2>/dev/null
exit 0
