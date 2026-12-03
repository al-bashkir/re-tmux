#!/bin/sh

# display-panes shows the active pane as it was before the window was zoomed (tmux
# 496bfdce38): the zoom shows other lines of the history in the pane, but the
# preview keeps the first row that the pane had.

PATH=/bin:/usr/bin
TERM=screen

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
TMUX="$TEST_TMUX -f/dev/null -Ltest"
TMUX2="${OUTER_TMUX:-$TEST_TMUX} -f/dev/null -Ltest2"
$TMUX kill-server 2>/dev/null
$TMUX2 kill-server 2>/dev/null

fail() { echo "$1"; $TMUX kill-server 2>/dev/null; $TMUX2 kill-server 2>/dev/null; exit 1; }

# The top pane has 30 lines, so that most of them are in the history. The cursor
# is on the third row and the rows under it are empty.
$TMUX new -d -x80 -y24 -s main 'sleep 1; seq 1 30; printf "\033[3;1H\033[J"; sleep 100' || exit 1
$TMUX set -g status off || exit 1
$TMUX split-window -d -v 'sleep 100' || fail "split-window"
$TMUX2 new -d -x80 -y24 -s a "env TERM=xterm-256color $TMUX attach" || exit 1
sleep 3
want=$($TMUX capture-pane -p -t %0 | sed -n 1p)

$TMUX display-panes -d 0 || fail "display-panes"
sleep 1
# The size of the pane follows the line at the right end of the row.
first=$($TMUX2 capture-pane -p -t a | sed -n 1p | sed 's/  .*//')
[ "$first" = "$want" ] || fail "first row of the preview is '$first', not '$want'"

$TMUX kill-server 2>/dev/null
$TMUX2 kill-server 2>/dev/null
exit 0
