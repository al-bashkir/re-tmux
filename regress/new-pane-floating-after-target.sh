#!/bin/sh

# A new floating pane is put into the layout right after the pane it was made
# from (upstream e680420c89), also inside a nested split. The order of the
# panes in #{window_layout} shows it (3.8 prints JSON, older versions the
# classic layout string; the script reads both).

PATH=/bin:/usr/bin
TERM=screen

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
TMUX="$TEST_TMUX -f/dev/null -Ltest"
$TMUX kill-server 2>/dev/null

fail() { echo "$1"; $TMUX kill-server 2>/dev/null; exit 1; }

# The pane indexes in the order of the layout cells, on one line.
order() {
	l=$($TMUX display-message -p '#{window_layout}') || return 1
	case "$l" in
	'{'*) echo "$l" | grep -o '"i":[0-9]*' | tr -dc '0-9\n' ;;
	*) echo "${l%%<*}" | grep -oE '[0-9]+x[0-9]+,-?[0-9]+,-?[0-9]+,[0-9]+' |
		sed 's/.*,//' ;;
	esac | tr '\n' ' '
}

# Tiled panes 0 | 1 over 2 (the right side is a node of its own).
check() {
	$TMUX kill-server 2>/dev/null
	sleep 0.5
	$TMUX new -d -x80 -y24 -- sleep 100 || exit 1
	$TMUX split-window -h -d -- sleep 100 || fail "split"
	$TMUX split-window -v -d -t 1 -- sleep 100 || fail "split"
	$TMUX new-pane -d -t "$1" -x 10 -y 5 -- sleep 100 || fail "new-pane -t $1"
	got=$(order)
	[ "$got" = "$2" ] || fail "new-pane -t $1: layout order '$got', want '$2'"
	$TMUX has-session || fail "server stopped (new-pane -t $1)"
}

check 0 '0 3 1 2 '
check 1 '0 1 3 2 '
check 2 '0 1 2 3 '

$TMUX kill-server 2>/dev/null
exit 0
