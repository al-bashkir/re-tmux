#!/bin/sh

# cursor-centre-vertical and cursor-centre-horizontal move the cursor of copy
# mode to the middle of the pane, and M-l is bound to the horizontal one.

PATH=/bin:/usr/bin
TERM=screen

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
TMUX="$TEST_TMUX -f/dev/null -Ltest"
$TMUX kill-server 2>/dev/null

# Lines of 39 characters, so the middle column is on the text.
$TMUX new -d -x40 -y10 "yes xxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxx | head -30; cat" || exit 1
sleep 0.5
$TMUX set -g window-size manual || exit 1
$TMUX set -g mode-keys emacs

pos() { $TMUX display -p -t0 '#{copy_cursor_x},#{copy_cursor_y}'; }

$TMUX copy-mode
$TMUX send-keys -X history-top
$TMUX send-keys -X start-of-line
[ "$(pos)" = "0,0" ] || { echo "start: $(pos)"; exit 1; }

$TMUX send-keys -X cursor-centre-vertical
[ "$(pos)" = "0,5" ] || { echo "vertical: $(pos)"; exit 1; }
$TMUX send-keys -X cursor-centre-horizontal
[ "$(pos)" = "20,5" ] || { echo "horizontal: $(pos)"; exit 1; }

# The default key of emacs mode (C-l is bound to this one too, until tmux 3.8
# changes it to recentre-top-bottom).
$TMUX list-keys -T copy-mode | grep -q 'M-l .*send-keys -X cursor-centre-horizontal' ||
	{ echo "M-l"; exit 1; }

$TMUX kill-server 2>/dev/null
exit 0
