#!/bin/sh

# With pane-border-status top, dragging the bottom right corner of a floating
# pane (made with new-pane) resizes it and keeps its position.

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
$TMUX set -g pane-border-status top || exit 1
float 20 10 5 3 'sleep 100' || fail "new-pane"
[ "$(geometry)" = "1 20x10 5,3" ] || fail "start: $(geometry)"
$TMUX2 new -d -x80 -y24 "env TERM=xterm-256color $TMUX attach" || exit 1
sleep 1

# The bottom right corner is at column 25, row 13 (0-based): 10 columns and
# 3 rows more.
send '\033[<0;26;14M\033[<32;31;15M\033[<32;36;17M\033[<0;36;17m'
[ "$(geometry)" = "1 30x13 5,3" ] || fail "after corner drag: $(geometry)"

$TMUX kill-server 2>/dev/null
$TMUX2 kill-server 2>/dev/null
exit 0
