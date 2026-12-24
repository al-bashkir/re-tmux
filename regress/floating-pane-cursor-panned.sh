#!/bin/sh
# Fails on tmux 3.8 on purpose: it compares a column of the view with columns of the window.

# A client shows a part of a wider window. The cursor of a pane is hidden where
# a floating pane covers it and shown where none does.

. ./regress-common.inc

PATH=/bin:/usr/bin
TERM=screen

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
TMUX="$TEST_TMUX -LtestA$$ -f/dev/null"
TMUX2="$TEST_TMUX -LtestB$$ -f/dev/null"
trap 'stop_server $TMUX; stop_server $TMUX2' 0
trap 'exit 1' 1 2 3 15

$TMUX new -d -x60 -y10 cat || exit 1
$TMUX set -g status off || exit 1
$TMUX set -g window-size manual || exit 1
$TMUX resize-window -x60 -y10 || exit 1
$TMUX2 new -d -x40 -y10 "$TMUX attach" || exit 1
wait_for_clients 1 $TMUX || exit 1

# The view starts at column 20, the floating pane covers the columns 30 to 44.
$TMUX new-pane -d -x15 -y6 -X30 -Y2 cat || exit 1
$TMUX refresh-client -t "$($TMUX list-clients -F '#{client_name}')" -R 20 || exit 1

# check column cursor_flag: the cursor of the pane is in this column of the window
check()
{
	$TMUX respawn-pane -k -t :.0 "printf '\\033[5;$(($1 + 1))H'; cat" || exit 1
	wait_for_output "$1" $TMUX display -p -t :.0 '#{cursor_x}' || exit 1
	wait_for_output "$2" $TMUX2 display -p '#{cursor_flag}' || {
		echo "column $1: cursor is not $2"
		exit 1
	}
}
check 25 1
check 35 0
check 50 1

exit 0
