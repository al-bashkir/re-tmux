#!/bin/sh

# With focus-follows-mouse on, moving the mouse into a pane selects it. With
# it off, the mouse move does not change the active pane.

PATH=/bin:/usr/bin
TERM=screen

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
TMUX="$TEST_TMUX -f/dev/null -Ltest"
TMUX2="${OUTER_TMUX:-$TEST_TMUX} -f/dev/null -Ltest2"
$TMUX kill-server 2>/dev/null
$TMUX2 kill-server 2>/dev/null

fail() { echo "$1"; $TMUX kill-server 2>/dev/null; $TMUX2 kill-server 2>/dev/null; exit 1; }
active() { $TMUX display -p '#{pane_index}'; }
# Move the mouse (no button) to column $1, row 5, as an SGR sequence, to the
# client that runs in the outer server.
move() { $TMUX2 send-keys -l "$(printf '\033[<35;%s;5M' $1)"; sleep 1; }

$TMUX new -d -x81 -y21 cat || exit 1
$TMUX set -g status off || exit 1
$TMUX set -g mouse on || exit 1
$TMUX split-window -h cat || exit 1
$TMUX2 new -d -x81 -y21 "env TERM=xterm-256color $TMUX attach" || exit 1
sleep 1
[ "$(active)" = 1 ] || fail "start: $(active)"

# Off: the move does nothing.
move 10
[ "$(active)" = 1 ] || fail "off: $(active)"

# On: the move into the left pane selects it, and back into the right one.
$TMUX set -g focus-follows-mouse on || fail "no option focus-follows-mouse"
sleep 1
move 10
[ "$(active)" = 0 ] || fail "on, left pane: $(active)"
move 70
[ "$(active)" = 1 ] || fail "on, right pane: $(active)"

$TMUX kill-server 2>/dev/null
$TMUX2 kill-server 2>/dev/null
exit 0
