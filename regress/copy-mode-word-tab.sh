#!/bin/sh

# Word movement in copy mode must treat a tab as white space and skip the
# whole tab (a tab cell is wider than one column).

PATH=/bin:/usr/bin
TERM=screen

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
TMUX="$TEST_TMUX -f/dev/null -Ltest"
$TMUX kill-server 2>/dev/null

$TMUX new -d -x40 -y10 "printf 'ab\\t\\tcd ef\\n\\tgh\\n'; cat" || exit 1
$TMUX set -g mode-keys vi || exit 1
sleep 1

$TMUX copy-mode || exit 1
$TMUX send-keys -X history-top
$TMUX send-keys -X start-of-line
$TMUX send-keys -X next-word
got=$($TMUX display -p '#{copy_cursor_x},#{copy_cursor_y}')
[ "$got" = "16,0" ] || { echo "next-word: $got"; exit 1; }

# A tab at the start of a line is skipped by back-to-indentation.
$TMUX send-keys -X cursor-down
$TMUX send-keys -X back-to-indentation
got=$($TMUX display -p '#{copy_cursor_x},#{copy_cursor_y}')
[ "$got" = "8,1" ] || { echo "indentation: $got"; exit 1; }

$TMUX kill-server 2>/dev/null
exit 0
