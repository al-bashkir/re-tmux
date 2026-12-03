#!/bin/sh

# select-line selects the cursor line; a repeat count of N extends the
# selection by N - 1 lines (C: for (; np > 1; np--)).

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

$TMUX new -d -x20 -y8 'printf "aa\nbb\ncc\ndd\n"; cat' || exit 1
sleep 0.5

state()
{
	$TMUX display-message -p '#{selection_present} #{selection_start_y} #{selection_end_y} #{copy_cursor_y}'
}

# Rows 0 to 3 hold the text; the cursor starts on row 4.
$TMUX copy-mode || exit 1
$TMUX send-keys -X cursor-up || exit 1
$TMUX send-keys -X cursor-up || exit 1
$TMUX send-keys -X select-line || exit 1
[ "$(state)" = "1 2 2 2" ] || { echo "select-line: $(state)"; exit 1; }

$TMUX send-keys -X cancel || exit 1
$TMUX copy-mode || exit 1
$TMUX send-keys -X cursor-up || exit 1
$TMUX send-keys -X cursor-up || exit 1
$TMUX send-keys -N 2 -X select-line || exit 1
[ "$(state)" = "1 2 3 3" ] || { echo "select-line -N 2: $(state)"; exit 1; }

exit 0
