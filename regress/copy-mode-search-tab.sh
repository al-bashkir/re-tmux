#!/bin/sh

# Searching in copy mode for text that holds a tab must find it, and mark it,
# at the real columns (a tab cell is wider than one column).

PATH=/bin:/usr/bin
TERM=screen

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
TMUX="$TEST_TMUX -f/dev/null -Ltest"
$TMUX kill-server 2>/dev/null

$TMUX new -d -x40 -y10 "printf 'a\\tb\\nc\\td\\te\\n'; cat" || exit 1
$TMUX set -g mode-keys vi || exit 1
sleep 1

$TMUX copy-mode || exit 1
$TMUX send-keys -X history-top
$TMUX send-keys -X start-of-line
$TMUX send-keys -X search-forward "$(printf 'a\tb')"
got=$($TMUX display -p '#{copy_cursor_x},#{copy_cursor_y} #{search_present} #{search_count}')
[ "$got" = "0,0 1 1" ] || { echo "forward: $got"; exit 1; }

# Backwards, from the end of the history.
$TMUX send-keys -X history-bottom
$TMUX send-keys -X search-backward "$(printf 'd\te')"
got=$($TMUX display -p '#{copy_cursor_x},#{copy_cursor_y} #{search_present} #{search_count}')
[ "$got" = "8,1 1 1" ] || { echo "backward: $got"; exit 1; }

$TMUX kill-server 2>/dev/null
exit 0
