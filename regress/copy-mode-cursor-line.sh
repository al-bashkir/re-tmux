#!/bin/sh

# copy_cursor_line is the text of the line of the cursor in copy mode, from the
# history of the pane, also when the view is scrolled and has line numbers.

PATH=/bin:/usr/bin
TERM=screen

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
TMUX="$TEST_TMUX -f/dev/null -Ltest"
$TMUX kill-server 2>/dev/null

fail() { echo "$1"; $TMUX kill-server 2>/dev/null; exit 1; }

$TMUX new -d -x30 -y8 "seq 1 30; cat" || exit 1
$TMUX set -g status off || exit 1
sleep 1

for mode in off absolute; do
	$TMUX set -w copy-mode-line-numbers $mode || exit 1
	$TMUX copy-mode || exit 1
	# The view shows 25 to 30 and an empty line: the cursor is on the empty
	# line, two lines up is 29.
	$TMUX send -X history-bottom || exit 1
	$TMUX send -X cursor-up || exit 1
	$TMUX send -X cursor-up || exit 1
	got=$($TMUX display -p '#{copy_cursor_line}')
	[ "$got" = 29 ] || fail "$mode: cursor line '$got', want 29"
	# Scroll up by a page and put the cursor on the top line.
	$TMUX send -X page-up || exit 1
	$TMUX send -X top-line || exit 1
	got=$($TMUX display -p '#{copy_cursor_line}')
	case "$got" in
	[0-9]|[0-9][0-9]) ;;
	*) fail "$mode: top line '$got'" ;;
	esac
	[ "$got" -lt 24 ] || fail "$mode: top line '$got' is not above the first view"
	$TMUX send -X cancel
done

$TMUX kill-server 2>/dev/null
exit 0
