#!/bin/sh

# When display-panes ends, the unzoom resizes the active pane like any other
# resize (tmux aea209b142): the blank lines under the cursor are taken first, so
# the cursor is on the last row and the history is shorter than before the mode.

PATH=/bin:/usr/bin
TERM=screen

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
TMUX="$TEST_TMUX -f/dev/null -Ltest"
$TMUX kill-server 2>/dev/null

fail() { echo "$1"; $TMUX kill-server 2>/dev/null; exit 1; }

state() { $TMUX display-message -p -t %0 '#{history_size} #{cursor_y} #{pane_height}'; }

# The cursor is on the third row and the rows under it are empty.
$TMUX new -d -x80 -y24 -s main 'sleep 1; seq 1 30; printf "\033[3;1H\033[J"; sleep 100' || exit 1
$TMUX set -g status off || exit 1
$TMUX split-window -d -v 'sleep 100' || fail "split-window"
sleep 3
[ "$(state)" = "19 2 12" ] || fail "state before is '$(state)'"

# Without a client the mode ends with the time; with -d 1 it is short.
$TMUX display-panes -d 1 || fail "display-panes"
sleep 1
[ "$($TMUX display-message -p -t %0 '#{pane_in_mode}')" = 0 ] || fail "mode not ended"
after=$(state)
[ "$after" = "10 11 12" ] || fail "state is '$after', expected '10 11 12'"

$TMUX kill-server 2>/dev/null
exit 0
