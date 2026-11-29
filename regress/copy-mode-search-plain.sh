#!/bin/sh

# Plain text (not regex) search in copy mode must find a match, forwards
# and backwards.

PATH=/bin:/usr/bin
TERM=screen

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
TMUX="$TEST_TMUX -f/dev/null -Ltest"
$TMUX kill-server 2>/dev/null

$TMUX new -d -x40 -y10 \
      "cat copy-mode-test.txt; printf '\e[9;15H'; cat" || exit 1
$TMUX set -g window-size manual || exit 1
$TMUX set -g mode-keys vi || exit 1
sleep 1

$TMUX copy-mode || exit 1
$TMUX send-keys -X history-top
$TMUX send-keys -X start-of-line
$TMUX send-keys -X search-forward 'words'
[ "$($TMUX display -p '#{copy_cursor_x},#{copy_cursor_y}')" = "10,0" ] || exit 1

$TMUX send-keys -X history-bottom
$TMUX send-keys -X search-backward 'Indented'
[ "$($TMUX display -p '#{copy_cursor_x},#{copy_cursor_y}')" = "8,1" ] || exit 1

# In emacs mode, a forward search leaves the cursor just after the match.
$TMUX send-keys -X cancel
$TMUX set -g mode-keys emacs || exit 1
$TMUX copy-mode || exit 1
$TMUX send-keys -X history-top
$TMUX send-keys -X start-of-line
$TMUX send-keys -X search-forward 'words'
[ "$($TMUX display -p '#{copy_cursor_x},#{copy_cursor_y}')" = "15,0" ] || exit 1

$TMUX kill-server 2>/dev/null
exit 0
