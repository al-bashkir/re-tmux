#!/bin/sh

# move-pane -M (tmux 3.8 d4defd943a): M-MouseDrag1Pane and M-MouseDrag1Border
# move a floating pane with the mouse. The size does not change; the tiled
# pane is not moved and does not start copy mode.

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
float() {
	w=$1 h=$2 l=$3 t=$4
	shift 4
	$TMUX new-pane -d -x $((w + 2 * b)) -y $((h + 2 * b)) -X $((l - b)) -Y $((t - b)) "$@"
}

# Send events (SGR sequences) to the client that runs in the outer server.
send() { $TMUX2 send-keys -l "$(printf "$1")"; sleep 0.3; }
geometry() { $TMUX list-panes -F '#{pane_floating_flag} #{pane_width}x#{pane_height} #{pane_left},#{pane_top}' | tail -n 1; }

$TMUX new -d -x80 -y24 'sleep 100' || exit 1
$TMUX set -g status off || exit 1
$TMUX set -g mouse on || exit 1
float 20 10 5 3 'sleep 100' || fail "new-pane"
[ "$(geometry)" = "1 20x10 5,3" ] || fail "start: $(geometry)"

# The key bindings (tmux 3.8).
$TMUX list-keys -T root | grep -Eq ' M-MouseDrag1Pane +move-pane -M$' ||
	fail "M-MouseDrag1Pane binding: $($TMUX list-keys -T root | grep M-MouseDrag1Pane)"
$TMUX list-keys -T root | grep -Eq ' M-MouseDrag1Border +move-pane -M$' ||
	fail "M-MouseDrag1Border binding: $($TMUX list-keys -T root | grep M-MouseDrag1Border)"

$TMUX2 new -d -x80 -y24 "env TERM=xterm-256color $TMUX attach" || exit 1
sleep 1

# Meta (8) with button 1 inside the pane (column 10, row 6), dragged 3 columns right and
# 2 rows down.
send '\033[<8;11;7M\033[<40;14;9M\033[<8;14;9m'
[ "$(geometry)" = "1 20x10 8,5" ] || fail "after pane drag: $(geometry)"

# The same on the top border (row 4 now, column 12).
send '\033[<8;13;5M\033[<40;11;4M\033[<8;11;4m'
[ "$(geometry)" = "1 20x10 6,4" ] || fail "after border drag: $(geometry)"

# A drag in the tiled pane does nothing.
send '\033[<8;70;20M\033[<40;72;21M\033[<8;72;21m'
[ "$(geometry)" = "1 20x10 6,4" ] || fail "after tiled drag: $(geometry)"
[ "$($TMUX list-panes -F '#{pane_in_mode}' | head -n 1)" = "0" ] || fail "tiled pane in a mode"

# From the command line there is no mouse: no error, no change.
$TMUX move-pane -M || fail "move-pane -M"
[ "$(geometry)" = "1 20x10 6,4" ] || fail "after move-pane -M: $(geometry)"

$TMUX kill-server 2>/dev/null
$TMUX2 kill-server 2>/dev/null
exit 0
