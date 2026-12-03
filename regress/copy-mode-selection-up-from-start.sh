#!/bin/sh

# A selection that starts in column 0 and goes up (emacs keys): the check
# whether a cell is selected takes one from the start column with the
# unsigned wrap of C. The server must stay alive.

PATH=/bin:/usr/bin
TERM=screen

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
TMUX="$TEST_TMUX -LtestA$$ -f/dev/null"
$TMUX kill-server 2>/dev/null

cleanup()
{
	$TMUX kill-server 2>/dev/null
}
trap cleanup 0
trap 'exit 1' 1 2 3 15

$TMUX new -d -x40 -y10 'printf "one\ntwo\nthree\n"; cat' || exit 1
sleep 0.5

$TMUX copy-mode || exit 1
$TMUX send-keys -X cursor-down || exit 1
$TMUX send-keys -X start-of-line || exit 1
$TMUX send-keys -X begin-selection || exit 1
$TMUX send-keys -X cursor-up || exit 1
$TMUX send-keys -X cursor-up || exit 1

[ "$($TMUX display-message -p '#{pane_in_mode} #{selection_present}')" = "1 1" ] ||
	exit 1

exit 0
