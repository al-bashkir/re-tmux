#!/bin/sh

# copy-mode: a drag that starts in a word selection goes on when the word at the
# press starts above the view: the cursor goes to the first row and follows the
# pointer.

. ./regress-common.inc

PATH=/bin:/usr/bin
TERM=screen
LC_ALL=C.UTF-8
export LC_ALL

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
TMUX="$TEST_TMUX -f/dev/null -Ltest"
TMUX2="${OUTER_TMUX:-$TEST_TMUX} -f/dev/null -Ltest2"
TEXT=$(mktemp) || exit 1

cleanup()
{
	$TMUX2 kill-server 2>/dev/null
	$TMUX kill-server 2>/dev/null
	rm -f "$TEXT"
}
trap cleanup EXIT
$TMUX2 kill-server 2>/dev/null
$TMUX kill-server 2>/dev/null

fail() { echo "$1" >&2; exit 1; }

# A line with one tab, two blank lines and a word after ten blanks, with blank
# lines above them in the history.
{
	echo word
	i=0; while [ $i -lt 20 ]; do echo; i=$((i + 1)); done
	printf '\t\n\n\n          longword\n'
	i=0; while [ $i -lt 30 ]; do echo x; i=$((i + 1)); done
	echo ready
} >"$TEXT"

$TMUX new-session -d -x 40 -y 10 "cat '$TEXT'; exec sleep 100" || exit 1
$TMUX set -g status off \; set -g mouse on \; set -g window-size manual \; \
    set -g mode-keys emacs || exit 1
wait_for_text ready $TMUX capture-pane -p || fail "no output"
$TMUX2 new-session -d -x 40 -y 10 "env TERM=xterm-256color $TMUX attach" ||
    exit 1
$TMUX2 set -g status off || exit 1
wait_for_clients 1 $TMUX || fail "no client"

mouse() { $TMUX2 send-keys -l "$(printf '\033[<%s;%s;1%s' "$1" "$2" "$3")"; }

# The line with the tab is the first row of the view, and the word is selected
# from the second blank line under it.
for x in 9 14 19; do
	$TMUX copy-mode || exit 1
	H=$($TMUX display -p '#{history_size}')
	$TMUX send -X goto-line $((H - 21)) \; send -X top-line \; \
	    send -X -N 2 cursor-down \; send -X select-word || exit 1

	mouse 0 $x M
	mouse 32 $((x + 1)) M
	# The cursor is on the first row, at the pointer or at the end of the tab.
	wait_for_output 0 $TMUX display -p '#{copy_cursor_y}' ||
	    fail "x=$x: the cursor is not on the first row"
	mouse 0 $((x + 1)) m
	wait_for_output 0 $TMUX display -p '#{pane_in_mode}' ||
	    fail "x=$x: the drag did not end"
done
exit 0
