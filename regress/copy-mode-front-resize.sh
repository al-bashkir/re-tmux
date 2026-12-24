#!/bin/sh
# Fails on tmux 3.8 on purpose: 3.8 does not resize a copy mode that comes back to the front.

# A copy mode that was behind another mode while its pane got smaller comes back
# to the front with the new size. The terminal gets its lines once, by the redraw
# of the pane, and not also by the resize.

. ./regress-common.inc

PATH=/bin:/usr/bin
TERM=screen

[ -z "$TEST_TMUX" ] && TEST_TMUX=$(readlink -f ../tmux)
TMUX="$TEST_TMUX -f/dev/null -Ltest"
TMUX2="$TEST_TMUX -f/dev/null -Ltest2"
$TMUX kill-server 2>/dev/null
$TMUX2 kill-server 2>/dev/null
LOG=$(mktemp) || exit 1
trap '$TMUX2 kill-server 2>/dev/null; $TMUX kill-server 2>/dev/null; rm -f "$LOG"' EXIT

fail() { echo "$1" >&2; exit 1; }

$TMUX new-session -d -x 40 -y 10 \
    'i=0; while [ $i -lt 30 ]; do echo "row $i"; i=$((i + 1)); done; exec sleep 100' ||
	exit 1
$TMUX set -g status off \; set -g window-size manual || exit 1
wait_for_text 'row 29' $TMUX capture-pane -p || fail "no text"
$TMUX2 new-session -d -x 40 -y 10 "$TMUX attach" \; set -g status off || exit 1
wait_for_clients 1 $TMUX || fail "no client"

# The rows under the clock have changed when the client shows it.
$TMUX copy-mode \; clock-mode \; resize-window -x 30 -y 8 || exit 1
no_rows() { ! $TMUX2 capture-pane -p | grep -q row; }
wait_until no_rows || fail "the clock is not shown"

$TMUX2 pipe-pane -O "cat >'$LOG'" || exit 1
$TMUX copy-mode || exit 1
wait_for_text 'row 29' $TMUX2 capture-pane -p || fail "no copy mode"
$TMUX2 pipe-pane || exit 1

# The mark of the position in the first row is written with each drawing.
position() { grep -o '\[0/[0-9]*\]' "$LOG" | wc -l; }
written() { [ "$(position)" -ge 1 ]; }
wait_until written || fail "no position in the output"
[ "$(position)" -eq 1 ] || fail "the lines came $(position) times"
exit 0
