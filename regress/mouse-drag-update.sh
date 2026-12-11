#!/bin/sh

# The first move of a drag runs the bound command (new-pane -M, move-pane -M).
# After that the client keeps the drag: the next moves go to the function that
# the command set, and the binding does not run again. The pane follows the
# last move, and the release ends the drag.

PATH=/bin:/usr/bin
TERM=screen

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
TMUX="$TEST_TMUX -f/dev/null -Ltest"
TMUX2="${OUTER_TMUX:-$TEST_TMUX} -f/dev/null -Ltest2"
$TMUX kill-server 2>/dev/null
$TMUX2 kill-server 2>/dev/null

fail() { echo "$1"; $TMUX kill-server 2>/dev/null; $TMUX2 kill-server 2>/dev/null; exit 1; }

# Send events (SGR sequences) to the client that runs in the outer server.
send() { $TMUX2 send-keys -l "$(printf "$1")"; sleep 0.3; }
geometry() { $TMUX list-panes -F '#{pane_floating_flag} #{pane_width}x#{pane_height} #{pane_left},#{pane_top}' | tail -n 1; }

$TMUX new -d -x80 -y24 'sleep 100' || exit 1
$TMUX set -g status off || exit 1
$TMUX set -g mouse on || exit 1
$TMUX set -g default-command 'sleep 100' || exit 1
$TMUX2 new -d -x80 -y24 "env TERM=xterm-256color $TMUX attach" || exit 1
sleep 1

# new-pane -M: Ctrl (16) and button 1. Press at column 3, row 1 and move twice.
# The first move makes the pane and the second one sizes it.
send '\033[<16;3;1M\033[<48;6;3M'
first=$(geometry)
send '\033[<48;10;5M'
second=$(geometry)
send '\033[<16;10;5m'
[ "$(geometry)" = "$second" ] || fail "the release changed the pane: $(geometry)"
[ "$first" = "1 2x1 3,1" ] || fail "new-pane after the first move: $first"
[ "$second" = "1 6x3 3,1" ] || fail "new-pane after the second move: $second"
# A move with no button does not size it.
send '\033[<35;40;15M'
[ "$(geometry)" = "$second" ] || fail "a move with no button changed the pane: $(geometry)"

# move-pane -M: Meta (8) and button 1 in the floating pane. Move twice.
send '\033[<8;5;3M\033[<40;8;5M'
first=$(geometry)
send '\033[<40;12;7M'
second=$(geometry)
send '\033[<8;12;7m'
[ "$(geometry)" = "$second" ] || fail "the release moved the pane: $(geometry)"
[ "$first" = "1 6x3 6,3" ] || fail "move-pane after the first move: $first"
[ "$second" = "1 6x3 10,5" ] || fail "move-pane after the second move: $second"

$TMUX kill-server 2>/dev/null
$TMUX2 kill-server 2>/dev/null
exit 0
