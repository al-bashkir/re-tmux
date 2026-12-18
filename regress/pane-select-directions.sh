#!/bin/sh

# select-pane -U, -D, -L and -R choose the neighbour of the active pane in a
# 3x3 tiled window, and wrap round at the edge of the window. A floating pane
# does not take part in the search of a tiled pane, and a search from the
# floating pane stays on it. #{pane_index} names the pane after each move.
# The expected indexes are the ones of tmux 3.8.

PATH=/bin:/usr/bin
TERM=screen

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
TMUX="$TEST_TMUX -LtestPSD$$ -f/dev/null"
$TMUX kill-server 2>/dev/null

fail()
{
	echo "$*" >&2
	$TMUX kill-server 2>/dev/null
	exit 1
}

# go FROM DIR WANT: make pane FROM active, move in DIR, expect pane index WANT.
go()
{
	$TMUX select-pane -t "$1" || fail "select-pane -t $1 failed"
	$TMUX select-pane -"$2" || fail "select-pane -$2 from $1 failed"
	got=$($TMUX display-message -p '#{pane_index}')
	[ "$got" = "$3" ] || fail "from $1 -$2: got pane $got, expected $3"
}

# step DIR WANT: move in DIR from the active pane, expect pane index WANT.
step()
{
	$TMUX select-pane -"$1" || fail "select-pane -$1 failed"
	got=$($TMUX display-message -p '#{pane_index}')
	[ "$got" = "$2" ] || fail "-$1: got pane $got, expected $2"
}

$TMUX new-session -d -x 80 -y 24 'sleep 1000' || exit 1
for i in 1 2 3 4 5 6 7 8; do
	$TMUX split-window -d 'sleep 1000' || fail "split-window failed"
	$TMUX select-layout tiled || fail "select-layout tiled failed"
done
$TMUX new-pane -d -x 20 -y 6 -X 30 -Y 8 'sleep 1000' || fail "new-pane failed"

# The tiled panes are 0 1 2 / 3 4 5 / 6 7 8, and the floating pane is 9.
[ "$($TMUX list-panes -F '#{pane_index}' | tr '\n' ' ')" = "0 1 2 3 4 5 6 7 8 9 " ] ||
	fail "unexpected pane list"
[ "$($TMUX display-message -p -t 9 '#{pane_floating_flag}')" = 1 ] ||
	fail "pane 9 is not floating"

# From the top left pane: up and left wrap to the other edge.
$TMUX select-pane -t 0 || fail "select-pane -t 0 failed"
step U 6
step D 0
step L 2
step R 0

# A row of moves in one direction goes round the window.
step U 6
step U 3
step U 0
step D 3
step D 6
step D 0
step L 2
step L 1
step L 0
step R 1
step R 2
step R 0

# From the middle pane the floating pane (over it) is not a neighbour.
go 4 U 1
go 4 D 7
go 4 L 3
go 4 R 5

# From the floating pane there is no tiled neighbour: the pane stays.
go 9 U 9
go 9 D 9
go 9 L 9
go 9 R 9

$TMUX kill-server 2>/dev/null
exit 0
