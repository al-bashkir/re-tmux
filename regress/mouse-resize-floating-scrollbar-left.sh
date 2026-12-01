#!/bin/sh

# A floating pane with a scrollbar on the left is resized with the mouse from
# its left border, which is left of the scrollbar, and the scrollbar itself is
# not the border.

PATH=/bin:/usr/bin
TERM=screen

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
TMUX="$TEST_TMUX -f/dev/null -Ltest"
TMUX2="${OUTER_TMUX:-$TEST_TMUX} -f/dev/null -Ltest2"
PROBE="$TEST_TMUX -f/dev/null -Ltest3"
$TMUX kill-server 2>/dev/null
$TMUX2 kill-server 2>/dev/null
$PROBE kill-server 2>/dev/null

fail() { echo "$1"; $TMUX kill-server 2>/dev/null; $TMUX2 kill-server 2>/dev/null; exit 1; }

# The cell of a floating pane has the border inside it in tmux 3.8 (b=1) and
# has not here (b=0): a probe pane tells which. float W H L T COMMAND makes a
# floating pane that is W by H at column L, row T inside its border.
$PROBE new -d -x80 -y24 'sleep 100' || exit 1
$PROBE new-pane -d -x 20 -y 10 -X 5 -Y 3 'sleep 100' || exit 1
b=0
[ "$($PROBE list-panes -F '#{pane_width}' | tail -n 1)" = 18 ] && b=1
$PROBE kill-server

# Send events (SGR sequences) to the client that runs in the outer server.
send() { $TMUX2 send-keys -l "$(printf "$1")"; sleep 0.3; }
geometry() { $TMUX list-panes -F '#{pane_floating_flag} #{pane_width}x#{pane_height} #{pane_left},#{pane_top}' | tail -n 1; }

$TMUX new -d -x80 -y24 'sleep 100' || exit 1
$TMUX set -g status off || exit 1
$TMUX set -g mouse on || exit 1
$TMUX set -g pane-scrollbars on || exit 1
$TMUX set -g pane-scrollbars-position left || exit 1
# A pane of 20x8 inside its border at column 30, row 5 (the scrollbar is the
# column left of it; with the scrollbar the cell here is 21 wide).
$TMUX new-pane -d -x $((21 + 2 * b)) -y $((8 + 2 * b)) -X $((29 - b)) -Y $((5 - b)) 'sleep 100' || fail "new-pane"
start=$(geometry)
$TMUX2 new -d -x80 -y24 "env TERM=xterm-256color $TMUX attach" || exit 1
sleep 1

# The left border is at column 28 (the scrollbar is at 29): the bottom left
# corner is at row 13 (0-based), so with 1-based SGR numbers it is 29;14.
# Drag it 4 columns to the left: the pane gets wider by 4.
send '\033[<0;29;14M\033[<32;27;15M\033[<32;25;15M\033[<0;25;15m'
after=$(geometry)
echo "start $start after $after"
[ "$start" != "$after" ] || fail "the corner drag changed nothing: $start"
w1=${start#* }
w1=${w1%%x*}
w2=${after#* }
w2=${w2%%x*}
[ "$w2" -gt "$w1" ] || fail "the pane did not get wider: $start, then $after"

$TMUX kill-server 2>/dev/null
$TMUX2 kill-server 2>/dev/null
exit 0
