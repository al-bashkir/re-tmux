#!/bin/sh

# A window taller than the client scrolls when the cursor reaches the bottom
# of the client: the cursor line is shown on the last line, not in the middle.

PATH=/bin:/usr/bin
TERM=screen

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
TMUX="$TEST_TMUX -f/dev/null -Ltest"
TMUX2="${OUTER_TMUX:-$TEST_TMUX} -f/dev/null -Ltest2"
$TMUX kill-server 2>/dev/null
$TMUX2 kill-server 2>/dev/null

fail() { echo "$1"; $TMUX kill-server 2>/dev/null; $TMUX2 kill-server 2>/dev/null; exit 1; }

$TMUX new -d -x80 -y40 "seq -f L%g 1 21; cat" || exit 1
$TMUX set -g status off || exit 1
$TMUX set -g window-size manual || exit 1
$TMUX2 new -d -x80 -y10 "env TERM=xterm-256color $TMUX attach" || exit 1
sleep 1

# The cursor is on row 21 of 40; the client has 10 rows: rows 12 to 21 show.
first=$($TMUX2 capture-pane -p | head -n 1 | tr -d ' ')
[ "$first" = "L13" ] || fail "first line of the client is '$first', not L13"

$TMUX kill-server 2>/dev/null
$TMUX2 kill-server 2>/dev/null
exit 0
