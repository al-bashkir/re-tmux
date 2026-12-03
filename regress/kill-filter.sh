#!/bin/sh

# kill-pane, kill-window and kill-session take -f with -a: only the panes,
# windows or sessions for which the format is true are killed. -f without -a
# is an error.

PATH=/bin:/usr/bin
TERM=screen

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
TMUX="$TEST_TMUX -f/dev/null -Ltest"
$TMUX kill-server 2>/dev/null

fail() { echo "$1"; $TMUX kill-server 2>/dev/null; exit 1; }

# Panes: the title tells them apart. -a keeps the target pane.
$TMUX new -d -x80 -y30 -s main cat || exit 1
$TMUX select-pane -T keep || exit 1
for t in drop1 keep2 drop3; do
	id=$($TMUX splitw -d -P -F '#{pane_id}' cat) || exit 1
	$TMUX select-pane -t "$id" -T $t || exit 1
done
ids=$($TMUX list-panes -F '#{pane_id}:#{pane_title}')
n=$($TMUX list-panes | wc -l)
[ "$n" = 4 ] || fail "want 4 panes, have $n: $ids"
$TMUX kill-pane -a -f '#{m:drop*,#{pane_title}}' -t %0 || fail "kill-pane -a -f failed"
left=$($TMUX list-panes -F '#{pane_title}' | sort | tr '\n' ' ')
case "$left" in
"keep keep2 ") ;;
*) fail "kill-pane -a -f left '$left'" ;;
esac
# Without -f every other pane goes.
$TMUX kill-pane -a -t %0 || fail "kill-pane -a failed"
[ "$($TMUX list-panes | wc -l)" = 1 ] || fail "kill-pane -a left panes"

# Windows.
for n in a1 b2 a3 b4; do
	$TMUX neww -d -n $n cat || exit 1
done
$TMUX kill-window -a -f '#{m:a*,#{window_name}}' -t :0 || fail "kill-window -a -f failed"
left=$($TMUX list-windows -F '#{window_name}' | sort | tr '\n' ' ')
case "$left" in
"b2 b4 "*|*" b2 b4 ") ;;
*) fail "kill-window -a -f left '$left'" ;;
esac
[ "$($TMUX list-windows | wc -l)" = 3 ] || fail "kill-window -a -f: want 3 windows: $left"

# The current window linked twice is killed (once) only if it matches.
$TMUX link-window -s :0 -t :9 || exit 1
$TMUX kill-window -a -f '#{==:#{window_name},nomatch}' -t :0 || exit 1
[ "$($TMUX list-windows | wc -l)" = 4 ] || fail "kill-window -a: non matching windows died"
$TMUX kill-window -a -f '#{m:b*,#{window_name}}' -t :0 || exit 1
left=$($TMUX list-windows -F '#{window_name}' | tr '\n' ' ')
[ "$($TMUX list-windows | wc -l)" = 2 ] || fail "kill-window -a -f with a link: windows '$left'"

# Sessions.
$TMUX new -d -s foo1 cat || exit 1
$TMUX new -d -s bar cat || exit 1
$TMUX new -d -s foo2 cat || exit 1
$TMUX kill-session -a -f '#{m:foo*,#{session_name}}' -t main || fail "kill-session -a -f failed"
left=$($TMUX list-sessions -F '#{session_name}' | sort | tr '\n' ' ')
[ "$left" = "bar main " ] || fail "kill-session -a -f left '$left'"
$TMUX new -d -s foo3 cat || exit 1
$TMUX kill-session -a -t main || fail "kill-session -a failed"
left=$($TMUX list-sessions -F '#{session_name}' | tr '\n' ' ')
[ "$left" = "main " ] || fail "kill-session -a left '$left'"

# -f needs -a (and kill-session -C is not -a).
for c in kill-pane kill-window kill-session; do
	err=$($TMUX $c -f 1 2>&1) && fail "$c -f without -a worked"
	[ "$err" = "-f only valid with -a" ] || fail "$c -f: '$err'"
done
err=$($TMUX kill-session -C -a -f 1 2>&1) && fail "kill-session -C -a -f worked"
[ "$err" = "-f only valid with -a" ] || fail "kill-session -C -a -f: '$err'"

$TMUX kill-server 2>/dev/null
exit 0
