#!/bin/sh

# new-window -S selects an existing window instead of creating one: the window
# at the index given by -t if there is one, else the window named by -n; if
# neither exists the window is created (tmux a6f9a206b7 "Extend neww -S to
# work with -t as well as -t").

PATH=/bin:/usr/bin
TERM=screen

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
TMUX="$TEST_TMUX -f/dev/null -Ltest"
$TMUX kill-server 2>/dev/null

fail() { echo "$1"; $TMUX kill-server 2>/dev/null; exit 1; }

# chk WHAT EXPECTED: the window indexes and the current window.
chk() {
	got=$($TMUX list-windows -t s -F '#{window_index}#{?window_active,*,}' | tr '\n' ' ')
	[ "$got" = "$2 " ] || fail "$1: got '$got', expected '$2 '"
}

$TMUX new -d -s s 'sleep 100' || exit 1
$TMUX neww -d -t s:3 -n three 'sleep 100' || exit 1
chk "setup" "0* 3"

# -t at an existing index selects that window.
$TMUX neww -S -t s:3 'sleep 100' || fail "-S -t existing index failed"
chk "-S -t s:3" "0 3*"

# -d does not select it.
$TMUX neww -dS -t s:0 'sleep 100' || fail "-dS -t existing index failed"
chk "-dS -t s:0" "0 3*"

# -t is preferred to -n.
$TMUX neww -S -t s:0 -n three 'sleep 100' || fail "-S -t with -n failed"
chk "-S -t s:0 -n three" "0* 3"

# With no window at the index, a window is created there.
$TMUX neww -S -t s:5 'sleep 100' || fail "-S -t new index failed"
chk "-S -t s:5" "0 3 5*"

# Without -t, -n still selects by name.
$TMUX neww -S -n three 'sleep 100' || fail "-S -n failed"
chk "-S -n three" "0 3* 5"

$TMUX kill-server 2>/dev/null
exit 0
